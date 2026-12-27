use super::logto::Logto;
use anyhow::{Context, Result, ensure};
use jsonwebtoken::{
    Algorithm, DecodingKey, EncodingKey, Header, Validation, decode, decode_header, encode,
    jwk::{JwkSet, KeyOperations, PublicKeyUse},
};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;
use std::{
    collections::HashMap,
    env,
    net::SocketAddr,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};
use url::{Host, Url};
pub const SCOPE: &str = "knowledge:read";

#[derive(Clone)]
pub struct Config {
    pub bind: SocketAddr,
    pub(crate) origin: String,
    pub(crate) issuer: String,
    pub(super) policy: PathBuf,
    verification: Verification,
}

#[derive(Clone)]
enum Verification {
    Local(Vec<u8>),
    OwnerKey(Vec<u8>),
    Jwks(PathBuf),
    Remote(Arc<Logto>, String),
}

#[derive(Deserialize)]
struct Claims {
    sub: String,
    scope: String,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub(super) struct Grant {
    #[serde(default)]
    pub disabled: bool,
    pub read: Vec<String>,
    #[serde(default)]
    pub history: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    users: HashMap<String, Grant>,
    versions: HashMap<String, u32>,
}

#[derive(Clone)]
pub(super) struct Access {
    pub subject: String,
    pub grant: Grant,
    pub versions: HashMap<String, u32>,
}

fn is_loopback_host(url: &Url) -> bool {
    match url.host() {
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        Some(Host::Domain("localhost")) => true,
        _ => false,
    }
}

impl Config {
    pub fn from_env() -> Result<Self> {
        Self::load(false)
    }
    pub(crate) fn load(personal: bool) -> Result<Self> {
        Self::configured(personal, |key| env::var(key).ok())
    }
    pub(crate) fn configured(
        personal: bool,
        read: impl Fn(&str) -> Option<String>,
    ) -> Result<Self> {
        let bind = read("SHIORIUM_BIND")
            .unwrap_or_else(|| "127.0.0.1:8787".to_owned())
            .parse()?;
        let policy = if personal {
            PathBuf::new()
        } else {
            PathBuf::from(read("SHIORIUM_POLICY").context("set SHIORIUM_POLICY")?)
        };
        let mode = read("SHIORIUM_MODE").unwrap_or_default();
        let supplied = |name: &str| read(name).filter(|v| !v.is_empty());
        let file = supplied("SHIORIUM_JWKS_FILE");
        let configured = personal
            && [
                "SHIORIUM_ISSUER",
                "SHIORIUM_WEB_CLIENT_ID",
                "SHIORIUM_LOGTO_OWNER_ID",
                "SHIORIUM_ORIGIN",
            ]
            .iter()
            .any(|k| supplied(k).is_some());
        let remote = configured && file.is_none();
        if configured && file.is_some() {
            ensure!(
                mode == "jwks" && supplied("SHIORIUM_LOGTO_OWNER_ID").is_none(),
                "remove SHIORIUM_JWKS_FILE for automatic Logto"
            );
        }
        let mode = if remote {
            "jwks"
        } else if personal && mode.is_empty() {
            "local"
        } else {
            mode.as_str()
        };
        match mode {
            "local" => {
                if personal
                    && (supplied("SHIORIUM_LOGIN_KEY").is_some()
                        || supplied("SHIORIUM_TEST_SECRET").is_none())
                {
                    return Self::owner_key(
                        bind,
                        supplied("SHIORIUM_LOGIN_KEY")
                            .context("set SHIORIUM_LOGIN_KEY or configure Logto")?,
                    );
                }
                Self::local(
                    bind,
                    policy,
                    read("SHIORIUM_TEST_SECRET")
                        .context("missing SHIORIUM_TEST_SECRET")?
                        .into_bytes(),
                )
            }
            "jwks" => {
                let origin = supplied("SHIORIUM_ORIGIN").context("missing SHIORIUM_ORIGIN")?;
                let issuer = supplied("SHIORIUM_ISSUER").context("missing SHIORIUM_ISSUER")?;
                let site = Url::parse(&origin).context("invalid SHIORIUM_ORIGIN")?;
                ensure!(
                    site.scheme() == "https"
                        || (personal && site.scheme() == "http" && is_loopback_host(&site)),
                    "SHIORIUM_ORIGIN requires HTTPS except on personal loopback addresses"
                );
                ensure!(
                    site.origin().ascii_serialization() == origin,
                    "SHIORIUM_ORIGIN must be canonical, without path or trailing slash"
                );
                let provider = Url::parse(&issuer).context("invalid SHIORIUM_ISSUER")?;
                ensure!(
                    provider.scheme() == "https"
                        && provider.host().is_some()
                        && provider.username().is_empty()
                        && provider.password().is_none()
                        && provider.query().is_none()
                        && provider.fragment().is_none(),
                    "SHIORIUM_ISSUER requires an HTTPS URL without credentials, query or fragment"
                );
                let verification = if remote {
                    let client = supplied("SHIORIUM_WEB_CLIENT_ID")
                        .context("missing SHIORIUM_WEB_CLIENT_ID")?;
                    let owner = supplied("SHIORIUM_LOGTO_OWNER_ID")
                        .context("set SHIORIUM_LOGTO_OWNER_ID to the Logto user ID")?;
                    ensure!(
                        !client.contains(char::is_whitespace)
                            && !owner.contains(char::is_whitespace),
                        "invalid Logto client or owner ID"
                    );
                    Verification::Remote(Arc::new(Logto::new(&issuer)?), owner)
                } else {
                    Verification::Jwks(file.context("missing SHIORIUM_JWKS_FILE")?.into())
                };
                Ok(Self {
                    bind,
                    policy,
                    origin,
                    issuer,
                    verification,
                })
            }
            _ => anyhow::bail!("choose SHIORIUM_MODE=local or jwks explicitly"),
        }
    }
    pub fn local(bind: SocketAddr, policy: PathBuf, key: Vec<u8>) -> Result<Self> {
        ensure!(
            bind.ip().is_loopback() && key.len() >= 32,
            "local mode requires loopback and a 32+ byte test secret"
        );
        let origin = format!("http://{bind}");
        Ok(Self {
            bind,
            policy,
            issuer: format!("{origin}/test-issuer"),
            origin,
            verification: Verification::Local(key),
        })
    }
    fn owner_key(bind: SocketAddr, key: String) -> Result<Self> {
        ensure!(
            key.len() >= 32 && key.bytes().all(|b| b.is_ascii_graphic()),
            "SHIORIUM_LOGIN_KEY requires at least 32 printable ASCII characters without spaces"
        );
        let mut cfg = Self::local(bind, PathBuf::new(), key.into_bytes())?;
        if let Verification::Local(key) = cfg.verification {
            cfg.verification = Verification::OwnerKey(key);
        }
        Ok(cfg)
    }
    pub(crate) fn logto_owner(&self) -> Option<&str> {
        match &self.verification {
            Verification::Remote(_, id) => Some(id),
            _ => None,
        }
    }
    pub(crate) async fn start_logto(&self) -> Result<()> {
        if let Verification::Remote(provider, _) = &self.verification {
            provider.keys(None).await?;
            let provider = provider.clone();
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(std::time::Duration::from_secs(15)).await;
                    if let Err(e) = provider.keys(None).await {
                        eprintln!("Logto key refresh failed: {e:#}");
                    }
                }
            });
        }
        Ok(())
    }
    pub(crate) fn fixed_login(&self) -> bool {
        matches!(self.verification, Verification::OwnerKey(_))
    }
    pub fn test_token(&self, sub: &str) -> Result<String> {
        self.local_token(sub, SCOPE)
    }
    pub(crate) fn local_token(&self, sub: &str, scope: &str) -> Result<String> {
        let Verification::Local(key) = &self.verification else {
            anyhow::bail!("only local mode can sign test tokens")
        };
        let exp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() + 900;
        Ok(encode(
            &Header::default(),
            &json!({"iss":self.issuer,"sub":sub,"aud":self.resource(),"scope":scope,"exp":exp}),
            &EncodingKey::from_secret(key)?,
        )?)
    }
    pub(crate) fn resource(&self) -> String {
        format!("{}/mcp", self.origin)
    }
    pub(super) async fn subject(&self, token: &str) -> Result<String> {
        Ok(self.identity(token).await?.0)
    }
    pub(crate) async fn identity(&self, token: &str) -> Result<(String, bool)> {
        let (alg, key) = match &self.verification {
            Verification::Local(bytes) => (Algorithm::HS256, DecodingKey::from_secret(bytes)?),
            Verification::OwnerKey(key) => {
                use subtle::ConstantTimeEq;
                ensure!(
                    bool::from(key.as_slice().ct_eq(token.as_bytes())),
                    "invalid login key"
                );
                return Ok(("owner".to_owned(), true));
            }
            Verification::Jwks(_) | Verification::Remote(..) => {
                let header = decode_header(token)?;
                ensure!(
                    matches!(
                        header.alg,
                        Algorithm::RS256 | Algorithm::ES256 | Algorithm::ES384
                    ),
                    "unexpected algorithm"
                );
                let kid = header
                    .kid
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .context("missing kid")?;
                let set: Arc<JwkSet> = match &self.verification {
                    Verification::Jwks(path) => {
                        Arc::new(serde_json::from_slice(&tokio::fs::read(path).await?)?)
                    }
                    Verification::Remote(provider, _) => provider.keys(Some(kid)).await?,
                    _ => unreachable!(),
                };
                let key = set.find(kid).context("unknown key")?;
                ensure!(
                    key.common
                        .key_algorithm
                        .is_none_or(|alg| alg == header.alg.into())
                        && matches!(
                            key.common.public_key_use,
                            None | Some(PublicKeyUse::Signature)
                        )
                        && key
                            .common
                            .key_operations
                            .as_ref()
                            .is_none_or(|ops| ops.contains(&KeyOperations::Verify)),
                    "key is not valid for this signature"
                );
                (header.alg, DecodingKey::from_jwk(key)?)
            }
        };
        let mut check = Validation::new(alg);
        check.leeway = 0;
        check.validate_nbf = true;
        check.set_audience(&[self.resource()]);
        check.set_issuer(&[&self.issuer]);
        check.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
        let claims = decode::<Claims>(token, &key, &check)?.claims;
        ensure!(
            !claims.sub.is_empty() && claims.scope.split_ascii_whitespace().any(|s| s == SCOPE),
            "invalid claims"
        );
        Ok((
            claims.sub,
            claims
                .scope
                .split_ascii_whitespace()
                .any(|s| s == "knowledge:write"),
        ))
    }
    // A single issuer per probe. Reload the file on each request so a valid token
    // never carries an obsolete grant, even after a policy change.
    pub(super) async fn access(&self, subject: String) -> Result<Option<Access>> {
        let mut policy: Policy = serde_json::from_slice(&tokio::fs::read(&self.policy).await?)?;
        Ok(policy
            .users
            .remove(&subject)
            .filter(|g| !g.disabled)
            .map(|grant| Access {
                subject,
                grant,
                versions: policy.versions,
            }))
    }
}

