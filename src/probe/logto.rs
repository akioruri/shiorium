//! Shared, bounded OIDC discovery and signing-key cache.
use anyhow::{Context, Result, ensure};
use jsonwebtoken::jwk::JwkSet;
use reqwest::Client;
use serde::Deserialize;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{Mutex, RwLock};
use url::Url;

const TTL: Duration = Duration::from_secs(300);
const RETRY: Duration = Duration::from_secs(15);

#[derive(Deserialize)]
struct Discovery {
    issuer: String,
    jwks_uri: String,
}

pub(super) struct Logto {
    issuer: String,
    client: Client,
    current: RwLock<Option<(Instant, Arc<JwkSet>)>>,
    last_attempt: Mutex<Option<Instant>>,
}

impl Logto {
    pub fn new(issuer: &str) -> Result<Self> {
        Ok(Self {
            issuer: issuer.into(),
            client: Client::builder()
                .https_only(true)
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(6))
                .build()?,
            current: RwLock::new(None),
            last_attempt: Mutex::new(None),
        })
    }
    async fn get<T: serde::de::DeserializeOwned>(&self, url: Url) -> Result<T> {
        let mut response = self.client.get(url).send().await?;
        ensure!(
            response.status().is_success(),
            "OIDC endpoint returned {}",
            response.status()
        );
        let mut data = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            ensure!(
                data.len() + chunk.len() <= 1024 * 1024,
                "oversized OIDC response"
            );
            data.extend_from_slice(&chunk);
        }
        Ok(serde_json::from_slice(&data)?)
    }
    async fn download(&self) -> Result<JwkSet> {
        let issuer = Url::parse(&self.issuer)?;
        let doc: Discovery = self
            .get(
                format!(
                    "{}/.well-known/openid-configuration",
                    self.issuer.trim_end_matches('/')
                )
                .parse()?,
            )
            .await?;
        let uri = Url::parse(&doc.jwks_uri)?;
        ensure!(
            doc.issuer == self.issuer
                && uri.origin() == issuer.origin()
                && uri.username().is_empty()
                && uri.password().is_none(),
            "unexpected Logto issuer or JWKS origin"
        );
        let set: JwkSet = self.get(uri).await?;
        ensure!(!set.keys.is_empty(), "empty JWKS");
        Ok(set)
    }
    async fn cached(&self, kid: Option<&str>) -> Option<Arc<JwkSet>> {
        let guard = self.current.read().await;
        let (at, keys) = guard.as_ref()?;
        (at.elapsed() < TTL && kid.is_none_or(|id| keys.find(id).is_some())).then(|| keys.clone())
    }
    pub async fn keys(&self, kid: Option<&str>) -> Result<Arc<JwkSet>> {
        if let Some(keys) = self.cached(kid).await {
            return Ok(keys);
        }
        let mut last = self.last_attempt.lock().await;
        if let Some(keys) = self.cached(kid).await {
            return Ok(keys);
        }
        ensure!(
            last.is_none_or(|at| at.elapsed() >= RETRY),
            "JWKS retry limited"
        );
        *last = Some(Instant::now());
        let keys = Arc::new(
            self.download()
                .await
                .context("Logto discovery or JWKS fetch failed")?,
        );
        *self.current.write().await = Some((Instant::now(), keys.clone()));
        Ok(keys)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Json, Router, routing::get};
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[tokio::test]
    async fn refresh_rotation_throttle_and_failure() -> Result<()> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let base = format!("http://{}", listener.local_addr()?);
        let mut provider = Logto::new(&base)?;
        // Only the test fixture can use plain HTTP.
        provider.client = Client::builder().no_proxy().build()?;
        let requests = Arc::new(AtomicUsize::new(0));
        let hits = requests.clone();
        let router=Router::new()
            .route("/.well-known/openid-configuration", get(move || async move {
                Json(json!({"issuer":base,"jwks_uri":format!("{base}/keys")}))
            }))
            .route("/keys",get(move || async move {
                let id=hits.fetch_add(1,Ordering::SeqCst);
                if id>=2 {return Json(json!({"keys":[]}))}
                Json(json!({"keys":[{"kty":"RSA","kid":id.to_string(),"alg":"RS256","n":"AQAB","e":"AQAB"}]}))
            }));
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        provider.keys(None).await?;
        assert!(provider.keys(Some("1")).await.is_err());
        assert_eq!(requests.load(Ordering::SeqCst), 1);
        *provider.last_attempt.lock().await = None;
        let (a, b) = tokio::join!(provider.keys(Some("1")), provider.keys(Some("1")));
        assert!(a?.find("0").is_none() && b?.find("1").is_some());
        assert_eq!(requests.load(Ordering::SeqCst), 2);
        *provider.last_attempt.lock().await = None;
        assert!(provider.keys(Some("2")).await.is_err());
        assert!(provider.keys(Some("1")).await.is_ok());
        provider.current.write().await.as_mut().unwrap().0 = Instant::now() - TTL;
        assert!(provider.keys(Some("1")).await.is_err());
        server.abort();
        Ok(())
    }
}
