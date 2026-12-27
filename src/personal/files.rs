//! Raw uploads are spooled outside the web root. No client-supplied path,
//! executable content or bearer token is forwarded to the conversion worker.
use super::*;
use axum::{
    body::Body,
    extract::{Path, Query},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::{StreamExt, stream};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{path::PathBuf, process::Stdio, time::Duration};
use tokio::{
    fs,
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    sync::Semaphore,
};

const BLOCK: usize = 1024 * 1024;
static JOBS: Semaphore = Semaphore::const_new(2);
const TEXT: &[&str] = &["txt", "md", "markdown", "csv", "json"];
const FILES: &[&str] = &[
    "pdf", "doc", "docx", "odt", "rtf", "xls", "xlsx", "ods", "ppt", "pptx", "odp", "png", "jpg",
    "jpeg", "webp",
];

#[derive(Deserialize)]
pub(super) struct Upload {
    pub(super) kb: Uuid,
    name: String,
    request_id: Uuid,
    pub(super) id: Option<Uuid>,
    pub(super) expected: Option<Uuid>,
    pub(super) ocr_revision: Option<Uuid>,
    settings_revision: Option<Uuid>,
    #[serde(skip)]
    replay_key: Option<String>,
}

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
impl Temp {
    fn new() -> Result<Self> {
        let path = env::temp_dir().join(format!("shiorium-{}", Uuid::new_v4()));
        let mut dir = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut dir, 0o700);
        dir.create(&path)?;
        Ok(Self(path))
    }
}

