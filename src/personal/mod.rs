//! Single-owner service. No implicit identity and no access to lab grants.
mod claims;
mod commands;
mod connections;
mod files;
mod import;
mod libraries;
mod limits;
mod models;
mod ocr;
mod preview;
mod search;
mod tags;
use crate::{index, probe::Config};
use anyhow::{Context, Result, ensure};
use axum::{
    Extension, Json, Router,
    extract::{Request, State},
    http::{StatusCode, header, request::Parts},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use rmcp::{
    ErrorData, RoleServer, ServerHandler,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ListToolsResult, MetaObject,
        PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool, ToolAnnotations,
    },
    service::RequestContext,
    transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
    },
};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::env;
use uuid::Uuid;
#[derive(Clone)]
struct App {
    pool: PgPool,
    cfg: Config,
    models: models::Pool,
    limits: limits::Limits,
}
#[derive(Clone)]
struct Actor {
    user: Uuid,
    write: bool,
}
const READ: &str = "knowledge:read";
const WRITE: &str = "knowledge:write";
pub async fn run(args: Vec<String>) -> Result<()> {
    let cfg = Config::load(true)?;
    if let [cmd, sub] = args.as_slice()
        && cmd == "token"
    {
        println!(
            "{}",
            cfg.local_token(sub, "knowledge:read knowledge:write")?
        );
        return Ok(());
    }
    let pool = index::connect(&env::var("SHIORIUM_DATABASE_URL")?).await?;
    index::migrate(&pool).await?;
    if let [cmd, id] = args.as_slice()
        && cmd == "import-lab"
    {
        return import::import(&pool, id.parse()?).await;
    }
    if let [cmd, subject] = args.as_slice()
        && matches!(cmd.as_str(), "init" | "init-if-empty")
    {
        ensure!(!subject.trim().is_empty(), "empty subject");
        let mut tx = pool.begin().await?;
        sqlx::query("LOCK TABLE workspaces IN EXCLUSIVE MODE")
            .execute(&mut *tx)
            .await?;
        if sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT FROM workspaces)")
            .fetch_one(&mut *tx)
            .await?
        {
            ensure!(cmd == "init-if-empty", "already initialized");
            tx.commit().await?;
            return Ok(());
        }
        // Keep the local owner identity stable across changes of login method.
        let local_issuer = format!("http://{}/test-issuer", cfg.bind);
        let (issuer, subject) = if cfg.logto_owner().is_some() {
            (&local_issuer, "owner")
        } else {
            (&cfg.issuer, subject.as_str())
        };
        let user: Uuid =
            sqlx::query_scalar("INSERT INTO users(issuer,subject) VALUES($1,$2) RETURNING id")
                .bind(issuer)
                .bind(subject)
                .fetch_one(&mut *tx)
                .await?;
        let workspace: Uuid = sqlx::query_scalar(
            "INSERT INTO workspaces(owner_id,name) VALUES($1,'个人空间') RETURNING id",
        )
        .bind(user)
        .fetch_one(&mut *tx)
        .await?;
        commands::library(&mut tx, user, workspace, "我的知识库").await?;
        tx.commit().await?;
        return Ok(());
    }
    ensure!(
        args.is_empty(),
        "personal [init|init-if-empty LOGTO_SUBJECT]"
    );
    cfg.start_logto().await?;
    let app = App {
        pool,
        cfg: cfg.clone(),
        models: models::load()?,
        limits: limits::Limits::load()?,
    };
    let listener = tokio::net::TcpListener::bind(cfg.bind).await?;
    let router = router(app.clone())?;
    tokio::spawn(connections::mirror(app.clone()));
    tokio::spawn(models::worker(app));
    axum::serve(listener, router)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
