mod folders;
use super::*;
use axum::body::Bytes;
use folders::validate_target;
pub(super) use folders::{
    create_folder, deletion_preview, move_file, remove_folder, rename_folder,
};
use object_store::{ObjectStoreExt, path::Path as ObjectPath};
use shiorium::{parser::Limits, reading};
use sqlx::{Postgres, Transaction};

type Tx = Transaction<'static, Postgres>;

#[derive(sqlx::FromRow)]
struct Grants {
    can_manage: bool,
    can_upload: bool,
    can_edit: bool,
    can_delete: bool,
    is_default: bool,
}

fn require(granted: bool) -> Result<(), StatusCode> {
    granted.then_some(()).ok_or(StatusCode::FORBIDDEN)
}
fn worker(lab: &Lab) -> Result<&Index<Offline>, StatusCode> {
    lab.worker.as_deref().ok_or(StatusCode::FORBIDDEN)
}

// Serialize updates in this library. Hold the grants until the write commits.
async fn authorize(lab: &Lab, kb: Uuid) -> Result<(Tx, Grants), StatusCode> {
    worker(lab)?;
    let mut tx = lab.pool.begin().await.map_err(db_error)?;
    let grant=sqlx::query_as("SELECT p.can_manage,p.can_upload,p.can_edit,p.can_delete,k.slug='local-lab' AS is_default
        FROM knowledge_bases k JOIN knowledge_base_permissions p ON p.kb_id=k.id JOIN users u ON u.id=p.user_id
        WHERE k.id=$1 AND u.id=$2 AND p.can_read AND NOT u.disabled AND NOT u.suspended
        FOR UPDATE OF k FOR SHARE OF p,u")
        .bind(kb).bind(lab.user).fetch_optional(&mut *tx).await.map_err(db_error)?.ok_or(StatusCode::FORBIDDEN)?;
    Ok((tx, grant))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Library {
    name: String,
    #[serde(default)]
    description: String,
}
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.trim() == name
        && name.len() <= 255
        && !name.chars().any(char::is_control)
}
async fn validate_library(
    tx: &mut Tx,
    form: &Library,
    id: Uuid,
    user: Uuid,
) -> Result<(), StatusCode> {
    if !valid_name(&form.name)
        || form.description.chars().count() > 1000
        || form.description.contains('\0')
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    // Uniqueness within the operator's readable libraries only.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended(lower($1),0))")
        .bind(&form.name)
        .execute(&mut **tx)
        .await
        .map_err(db_error)?;
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM knowledge_bases k
        JOIN knowledge_base_permissions p ON p.kb_id=k.id
        WHERE p.user_id=$3 AND p.can_read AND lower(k.name)=lower($1) AND k.id<>$2)",
    )
    .bind(&form.name)
    .bind(id)
    .bind(user)
    .fetch_one(&mut **tx)
    .await
    .map_err(db_error)?;
    if exists {
        return Err(StatusCode::CONFLICT);
    }
    Ok(())
}

pub(super) async fn create(State(lab): State<Lab>, Json(form): Json<Library>) -> Reply {
    worker(&lab)?;
    let mut tx = lab.pool.begin().await.map_err(db_error)?;
    sqlx::query_scalar::<_,Uuid>("SELECT id FROM users WHERE id=$1 AND can_create_library AND NOT disabled AND NOT suspended FOR SHARE")
        .bind(lab.user).fetch_optional(&mut *tx).await.map_err(db_error)?.ok_or(StatusCode::FORBIDDEN)?;
    let kb = Uuid::new_v4();
    validate_library(&mut tx, &form, kb, lab.user).await?;
    sqlx::query("INSERT INTO knowledge_bases(id,slug,name,description) VALUES ($1,$2,$3,$4)")
        .bind(kb)
        .bind(format!("lab-{kb}"))
        .bind(form.name)
        .bind(form.description)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
    sqlx::query("INSERT INTO knowledge_base_permissions(user_id,kb_id,can_read,can_upload,can_edit,can_delete,can_manage,can_download)
        VALUES ($1,$2,true,true,true,true,true,true)").bind(lab.user).bind(kb).execute(&mut *tx).await.map_err(db_error)?;
    tx.commit().await.map_err(db_error)?;
    Ok(Json(json!({"id":kb})))
}

pub(super) async fn edit(
    State(lab): State<Lab>,
    Path(kb): Path<Uuid>,
    Json(form): Json<Library>,
) -> Reply {
    let (mut tx, grant) = authorize(&lab, kb).await?;
    require(grant.can_manage)?;
    validate_library(&mut tx, &form, kb, lab.user).await?;
    sqlx::query("UPDATE knowledge_bases SET name=$2, description=$3 WHERE id=$1")
        .bind(kb)
        .bind(form.name)
        .bind(form.description)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
    tx.commit().await.map_err(db_error)?;
    Ok(Json(json!({"id":kb})))
}

#[derive(Deserialize)]
pub(super) struct ConfirmLibrary {
    name: String,
    documents: i64,
}
pub(super) async fn remove_library(
    State(lab): State<Lab>,
    Path(kb): Path<Uuid>,
    Json(confirm): Json<ConfirmLibrary>,
) -> Reply {
    let (mut tx, grant) = authorize(&lab, kb).await?;
    require(grant.can_manage && grant.can_delete && !grant.is_default)?;
    queue_cleanup(&mut tx, kb, None).await?;
    sqlx::query_scalar::<_, Uuid>(
        "DELETE FROM knowledge_bases WHERE id=$1 AND name=$2
        AND (SELECT count(*) FROM documents WHERE kb_id=$1)=$3 RETURNING id",
    )
    .bind(kb)
    .bind(confirm.name)
    .bind(confirm.documents)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db_error)?
    .ok_or(StatusCode::CONFLICT)?;
    tx.commit().await.map_err(db_error)?;
    Ok(Json(json!({"deleted":kb})))
}

