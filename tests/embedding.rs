use axum::{
    Json, Router,
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::post,
};
use serde_json::{Value, json};
use shiorium::embedding::{OpenAi, Options, Provider};
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

fn options(base_url: String) -> Options {
    Options {
        base_url,
        key: "local-fixture".into(),
        model: "test".into(),
        dimensions: 2,
        batch_size: 2,
        concurrency: 1,
        timeout: Duration::from_secs(3),
        retries: 1,
    }
}

#[tokio::test]
async fn local_http_retry_order_and_validation() {
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let app=Router::new().route("/v1/embeddings",post(move|headers:HeaderMap,Json(body):Json<Value>|{
        let attempt=count.fetch_add(1,Ordering::SeqCst);
        async move {
            assert_eq!(headers["authorization"],"Bearer local-fixture");
            assert_eq!(body["model"],"test");
            assert_eq!(body["dimensions"],2);
            match attempt{
                0=>StatusCode::TOO_MANY_REQUESTS.into_response(),
                1=>Json(json!({"data":[{"index":1,"embedding":[0,1]},{"index":0,"embedding":[1,0]}],"usage":{"total_tokens":4}})).into_response(),
                2=>Json(json!({"data":[{"index":0,"embedding":[3]}],"usage":{"total_tokens":2}})).into_response(),
                _=>StatusCode::BAD_REQUEST.into_response()
            }
        }
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let provider = OpenAi::new(options(format!(
        "http://{}/v1",
        listener.local_addr().unwrap()
    )))
    .unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let result = provider
        .embed(&["hello".into(), "world".into()])
        .await
        .unwrap();
    assert_eq!(result.vectors, vec![vec![1., 0.], vec![0., 1.]]);
    assert_eq!(result.billed_tokens, 4);
    assert!(provider.embed(&["wrong dimension".into()]).await.is_err());
    assert!(provider.embed(&["bad request".into()]).await.is_err());
    assert!(provider.embed(&["long input ".repeat(8192)]).await.is_err());
    assert_eq!(calls.load(Ordering::SeqCst), 4);
    server.abort();
}

#[test]
fn non_local_http_rejected() {
    assert!(OpenAi::new(options("http://example.invalid".into())).is_err());
}
