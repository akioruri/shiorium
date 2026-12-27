use super::*;
use crate::{embedding::Provider, parser::hash};
use object_store::{ObjectStoreExt, buffered::BufWriter, path::Path};
use ring::{
    aead::*,
    rand::{SecureRandom, SystemRandom},
};
use std::{sync::Arc, time::Duration};
use tokio::{io::AsyncWriteExt, sync::Mutex};
pub(super) static EMBED_ERROR: Mutex<bool> = Mutex::const_new(false);
static STORAGE_ERROR: Mutex<bool> = Mutex::const_new(false);
static CHANGES: Mutex<()> = Mutex::const_new(());
type Store = Arc<dyn object_store::ObjectStore>;

fn key() -> Result<LessSafeKey> {
    let k = env::var("SHIORIUM_SETTINGS_KEY").unwrap_or_default();
    ensure!(k.len() >= 32, "input: 请配置 SHIORIUM_SETTINGS_KEY");
    let digest = ring::digest::digest(&ring::digest::SHA256, k.as_bytes());
    Ok(LessSafeKey::new(
        UnboundKey::new(&AES_256_GCM, digest.as_ref()).map_err(|_| anyhow::anyhow!("key"))?,
    ))
}
fn seal(config: &Value, secret: &str) -> Result<Vec<u8>> {
    let mut nonce = [0; 12];
    SystemRandom::new()
        .fill(&mut nonce)
        .map_err(|_| anyhow::anyhow!("nonce"))?;
    let mut bytes = secret.as_bytes().to_vec();
    key()?
        .seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(config.to_string()),
            &mut bytes,
        )
        .map_err(|_| anyhow::anyhow!("encrypt"))?;
    Ok([nonce.as_slice(), &bytes].concat())
}
pub(super) fn open(config: &Value, mut data: Vec<u8>) -> Result<String> {
    ensure!(data.len() >= 28, "missing credential");
    let (nonce, bytes) = data.split_at_mut(12);
    let plain = key()?
        .open_in_place(
            Nonce::try_assume_unique_for_key(nonce).unwrap(),
            Aad::from(config.to_string()),
            bytes,
        )
        .map_err(|_| anyhow::anyhow!("input: 无法解密，请检查设置密钥"))?;
    Ok(String::from_utf8(plain.to_vec())?)
}
fn field<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("").trim()
}
fn model(c: &Value, secret: String) -> models::Model {
    models::Model {
        kind: field(c, "kind").into(),
        base_url: field(c, "endpoint").into(),
        model: field(c, "model").into(),
        key_env: String::new(),
        secret: Some(secret),
        revision: None,
        dimensions: c["dimensions"].as_u64().map(|d| d as usize),
    }
}
fn store(c: &Value, secret: &str) -> Result<Store> {
    let endpoint = field(c, "endpoint");
    index::s3_store(
        endpoint,
        field(c, "region"),
        field(c, "bucket"),
        field(c, "access"),
        secret,
        endpoint.starts_with("http://"),
    )
}
fn destination(c: &Value) -> String {
    hash(format!("{}\n{}\n{}", c["endpoint"], c["bucket"], c["region"]).as_bytes())
}
impl App {
    pub(super) async fn with_connections(&self) -> Result<Self> {
        let mut app = self.clone();
        for (c, data, revision) in sqlx::query_as::<_, (Value, Vec<u8>, Uuid)>(
            "SELECT config,credential,revision FROM service_connections WHERE kind IN ('generator','embedder')",
        )
        .fetch_all(&self.pool)
        .await?
        {
            let name = field(&c,"name");
            let models = Arc::make_mut(&mut app.models);
            // An unreadable saved credential must never fall back to a different
            // destination defined under the same alias in the environment.
            models.remove(name);
            if let Ok(secret) = open(&c, data) {
                let mut connection=model(&c, secret);
                connection.revision=Some(revision);
                models.insert(name.to_owned(), connection);
            }
        }
        Ok(app)
    }

