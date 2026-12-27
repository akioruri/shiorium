//! Explicit opt-in only. Run against a disposable, dedicated shiorium_test database.
use anyhow::Result;
use object_store::memory::InMemory;
use shiorium::{
    embedding::{Batch, Provider},
    index::{self, Index},
    parser::Limits,
    reading::{download, fetch},
    retrieval::{self, Mode, Query},
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use uuid::Uuid;

#[derive(Default)]
struct Fake {
    down: AtomicBool,
    inputs: AtomicUsize,
}
impl Provider for Fake {
    fn profile(&self) -> &str {
        "unit-fixture-3d"
    }
    fn dimensions(&self) -> usize {
        3
    }
    async fn embed(&self, inputs: &[String]) -> Result<Batch> {
        anyhow::ensure!(!self.down.load(Ordering::Relaxed), "offline");
        self.inputs.fetch_add(inputs.len(), Ordering::Relaxed);
        let vectors = inputs
            .iter()
            .map(|s| {
                if s.contains("select") {
                    vec![0., 1., 0.]
                } else if s.contains("ITEM_CODE") {
                    vec![1., 0., 0.]
                } else {
                    vec![0.9, 0.1, 0.]
                }
            })
            .collect();
        Ok(Batch {
            vectors,
            billed_tokens: inputs.len() as i64,
        })
    }
}

#[tokio::test]
#[ignore = "requires SHIORIUM_TEST_DATABASE_URL for an isolated PostgreSQL with vector and pg_trgm"]
async fn database_pipeline() -> Result<()> {
    let pool = index::connect(&std::env::var("SHIORIUM_TEST_DATABASE_URL")?).await?;
    let db: String = sqlx::query_scalar("SELECT current_database()")
        .fetch_one(&pool)
        .await?;
    anyhow::ensure!(db == "shiorium_test", "requires disposable shiorium_test");
    index::migrate(&pool).await?;
    index::migrate(&pool).await?;
    let run = Uuid::new_v4();
    let kb = Uuid::new_v4();
    let other = Uuid::new_v4();
    sqlx::query("INSERT INTO knowledge_bases(id,slug,name) VALUES($1,$3,'test'),($2,$4,'other')")
        .bind(kb)
        .bind(other)
        .bind(kb.to_string())
        .bind(other.to_string())
        .execute(&pool)
        .await?;
    sqlx::query("INSERT INTO users(id,issuer,subject) VALUES ($1,'local',$2)")
        .bind(run)
        .bind(run.to_string())
        .execute(&pool)
        .await?;
    sqlx::query(
        "INSERT INTO knowledge_base_permissions(user_id,kb_id,can_read) VALUES ($1,$2,true)",
    )
    .bind(run)
    .bind(kb)
    .execute(&pool)
    .await?;
    let worker = Index {
        pool: pool.clone(),
        objects: Arc::new(InMemory::new()),
        provider: Fake::default(),
    };
    let initial = "# 字段定义\n\nITEM_CODE 是物料编码。\n\n## SQL\n\n```sql\nselect ITEM_CODE from items;\n```\n";
    let enqueue =
        |s: &str| worker.enqueue(kb, "fields.md", s.as_bytes().to_vec(), Limits::default());
    let v1 = enqueue(initial).await?;
    assert_eq!(v1, enqueue(initial).await?);
    let (x, y) = tokio::join!(worker.work_one(), worker.work_one());
    let jobs = [x?, y?];
    assert!(jobs.contains(&None) && jobs.contains(&Some(v1)));
    let count = worker.provider.inputs.load(Ordering::Relaxed);
    assert!(count >= 2);
    let query = || Query::new(run, "ITEM_CODE 字段是做什么的");
    let r = retrieval::search(&pool, &worker.provider, query()).await?;
    assert_eq!(r.actual, Mode::Hybrid);
    assert!(r.results[0].body.contains("物料编码"));
    let old_id = r.results[0].id;
    assert!(
        fetch(&pool, run, old_id)
            .await?
            .unwrap()
            .newer_version
            .is_none()
    );
    assert!(
        download(&pool, worker.objects.as_ref(), run, v1)
            .await?
            .is_none()
    );
    sqlx::query("UPDATE knowledge_base_permissions SET can_download=true WHERE user_id=$1")
        .bind(run)
        .execute(&pool)
        .await?;
    assert_eq!(
        download(&pool, worker.objects.as_ref(), run, v1)
            .await?
            .unwrap(),
        initial.as_bytes()
    );
    let v2 = enqueue(&initial.replace("物料编码", "物料编号")).await?;
    worker.provider.down.store(true, Ordering::Relaxed);
    assert!(worker.work_one().await.is_err());
    let fallback = retrieval::search(&pool, &worker.provider, query()).await?;
    assert_eq!(fallback.actual, Mode::Keyword);
    assert_eq!(fallback.results[0].version_id, v1);
    let empty = retrieval::search(&pool, &worker.provider, Query::new(run, "zzunrelated")).await?;
    assert!(empty.results.is_empty() && empty.warning.is_some());
    let mut pure = query();
    pure.mode = Mode::Vector;
    assert!(
        retrieval::search(&pool, &worker.provider, pure)
            .await
            .is_err()
    );
    worker.provider.down.store(false, Ordering::Relaxed);
    sqlx::query("UPDATE indexing_jobs SET ready_at=now(),state='embedding',lease=gen_random_uuid(),lease_until=now()-interval '1 minute' WHERE version_id=$1")
        .bind(v2).execute(&pool).await?;
    let before = worker.provider.inputs.load(Ordering::Relaxed);
    assert_eq!(worker.work_one().await?, Some(v2));
    assert_eq!(worker.provider.inputs.load(Ordering::Relaxed) - before, 1);
    assert!(fetch(&pool, run, old_id).await?.is_none());
    assert!(
        download(&pool, worker.objects.as_ref(), run, v1)
            .await?
            .is_none()
    );
    sqlx::query("UPDATE knowledge_base_permissions SET can_history=true WHERE user_id=$1")
        .bind(run)
        .execute(&pool)
        .await?;
    assert_eq!(
        fetch(&pool, run, old_id).await?.unwrap().newer_version,
        Some(v2)
    );
    assert_eq!(
        download(&pool, worker.objects.as_ref(), run, v1)
            .await?
            .unwrap(),
        initial.as_bytes()
    );
    sqlx::query("UPDATE knowledge_base_permissions SET can_download=false WHERE user_id=$1")
        .bind(run)
        .execute(&pool)
        .await?;
    assert!(
        download(&pool, worker.objects.as_ref(), run, v1)
            .await?
            .is_none()
    );
    assert!(fetch(&pool, run, old_id).await?.is_some());
    let before_hidden = retrieval::search(&pool, &worker.provider, query()).await?;
    let secret = worker
        .enqueue(
            other,
            "hidden.md",
            b"ITEM_CODE confidential".to_vec(),
            Limits::default(),
        )
        .await?;
    assert_eq!(worker.work_one().await?, Some(secret));
    let after_hidden = retrieval::search(&pool, &worker.provider, query()).await?;
    assert_eq!(
        serde_json::to_value(&before_hidden)?,
        serde_json::to_value(&after_hidden)?
    );
    let foreign_id: Uuid = sqlx::query_scalar("SELECT id FROM chunks WHERE version_id=$1 LIMIT 1")
        .bind(secret)
        .fetch_one(&pool)
        .await?;
    assert!(fetch(&pool, run, foreign_id).await?.is_none());
    let mut filtered = query();
    filtered.section = Some("字段定义".into());
    filtered.neighbors = true;
    let hits = retrieval::search(&pool, &worker.provider, filtered).await?;
    assert!(hits.results[0].body.contains("物料编号"));
    assert!(
        hits.results
            .iter()
            .all(|h| h.version_id == v2 && h.kb_id == kb)
    );
    assert!(!hits.results[0].neighbors.as_array().unwrap().is_empty());
    let mut denied = query();
    denied.libraries = Some(vec![other]);
    assert!(
        retrieval::search(&pool, &worker.provider, denied)
            .await
            .is_err()
    );
    let v3 = enqueue("third").await?;
    assert!(worker.cancel(v3).await?);
    assert!(worker.work_one().await?.is_none());
    assert!(worker.retry(v3).await?);
    let v4 = enqueue("fourth").await?;
    assert!(!worker.retry(v3).await?);
    assert_eq!(worker.work_one().await?, Some(v4));
    sqlx::query("UPDATE users SET disabled=true WHERE id=$1")
        .bind(run)
        .execute(&pool)
        .await?;
    assert!(
        retrieval::search(&pool, &worker.provider, query())
            .await
            .is_err()
    );
    sqlx::query("DELETE FROM knowledge_bases WHERE id IN ($1,$2)")
        .bind(kb)
        .bind(other)
        .execute(&pool)
        .await?;
    sqlx::query("DELETE FROM users WHERE id=$1")
        .bind(run)
        .execute(&pool)
        .await?;
    Ok(())
}