fn extension(name: &str) -> Result<String, StatusCode> {
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return Err(StatusCode::BAD_REQUEST);
    };
    let ext = ext.to_ascii_lowercase();
    if !valid_name(name)
        || stem.trim().is_empty()
        || name.contains(['/', '\\'])
        || !matches!(ext.as_str(), "md" | "markdown" | "txt" | "json" | "csv")
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    Ok(ext)
}

#[derive(Deserialize)]
pub(super) struct Upload {
    name: String,
    previous: Option<Uuid>,
    folder_id: Option<Uuid>,
}
pub(super) async fn upload(
    State(lab): State<Lab>,
    Path(kb): Path<Uuid>,
    Query(input): Query<Upload>,
    body: Bytes,
) -> Reply {
    let (mut tx, grant) = authorize(&lab, kb).await?;
    require(grant.can_upload)?;
    extension(&input.name)?;
    validate_target(&mut tx, kb, input.folder_id, &input.name).await?;
    let text = std::str::from_utf8(&body).map_err(|_| StatusCode::UNPROCESSABLE_ENTITY)?;
    if text.trim().is_empty() || text.contains('\0') {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    let previous: Option<Uuid> = sqlx::query_scalar(
        "SELECT latest_version FROM documents WHERE kb_id=$1 AND name=$2 AND folder_id IS NOT DISTINCT FROM $3 FOR UPDATE",
    )
    .bind(kb)
    .bind(&input.name)
    .bind(input.folder_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db_error)?;
    require(previous.is_none() || grant.can_edit)?;
    if previous != input.previous {
        return Err(StatusCode::CONFLICT);
    }
    let limits = match std::env::var("SHIORIUM_CHUNK_SETTINGS") {
        Ok(v) => serde_json::from_str(&v).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        Err(_) => Limits::default(),
    };
    let version = worker(&lab)?
        .enqueue_in(
            &mut tx,
            kb,
            input.folder_id,
            &input.name,
            body.to_vec(),
            limits,
        )
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    sqlx::query("UPDATE indexing_jobs SET web_upload=true WHERE version_id=$1")
        .bind(version)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
    tx.commit().await.map_err(db_error)?;
    Ok(Json(
        json!({"version":version,"unchanged":Some(version)==previous}),
    ))
}

#[derive(Deserialize)]
pub(super) struct Document {
    name: String,
    latest_id: Uuid,
    folder_id: Option<Uuid>,
}
pub(super) async fn rename(
    State(lab): State<Lab>,
    Path((kb, id)): Path<(Uuid, Uuid)>,
    Json(form): Json<Document>,
) -> Reply {
    let (mut tx, grant) = authorize(&lab, kb).await?;
    require(grant.can_edit)?;
    let ext = extension(&form.name)?;
    validate_target(&mut tx, kb, form.folder_id, &form.name).await?;
    let result = sqlx::query(
        "UPDATE documents d SET name=$3 FROM document_versions v
        WHERE d.id=$1 AND d.kb_id=$2 AND d.latest_version=$4 AND v.id=$4 AND v.extension=$5 AND d.folder_id IS NOT DISTINCT FROM $6",
    )
    .bind(id)
    .bind(kb)
    .bind(form.name)
    .bind(form.latest_id)
    .bind(ext)
    .bind(form.folder_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| match e.as_database_error() {
        Some(err) if err.is_unique_violation() => StatusCode::CONFLICT,
        _ => db_error(e),
    })?;
    if result.rows_affected() != 1 {
        return Err(StatusCode::CONFLICT);
    }
    tx.commit().await.map_err(db_error)?;
    Ok(Json(json!({"id":id})))
}

pub(super) async fn remove_document(
    State(lab): State<Lab>,
    Path((kb, id)): Path<(Uuid, Uuid)>,
    Json(form): Json<Document>,
) -> Reply {
    let (mut tx, grant) = authorize(&lab, kb).await?;
    require(grant.can_delete)?;
    queue_cleanup(&mut tx, kb, Some(id)).await?;
    let result = sqlx::query(
        "DELETE FROM documents WHERE id=$1 AND kb_id=$2 AND name=$3 AND latest_version=$4 AND folder_id IS NOT DISTINCT FROM $5",
    )
    .bind(id)
    .bind(kb)
    .bind(form.name)
    .bind(form.latest_id)
    .bind(form.folder_id)
    .execute(&mut *tx)
    .await
    .map_err(db_error)?;
    if result.rows_affected() != 1 {
        return Err(StatusCode::CONFLICT);
    }
    tx.commit().await.map_err(db_error)?;
    Ok(Json(json!({"deleted":id})))
}

pub(super) async fn download(
    State(lab): State<Lab>,
    Path((kb, id)): Path<(Uuid, Uuid)>,
) -> Result<([(&'static str, &'static str); 2], Vec<u8>), StatusCode> {
    let version:Uuid=sqlx::query_scalar("SELECT active_version FROM documents WHERE kb_id=$1 AND id=$2 AND active_version IS NOT NULL")
        .bind(kb).bind(id).fetch_optional(&lab.pool).await.map_err(db_error)?.ok_or(StatusCode::NOT_FOUND)?;
    let bytes = reading::download(&lab.pool, worker(&lab)?.objects.as_ref(), lab.user, version)
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
        .ok_or(StatusCode::NOT_FOUND)?;
    Ok((
        [
            ("content-type", "application/octet-stream"),
            ("content-disposition", "attachment"),
        ],
        bytes,
    ))
}

async fn queue_cleanup(tx: &mut Tx, kb: Uuid, doc: Option<Uuid>) -> Result<(), StatusCode> {
    sqlx::query("INSERT INTO lab_object_cleanup(kb_id,digest)
        SELECT DISTINCT kb_id,content_hash FROM document_versions WHERE kb_id=$1 AND ($2::uuid IS NULL OR document_id=$2)
        ON CONFLICT DO NOTHING").bind(kb).bind(doc).execute(&mut **tx).await.map_err(db_error)?;
    Ok(())
}

// Recheck references after the document transaction commits. A duplicate file or
// a later upload may still need the same object. Failed removals stay queued.
async fn cleanup(worker: &Index<Offline>) -> Result<()> {
    let pending: Vec<(Uuid, String)> =
        sqlx::query_as("SELECT kb_id,digest FROM lab_object_cleanup ORDER BY queued_at LIMIT 32")
            .fetch_all(&worker.pool)
            .await?;
    for (kb, digest) in pending {
        let mut tx = worker.pool.begin().await?;
        sqlx::query("SELECT id FROM knowledge_bases WHERE id=$1 FOR UPDATE")
            .bind(kb)
            .execute(&mut *tx)
            .await?;
        let used: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT FROM document_versions WHERE kb_id=$1 AND content_hash=$2)",
        )
        .bind(kb)
        .bind(&digest)
        .fetch_one(&mut *tx)
        .await?;
        if !used {
            let key = ObjectPath::from(format!("{kb}/{digest}"));
            match worker.objects.delete(&key).await {
                Ok(()) | Err(object_store::Error::NotFound { .. }) => (),
                Err(_) => {
                    sqlx::query("UPDATE lab_object_cleanup SET queued_at=now() WHERE kb_id=$1 AND digest=$2")
                        .bind(kb).bind(&digest).execute(&mut *tx).await?;
                    tx.commit().await?;
                    tracing::warn!("local object cleanup deferred");
                    continue;
                }
            }
        }
        sqlx::query("DELETE FROM lab_object_cleanup WHERE kb_id=$1 AND digest=$2")
            .bind(kb)
            .bind(&digest)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
    }
    Ok(())
}

pub(super) async fn process_queue(worker: Arc<Index<Offline>>) {
    loop {
        if cleanup(&worker).await.is_err() {
            tracing::warn!("local cleanup queue unavailable");
        }
        match worker.work_next(true).await {
            Ok(Some(_)) => continue,
            Err(_) => tracing::warn!("local index job failed or cancelled"),
            _ => (),
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
}