    // Called with the workspace locked. A form can retain a temporarily
    // unavailable binding, but cannot choose a stale destination for a new one.
    pub(super) async fn binding(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        input: &Value,
        library: &Value,
        kind: &str,
    ) -> Result<(Option<String>, Option<Value>, bool)> {
        let name = field(input, kind);
        if name.is_empty() {
            ensure!(
                input[kind].is_null() || input[kind] == "",
                "input: 无效的模型设置"
            );
            return Ok((None, None, !library[kind].is_null()));
        }
        let key = format!("{kind}_target");
        let target = &input[&key];
        if library[kind] == name && library[&key] == *target {
            return Ok((
                Some(name.into()),
                (!target.is_null()).then(|| target.clone()),
                false,
            ));
        }
        let stored: Option<(Value, Vec<u8>)> = sqlx::query_as(
            "SELECT config,credential FROM service_connections WHERE name=$1 FOR SHARE",
        )
        .bind(name)
        .fetch_optional(&mut **tx)
        .await?;
        let current = if let Some((c, bytes)) = stored {
            Some(model(&c, open(&c, bytes)?))
        } else {
            self.models
                .get(name)
                .filter(|m| m.secret.is_none())
                .cloned()
        };
        ensure!(
            current.is_some_and(|m| m.kind == kind && m.target() == *target),
            "input: 模型连接已更改或不可用，请刷新后重新确认服务地址和模型"
        );
        Ok((Some(name.into()), Some(target.clone()), true))
    }
}
async fn storage(pool: &PgPool) -> Result<Option<(String, Store)>> {
    let row:Option<(Value,Vec<u8>)>=sqlx::query_as("SELECT config,credential FROM service_connections WHERE kind='s3' AND config->>'enabled'='true'").fetch_optional(pool).await?;
    row.map(|(c, d)| Ok((destination(&c), store(&c, &open(&c, d)?)?)))
        .transpose()
}
async fn copy_one(pool: &PgPool) -> Result<bool> {
    let Some((dest, bucket)) = storage(pool).await? else {
        return Ok(false);
    };
    let row:Option<(Uuid,i64)>=sqlx::query_as("SELECT DISTINCT f.asset,f.bytes FROM live_files f WHERE NOT EXISTS(SELECT FROM object_copies o WHERE o.asset=f.asset AND o.destination=$1) ORDER BY f.asset LIMIT 1").bind(&dest).fetch_optional(pool).await?;
    let Some((id, size)) = row else {
        return Ok(false);
    };
    let path = Path::from(format!("shiorium/originals/{id}"));
    let mut writer = BufWriter::new(bucket.clone(), path.clone());
    // An object store can apply back pressure. Release the database connection
    // after each immutable block, before awaiting the remote write.
    let mut n = 0;
    let mut ordinal = 0i64;
    while n < size {
        let data = files::block(pool, id, ordinal).await?;
        n += data.len() as i64;
        ordinal += 1;
        writer.put(data.into()).await?;
    }
    ensure!(n == size, "missing blocks");
    writer.shutdown().await?;
    ensure!(
        bucket.head(&path).await?.size == size as u64,
        "size mismatch"
    );
    sqlx::query("INSERT INTO object_copies VALUES($1,$2,$3) ON CONFLICT DO NOTHING")
        .bind(id)
        .bind(dest)
        .bind(path.to_string())
        .execute(pool)
        .await?;
    Ok(true)
}
pub(super) async fn mirror(app: App) {
    loop {
        let result = copy_one(&app.pool).await;
        *STORAGE_ERROR.lock().await = result.is_err();
        let delay = match result {
            Ok(true) => continue,
            Ok(false) => 4,
            Err(_) => 20,
        };
        tokio::time::sleep(Duration::from_secs(delay)).await;
    }
}
pub(super) async fn remote(pool: &PgPool, id: Uuid, size: i64) -> Option<axum::body::Body> {
    let (dest, bucket) = storage(pool).await.ok()??;
    let path: String =
        sqlx::query_scalar("SELECT location FROM object_copies WHERE asset=$1 AND destination=$2")
            .bind(id)
            .bind(dest)
            .fetch_optional(pool)
            .await
            .ok()??;
    let object = tokio::time::timeout(Duration::from_secs(5), bucket.get(&Path::from(path)))
        .await
        .ok()?
        .ok()?;
    (object.meta.size == size as u64).then(|| axum::body::Body::from_stream(object.into_stream()))
}
async fn test(c: &Value, secret: String) -> Result<()> {
    match field(c, "kind") {
        "s3" => {
            let bucket = store(c, &secret)?;
            let path = Path::from(format!("shiorium/probes/{}", Uuid::new_v4()));
            bucket
                .put(&path, "Shiorium".into())
                .await
                .context("input: 写入失败，请检查地址、桶名、区域及写入权限")?;
            let check = async {
                let bytes = bucket.get(&path).await?.bytes().await?;
                ensure!(bytes.as_ref() == b"Shiorium", "read");
                Ok::<_, anyhow::Error>(())
            }
            .await;
            bucket
                .delete(&path)
                .await
                .context("input: 测试对象清理失败，请检查删除权限")?;
            check.context("input: 读取测试对象失败，请检查读取权限")?;
        }
        "ocr" => ocr::probe_remote(c, &secret).await?,
        "generator" => {
            model(c, secret).generate("Ping", "Return OK").await?;
        }
        _ => {
            model(c, secret)
                .embedder()?
                .embed(&["Shiorium".into()])
                .await?;
        }
    }
    Ok(())
}
pub(super) async fn readable(pool: &PgPool) -> Result<bool> {
    let rows: Vec<(Value, Vec<u8>)> =
        sqlx::query_as("SELECT config,credential FROM service_connections")
            .fetch_all(pool)
            .await?;
    Ok(rows.into_iter().all(|(c, data)| open(&c, data).is_ok()))
}
async fn snapshot(app: &App) -> Result<Value> {
    let mut items = Vec::new();
    for (mut c, data, revision) in sqlx::query_as::<_, (Value, Vec<u8>, Uuid)>(
        "SELECT config,credential,revision FROM service_connections ORDER BY name",
    )
    .fetch_all(&app.pool)
    .await?
    {
        let unlocked = open(&c, data).is_ok();
        c["readable"] = json!(unlocked);
        c["revision"] = json!(revision);
        items.push(c);
    }
    let unreadable = items.iter().filter(|c| c["readable"] == false).count();
    let configured = key().is_ok();
    let mut copied = 0i64;
    for c in &items {
        if c["kind"] == "s3" {
            copied=sqlx::query_scalar("SELECT count(DISTINCT asset) FROM live_files JOIN object_copies USING(asset) WHERE destination=$1").bind(destination(c)).fetch_one(&app.pool).await?;
        }
    }
    for (name, m) in app.models.iter() {
        if !items.iter().any(|c| c["name"] == *name) {
            items.push(json!({"name":name,"kind":m.kind,"endpoint":m.base_url,"model":m.model,"dimensions":m.dimensions,"managed":true,"readable":true}));
        }
    }
    let stats:Value=sqlx::query_scalar("SELECT jsonb_build_object('db',current_setting('server_version'),'vector',(SELECT extversion FROM pg_extension WHERE extname='vector'),'assets',(SELECT count(DISTINCT asset) FROM live_files),'total',count(*),'embedded',count(p.embedding),'queue',(SELECT count(*) FROM available_tasks WHERE state='queued'),'failed',(SELECT count(*) FROM available_tasks WHERE state='failed'),'review',(SELECT count(*) FROM available_tasks WHERE state='review')) FROM passages p JOIN live_knowledge l ON l.version=p.revision").fetch_one(&app.pool).await?;
    let failures: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',s.id,'kb',s.kb,'title',s.title,'version',s.version,
            'ordinal',j.ordinal,'model',j.model,'category',j.category,'attempts',j.attempts,
            'next_attempt',j.next_attempt,'total',count(*) OVER ())
         FROM passage_jobs j JOIN vector_sources s ON s.version=j.revision AND j.model=s.embedder
         JOIN personal_access a ON a.kb_id=s.kb AND a.user_id=s.user_id
         WHERE a.can_manage AND j.category IS NOT NULL AND j.lease IS NULL
         ORDER BY j.updated DESC,j.revision,j.ordinal LIMIT 50",
    )
    .fetch_all(&app.pool)
    .await?;
    Ok(
        json!({"items":items,"stats":stats,"rapid":ocr::installed(),"copied":copied,
       "storeError":*STORAGE_ERROR.lock().await,"embedError":*EMBED_ERROR.lock().await,
       "embeddingFailures":failures,"keyConfigured":configured,"unreadable":unreadable,
       "ready":configured && unreadable==0}),
    )
}
async fn change(app: &App, user: Uuid, v: Value) -> Result<Value> {
    let action = field(&v, "action");
    if action == "local_test" {
        return Ok(json!({"text":ocr::probe_local().await?}));
    }
    if action == "list" {
        return snapshot(app).await;
    }
    if action == "retry_embedding" {
        let ordinal = v["ordinal"]
            .as_i64()
            .and_then(|n| i32::try_from(n).ok())
            .context("input: 无效切片")?;
        let result=sqlx::query(
            "DELETE FROM passage_jobs j USING vector_sources s,personal_access a
             WHERE j.revision=$1 AND j.ordinal=$2 AND j.model=$3 AND j.category IS NOT NULL AND j.lease IS NULL
             AND s.version=j.revision AND s.embedder=j.model AND a.kb_id=s.kb AND a.user_id=$4
             AND a.user_id=s.user_id AND a.can_manage AND s.settings_revision=$5")
            .bind(commands::uuid(&v,"version")?).bind(ordinal).bind(field(&v,"model"))
            .bind(user).bind(commands::uuid(&v,"settings_revision")?).execute(&app.pool).await?;
        ensure!(
            result.rows_affected() > 0,
            "input: 切片或设置已变更，请刷新状态"
        );
        return snapshot(app).await;
    }
    let kind = field(&v, "kind");
    ensure!(
        matches!(kind, "generator" | "embedder" | "s3" | "ocr"),
        "input: 无效的服务类型"
    );
    let s3 = kind == "s3";
    let name = if s3 { "@s3" } else { field(&v, "name") };
    ensure!(
        s3 || (!name.is_empty()
            && name.len() <= 128
            && !name.starts_with('@')
            && !app.models.contains_key(name)),
        "input: 名称无效或已由环境变量管理"
    );
    let _guard = CHANGES.lock().await;
    let old: Option<(Value, Vec<u8>, Uuid)> =
        sqlx::query_as("SELECT config,credential,revision FROM service_connections WHERE name=$1")
            .bind(name)
            .fetch_optional(&app.pool)
            .await?;
    ensure!(
        old.as_ref().map(|x| x.2.to_string()).as_deref() == v["revision"].as_str(),
        "input: 名称重复或配置已更改，请刷新"
    );
    if action == "remove" {
        let revision = old.context("input: 连接不存在")?.2;
        let mut tx = app.pool.begin().await?;
        sqlx::query("SELECT id FROM workspaces FOR UPDATE")
            .execute(&mut *tx)
            .await?;
        let changed=sqlx::query("DELETE FROM service_connections WHERE name=$1 AND revision=$2 AND NOT EXISTS (SELECT FROM personal_libraries WHERE generator=$1 OR embedder=$1 OR ocr_service=$1)")
            .bind(name).bind(revision).execute(&mut *tx).await?;
        ensure!(
            changed.rows_affected() == 1,
            "input: 配置已更改，或仍有知识库使用此连接，请先解除绑定"
        );
        tx.commit().await?;
        return snapshot(app).await;
    }
    let endpoint = field(&v, "endpoint").trim_end_matches('/');
    let url = url::Url::parse(endpoint).context("input: 请填写完整服务地址")?;
    ensure!(
        (url.scheme() == "https" || url.scheme() == "http" && url.host_str() == Some("127.0.0.1"))
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "input: 请使用 HTTPS 或 http://127.0.0.1，地址中不能包含密钥"
    );
    let mut c = json!({"kind":kind,"name":name,"endpoint":endpoint});
    if s3 {
        for k in ["bucket", "region", "access"] {
            ensure!(
                !field(&v, k).is_empty(),
                "input: 请填写存储桶、区域和访问标识"
            );
            c[k] = json!(field(&v, k));
        }
        ensure!(
            field(&c, "bucket")
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b)),
            "input: 存储桶名称无效"
        );
        c["enabled"] = json!(v["enabled"] == true);
    } else if kind == "ocr" {
        let engine = field(&v, "engine");
        let auth = field(&v, "auth");
        ensure!(
            matches!(engine, "mistral" | "paddle" | "paddle_vl"),
            "input: 未知 OCR 协议"
        );
        ensure!(
            auth == "bearer" || (engine != "mistral" && matches!(auth, "token" | "none")),
            "input: 无效的认证方式"
        );
        c["auth"] = json!(auth);
        c["engine"] = json!(engine);
        if engine == "mistral" {
            ensure!(!field(&v, "model").is_empty(), "input: 请输入模型 ID");
            c["model"] = json!(field(&v, "model"));
        }
    } else {
        ensure!(!field(&v, "model").is_empty(), "input: 请输入模型 ID");
        c["model"] = json!(field(&v, "model"));
        if kind == "embedder" {
            ensure!(
                (1..=16000).contains(&v["dimensions"].as_u64().unwrap_or(0)),
                "input: 向量维度应为 1–16000"
            );
            c["dimensions"] = v["dimensions"].clone();
        }
    }
    let mut secret = field(&v, "secret").to_owned();
    if let Some((prev, data, _)) = old {
        ensure!(
            s3 || prev == c,
            "input: 请使用新别名添加不同模型，避免改变已授权的数据目的地"
        );
        if secret.is_empty() {
            ensure!(
                prev["endpoint"] == c["endpoint"]
                    && prev["bucket"] == c["bucket"]
                    && prev["access"] == c["access"]
                    && prev["region"] == c["region"],
                "input: 连接信息改变后请重新输入密钥"
            );
            secret = open(&prev, data)?;
        }
    }
    if c["auth"] == "none" {
        secret.clear()
    } else {
        ensure!(!secret.is_empty(), "input: 请输入密钥");
    }
    if action == "test" {
        drop(_guard);
        tokio::time::timeout(Duration::from_secs(50), test(&c, secret))
            .await
            .context("input: 连接超时")?
            .map_err(|e| {
                if s3 || kind == "ocr" {
                    e
                } else {
                    anyhow::anyhow!("input: 测试失败，请检查地址、凭据、模型 ID 或维度")
                }
            })?;
        return Ok(json!({"ok":true}));
    }
    ensure!(action == "save", "input: 未知操作");
    ensure!(
        readable(&app.pool).await?,
        "input: 已有凭据无法解密，请恢复原 SHIORIUM_SETTINGS_KEY 后再保存"
    );
    let encrypted = seal(&c, &secret)?;
    let mut tx = app.pool.begin().await?;
    sqlx::query("SELECT id FROM workspaces WHERE owner_id=$1 FOR UPDATE")
        .bind(user)
        .fetch_one(&mut *tx)
        .await?;
    let result=sqlx::query("INSERT INTO service_connections(name,kind,config,credential) VALUES($1,$2,$3,$4) ON CONFLICT(name) DO UPDATE SET config=excluded.config,credential=excluded.credential,revision=gen_random_uuid() WHERE service_connections.revision=$5")
 .bind(name).bind(kind).bind(c).bind(encrypted).bind(v["revision"].as_str().and_then(|s|s.parse::<Uuid>().ok())).execute(&mut *tx).await?;
    ensure!(result.rows_affected() == 1, "input: 请刷新后重试");
    if kind == "embedder" {
        sqlx::query("DELETE FROM passage_jobs WHERE model=$1 AND category='authorization' AND lease IS NULL")
            .bind(name).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    snapshot(app).await
}
pub(super) async fn handle(
    State(app): State<App>,
    Extension(actor): Extension<Actor>,
    Json(v): Json<Value>,
) -> Response {
    if !actor.write {
        return StatusCode::FORBIDDEN.into_response();
    }
    match change(&app, actor.user, v).await {
        Ok(data) => Json(data).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(failure(e))).into_response(),
    }
}