pub(super) struct Asset {
    path: PathBuf,
    name: String,
    bytes: i64,
    pub digest: String,
    pub lease: Uuid,
    info: Value,
}
impl Asset {
    pub async fn persist(&self, tx: &mut sqlx::PgConnection, version: Uuid) -> Result<()> {
        let asset: Uuid = sqlx::query_scalar(
            "INSERT INTO file_assets (name,bytes,digest,info) VALUES ($1,$2,$3,$4) RETURNING id",
        )
        .bind(&self.name)
        .bind(self.bytes)
        .bind(&self.digest)
        .bind(&self.info)
        .fetch_one(&mut *tx)
        .await?;
        let mut source = fs::File::open(&self.path).await?;
        let mut block = vec![0; BLOCK];
        let mut remaining = self.bytes;
        let mut ordinal = 0i64;
        while remaining > 0 {
            let n = remaining.min(BLOCK as i64) as usize;
            source.read_exact(&mut block[..n]).await?;
            sqlx::query("INSERT INTO file_blocks (asset,ordinal,payload) VALUES ($1,$2,$3)")
                .bind(asset)
                .bind(ordinal)
                .bind(&block[..n])
                .execute(&mut *tx)
                .await?;
            remaining -= n as i64;
            ordinal += 1;
        }
        for (i, _) in self.info["pages"]
            .as_array()
            .context("missing preview")?
            .iter()
            .enumerate()
        {
            let page = fs::read(self.path.with_file_name(i.to_string())).await?;
            sqlx::query("INSERT INTO file_pages (asset,ordinal,payload) VALUES ($1,$2,$3)")
                .bind(asset)
                .bind(i as i32)
                .bind(page)
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query("INSERT INTO revision_files(revision,asset) VALUES ($1,$2)")
            .bind(version)
            .bind(asset)
            .execute(tx)
            .await?;
        Ok(())
    }
}

async fn convert(temp: &Temp, ext: &str, limits: limits::Limits) -> Result<Value> {
    let dir = &temp.0;
    let mut worker =
        Command::new(env::var_os("SHIORIUM_PYTHON").unwrap_or_else(|| "python3".into()));
    worker
        .current_dir(dir)
        .env_clear()
        .env("HOME", dir)
        .env("TMPDIR", dir)
        .env("XDG_CACHE_HOME", dir)
        .env("LANG", "zh_CN.UTF-8")
        .env("MAX_TEMP_BYTES", limits.temp.to_string())
        .env("MAX_ARCHIVE_BYTES", limits.archive.to_string())
        .env("MAX_TEXT_BYTES", limits.text.to_string())
        .env("MAX_PAGES", limits.pages.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .args([
            "-I",
            "-c",
            include_str!("../../scripts/extract_files.py"),
            ext,
        ]);
    for key in ["PATH", "SHIORIUM_SOFFICE", "FONTCONFIG_FILE", "SYSTEMROOT"] {
        if let Some(value) = env::var_os(key) {
            worker.env(key, value);
        }
    }
    let status = tokio::time::timeout(Duration::from_secs(600), worker.status())
        .await
        .context("input: 解析超时，请拆分文件后重试")?
        .context("input: 请配置服务器的 Python 文件解析环境")?;
    if !status.success() {
        let message = fs::read_to_string(dir.join("error.txt"))
            .await
            .unwrap_or_else(|_| "文件转换失败，请检查本机解析环境".into());
        anyhow::bail!("input: {message}");
    }
    Ok(serde_json::from_slice(
        &fs::read(dir.join("info.json")).await?,
    )?)
}

pub(super) async fn upload(
    State(app): State<App>,
    Extension(actor): Extension<Actor>,
    Query(u): Query<Upload>,
    headers: axum::http::HeaderMap,
    body: Body,
) -> Response {
    if !actor.write {
        return StatusCode::FORBIDDEN.into_response();
    }
    match ingest(&app, actor, u, headers, body).await {
        Ok(data) => Json(data).into_response(),
        Err(e) => {
            let status = if e.to_string().starts_with("input: 超出") {
                StatusCode::PAYLOAD_TOO_LARGE
            } else {
                StatusCode::BAD_REQUEST
            };
            (status, Json(failure(e))).into_response()
        }
    }
}
async fn ingest(
    app: &App,
    actor: Actor,
    u: Upload,
    headers: axum::http::HeaderMap,
    body: Body,
) -> Result<Value> {
    // Keep labels out of the URL. Validate before parsing or sending pages for OCR.
    let labels = if let Some(header) = headers.get("x-shiorium-tags") {
        ensure!(
            u.id.is_none(),
            "input: 新版本沿用文档的标签模式，请在编辑器中修改标签"
        );
        let raw = STANDARD
            .decode(header.as_bytes())
            .context("input: invalid tags")?;
        tags::normalize(serde_json::from_slice(&raw).context("input: invalid tags")?)?
    } else {
        vec![]
    };
    ensure!(
        !u.name.trim().is_empty()
            && u.name.chars().count() <= 255
            && !u.name.contains(['/', '\\'])
            && !u.name.chars().any(char::is_control),
        "input: 文件名无效"
    );
    let ext = u
        .name
        .rsplit_once('.')
        .context("input: 缺少扩展名")?
        .1
        .to_ascii_lowercase();
    ensure!(
        FILES.contains(&ext.as_str()) || TEXT.contains(&ext.as_str()),
        "input: 不支持此格式"
    );
    ensure!(
        u.id.is_some() == u.expected.is_some(),
        "input: 请指定文档及其当前版本"
    );
    // Authorize before accepting bytes. The mutation checks permissions and CAS again.
    let title = if let Some(id) = u.id {
        let (title, format): (String, Option<String>) = sqlx::query_as(
            "SELECT l.title,f.info->>'format' FROM live_knowledge l
             JOIN personal_access a ON a.kb_id=l.kb AND a.user_id=l.user_id
             LEFT JOIN revision_files rf ON rf.revision=l.version
             LEFT JOIN file_assets f ON f.id=rf.asset
             WHERE l.id=$1 AND l.user_id=$2 AND l.kb=$3 AND l.kind='document' AND a.can_edit",
        )
        .bind(id)
        .bind(actor.user)
        .bind(u.kb)
        .fetch_optional(&app.pool)
        .await?
        .context("input: permission denied")?;
        let compatible = match format {
            Some(previous) => previous == ext,
            None => match title
                .rsplit_once('.')
                .map(|(_, e)| e.to_ascii_lowercase())
                .as_deref()
            {
                Some(previous @ ("json" | "csv" | "txt")) => previous == ext,
                Some("md" | "markdown") => matches!(ext.as_str(), "md" | "markdown"),
                _ => matches!(ext.as_str(), "txt" | "md" | "markdown"),
            },
        };
        ensure!(compatible, "input: 新版本的文件格式与原件不符");
        title
    } else {
        sqlx::query_scalar(
            "SELECT $3::text FROM personal_access WHERE kb_id=$1 AND user_id=$2 AND can_upload",
        )
        .bind(u.kb)
        .bind(actor.user)
        .bind(&u.name)
        .fetch_optional(&app.pool)
        .await?
        .context("input: permission denied")?
    };
    let max = if TEXT.contains(&ext.as_str()) {
        app.limits.upload.min(app.limits.text)
    } else {
        app.limits.upload
    };
    let declared = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|h| h.to_str().ok()?.parse::<u64>().ok());
    ensure!(
        declared.is_none_or(|n| n <= max as u64),
        "input: 超出单文件大小限制，请拆分后重试"
    );
    let _permit = JOBS.acquire().await?;
    let temp = Temp::new()?;
    let path = temp.0.join(format!("source.{ext}"));
    let mut file = fs::File::create_new(&path).await?;
    let mut stream = body.into_data_stream();
    let mut hasher = Sha256::new();
    let mut bytes = 0i64;
    while let Some(frame) = tokio::time::timeout(Duration::from_secs(120), stream.next())
        .await
        .context("input: 上传长时间无响应，请重试")?
    {
        let frame = frame.context("input: 文件上传中断")?;
        ensure!(
            frame.len() <= max.saturating_sub(bytes as usize),
            "input: 超出单文件大小限制，请拆分后重试"
        );
        bytes += frame.len() as i64;
        hasher.update(&frame);
        file.write_all(&frame).await?;
    }
    file.flush().await?;
    drop(file);
    ensure!(bytes > 0, "input: 空文件");
    let digest = format!("{:x}", hasher.finalize());
    let mut v = json!({"request_id":u.request_id,"kb":u.kb,"title":title});
    if let Some(settings) = u.settings_revision {
        v["settings_revision"] = json!(settings);
    }
    if !labels.is_empty() {
        v["tags"] = json!(labels);
        v["tag_mode"] = json!("manual");
    }
    let op = if let Some(id) = u.id {
        v["id"] = json!(id);
        v["expected"] = json!(u.expected);
        "update_document"
    } else {
        "create_document"
    };
    if TEXT.contains(&ext.as_str()) {
        let text = fs::read_to_string(&path)
            .await
            .context("input: 请使用 UTF-8 编码的文本文件")?;
        ensure!(!text.contains('\0'), "input: 请使用 UTF-8 编码的文本文件");
        v["body"] = Value::String(text);
        return app.execute_inner(actor, op, v, "web", None).await;
    }
    v["upload_name"] = json!(u.name);
    v["ocr_revision"] = json!(u.ocr_revision);
    v["replay_key"] = json!(u.replay_key);
    let fingerprint = upload_fingerprint(op, &v, &digest);
    let lease = match claims::acquire(&app.pool, actor.user, u.request_id, &fingerprint).await? {
        claims::Claim::Completed(result) => return Ok(result),
        claims::Claim::Acquired(lease) => lease,
    };
    claims::run(&app.pool, actor.user, u.request_id, lease, async {
        let valid: bool = sqlx::query_scalar(
            "SELECT EXISTS(
            SELECT FROM personal_libraries l JOIN personal_access a ON a.kb_id=l.kb
            WHERE a.user_id=$1 AND l.kb=$2 AND ($3::uuid IS NULL OR l.settings_revision=$3)
            AND ($4::uuid IS NULL OR l.ocr_revision=$4)
            AND (($5::uuid IS NULL AND a.can_upload) OR (a.can_edit AND EXISTS(
                SELECT FROM live_knowledge WHERE user_id=$1 AND kb=$2 AND id=$5 AND version=$6))))",
        )
        .bind(actor.user)
        .bind(u.kb)
        .bind(u.settings_revision)
        .bind(u.ocr_revision)
        .bind(u.id)
        .bind(u.expected)
        .fetch_one(&app.pool)
        .await?;
        ensure!(
            valid,
            "input: 解析策略已变更，或资料版本、模型设置、权限已改变，请刷新后重试"
        );
        let mut info = convert(&temp, &ext, app.limits).await?;
        let source = temp.0.join("body.txt");
        ensure!(
            fs::metadata(&source).await?.len() <= app.limits.text as u64,
            "input: 超出解析文本大小限制，请拆分文件"
        );
        let text = fs::read_to_string(source).await?;
        v["body"] = Value::String(
            ocr::parse(
                &app.pool,
                actor.user,
                &u,
                &temp.0,
                &mut info,
                text,
                app.limits.text,
            )
            .await?,
        );
        let asset = Asset {
            path,
            name: u.name,
            bytes,
            digest,
            info,
            lease,
        };
        app.execute_inner(actor, op, v, "web", Some(&asset)).await
    })
    .await
}

