//! Explicit, transactional import from a lab snapshot. Never remove or mutate lab rows.
use super::*;
use crate::parser::hash;
use object_store::{ObjectStoreExt, path::Path};
use sqlx::Row;
pub(super) async fn import(pool: &PgPool, source: Uuid) -> Result<()> {
    let store = index::store_from_env()?;
    let mut tx = pool.begin().await?;
    let (ws, user): (Uuid, Uuid) = sqlx::query_as("SELECT id,owner_id FROM workspaces FOR UPDATE")
        .fetch_one(&mut *tx)
        .await?;
    let name:String=sqlx::query_scalar("SELECT name FROM knowledge_bases WHERE id=$1 AND NOT EXISTS(SELECT FROM personal_libraries WHERE kb=$1) FOR UPDATE").bind(source).fetch_one(&mut *tx).await?;
    let kb = commands::library(&mut tx, user, ws, &name).await?;
    let rows=sqlx::query("WITH RECURSIVE tree AS (
 SELECT id,name AS path FROM folders WHERE kb_id=$1 AND parent_id IS NULL
 UNION ALL SELECT f.id,t.path||'/'||f.name FROM folders f JOIN tree t ON f.parent_id=t.id)
 SELECT d.id,d.name,t.path,d.active_version FROM documents d LEFT JOIN tree t ON t.id=d.folder_id WHERE d.kb_id=$1").bind(source).fetch_all(&mut *tx).await?;
    ensure!(!rows.is_empty(), "no documents");
    for row in &rows {
        let item: Uuid = row.try_get("id")?;
        let active: Uuid = row
            .try_get("active_version")
            .context("missing active version")?;
        sqlx::query("INSERT INTO items(id,kb,kind,legacy_path) VALUES($1,$2,'document',$3)")
            .bind(item)
            .bind(kb)
            .bind(row.try_get::<Option<String>, _>("path")?)
            .execute(&mut *tx)
            .await?;
        for version in sqlx::query("SELECT v.*,j.state FROM document_versions v JOIN indexing_jobs j ON j.version_id=v.id WHERE v.document_id=$1 ORDER BY revision").bind(item).fetch_all(&mut *tx).await?{
 ensure!(version.try_get::<String,_>("state")?=="done","unfinished versions must be resolved before import");
 let id:Uuid=version.try_get("id")?;
 let key=version.try_get::<String,_>("object_key")?;
 let bytes=store.get(&Path::from(key)).await?.bytes().await?;
 ensure!(hash(&bytes)==version.try_get::<String,_>("content_hash")?,"hash mismatch");
 sqlx::query("INSERT INTO revisions(id,item,title,body,tags,links,sources,digest,author_id,origin,created) SELECT id,document_id,$2,$3,'{}','{}','{}',content_hash,$4,'lab',created_at FROM document_versions WHERE id=$1").bind(id).bind(row.try_get::<String,_>("name")?).bind(std::str::from_utf8(&bytes)?).bind(user).execute(&mut *tx).await?;
 let n=sqlx::query("INSERT INTO passages(revision,ordinal,section,body,terms,byte_start,byte_end) SELECT version_id,ordinal,section,body,terms,byte_start,byte_end FROM chunks WHERE version_id=$1").bind(id).execute(&mut *tx).await?;
 ensure!(n.rows_affected()>0,"missing chunks");
 }
        let (title, body): (String, String) =
            sqlx::query_as("SELECT title,left(body,64000) FROM revisions WHERE id=$1")
                .bind(active)
                .fetch_one(&mut *tx)
                .await?;
        sqlx::query("UPDATE revisions SET tags=$2,automatic_tags=true WHERE id=$1")
            .bind(active)
            .bind(tags::extract(&title, &body))
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE items SET current_id=$2 WHERE id=$1")
            .bind(item)
            .bind(active)
            .execute(&mut *tx)
            .await?;
    }
    tags::refresh(&mut tx, kb, None).await?;
    tx.commit().await?;
    println!("Imported {} documents into {kb}", rows.len());
    Ok(())
}