async fn owner_id(pool: &PgPool, cfg: &Config, sub: &str) -> Result<Option<Uuid>, sqlx::Error> {
    let local_issuer = format!("http://{}/test-issuer", cfg.bind);
    let remote = cfg.logto_owner();
    if remote.is_some_and(|owner| owner != sub) {
        return Ok(None);
    }
    // A native identity takes precedence even when disabled or suspended.
    sqlx::query_scalar(
        "SELECT id FROM users WHERE id = COALESCE(
           (SELECT id FROM users WHERE issuer=$1 AND subject=$2),
           (SELECT id FROM users WHERE issuer=$3 AND subject='owner')
         ) AND NOT disabled AND NOT suspended
         AND EXISTS(SELECT FROM workspaces WHERE owner_id=users.id)",
    )
    .bind(&cfg.issuer)
    .bind(sub)
    .bind(remote.map(|_| local_issuer))
    .fetch_optional(pool)
    .await
}
async fn auth(State(app): State<App>, mut req: Request, next: Next) -> Response {
    let token = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|x| x.to_str().ok())
        .and_then(|x| x.strip_prefix("Bearer "))
        .unwrap_or("");
    let Ok((sub, write)) = app.cfg.identity(token).await else {
        return (StatusCode::UNAUTHORIZED,[(header::WWW_AUTHENTICATE,format!("Bearer resource_metadata=\"{}/.well-known/oauth-protected-resource/mcp\", scope=\"{READ} {WRITE}\"",app.cfg.origin))]).into_response();
    };
    let user = owner_id(&app.pool, &app.cfg, &sub).await;
    match user {
        Ok(Some(user)) => {
            req.extensions_mut().insert(Actor { user, write });
        }
        Ok(None) => return StatusCode::FORBIDDEN.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
    let mut res = next.run(req).await;
    res.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("private, no-store"),
    );
    res
}
fn router(app: App) -> Result<Router> {
    let url = url::Url::parse(&app.cfg.origin)?;
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_allowed_hosts([url.host_str().context("host")?])
        .with_allowed_origins([app.cfg.origin.clone()])
        .with_max_request_body_bytes(2097152);
    let server = app.clone();
    let service: StreamableHttpService<_, LocalSessionManager> =
        StreamableHttpService::new(move || Ok(server.clone()), Default::default(), config);
    let info = json!({"limits":app.limits,"fixedLogin":app.cfg.fixed_login(),"issuer":app.cfg.issuer,"resource":app.cfg.resource(),"client":env::var("SHIORIUM_WEB_CLIENT_ID").ok().filter(|s|!s.is_empty() && !app.cfg.fixed_login())});
    let meta = || {
        let v = json!({"resource":app.cfg.resource(),"authorization_servers":[app.cfg.issuer],"scopes_supported":[READ,WRITE],"bearer_methods_supported":["header"]});
        move || async move { Json(v) }
    };
    Ok(Router::new()
        .route_service("/mcp", service)
        .route("/api/{op}", post(web))
        .route("/system", post(connections::handle))
        .route("/files", post(files::upload))
        .route("/files/{version}/original", get(files::original))
        .route("/files/{version}/reparse", post(files::reparse))
        .route("/files/{version}/pages/{page}", get(files::page))
        .route_layer(middleware::from_fn_with_state(app.clone(), auth))
        .route("/", get(|| async { Html(include_str!("index.html")) }))
        .route(
            "/workspace.css",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
                    include_str!("workspace.css"),
                )
            }),
        )
        .route(
            "/workspace.js",
            get(|| async { javascript(include_str!("workspace.js")) }),
        )
        .route("/config", get(move || async move { Json(info) }))
        .route(
            "/session.js",
            get(|| async { javascript(include_str!("session.js")) }),
        )
        .route(
            "/editor.js",
            get(|| async { javascript(include_str!("editor.js")) }),
        )
        .route(
            "/settings.js",
            get(|| async { javascript(include_str!("settings.js")) }),
        )
        .route(
            "/uploads.js",
            get(|| async { javascript(include_str!("uploads.js")) }),
        )
        .route("/livez", get(|| async { StatusCode::OK }))
        .route("/readyz", get(ready))
        .route("/.well-known/oauth-protected-resource/mcp", get(meta()))
        .route("/.well-known/oauth-protected-resource", get(meta()))
        .with_state(app.clone()))
}
fn javascript(source: &'static str) -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        source,
    )
}
async fn ready(State(app): State<App>) -> impl IntoResponse {
    // This probe is public. Do not return credentials, database details or errors.
    let check = async {
        let rows: Vec<(i64, Vec<u8>, bool)> = sqlx::query_as(
            "SELECT version,checksum,success FROM _sqlx_migrations
             WHERE EXISTS (SELECT FROM workspaces w JOIN users u ON w.owner_id=u.id
                           WHERE NOT u.disabled AND NOT u.suspended)
             AND (SELECT count(*) FROM pg_extension WHERE extname IN ('vector','pg_trgm'))=2
             ORDER BY version",
        )
        .fetch_all(&app.pool)
        .await?;
        let expected = index::MIGRATIONS
            .iter()
            .filter(|m| !m.migration_type.is_down_migration());
        if !expected
            .map(|m| (m.version, m.checksum.as_ref(), true))
            .eq(rows.iter().map(|(v, d, s)| (*v, d.as_slice(), *s)))
        {
            return Ok::<_, anyhow::Error>(false);
        }
        connections::readable(&app.pool).await
    };
    let status = if matches!(
        tokio::time::timeout(std::time::Duration::from_secs(2), check).await,
        Ok(Ok(true))
    ) {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (status, [(header::CACHE_CONTROL, "no-store")])
}
async fn web(
    State(app): State<App>,
    Extension(actor): Extension<Actor>,
    axum::extract::Path(op): axum::extract::Path<String>,
    request: Request,
) -> Response {
    // Only authorized editor saves may exceed the default JSON envelope.
    // File transfers use the separate streaming route.
    use axum::extract::FromRequest;
    let Json(v) = if actor.write
        && matches!(
            op.as_str(),
            "create_document" | "update_document" | "create_page" | "update_page"
        ) {
        let Ok(body) = axum::body::to_bytes(request.into_body(), app.limits.editor).await else {
            return (
                StatusCode::PAYLOAD_TOO_LARGE,
                Json(json!({"error":"input: 保存请求过大，请拆分正文或调整编辑限额"})),
            )
                .into_response();
        };
        match Json::<Value>::from_bytes(&body) {
            Ok(data) => data,
            Err(e) => return e.into_response(),
        }
    } else {
        match Json::<Value>::from_request(request, &app).await {
            Ok(data) => data,
            Err(e) => return e.into_response(),
        }
    };
    match app.execute(actor, &op, v, "web").await {
        Ok(v) => Json(v).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(failure(e))).into_response(),
    }
}
fn failure(e: anyhow::Error) -> Value {
    let s = e.to_string();
    if s.starts_with("input:") {
        json!({"error":s})
    } else {
        tracing::warn!("knowledge operation failed");
        json!({"error":"operation failed"})
    }
}
fn tools() -> Vec<Tool> {
    let fields = json!({
        "kind":{"type":"string","enum":["document","wiki"]},
        "tag":{"type":"string","description":"Exact tag, case-insensitive. Empty string matches untagged items."},
        "tag_mode":{"type":"string","enum":["auto","manual"],"description":"Auto extracts from title and body. Manual keeps supplied tags, including an empty list."},
        "offset":{"type":"integer","minimum":0,"description":"Start at zero. Add 100 while has_more is true."},
        "id":{"type":"string","description":"Item or dispute UUID"},
        "kb":{"type":"string","description":"Knowledge base UUID"},
        "title":{"type":"string","maxLength":255},
        "body":{"type":"string"},
        "query":{"type":"string"},
        "expected":{"type":"string","description":"Current version UUID"},
        "version":{"type":"string"},
        "passage":{"type":"integer","minimum":0,"description":"Passage ordinal returned by search. Supply the matching version."},
        "request_id":{"type":"string","description":"Fresh UUID per mutation, reuse on retry"},
        "tags":{"type":"array","items":{"type":"string","maxLength":64}},
        "links":{"type":"array","items":{"type":"string"},"description":"Related item UUIDs in this library"},
        "sources":{"type":"array","items":{"type":"string"},"description":"Current original version UUIDs"},
        "reason":{"type":"string"},
        "decision":{"type":"string"}
    });
    commands::OPS.iter().map(|&(name,description,keys,write)|{
        let mut props=json!({});
        let mut required=vec![];
        for key in keys.split_ascii_whitespace().chain(write.then_some("request_id")){
            let field=key.trim_end_matches('?');
            props[field]=fields[field].clone();
            if field==key {required.push(key)}
        }
        let scopes=if write{vec![READ,WRITE]}else{vec![READ]};
        let schema=json!({"type":"object","properties":props,"required":required,"additionalProperties":false});
        let meta=json!({"securitySchemes":[{"type":"oauth2","scopes":scopes}]});
        Tool::new(name,description,schema.as_object().unwrap().clone())
        .with_annotations(ToolAnnotations::new().read_only(!write).destructive(write).open_world(false))
        .with_meta(MetaObject(meta.as_object().unwrap().clone()))
    }).collect()
}
impl ServerHandler for App {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
    }
    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(tools()))
    }
    fn get_tool(&self, name: &str) -> Option<Tool> {
        tools().into_iter().find(|t| t.name == name)
    }
    async fn call_tool(
        &self,
        req: CallToolRequestParams,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let actor = ctx
            .extensions
            .get::<Parts>()
            .and_then(|p| p.extensions.get::<Actor>())
            .cloned()
            .ok_or_else(|| ErrorData::internal_error("authorization unavailable", None))?;
        let res = self
            .execute(
                actor,
                &req.name,
                Value::Object(req.arguments.unwrap_or_default()),
                "mcp",
            )
            .await;
        Ok(match res {
            Ok(v) => CallToolResult::structured(v),
            Err(e) => CallToolResult::structured_error(failure(e)),
        }
        .into())
    }
}