// Resolve both page and download requests from a visible version, never a public file URL.
pub(super) async fn page(
    State(app): State<App>,
    Extension(actor): Extension<Actor>,
    Path((version, page)): Path<(Uuid, i32)>,
) -> Response {
    let row: Result<Option<(String, Vec<u8>)>, _> = sqlx::query_as(
        "SELECT f.info->>'view',p.payload FROM live_files f JOIN file_pages p ON p.asset=f.asset
         WHERE f.version=$1 AND f.user_id=$2 AND p.ordinal=$3",
    )
    .bind(version)
    .bind(actor.user)
    .bind(page)
    .fetch_optional(&app.pool)
    .await;
    let Ok(Some((view, data))) = row else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let kind = if view == "sheet" {
        "application/json"
    } else {
        "image/jpeg"
    };
    (
        [
            (header::CONTENT_TYPE, kind),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        data,
    )
        .into_response()
}
pub(super) async fn original(
    State(app): State<App>,
    Extension(actor): Extension<Actor>,
    Path(version): Path<Uuid>,
) -> Response {
    let row: Result<Option<(Uuid, i64)>, _> = sqlx::query_as(
        "SELECT asset,bytes FROM live_files WHERE version=$1 AND user_id=$2 AND can_download",
    )
    .bind(version)
    .bind(actor.user)
    .fetch_optional(&app.pool)
    .await;
    let Ok(Some((asset, bytes))) = row else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let remote = connections::remote(&app.pool, asset, bytes).await;
    (
        [
            (header::CONTENT_TYPE, "application/octet-stream".to_owned()),
            (header::CONTENT_DISPOSITION, "attachment".to_owned()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_owned()),
            (header::CONTENT_LENGTH, bytes.to_string()),
        ],
        remote.unwrap_or_else(|| local_body(app.pool, asset, bytes)),
    )
        .into_response()
}

// Keep the bigint bind type identical for mirroring, reparse and download.
// They share prepared statements on the same database pool.
pub(super) async fn block(
    pool: &PgPool,
    asset: Uuid,
    ordinal: i64,
) -> Result<Vec<u8>, sqlx::Error> {
    sqlx::query_scalar("SELECT payload FROM file_blocks WHERE asset=$1 AND ordinal=$2")
        .bind(asset)
        .bind(ordinal)
        .fetch_one(pool)
        .await
}

fn local_body(pool: PgPool, asset: Uuid, bytes: i64) -> Body {
    let chunks = stream::try_unfold((pool, 0i64), move |(pool, i)| async move {
        if i * BLOCK as i64 >= bytes {
            return Ok::<_, sqlx::Error>(None);
        }
        let data = block(&pool, asset, i).await?;
        Ok(Some((data, (pool, i + 1))))
    });

    Body::from_stream(chunks)
}

#[derive(Deserialize)]
pub(super) struct Reparse {
    request_id: Uuid,
    ocr_revision: Uuid,
    settings_revision: Option<Uuid>,
}
pub(super) async fn reparse(
    State(app): State<App>,
    Extension(actor): Extension<Actor>,
    Path(version): Path<Uuid>,
    Json(args): Json<Reparse>,
) -> Response {
    if !actor.write {
        return StatusCode::FORBIDDEN.into_response();
    }
    // A successful reparse has already replaced the requested version.
    // Resolve its receipt before checking whether that version is still current.
    let mut identity = format!("reparse:{version}:{}", args.ocr_revision);
    if let Some(settings) = args.settings_revision {
        identity.push_str(&format!(":{settings}"));
    }
    let key = crate::parser::hash(identity.as_bytes());
    let receipt=sqlx::query_scalar::<_,Value>(
        "SELECT e.result FROM knowledge_events e
         JOIN revisions r ON r.id=$4 JOIN items i ON i.id=r.item
         JOIN personal_access a ON a.kb_id=i.kb AND a.user_id=e.actor
         WHERE e.actor=$1 AND e.request_id=$2 AND e.fingerprint=$3 AND a.can_edit AND NOT i.deleted"
    ).bind(actor.user).bind(args.request_id).bind(&key).bind(version).fetch_optional(&app.pool).await;
    match receipt {
        Ok(Some(result)) => return Json(result).into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        Ok(None) => {}
    }
    let row = sqlx::query_as::<_, (Uuid, Uuid, Uuid, String, i64)>(
        "SELECT l.kb,f.id,f.asset,f.name,f.bytes FROM live_files f
        JOIN live_knowledge l ON l.version=f.version AND l.user_id=f.user_id
        JOIN personal_access a ON a.kb_id=l.kb AND a.user_id=l.user_id
        WHERE f.version=$1 AND f.user_id=$2 AND a.can_edit AND f.info->>'view'='page'",
    )
    .bind(version)
    .bind(actor.user)
    .fetch_optional(&app.pool)
    .await;
    let Ok(Some((kb, id, asset, name, bytes))) = row else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let u = Upload {
        kb,
        id: Some(id),
        expected: Some(version),
        name,
        request_id: args.request_id,
        ocr_revision: Some(args.ocr_revision),
        settings_revision: args.settings_revision,
        replay_key: Some(key),
    };
    let body = local_body(app.pool.clone(), asset, bytes);
    upload(
        State(app),
        Extension(actor),
        Query(u),
        axum::http::HeaderMap::new(),
        body,
    )
    .await
}

pub(super) fn upload_fingerprint(op: &str, v: &Value, digest: &str) -> String {
    if let Some(key) = v["replay_key"].as_str() {
        return key.into();
    }
    let settings = v["settings_revision"]
        .as_str()
        .map(|id| format!(":{id}"))
        .unwrap_or_default();
    crate::parser::hash(
        format!(
            "upload:{op}:{}:{}:{}:{}:{}:{}:{}{settings}",
            v["kb"], v["id"], v["expected"], v["upload_name"], v["ocr_revision"], digest, v["tags"]
        )
        .as_bytes(),
    )
}
