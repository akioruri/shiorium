//! Isolated Phase 1 worker. The operator CLI is not exposed via HTTP or MCP.
use crate::{
    embedding::{Provider, valid_vector},
    parser::{self, Limits, hash},
    retrieval,
};
use anyhow::{Context, Result, ensure};
use object_store::{
    ObjectStore, ObjectStoreExt, aws::AmazonS3Builder, local::LocalFileSystem, path::Path,
};
use pgvector::Vector;
use sqlx::{PgPool, Postgres, Transaction, types::Json};
use std::{collections::HashMap, env, sync::Arc};
use uuid::Uuid;

pub async fn connect(url: &str) -> Result<PgPool> {
    Ok(sqlx::postgres::PgPoolOptions::new()
        .max_connections(5)
        .connect(url)
        .await?)
}
pub(crate) static MIGRATIONS: sqlx::migrate::Migrator = sqlx::migrate!();
pub async fn migrate(pool: &PgPool) -> Result<()> {
    MIGRATIONS.run(pool).await?;
    Ok(())
}
pub fn store_from_env() -> Result<Arc<dyn ObjectStore>> {
    if let Ok(dir) = env::var("SHIORIUM_LOCAL_STORE") {
        return Ok(Arc::new(LocalFileSystem::new_with_prefix(dir)?));
    }
    s3_store(
        &env::var("S3_ENDPOINT")?,
        &env::var("S3_REGION").unwrap_or_else(|_| "us-east-1".into()),
        &env::var("S3_BUCKET")?,
        &env::var("S3_ACCESS_KEY_ID")?,
        &env::var("S3_SECRET_ACCESS_KEY")?,
        env::var("S3_ALLOW_HTTP").as_deref() == Ok("true"),
    )
}

pub fn s3_store(
    endpoint: &str,
    region: &str,
    bucket: &str,
    access_key: &str,
    secret: &str,
    allow_http: bool,
) -> Result<Arc<dyn ObjectStore>> {
    let url = url::Url::parse(endpoint)?;
    ensure!(
        url.scheme() == "https" || (allow_http && url.scheme() == "http"),
        "S3 requires HTTPS"
    );
    ensure!(
        !access_key.is_empty() && !secret.is_empty() && !bucket.is_empty(),
        "S3 credentials and bucket required"
    );
    Ok(Arc::new(
        AmazonS3Builder::new()
            .with_disable_bulk_delete(true)
            .with_allow_http(url.scheme() == "http")
            .with_endpoint(endpoint)
            .with_region(region)
            .with_access_key_id(access_key)
            .with_secret_access_key(secret)
            .with_bucket_name(bucket)
            .build()?,
    ))
}

pub struct Index<P> {
    pub pool: PgPool,
    pub objects: Arc<dyn ObjectStore>,
    pub provider: P,
}

#[derive(sqlx::FromRow)]
struct Job {
    version_id: Uuid,
    lease: Uuid,
    document_id: Uuid,
    kb_id: Uuid,
    object_key: String,
    extension: String,
    content_hash: String,
    settings: Json<Limits>,
}

impl<P: Provider> Index<P> {
    pub async fn enqueue(
        &self,
        kb: Uuid,
        name: &str,
        content: Vec<u8>,
        limits: Limits,
    ) -> Result<Uuid> {
        let mut tx = self.pool.begin().await?;
        let revision = self
            .enqueue_in(&mut tx, kb, None, name, content, limits)
            .await?;
        tx.commit().await?;
        Ok(revision)
    }

