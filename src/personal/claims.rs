//! Cross-process upload idempotency. No database session is held while waiting
//! for conversion, a second uploader, or a remote OCR service.
use super::*;
use std::time::Duration;
use tokio::time::sleep;

pub(super) enum Claim {
    Completed(Value),
    Acquired(Uuid),
}
pub(super) async fn acquire(pool: &PgPool, actor: Uuid, request: Uuid, fp: &str) -> Result<Claim> {
    let lease = Uuid::new_v4();
    let mut waited = false;
    sqlx::query("DELETE FROM upload_claims WHERE lease_until<now()-interval '1 day'")
        .execute(pool)
        .await?;
    loop {
        // Test for a durable receipt *after* attempting to claim. A competing
        // upload may just have atomically replaced its claim with a receipt.
        let mut tx = pool.begin().await?;
        let claimed=sqlx::query(
            "INSERT INTO upload_claims(actor,request_id,fingerprint,lease,lease_until)
             VALUES($1,$2,$3,$4,now()+interval '90 seconds')
             ON CONFLICT(actor,request_id) DO UPDATE SET lease=$4,lease_until=excluded.lease_until,failed=false
             WHERE upload_claims.fingerprint=$3 AND upload_claims.lease_until<=now()
              AND (NOT $5 OR NOT upload_claims.failed)")
            .bind(actor).bind(request).bind(fp).bind(lease).bind(waited)
            .execute(&mut *tx).await?.rows_affected()==1;
        let previous: Option<(String, Value)> = sqlx::query_as(
            "SELECT fingerprint,result FROM knowledge_events WHERE actor=$1 AND request_id=$2",
        )
        .bind(actor)
        .bind(request)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some((key, result)) = previous {
            tx.rollback().await?;
            ensure!(key == fp, "input: request ID reused");
            return Ok(Claim::Completed(result));
        }
        if claimed {
            tx.commit().await?;
            return Ok(Claim::Acquired(lease));
        }
        let prior: Option<(String, bool)> = sqlx::query_as(
            "SELECT fingerprint,failed FROM upload_claims WHERE actor=$1 AND request_id=$2",
        )
        .bind(actor)
        .bind(request)
        .fetch_optional(&mut *tx)
        .await?;
        tx.commit().await?;
        if let Some((key, failed)) = prior {
            ensure!(key == fp, "input: request ID reused");
            ensure!(!failed, "input: 文件处理失败，请重试");
        }
        waited = true;
        sleep(Duration::from_millis(200)).await;
    }
}
pub(super) async fn run(
    pool: &PgPool,
    actor: Uuid,
    request: Uuid,
    lease: Uuid,
    processing: impl Future<Output = Result<Value>>,
) -> Result<Value> {
    // Keep polling the processing future during renewal. Its final transaction
    // deletes the claim and can hold that row lock while persisting the file.
    // Awaiting the UPDATE inside a timer arm would block our own commit.
    let renew = async {
        loop {
            sleep(Duration::from_secs(25)).await;
            let renewed = sqlx::query(
                "UPDATE upload_claims SET lease_until=now()+interval '90 seconds'
                WHERE actor=$1 AND request_id=$2 AND lease=$3 AND NOT failed",
            )
            .bind(actor)
            .bind(request)
            .bind(lease)
            .execute(pool)
            .await?;
            ensure!(
                renewed.rows_affected() == 1,
                "input: 任务已被接管，请使用原请求重试"
            );
        }
    };
    let result = tokio::select! {
        biased;
        result = processing => result,
        lost = renew => lost,
    };
    if result.is_err() {
        let _ = sqlx::query(
            "UPDATE upload_claims SET failed=true,lease_until=now()
            WHERE actor=$1 AND request_id=$2 AND lease=$3",
        )
        .bind(actor)
        .bind(request)
        .bind(lease)
        .execute(pool)
        .await;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::bail;

    #[tokio::test]
    #[ignore = "requires an isolated SHIORIUM_TEST_DATABASE_URL"]
    async fn lease_expiry_failure_and_replay() -> Result<()> {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect(&env::var("SHIORIUM_TEST_DATABASE_URL")?)
            .await?;
        sqlx::raw_sql("CREATE TEMP TABLE upload_claims(actor uuid,request_id uuid,fingerprint text,
            lease uuid,lease_until timestamptz,failed boolean DEFAULT false,PRIMARY KEY(actor,request_id));
            CREATE TEMP TABLE knowledge_events(actor uuid,request_id uuid,fingerprint text,result jsonb);")
            .execute(&pool).await?;
        let actor = Uuid::new_v4();
        let request = Uuid::new_v4();
        let claim = || acquire(&pool, actor, request, "same");
        let Claim::Acquired(old) = claim().await? else {
            bail!("unclaimed")
        };
        assert!(acquire(&pool, actor, request, "other").await.is_err());
        sqlx::query("UPDATE upload_claims SET lease_until=now()-interval '1 second'")
            .execute(&pool)
            .await?;
        let Claim::Acquired(new) = claim().await? else {
            bail!("no takeover")
        };
        assert_ne!(old, new);
        assert!(
            run(&pool, actor, request, old, async { bail!("stale") })
                .await
                .is_err()
        );
        let live: bool = sqlx::query_scalar("SELECT lease=$1 AND NOT failed FROM upload_claims")
            .bind(new)
            .fetch_one(&pool)
            .await?;
        assert!(live);
        assert!(
            run(&pool, actor, request, new, async {
                bail!("conversion failed")
            })
            .await
            .is_err()
        );
        let Claim::Acquired(retry) = claim().await? else {
            bail!("not retryable")
        };
        assert_ne!(new, retry);
        sqlx::raw_sql("INSERT INTO knowledge_events SELECT actor,request_id,fingerprint,'1'::jsonb FROM upload_claims;
            DELETE FROM upload_claims;").execute(&pool).await?;
        let Claim::Completed(receipt) = claim().await? else {
            bail!("no receipt")
        };
        assert_eq!(receipt, json!(1));
        assert!(acquire(&pool, actor, request, "other").await.is_err());
        Ok(())
    }
}
