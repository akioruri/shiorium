//! The stable result ID is a chunk UUID. It never grants authority by itself.
use crate::parser::hash;
use anyhow::{Result, ensure};
use object_store::{ObjectStore, ObjectStoreExt, path::Path};
use serde::Serialize;
use sqlx::PgPool;
use uuid::Uuid;

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct Citation {
    pub id: Uuid,
    pub kb_id: Uuid,
    pub document_id: Uuid,
    pub name: String,
    pub version_id: Uuid,
    pub revision: i64,
    pub section: serde_json::Value,
    pub body: String,
    pub byte_start: i64,
    pub byte_end: i64,
    pub newer_version: Option<Uuid>,
}

/// A missing and an unauthorized ID have the same external representation.
pub async fn fetch(pool: &PgPool, user: Uuid, id: Uuid) -> Result<Option<Citation>> {
    Ok(sqlx::query_as("SELECT c.id,c.kb_id,d.id AS document_id,d.name,c.version_id,
                v.revision,c.section,c.body,c.byte_start,c.byte_end,nullif(d.active_version,v.id) AS newer_version
            FROM chunks c JOIN document_versions v ON v.id=c.version_id
            JOIN documents d ON d.id=v.document_id
            JOIN knowledge_base_permissions p ON p.kb_id=c.kb_id
            JOIN users u ON u.id=p.user_id
            WHERE c.id=$1 AND u.id=$2 AND NOT u.disabled AND NOT u.suspended
              AND p.can_read AND (p.can_history OR d.active_version=v.id)")
        .bind(id).bind(user).fetch_optional(pool).await?)
}

async fn downloadable(
    pool: &PgPool,
    user: Uuid,
    version: Uuid,
) -> Result<Option<(String, String)>> {
    // Pending or failed versions were never published. A history grant must
    // not expose them.
    Ok(sqlx::query_as(
        "SELECT v.object_key,v.content_hash FROM document_versions v
        JOIN documents d ON d.id=v.document_id
        JOIN indexing_jobs j ON j.version_id=v.id AND j.state='done'
        JOIN knowledge_base_permissions p ON p.kb_id=d.kb_id
        JOIN users u ON u.id=p.user_id
        WHERE v.id=$1 AND u.id=$2 AND NOT u.disabled AND NOT u.suspended
          AND p.can_read AND p.can_download AND (d.active_version=v.id OR p.can_history)",
    )
    .bind(version)
    .bind(user)
    .fetch_optional(pool)
    .await?)
}

pub async fn download(
    pool: &PgPool,
    store: &dyn ObjectStore,
    user: Uuid,
    version: Uuid,
) -> Result<Option<Vec<u8>>> {
    let Some((key, digest)) = downloadable(pool, user, version).await? else {
        return Ok(None);
    };
    let bytes = store.get(&Path::from(key)).await?.bytes().await?;
    ensure!(hash(&bytes) == digest, "original file hash mismatch");
    if downloadable(pool, user, version).await?.is_none() {
        return Ok(None);
    }
    Ok(Some(bytes.to_vec()))
}