#[cfg(test)]
mod owner_key_tests {
    use super::*;

    #[test]
    fn personal_logto_allows_http_only_on_canonical_loopback_origins() {
        let load = |origin: &str, issuer: &str| {
            Config::configured(true, |name| {
                Some(
                    match name {
                        "SHIORIUM_ORIGIN" => origin,
                        "SHIORIUM_ISSUER" => issuer,
                        "SHIORIUM_WEB_CLIENT_ID" => "spa",
                        "SHIORIUM_LOGTO_OWNER_ID" => "owner",
                        _ => return None,
                    }
                    .to_owned(),
                )
            })
        };
        let issuer = "https://auth.example.org/oidc";
        for origin in [
            "http://127.0.0.1:8787",
            "http://127.1.2.3",
            "http://[::1]:8787",
            "http://localhost:8787",
            "https://wiki.example.org",
        ] {
            let cfg = load(origin, issuer).unwrap();
            assert_eq!(cfg.resource(), format!("{origin}/mcp"));
            assert_eq!(cfg.logto_owner(), Some("owner"));
            assert!(!cfg.fixed_login());
        }
        for origin in [
            "http://wiki.example.org",
            "http://localhost.example.org",
            "http://127.0.0.1.example.org",
            "http://192.168.1.10:8787",
            "http://0.0.0.0:8787",
            "http://[::]:8787",
            "http://[fd00::1]",
            "ftp://localhost",
            "http://127.1",
            "http://user@localhost",
            "http://localhost/",
            "http://localhost/path",
            "http://localhost?query",
            "http://localhost#fragment",
        ] {
            assert!(load(origin, issuer).is_err(), "{origin}");
        }
        assert!(load("http://localhost", "http://127.0.0.1/oidc").is_err());
    }