    /// The web caller holds the library and permission rows until commit.
    pub async fn enqueue_in(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        kb: Uuid,
        folder: Option<Uuid>,
        name: &str,
        content: Vec<u8>,
        limits: Limits,
    ) -> Result<Uuid> {
        ensure!(
            !name.contains(['/', '\\', '\0']) && name.len() <= 255,
            "invalid document name"
        );
        let ext = name
            .rsplit_once('.')
            .context("missing extension")?
            .1
            .to_ascii_lowercase();
        ensure!(
            matches!(ext.as_str(), "md" | "markdown" | "txt" | "csv" | "json"),
            "unsupported extension"
        );
        ensure!(
            !content.is_empty() && content.len() <= 64 * 1024 * 1024,
            "document must be 1 byte to 64 MiB"
        );
        std::str::from_utf8(&content).context("UTF-8 required")?;
        let digest = hash(&content);
        // Serialize object creation with last-reference cleanup, including CLI uploads.
        sqlx::query("SELECT id FROM knowledge_bases WHERE id=$1 FOR UPDATE")
            .bind(kb)
            .fetch_one(&mut **tx)
            .await?;
        // CLI and web uploads share the same directory namespace.
        let occupied: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT FROM folders
            WHERE kb_id=$1 AND parent_id IS NOT DISTINCT FROM $2 AND name=$3)",
        )
        .bind(kb)
        .bind(folder)
        .bind(name)
        .fetch_one(&mut **tx)
        .await?;
        ensure!(!occupied, "a folder has the same name");
        let key = format!("{kb}/{digest}");
        let path = Path::from(key.clone());
        match self.objects.head(&path).await {
            Ok(meta) => ensure!(meta.size == content.len() as u64, "object size mismatch"),
            Err(object_store::Error::NotFound { .. }) => {
                self.objects.put(&path, content.into()).await?;
            }
            Err(e) => return Err(e.into()),
        }
        let doc: Uuid = sqlx::query_scalar(
            "INSERT INTO documents(kb_id,name,folder_id) VALUES ($1,$2,$3)
              ON CONFLICT(kb_id,folder_id,name) DO UPDATE SET name=excluded.name RETURNING id",
        )
        .bind(kb)
        .bind(name)
        .bind(folder)
        .fetch_one(&mut **tx)
        .await?;
        let profile = self.provider.profile();
        let same:Option<Uuid>=sqlx::query_scalar("SELECT v.id FROM document_versions v JOIN documents d ON d.latest_version=v.id
            JOIN indexing_jobs j ON j.version_id=v.id WHERE d.id=$1 AND v.content_hash=$2 AND v.profile=$3 AND v.settings=$4
            AND j.state NOT IN ('failed','cancelled')")
            .bind(doc).bind(&digest).bind(profile).bind(Json(limits)).fetch_optional(&mut **tx).await?;
        if let Some(id) = same {
            return Ok(id);
        }
        let revision:Uuid=sqlx::query_scalar("INSERT INTO document_versions(document_id,kb_id,revision,extension,content_hash,object_key,profile,dimensions,settings)
            SELECT $1,$2,coalesce(max(revision),0)+1,$3,$4,$5,$6,$7,$8 FROM document_versions WHERE document_id=$1 RETURNING id")
            .bind(doc).bind(kb).bind(ext).bind(digest).bind(key).bind(profile).bind(i32::try_from(self.provider.dimensions())?).bind(Json(limits))
            .fetch_one(&mut **tx).await?;
        sqlx::query("UPDATE indexing_jobs SET state='cancelled',lease=NULL,lease_until=NULL WHERE version_id=(SELECT latest_version FROM documents WHERE id=$1) AND state NOT IN ('done','failed','cancelled')")
            .bind(doc).execute(&mut **tx).await?;
        sqlx::query("UPDATE documents SET latest_version=$1 WHERE id=$2")
            .bind(revision)
            .bind(doc)
            .execute(&mut **tx)
            .await?;
        sqlx::query("INSERT INTO indexing_jobs(version_id) VALUES ($1)")
            .bind(revision)
            .execute(&mut **tx)
            .await?;
        Ok(revision)
    }

    pub async fn cancel(&self, id: Uuid) -> Result<bool> {
        Ok(sqlx::query(
            "UPDATE indexing_jobs SET state='cancelled',lease=NULL,lease_until=NULL
            WHERE version_id=$1 AND state NOT IN ('done','failed','cancelled')",
        )
        .bind(id)
        .execute(&self.pool)
        .await?
        .rows_affected()
            == 1)
    }
    pub async fn retry(&self, id: Uuid) -> Result<bool> {
        Ok(sqlx::query("UPDATE indexing_jobs SET state='pending',ready_at=now(),attempts=0,error_code=NULL
            WHERE version_id=$1 AND state IN ('failed','cancelled') AND EXISTS (SELECT 1 FROM documents WHERE latest_version=$1)")
            .bind(id).execute(&self.pool).await?.rows_affected()==1)
    }
    async fn claim(&self, web_only: bool) -> Result<Option<Job>> {
        Ok(sqlx::query_as("WITH candidate AS (
            SELECT j.version_id FROM indexing_jobs j JOIN document_versions v ON v.id=j.version_id
            JOIN documents d ON d.latest_version=v.id
            WHERE j.state NOT IN ('done','cancelled','failed') AND j.ready_at<=now()
              AND (j.lease IS NULL OR j.lease_until<=now()) AND v.profile=$1
              AND (NOT $2 OR j.web_upload)
            ORDER BY j.created_at,j.version_id FOR UPDATE OF j SKIP LOCKED LIMIT 1
        ), claimed AS (
            UPDATE indexing_jobs j SET lease=gen_random_uuid(), lease_until=now()+interval '5 minutes',
            state='parsing', attempts=attempts+1, processed=0, total=0, error_code=NULL
            FROM candidate c WHERE c.version_id=j.version_id RETURNING j.version_id,j.lease
        ) SELECT c.*,v.document_id,v.kb_id,v.object_key,v.extension,v.content_hash,v.settings
          FROM claimed c JOIN document_versions v ON v.id=c.version_id")
            .bind(self.provider.profile()).bind(web_only).fetch_optional(&self.pool).await?)
    }

    pub async fn work_one(&self) -> Result<Option<Uuid>> {
        self.work_next(false).await
    }

    pub async fn work_next(&self, web_only: bool) -> Result<Option<Uuid>> {
        let Some(job) = self.claim(web_only).await? else {
            return Ok(None);
        };
        if let Err(error) = self.process(&job).await {
            // Never persist response bodies, credentials or raw user text.
            sqlx::query("UPDATE indexing_jobs SET state=CASE WHEN attempts>=3 THEN 'failed' ELSE 'pending' END,
                error_code=state||'_failed',ready_at=now()+interval '10 seconds',lease=NULL,lease_until=NULL
                WHERE version_id=$1 AND lease=$2").bind(job.version_id).bind(job.lease).execute(&self.pool).await?;
            return Err(error.context(format!("index job {}", job.version_id)));
        }
        Ok(Some(job.version_id))
    }
    async fn progress(
        &self,
        j: &Job,
        state: &str,
        total: usize,
        processed: usize,
        billed: i64,
    ) -> Result<()> {
        let n=sqlx::query("UPDATE indexing_jobs SET state=$3,total=$4,processed=$5,billed_tokens=billed_tokens+$6,
            lease_until=now()+interval '5 minutes' WHERE version_id=$1 AND lease=$2 AND lease_until>now()")
            .bind(j.version_id).bind(j.lease).bind(state).bind(i32::try_from(total)?).bind(i32::try_from(processed)?).bind(billed)
            .execute(&self.pool).await?.rows_affected();
        ensure!(n == 1, "cancelled or expired lease");
        Ok(())
    }
    async fn process(&self, j: &Job) -> Result<()> {
        let bytes = self
            .objects
            .get(&Path::from(j.object_key.clone()))
            .await?
            .bytes()
            .await?;
        ensure!(
            hash(&bytes) == j.content_hash,
            "object integrity check failed"
        );
        self.progress(j, "chunking", 0, 0, 0).await?;
        let (ext, limits) = (j.extension.clone(), j.settings.0);
        let (chunks, terms) = tokio::task::spawn_blocking(move || -> Result<_> {
            let chunks = parser::parse(&ext, std::str::from_utf8(&bytes)?, limits)?;
            let terms: Vec<_> = chunks
                .iter()
                .map(|c| retrieval::keywords(&c.input))
                .collect();
            Ok((chunks, terms))
        })
        .await??;
        let count = chunks.len();
        self.progress(j, "embedding", count, 0, 0).await?;
        let hashes: Vec<_> = chunks.iter().map(|c| hash(c.input.as_bytes())).collect();
        let profile = self.provider.profile();
        let mut vectors: HashMap<String, Vector> = sqlx::query_as::<_, (String, Vector)>(
            "SELECT input_hash,embedding FROM embedding_cache
            WHERE kb_id=$1 AND profile=$2 AND input_hash=ANY($3)",
        )
        .bind(j.kb_id)
        .bind(profile)
        .bind(&hashes)
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .collect();
        let mut missing = std::collections::HashSet::new();
        let indices: Vec<_> = (0..count)
            .filter(|&i| !vectors.contains_key(&hashes[i]) && missing.insert(&hashes[i]))
            .collect();
        let size = self.provider.batch_size().min(300000 / limits.max);
        ensure!(size > 0, "invalid provider batch size");
        let mut processed = count - indices.len();
        for batch in indices.chunks(size) {
            let inputs: Vec<_> = batch.iter().map(|&i| chunks[i].input.clone()).collect();
            let result = self.provider.embed(&inputs).await?;
            ensure!(batch.len() == result.vectors.len(), "missing embeddings");
            let mut tx = self.pool.begin().await?;
            for (&i, v) in batch.iter().zip(result.vectors) {
                ensure!(
                    valid_vector(&v, self.provider.dimensions()),
                    "invalid embedding"
                );
                let v = Vector::from(v);
                sqlx::query("INSERT INTO embedding_cache(kb_id,profile,input_hash,embedding) VALUES ($1,$2,$3,$4) ON CONFLICT DO NOTHING")
                    .bind(j.kb_id).bind(profile).bind(&hashes[i]).bind(&v).execute(&mut *tx).await?;
                vectors.insert(hashes[i].clone(), v);
            }
            tx.commit().await?;
            processed += batch.len();
            self.progress(j, "embedding", count, processed, result.billed_tokens)
                .await?;
        }
        self.progress(j, "indexing", count, count, 0).await?;
        let mut tx = self.pool.begin().await?;
        // Lock in the same order as enqueue: document first, job second.
        let current: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM documents WHERE id=$1 AND latest_version=$2 FOR UPDATE",
        )
        .bind(j.document_id)
        .bind(j.version_id)
        .fetch_optional(&mut *tx)
        .await?;
        ensure!(current.is_some(), "superseded");
        let n = sqlx::query(
            "UPDATE indexing_jobs SET state='done',lease=NULL,lease_until=NULL
            WHERE version_id=$1 AND lease=$2 AND lease_until>now()",
        )
        .bind(j.version_id)
        .bind(j.lease)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        ensure!(n == 1, "cancelled or expired lease");
        for (i, c) in chunks.iter().enumerate() {
            let (words, ids) = &terms[i];
            sqlx::query("INSERT INTO chunks(kb_id,version_id,ordinal,section,body,content_hash,byte_start,byte_end,tokens,terms,identifiers,profile,dimensions,embedding)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,to_tsvector('simple',$10),$11,$12,$13,$14)")
                .bind(j.kb_id).bind(j.version_id).bind(i as i32).bind(Json(&c.section)).bind(&c.text).bind(&c.hash)
                .bind(c.range.start as i64).bind(c.range.end as i64).bind(c.tokens as i32)
                .bind(words).bind(ids).bind(profile).bind(self.provider.dimensions() as i32)
                .bind(vectors.get(&hashes[i]).context("missing vector")?).execute(&mut *tx).await?;
        }
        sqlx::query("UPDATE documents SET active_version=$1 WHERE id=$2")
            .bind(j.version_id)
            .bind(j.document_id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }
}
