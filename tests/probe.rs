use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use serde_json::{Value, json};
use shiorium::probe::{Config, router};
use tower::ServiceExt;

async fn post(app: &Router, token: &str, method: &str, params: Value) -> (StatusCode, Value) {
    let data = json!({"jsonrpc":"2.0","id":1,"method":method,"params":params});
    let response = app
        .clone()
        .oneshot(
            Request::post("/mcp")
                .header("host", "127.0.0.1:8787")
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .header("accept", "application/json, text/event-stream")
                .body(Body::from(data.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 65536).await.unwrap();
    if status != StatusCode::OK {
        return (status, Value::Null);
    }
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or_else(|_| {
            panic!("invalid RPC response: {}", String::from_utf8_lossy(&bytes))
        }),
    )
}

async fn call(app: &Router, token: &str, name: &str, args: Value) -> Value {
    let (s, r) = post(
        app,
        token,
        "tools/call",
        json!({"name":name,"arguments":args}),
    )
    .await;
    assert_eq!(s, 200);
    assert!(r.get("error").is_none(), "{r}");
    r["result"]["structuredContent"].clone()
}
async fn source(app: &Router, token: &str, id: &str) -> (StatusCode, String) {
    let r = app
        .clone()
        .oneshot(
            Request::get(format!("/sources/{id}"))
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    (
        r.status(),
        String::from_utf8(to_bytes(r.into_body(), 8192).await.unwrap().to_vec()).unwrap(),
    )
}

#[tokio::test]
async fn two_accounts_versions_and_revocation() {
    let path = std::env::temp_dir().join(format!("{}.json", uuid::Uuid::new_v4()));
    let mut policy: Value = serde_json::from_str(include_str!("../fixtures/access.json")).unwrap();
    let save = |v: &Value| std::fs::write(&path, v.to_string()).unwrap();
    save(&policy);
    let cfg = Config::local("127.0.0.1:8787".parse().unwrap(), path.clone(), vec![2; 32]).unwrap();
    let a = cfg.test_token("alice").unwrap();
    let b = cfg.test_token("bob").unwrap();
    let app = router(cfg).unwrap();
    let r = app
        .clone()
        .oneshot(Request::post("/mcp").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(r.status(), 401);
    assert!(
        r.headers()["www-authenticate"]
            .to_str()
            .unwrap()
            .contains("resource_metadata=")
    );
    let meta = app
        .clone()
        .oneshot(
            Request::get("/.well-known/oauth-protected-resource/mcp")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let meta: Value =
        serde_json::from_slice(&to_bytes(meta.into_body(), 4096).await.unwrap()).unwrap();
    assert_eq!(meta["resource"], "http://127.0.0.1:8787/mcp");
    assert_eq!(post(&app, "invalid", "tools/list", json!({})).await.0, 401);
    let init=post(&app,&a,"initialize",json!({"protocolVersion":"2025-03-26","clientInfo":{"name":"test","version":"1"},"capabilities":{}})).await.1;
    assert!(
        init["result"]["capabilities"]["tools"].is_object(),
        "{init}"
    );
    let (_, list) = post(&app, &a, "tools/list", json!({})).await;
    let tools = list["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 4);
    assert!(
        tools
            .iter()
            .all(|t| t["annotations"]["readOnlyHint"] == true)
    );
    assert_eq!(call(&app, &a, "ping", json!({})).await["ok"], true);
    let (ua, ub) = tokio::join!(
        call(&app, &a, "whoami", json!({})),
        call(&app, &b, "whoami", json!({}))
    );
    assert_eq!(ua["sub"], "alice");
    assert_eq!(ub["sub"], "bob");
    let q = json!({"query":"审批"});
    let (ra, rb) = tokio::join!(
        call(&app, &a, "search", q.clone()),
        call(&app, &b, "search", q.clone())
    );
    assert_eq!(ra["results"].as_array().unwrap().len(), 1);
    assert_eq!(rb["results"].as_array().unwrap().len(), 1);
    let id = ra["results"][0]["id"].as_str().unwrap();
    assert_ne!(id, rb["results"][0]["id"]);
    let args = json!({"id":id});
    let old = call(&app, &a, "fetch", args.clone()).await;
    assert_eq!(old["url"], ra["results"][0]["url"]);
    assert!(old["text"].as_str().unwrap().contains("5 万元"));
    assert_eq!(
        call(&app, &b, "fetch", args.clone()).await["error"],
        "not_found"
    );
    assert_eq!(source(&app, &b, id).await.0, 404);
    policy["versions"]["planning"] = json!(2);
    save(&policy);
    assert_eq!(
        call(&app, &a, "fetch", args.clone()).await["error"],
        "not_found"
    );
    assert_ne!(
        call(&app, &a, "search", q.clone()).await["results"][0]["id"],
        id
    );
    policy["users"]["alice"]["history"] = json!(["planning"]);
    save(&policy);
    assert_eq!(call(&app, &a, "fetch", args.clone()).await, old);
    assert!(source(&app, &a, id).await.1.contains("查看最新版"));
    policy["users"]["alice"]["read"] = json!([]);
    save(&policy);
    assert_eq!(source(&app, &a, id).await.0, 404);
    assert_eq!(call(&app, &a, "search", q).await["results"], json!([]));
    policy["users"]["alice"]["disabled"] = json!(true);
    save(&policy);
    assert_eq!(post(&app, &a, "tools/list", json!({})).await.0, 403);
    assert_eq!(call(&app, &b, "whoami", json!({})).await["sub"], "bob");
    std::fs::remove_file(path).unwrap();
}

#[tokio::test]
async fn loopback_transport_and_claim_validation() {
    use jsonwebtoken::{EncodingKey, Header, encode};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let origin = format!("http://{addr}");
    let cfg = Config::local(addr, "fixtures/access.json".into(), vec![9; 32]).unwrap();
    let alice = cfg.test_token("alice").unwrap();
    let bob = cfg.test_token("bob").unwrap();
    let app = router(cfg).unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let request = |token: &str| {
        client.post(format!("{origin}/mcp")).bearer_auth(token)
        .header("accept","application/json, text/event-stream")
        .json(&json!({"jsonrpc":"2.0","method":"tools/call","id":2,"params":{"name":"search","arguments":{"query":"审批"}}}))
    };
    let response = request(&alice)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let result: Value = response.json().await.unwrap();
    let link = result["result"]["structuredContent"]["results"][0]["url"]
        .as_str()
        .unwrap();
    assert!(link.starts_with(&format!("{origin}/sources/")));
    assert!(
        client
            .get(link)
            .bearer_auth(&alice)
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap()
            .contains("5 万元")
    );
    assert_eq!(
        client
            .get(link)
            .bearer_auth(&bob)
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
    for (field, bad) in [
        ("exp", json!(1)),
        ("iss", json!("other")),
        ("aud", json!("client-id")),
        ("scope", json!("not-knowledge:read")),
        ("sub", json!("")),
    ] {
        let mut claims = json!({"iss":format!("{origin}/test-issuer"),"sub":"alice","scope":"knowledge:read","aud":format!("{origin}/mcp"),"exp":4102444800_i64});
        claims[field] = bad;
        let token = encode(
            &Header::default(),
            &claims,
            &EncodingKey::from_secret(&[9; 32]).unwrap(),
        )
        .unwrap();
        assert_eq!(
            request(&token).send().await.unwrap().status(),
            401,
            "{field}"
        );
    }
    server.abort();
}