    #[tokio::test]
    async fn personal_auto_detects_logto_and_never_downgrades() {
        let key = "x".repeat(48);
        let mut vars = HashMap::from([("SHIORIUM_LOGIN_KEY", key.as_str())]);
        let load = |v: &HashMap<&str, &str>| {
            Config::configured(true, |name| v.get(name).map(|s| s.to_string()))
        };
        assert!(load(&vars).unwrap().fixed_login());
        vars.insert("SHIORIUM_MODE", "local");
        vars.insert("SHIORIUM_ISSUER", "https://auth.example.org/oidc");
        assert!(load(&vars).is_err());
        vars.insert("SHIORIUM_ORIGIN", "https://wiki.example.org");
        vars.insert("SHIORIUM_WEB_CLIENT_ID", "spa");
        assert!(load(&vars).is_err());
        vars.insert("SHIORIUM_LOGTO_OWNER_ID", "user123");
        let cfg = load(&vars).unwrap();
        assert!(!cfg.fixed_login());
        assert_eq!(cfg.logto_owner(), Some("user123"));
        assert!(cfg.identity(&key).await.is_err());
        vars.remove("SHIORIUM_LOGIN_KEY");
        assert!(load(&vars).is_ok());
        vars.insert("SHIORIUM_ISSUER", "http://auth.example.org/oidc");
        assert!(load(&vars).is_err());
    }

    #[tokio::test]
    async fn fixed_login_is_local_and_excludes_signed_tokens() {
        let bind = "127.0.0.1:8787".parse().unwrap();
        let key = "a".repeat(64);
        assert!(Config::owner_key(bind, "short".into()).is_err());
        assert!(Config::owner_key("0.0.0.0:8787".parse().unwrap(), key.clone()).is_err());
        let cfg = Config::owner_key(bind, key.clone()).unwrap();
        assert_eq!(cfg.identity(&key).await.unwrap(), ("owner".into(), true));
        assert!(cfg.identity(&"b".repeat(64)).await.is_err());
        let jwt = Config::local(bind, PathBuf::new(), key.into_bytes()).unwrap();
        assert!(
            cfg.identity(&jwt.test_token("owner").unwrap())
                .await
                .is_err()
        );
    }
}
