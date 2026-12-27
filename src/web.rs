//! Loopback-only development service, separate from the read-only MCP probe.
mod management;
use crate::lab::Offline;
use anyhow::{Context, Result};
use axum::http::{HeaderMap, Method};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Query, Request, State},
    http::{HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::Response,
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use shiorium::index::{self, Index};
use shiorium::{embedding::Provider, retrieval};
use sqlx::PgPool;
use std::sync::Arc;
use std::time::Instant;
use tower_http::services::ServeDir;
use uuid::Uuid;

type Reply = Result<Json<Value>, StatusCode>;

#[derive(Clone)]
struct Lab {
    pool: PgPool,
    user: Uuid,
    kb: Uuid,
    worker: Option<Arc<Index<Offline>>>,
}
impl Lab {
    fn selected(mut self, headers: &HeaderMap) -> Result<Self, StatusCode> {
        if let Some(value) = headers.get("x-shiorium-library") {
            self.kb =
                Uuid::try_parse_ascii(value.as_bytes()).map_err(|_| StatusCode::BAD_REQUEST)?;
        }
        Ok(self)
    }

    async fn authorize(&self) -> Result<String, StatusCode> {
        sqlx::query_scalar(
            "SELECT k.name FROM knowledge_bases k
            JOIN knowledge_base_permissions p ON p.kb_id=k.id JOIN users u ON u.id=p.user_id
            WHERE k.id=$1 AND u.id=$2 AND p.can_read AND NOT u.disabled AND NOT u.suspended",
        )
        .bind(self.kb)
        .bind(self.user)
        .fetch_optional(&self.pool)
        .await
        .map_err(db_error)?
        .ok_or(StatusCode::FORBIDDEN)
    }
}

fn db_error(_: sqlx::Error) -> StatusCode {
    StatusCode::SERVICE_UNAVAILABLE
}

async fn overview(State(lab): State<Lab>, headers: HeaderMap) -> Reply {
    let lab = lab.selected(&headers)?;
    let name = lab.authorize().await?;
    let libraries:Vec<Value>=sqlx::query_scalar(
        "SELECT jsonb_build_object('id',k.id,'name',k.name,'description',k.description,
            'is_default',k.slug='local-lab','documents',(SELECT count(*) FROM documents WHERE kb_id=k.id),
            'create',u.can_create_library AND $2,'manage',p.can_manage AND $2,
            'upload',p.can_upload AND $2,'edit',p.can_edit AND $2,
            'delete',p.can_delete AND $2,'download',p.can_download AND $2)
         FROM knowledge_bases k JOIN knowledge_base_permissions p ON p.kb_id=k.id
         JOIN users u ON u.id=p.user_id WHERE u.id=$1 AND p.can_read AND NOT u.disabled AND NOT u.suspended
         ORDER BY (k.slug='local-lab') DESC,k.created_at,k.id")
        .bind(lab.user).bind(lab.worker.is_some()).fetch_all(&lab.pool).await.map_err(db_error)?;
    let view: Value = sqlx::query_scalar(include_str!("overview.sql"))
        .bind(lab.kb)
        .bind(lab.user)
        .bind(Offline.profile())
        .fetch_optional(&lab.pool)
        .await
        .map_err(db_error)?
        .ok_or(StatusCode::FORBIDDEN)?;
    Ok(Json(
        json!({"id":lab.kb,"libraries":libraries,"name":name,"dimensions":Offline.dimensions(),"profile":Offline.profile(),"data":view}),
    ))
}

#[derive(Deserialize, Default)]
struct Window {
    #[serde(default)]
    offset: i32,
}

async fn chunks(
    State(lab): State<Lab>,
    Path(id): Path<Uuid>,
    Query(window): Query<Window>,
    headers: HeaderMap,
) -> Reply {
    let lab = lab.selected(&headers)?;
    if window.offset < 0 {
        return Err(StatusCode::BAD_REQUEST);
    }
    lab.authorize().await?;
    let rows:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('id',c.id,'section',c.section,
                'body',c.body,'tokens',c.tokens,'ordinal',c.ordinal,'start',c.byte_start,'end',c.byte_end)
            FROM chunks c JOIN documents d ON d.active_version=c.version_id AND c.kb_id=d.kb_id
            JOIN knowledge_base_permissions p ON p.kb_id=d.kb_id JOIN users u ON u.id=p.user_id
            WHERE c.kb_id=$1 AND c.version_id=$2 AND u.id=$3 AND p.can_read AND NOT u.disabled AND NOT u.suspended
            ORDER BY c.ordinal LIMIT 12 OFFSET $4")
        .bind(lab.kb).bind(id).bind(lab.user).bind(window.offset).fetch_all(&lab.pool).await.map_err(db_error)?;
    if rows.is_empty() {
        return Err(StatusCode::NOT_FOUND);
    }
    Ok(Json(json!(rows)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Search {
    query: String,
    mode: String,
}

async fn search(State(lab): State<Lab>, headers: HeaderMap, Json(req): Json<Search>) -> Reply {
    let lab = lab.selected(&headers)?;
    lab.authorize().await?;
    if req.query.trim().is_empty() || req.query.len() > 4096 {
        return Err(StatusCode::BAD_REQUEST);
    }
    let mut q = retrieval::Query::new(lab.user, &req.query);
    q.libraries = Some(vec![lab.kb]);
    q.mode = match req.mode.as_str() {
        "hybrid" => retrieval::Mode::Hybrid,
        "vector" => retrieval::Mode::Vector,
        "keyword" => retrieval::Mode::Keyword,
        _ => return Err(StatusCode::BAD_REQUEST),
    };
    let before = Instant::now();
    let hits = retrieval::search(&lab.pool, &Offline, q)
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    Ok(Json(
        json!({"elapsed":before.elapsed().as_secs_f64()*1000.0,"hits":hits}),
    ))
}

async fn local_only(
    State(host): State<String>,
    req: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    let headers = req.headers();
    if (req.method() != Method::GET
        && req.method() != Method::HEAD
        && !headers.contains_key(header::ORIGIN))
        || headers.get(header::HOST).and_then(|v| v.to_str().ok()) != Some(&host)
        || headers
            .get(header::ORIGIN)
            .is_some_and(|v| v != format!("http://{host}").as_str())
        || (req.uri().path().starts_with("/api/")
            && !headers.get("x-shiorium").is_some_and(|v| v == "lab"))
    {
        return Err(StatusCode::FORBIDDEN);
    }
    let mut response = next.run(req).await;
    let h = response.headers_mut();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(header::CONTENT_SECURITY_POLICY,HeaderValue::from_static("default-src 'self'; object-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'; style-src 'self' 'unsafe-inline'"));
    Ok(response)
}

pub async fn serve(pool: PgPool) -> Result<()> {
    anyhow::ensure!(
        std::path::Path::new("frontend/dist/index.html").is_file(),
        "build the UI with npm --prefix frontend run build first"
    );
    let (user, kb): (Uuid, Uuid) = sqlx::query_as(
        "SELECT u.id,k.id FROM users u CROSS JOIN knowledge_bases k
        WHERE u.issuer='urn:shiorium:lab' AND u.subject='operator' AND k.slug='local-lab'",
    )
    .fetch_one(&pool)
    .await
    .context("run lab init first")?;
    let port: u16 = std::env::var("SHIORIUM_WEB_PORT")
        .unwrap_or_else(|_| "8788".into())
        .parse()?;
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    let host = listener.local_addr()?.to_string();
    let worker = if std::env::var_os("SHIORIUM_LOCAL_STORE").is_some() {
        let worker = Arc::new(Index {
            pool: pool.clone(),
            provider: Offline,
            objects: index::store_from_env()?,
        });
        Some(worker)
    } else {
        None
    };
    let writable = worker.is_some();
    let app = Router::new()
        .route("/api/overview", get(overview))
        .route("/api/versions/{id}/chunks", get(chunks))
        .route("/api/search", post(search))
        .route("/api/libraries", post(management::create))
        .route(
            "/api/libraries/{kb}/folders",
            post(management::create_folder),
        )
        .route(
            "/api/libraries/{kb}/folders/{id}",
            get(management::deletion_preview)
                .patch(management::rename_folder)
                .delete(management::remove_folder),
        )
        .route(
            "/api/libraries/{kb}/documents/{doc}/move",
            post(management::move_file),
        )
        .route(
            "/api/libraries/{kb}",
            axum::routing::patch(management::edit).delete(management::remove_library),
        )
        .route(
            "/api/libraries/{kb}/documents/{doc}",
            axum::routing::patch(management::rename).delete(management::remove_document),
        )
        .route(
            "/api/libraries/{kb}/documents/{doc}/original",
            get(management::download),
        )
        .layer(DefaultBodyLimit::max(16384))
        .route(
            "/api/libraries/{kb}/documents",
            post(management::upload).layer(DefaultBodyLimit::max(64 * 1024 * 1024)),
        )
        .fallback_service(ServeDir::new("frontend/dist"))
        .with_state(Lab {
            pool,
            user,
            kb,
            worker: worker.clone(),
        })
        .layer(middleware::from_fn_with_state(host.clone(), local_only));
    if let Some(worker) = worker {
        tokio::spawn(management::process_queue(worker));
    }
    println!("Shiorium · http://{host} · offline · local management {writable}");
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
