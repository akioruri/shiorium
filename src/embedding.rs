use crate::parser::{hash, tokens};
use anyhow::{Context, Result, bail, ensure};
use reqwest::{Client, Url};
use serde::Deserialize;
use std::{env, future::Future, sync::Arc, time::Duration};
use tokio::sync::Semaphore;

pub struct Batch {
    pub vectors: Vec<Vec<f32>>,
    pub billed_tokens: i64,
}
pub trait Provider: Send + Sync {
    /// Fingerprint includes endpoint, model and dimension, never credentials.
    fn profile(&self) -> &str;
    fn dimensions(&self) -> usize;
    fn batch_size(&self) -> usize {
        32
    }
    fn embed(&self, inputs: &[String]) -> impl Future<Output = Result<Batch>> + Send;
}

#[derive(Clone)]
pub struct OpenAi {
    endpoint: Url,
    key: String,
    model: String,
    dims: usize,
    profile: String,
    batch_size: usize,
    retries: u32,
    slots: Arc<Semaphore>,
    client: Client,
}

pub struct Options {
    pub base_url: String,
    pub key: String,
    pub model: String,
    pub dimensions: usize,
    pub batch_size: usize,
    pub concurrency: usize,
    pub timeout: Duration,
    pub retries: u32,
}
fn setting<T: std::str::FromStr>(name: &str, default: T) -> Result<T> {
    match env::var(name) {
        Ok(s) => s.parse().ok().with_context(|| format!("invalid {name}")),
        Err(_) => Ok(default),
    }
}
impl Options {
    pub fn from_env() -> Result<Self> {
        Ok(Self {
            base_url: env::var("OPENAI_BASE_URL")
                .unwrap_or_else(|_| "https://api.openai.com/v1".into()),
            key: env::var("OPENAI_API_KEY").context("OPENAI_API_KEY required")?,
            model: env::var("EMBEDDING_MODEL").unwrap_or_else(|_| "text-embedding-3-small".into()),
            dimensions: setting("EMBEDDING_DIMENSIONS", 1536)?,
            batch_size: setting("EMBEDDING_BATCH", 32)?,
            concurrency: setting("EMBEDDING_CONCURRENCY", 2)?,
            timeout: Duration::from_secs(setting("EMBEDDING_TIMEOUT", 30)?),
            retries: setting("EMBEDDING_RETRIES", 2)?,
        })
    }
}
#[derive(Deserialize)]
struct Response {
    data: Vec<Item>,
    usage: Usage,
}
#[derive(Deserialize)]
struct Usage {
    total_tokens: i64,
}
#[derive(Deserialize)]
struct Item {
    index: usize,
    embedding: Vec<f32>,
}

/// Only the HTTP status is retained. Never propagate provider payloads or keys.
#[derive(Debug)]
pub(crate) struct HttpFailure(pub u16);
impl std::fmt::Display for HttpFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "embedding HTTP {}", self.0)
    }
}
impl std::error::Error for HttpFailure {}
pub fn valid_vector(v: &[f32], dims: usize) -> bool {
    v.len() == dims && v.iter().all(|n| n.is_finite()) && v.iter().any(|&n| n != 0.)
}
impl OpenAi {
    pub fn new(o: Options) -> Result<Self> {
        ensure!(
            !o.key.trim().is_empty() && !o.model.trim().is_empty(),
            "missing embedding settings"
        );
        ensure!(
            (1..=16000).contains(&o.dimensions)
                && (1..=32).contains(&o.concurrency)
                && (1..=2048).contains(&o.batch_size)
                && o.retries <= 5
                && (1..=300).contains(&o.timeout.as_secs()),
            "invalid embedding limits"
        );
        let endpoint = Url::parse(&format!("{}/embeddings", o.base_url.trim_end_matches('/')))?;
        ensure!(
            endpoint.username().is_empty()
                && endpoint.password().is_none()
                && endpoint.query().is_none()
                && endpoint.fragment().is_none(),
            "invalid embedding URL"
        );
        ensure!(
            endpoint.scheme() == "https"
                || (endpoint.scheme() == "http" && endpoint.host_str() == Some("127.0.0.1")),
            "HTTPS required outside local tests"
        );
        let profile = hash(format!("{}\n{}\n{}", endpoint, o.model, o.dimensions).as_bytes());
        Ok(Self {
            endpoint,
            key: o.key,
            model: o.model,
            dims: o.dimensions,
            profile,
            batch_size: o.batch_size,
            retries: o.retries,
            slots: Arc::new(Semaphore::new(o.concurrency)),
            client: Client::builder()
                .timeout(o.timeout)
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
        })
    }
}
impl Provider for OpenAi {
    fn dimensions(&self) -> usize {
        self.dims
    }
    fn profile(&self) -> &str {
        &self.profile
    }
    fn batch_size(&self) -> usize {
        self.batch_size
    }
    async fn embed(&self, inputs: &[String]) -> Result<Batch> {
        ensure!(
            !inputs.is_empty() && inputs.len() <= self.batch_size,
            "invalid batch length"
        );
        let counts: Vec<_> = inputs.iter().map(|s| tokens(s)).collect();
        ensure!(
            counts.iter().all(|&n| (1..=8191).contains(&n))
                && counts.iter().sum::<usize>() <= 300000,
            "embedding token budget exceeded"
        );
        let _slot = self.slots.acquire().await?;
        let payload = serde_json::json!({"model":self.model,"input":inputs,"dimensions":self.dims,"encoding_format":"float"});
        for attempt in 0..=self.retries {
            let response = self
                .client
                .post(self.endpoint.clone())
                .bearer_auth(&self.key)
                .json(&payload)
                .send()
                .await;
            match response {
                Ok(resp) if resp.status().is_success() => {
                    let mut body: Response = resp
                        .json()
                        .await
                        .map_err(|_| anyhow::anyhow!("malformed embedding response"))?;
                    ensure!(
                        body.usage.total_tokens >= 0 && body.data.len() == inputs.len(),
                        "invalid embedding batch"
                    );
                    body.data.sort_by_key(|item| item.index);
                    ensure!(
                        body.data
                            .iter()
                            .enumerate()
                            .all(|(i, d)| d.index == i && valid_vector(&d.embedding, self.dims)),
                        "invalid vector or response index"
                    );
                    return Ok(Batch {
                        vectors: body.data.into_iter().map(|i| i.embedding).collect(),
                        billed_tokens: body.usage.total_tokens,
                    });
                }
                Ok(resp)
                    if !(resp.status().is_server_error()
                        || resp.status().as_u16() == 429
                        || resp.status().as_u16() == 408) =>
                {
                    return Err(HttpFailure(resp.status().as_u16()).into());
                }
                Ok(resp) if attempt == self.retries => {
                    return Err(HttpFailure(resp.status().as_u16()).into());
                }
                _ if attempt == self.retries => bail!("embedding unavailable"),
                _ => tokio::time::sleep(Duration::from_millis(250 << attempt)).await,
            }
        }
        bail!("embedding unavailable")
    }
}