#[cfg(test)]
mod login_tests {
    use super::*;

    #[tokio::test]
    #[ignore = "requires an isolated SHIORIUM_TEST_DATABASE_URL"]
    async fn logto_maps_only_the_configured_owner() -> Result<()> {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect(&env::var("SHIORIUM_TEST_DATABASE_URL")?)
            .await?;
        sqlx::raw_sql("CREATE TEMP TABLE users(id uuid DEFAULT gen_random_uuid(),issuer text,subject text,disabled boolean DEFAULT false,suspended boolean DEFAULT false);
            CREATE TEMP TABLE workspaces(owner_id uuid);
            INSERT INTO users(issuer,subject) VALUES('http://127.0.0.1:8787/test-issuer','owner');
            INSERT INTO workspaces SELECT id FROM users;").execute(&pool).await?;
        let id: Uuid = sqlx::query_scalar("SELECT id FROM users")
            .fetch_one(&pool)
            .await?;
        let cfg = Config::configured(true, |name| {
            Some(
                match name {
                    "SHIORIUM_ORIGIN" => "https://wiki.example.org",
                    "SHIORIUM_ISSUER" => "https://auth.example.org/oidc",
                    "SHIORIUM_WEB_CLIENT_ID" => "spa",
                    "SHIORIUM_LOGTO_OWNER_ID" => "alice",
                    _ => return None,
                }
                .to_owned(),
            )
        })?;
        assert_eq!(owner_id(&pool, &cfg, "alice").await?, Some(id));
        assert_eq!(owner_id(&pool, &cfg, "owner").await?, None);
        assert_eq!(owner_id(&pool, &cfg, "bob").await?, None);
        sqlx::query("INSERT INTO users(issuer,subject,disabled) VALUES($1,'alice',true)")
            .bind(&cfg.issuer)
            .execute(&pool)
            .await?;
        assert_eq!(owner_id(&pool, &cfg, "alice").await?, None);
        let local = Config::local(cfg.bind, Default::default(), vec![0; 32])?;
        assert_eq!(owner_id(&pool, &local, "owner").await?, Some(id));
        Ok(())
    }
}
