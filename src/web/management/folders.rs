use super::*;

// All writers hold the same library row lock (including CLI ingestion). Directory
// IDs are never interpreted as filesystem paths. The root is represented by NULL.
async fn parent_exists(tx: &mut Tx, kb: Uuid, parent: Option<Uuid>) -> Result<(), StatusCode> {
    if let Some(id) = parent {
        sqlx::query_scalar::<_, Uuid>("SELECT id FROM folders WHERE kb_id=$1 AND id=$2")
            .bind(kb)
            .bind(id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db_error)?
            .ok_or(StatusCode::NOT_FOUND)?;
    }
    Ok(())
}

pub(super) async fn validate_target(
    tx: &mut Tx,
    kb: Uuid,
    folder: Option<Uuid>,
    name: &str,
) -> Result<(), StatusCode> {
    parent_exists(tx, kb, folder).await?;
    let occupied: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM folders
        WHERE kb_id=$1 AND parent_id IS NOT DISTINCT FROM $2 AND name=$3)",
    )
    .bind(kb)
    .bind(folder)
    .bind(name)
    .fetch_one(&mut **tx)
    .await
    .map_err(db_error)?;
    if occupied {
        return Err(StatusCode::CONFLICT);
    }
    Ok(())
}

fn conflict(e: sqlx::Error) -> StatusCode {
    if e.as_database_error()
        .is_some_and(|e| e.is_unique_violation())
    {
        StatusCode::CONFLICT
    } else {
        db_error(e)
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::web) struct FolderForm {
    parent_id: Option<Uuid>,
    name: String,
}

async fn validate_folder(tx: &mut Tx, kb: Uuid, form: &FolderForm) -> Result<(), StatusCode> {
    if !valid_name(&form.name)
        || matches!(form.name.as_str(), "." | "..")
        || form.name.contains(['/', '\\'])
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    parent_exists(tx, kb, form.parent_id).await?;
    let occupied: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM documents
        WHERE kb_id=$1 AND folder_id IS NOT DISTINCT FROM $2 AND name=$3)",
    )
    .bind(kb)
    .bind(form.parent_id)
    .bind(&form.name)
    .fetch_one(&mut **tx)
    .await
    .map_err(db_error)?;
    if occupied {
        return Err(StatusCode::CONFLICT);
    }
    Ok(())
}

pub(in crate::web) async fn create_folder(
    State(lab): State<Lab>,
    Path(kb): Path<Uuid>,
    Json(form): Json<FolderForm>,
) -> Reply {
    let (mut tx, grant) = authorize(&lab, kb).await?;
    require(grant.can_upload)?;
    validate_folder(&mut tx, kb, &form).await?;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO folders(kb_id,parent_id,name) VALUES ($1,$2,$3) RETURNING id",
    )
    .bind(kb)
    .bind(form.parent_id)
    .bind(form.name)
    .fetch_one(&mut *tx)
    .await
    .map_err(conflict)?;
    tx.commit().await.map_err(db_error)?;
    Ok(Json(json!({"id":id})))
}

pub(in crate::web) async fn rename_folder(
    State(lab): State<Lab>,
    Path((kb, id)): Path<(Uuid, Uuid)>,
    Json(form): Json<FolderForm>,
) -> Reply {
    let (mut tx, grant) = authorize(&lab, kb).await?;
    require(grant.can_edit)?;
    validate_folder(&mut tx, kb, &form).await?;
    // A rename cannot reparent a folder, so clients cannot create cycles.
    sqlx::query_scalar::<_,Uuid>("UPDATE folders SET name=$3 WHERE kb_id=$1 AND id=$2 AND parent_id IS NOT DISTINCT FROM $4 RETURNING id")
        .bind(kb).bind(id).bind(form.name).bind(form.parent_id).fetch_optional(&mut *tx).await
        .map_err(conflict)?.ok_or(StatusCode::NOT_FOUND)?;
    tx.commit().await.map_err(db_error)?;
    Ok(Json(json!({"id":id})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::web) struct Move {
    from: Option<Uuid>,
    destination: String,
    name: String,
    latest_id: Uuid,
}
pub(in crate::web) async fn move_file(
    State(lab): State<Lab>,
    Path((kb, id)): Path<(Uuid, Uuid)>,
    Json(form): Json<Move>,
) -> Reply {
    let (mut tx, grant) = authorize(&lab, kb).await?;
    require(grant.can_edit)?;
    let to = match form.destination.as_str() {
        "root" => None,
        value => Some(Uuid::parse_str(value).map_err(|_| StatusCode::BAD_REQUEST)?),
    };
    validate_target(&mut tx, kb, to, &form.name).await?;
    sqlx::query_scalar::<_, Uuid>(
        "UPDATE documents SET folder_id=$3 WHERE kb_id=$1 AND id=$2
        AND folder_id IS NOT DISTINCT FROM $4 AND name=$5 AND latest_version=$6 RETURNING id",
    )
    .bind(kb)
    .bind(id)
    .bind(to)
    .bind(form.from)
    .bind(form.name)
    .bind(form.latest_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(conflict)?
    .ok_or(StatusCode::CONFLICT)?;
    tx.commit().await.map_err(db_error)?;
    Ok(Json(json!({"id":id,"folder_id":to})))
}

#[derive(sqlx::FromRow, serde::Serialize)]
struct Preview {
    name: String,
    #[serde(skip)]
    ids: Vec<Uuid>,
    folders: i64,
    documents: i64,
    revision: String,
}
async fn preview(tx: &mut Tx, kb: Uuid, id: Uuid) -> Result<Preview, StatusCode> {
    sqlx::query_as(include_str!("deletion.sql"))
        .bind(kb)
        .bind(id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db_error)?
        .ok_or(StatusCode::NOT_FOUND)
}
pub(in crate::web) async fn deletion_preview(
    State(lab): State<Lab>,
    Path((kb, id)): Path<(Uuid, Uuid)>,
) -> Reply {
    let (mut tx, grant) = authorize(&lab, kb).await?;
    require(grant.can_delete)?;
    let info = preview(&mut tx, kb, id).await?;
    Ok(Json(json!(info)))
}
#[derive(Deserialize)]
pub(in crate::web) struct Confirm {
    name: String,
    revision: String,
}
pub(in crate::web) async fn remove_folder(
    State(lab): State<Lab>,
    Path((kb, id)): Path<(Uuid, Uuid)>,
    Json(form): Json<Confirm>,
) -> Reply {
    let (mut tx, grant) = authorize(&lab, kb).await?;
    require(grant.can_delete)?;
    let info = preview(&mut tx, kb, id).await?;
    if info.name != form.name || info.revision != form.revision {
        return Err(StatusCode::CONFLICT);
    }
    sqlx::query("INSERT INTO lab_object_cleanup(kb_id,digest)
        SELECT DISTINCT v.kb_id,v.content_hash FROM document_versions v JOIN documents d ON v.document_id=d.id
        WHERE d.kb_id=$1 AND d.folder_id=ANY($2) ON CONFLICT DO NOTHING")
        .bind(kb).bind(&info.ids).execute(&mut *tx).await.map_err(db_error)?;
    sqlx::query("DELETE FROM folders WHERE kb_id=$1 AND id=$2")
        .bind(kb)
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
    tx.commit().await.map_err(db_error)?;
    Ok(Json(json!({"deleted":id})))
}
