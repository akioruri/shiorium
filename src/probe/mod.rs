//! Phase 0 only. No password login, production sessions or business documents.
mod auth;
mod logto;
pub use auth::Config;
use auth::{Access, SCOPE};
use axum::{
    Extension, Json, Router,
    extract::{Path, Request, State},
    http::{StatusCode, header, request::Parts},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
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

struct Document {
    kb: &'static str,
    version: u32,
    id: &'static str,
    text: &'static str,
}

const SAMPLES: [Document; 3] = [
    Document {
        kb: "planning",
        version: 1,
        id: "planning-v1-approval",
        text: include_str!("../../fixtures/planning-v1.md"),
    },
    Document {
        kb: "planning",
        version: 2,
        id: "planning-v2-approval",
        text: include_str!("../../fixtures/planning-v2.md"),
    },
    Document {
        kb: "configuration",
        version: 1,
        id: "configuration-v1-approval",
        text: include_str!("../../fixtures/configuration.md"),
    },
];

impl Document {
    fn available(&self, user: &Access, history: bool) -> bool {
        let Some(&current) = user.versions.get(self.kb) else {
            return false;
        };
        user.grant.read.iter().any(|k| k == self.kb)
            && (current == self.version
                || (history
                    && current > self.version
                    && user.grant.history.iter().any(|k| k == self.kb)))
    }
    fn result(&self, cfg: &Config) -> Value {
        json!({"id":self.id,"url":format!("{}/sources/{}",cfg.origin,self.id),
            "title":format!("{} · 审批流程 · V{}",self.text.lines().next().unwrap_or_default().trim_start_matches("# "),self.version)})
    }
    fn fetch(&self, cfg: &Config) -> Value {
        let mut result = self.result(cfg);
        result["text"] = json!(self.text);
        result["metadata"] =
            json!({"knowledge_base":self.kb,"version":self.version,"section":"审批流程"});
        result
    }
}

async fn authorize(State(cfg): State<Config>, mut request: Request, next: Next) -> Response {
    let Some(token) = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
        .map(|(_, t)| t)
    else {
        return cfg.challenge();
    };
    let Ok(subject) = cfg.subject(token).await else {
        return cfg.challenge();
    };
    match cfg.access(subject).await {
        Ok(Some(access)) => {
            request.extensions_mut().insert(access);
        }
        Ok(None) => return StatusCode::FORBIDDEN.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
    let mut response = next.run(request).await;
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("private, no-store"),
    );
    response
}

impl Config {
    fn challenge(&self) -> Response {
        (StatusCode::UNAUTHORIZED,[(header::WWW_AUTHENTICATE,format!("Bearer resource_metadata=\"{}/.well-known/oauth-protected-resource/mcp\", scope=\"{SCOPE}\"",self.origin))]).into_response()
    }
}
async fn metadata(State(cfg): State<Config>) -> Json<Value> {
    Json(
        json!({"resource":cfg.resource(),"authorization_servers":[cfg.issuer],"scopes_supported":[SCOPE],"bearer_methods_supported":["header"]}),
    )
}

async fn source(Path(id): Path<String>, Extension(access): Extension<Access>) -> Response {
    let Some(doc) = SAMPLES
        .iter()
        .find(|d| d.id == id && d.available(&access, true))
    else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let latest = SAMPLES
        .iter()
        .find(|d| d.kb == doc.kb && d.available(&access, false) && d.version > doc.version);
    // The only rendered content here is the fixed, bundled fixture.
    let link = latest
        .map(|d| format!(r#"<a href="/sources/{}">查看最新版</a>"#, d.id))
        .unwrap_or_default();
    axum::response::Html(format!(r#"<!doctype html><html lang="zh-CN"><meta charset="utf-8"><title>Shiorium · V{}</title><body><p>V{} {link}</p><pre>{}</pre></body></html>"#,doc.version,doc.version,doc.text)).into_response()
}

#[derive(Clone)]
struct Probe(Config);
fn tools() -> Vec<Tool> {
    [("ping","Verify MCP connectivity.",None),("whoami","Return the authenticated identity.",None),
     ("search","Search authorized Phase 0 fixtures by literal text.",Some("query")),
     ("fetch","Read the cited original fixture version.",Some("id"))].into_iter().map(|(name,description,arg)|{
        let schema=match arg{
            Some(key)=>json!({"type":"object","properties":{(key):{"type":"string","minLength":1,"maxLength":1024}},"required":[key],"additionalProperties":false}),
            None=>json!({"type":"object","properties":{},"additionalProperties":false})
        };
        Tool::new(name,description,schema.as_object().unwrap().clone())
            .with_annotations(ToolAnnotations::new().read_only(true).destructive(false).open_world(false))
            .with_meta(MetaObject(json!({"securitySchemes":[{"type":"oauth2","scopes":[SCOPE]}]}).as_object().unwrap().clone()))
    }).collect()
}

impl ServerHandler for Probe {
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
        request: CallToolRequestParams,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let user = ctx
            .extensions
            .get::<Parts>()
            .and_then(|p| p.extensions.get::<Access>())
            .ok_or_else(|| ErrorData::internal_error("authorization unavailable", None))?;
        let args = request.arguments.unwrap_or_default();
        let argument = |key: &str| {
            args.get(key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| args.len() == 1 && !s.is_empty() && s.chars().count() <= 1024)
                .ok_or_else(|| ErrorData::invalid_params("invalid argument", None))
        };
        let result = match request.name.as_ref() {
            "ping" if args.is_empty() => json!({"ok":true}),
            "whoami" if args.is_empty() => json!({"iss":self.0.issuer,"sub":user.subject}),
            "search" => {
                let q = argument("query")?.to_lowercase();
                let rows: Vec<_> = SAMPLES
                    .iter()
                    .filter(|d| d.available(user, false) && d.text.to_lowercase().contains(&q))
                    .map(|d| d.result(&self.0))
                    .collect();
                json!({"results":rows})
            }
            "fetch" => {
                let id = argument("id")?;
                let Some(doc) = SAMPLES
                    .iter()
                    .find(|d| d.id == id && d.available(user, true))
                else {
                    return Ok(
                        CallToolResult::structured_error(json!({"error":"not_found"})).into(),
                    );
                };
                doc.fetch(&self.0)
            }
            _ => return Err(ErrorData::invalid_params("unknown tool or arguments", None)),
        };
        Ok(CallToolResult::structured(result).into())
    }
}

pub fn router(cfg: Config) -> anyhow::Result<Router> {
    let url = url::Url::parse(&cfg.origin)?;
    let host = url
        .host_str()
        .ok_or_else(|| anyhow::anyhow!("missing host"))?;
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_allowed_hosts([host])
        .with_allowed_origins([cfg.origin.clone()])
        .with_max_request_body_bytes(65536);
    let server = Probe(cfg.clone());
    let service: StreamableHttpService<_, LocalSessionManager> =
        StreamableHttpService::new(move || Ok(server.clone()), Default::default(), config);
    Ok(Router::new()
        .route_service("/mcp", service)
        .route("/sources/{id}", get(source))
        .route_layer(middleware::from_fn_with_state(cfg.clone(), authorize))
        .route("/.well-known/oauth-protected-resource/mcp", get(metadata))
        .route("/.well-known/oauth-protected-resource", get(metadata))
        .route("/healthz", get(|| async { "ok" }))
        .with_state(cfg))
}
