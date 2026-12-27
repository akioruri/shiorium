//! Test the same S3 client as the worker against a loopback protocol fixture.
//! This fixture checks the request shape, not the cryptographic signature.
use axum::{
    Router,
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::get,
};
use object_store::{ObjectStoreExt, path::Path};
use shiorium::index::s3_store;
use std::sync::Arc;
use tokio::sync::Mutex;

type Object = Arc<Mutex<Option<Bytes>>>;

async fn read(State(data): State<Object>) -> impl IntoResponse {
    match data.lock().await.clone() {
        Some(bytes) => (
            [
                ("last-modified", "Tue, 01 Jan 2019 00:00:00 GMT"),
                ("etag", "\"test\""),
            ],
            bytes,
        )
            .into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn write(State(data): State<Object>, headers: HeaderMap, body: Bytes) -> impl IntoResponse {
    if !headers
        .get("authorization")
        .and_then(|h| h.to_str().ok())
        .is_some_and(|s| s.starts_with("AWS4-HMAC-SHA256 "))
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    *data.lock().await = Some(body);
    (StatusCode::OK, [("etag", "\"test\"")]).into_response()
}

#[tokio::test]
async fn s3_path_style_roundtrip() -> anyhow::Result<()> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let endpoint = format!("http://{}", listener.local_addr()?);
    let app = Router::new()
        .route("/test-bucket/library/digest", get(read).put(write))
        .with_state(Object::default());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let store = s3_store(
        &endpoint,
        "us-east-1",
        "test-bucket",
        "fixture",
        "local-only",
        true,
    )?;
    let key = Path::from("library/digest");
    assert!(matches!(
        store.head(&key).await,
        Err(object_store::Error::NotFound { .. })
    ));
    let original = Bytes::from_static(include_bytes!("../fixtures/fields.md"));
    store.put(&key, original.clone().into()).await?;
    assert_eq!(store.head(&key).await?.size, original.len() as u64);
    assert_eq!(store.get(&key).await?.bytes().await?, original);
    server.abort();
    Ok(())
}
