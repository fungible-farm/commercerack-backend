//! OIDC resource-server side: verify an access token issued by an external IdP (Zitadel) and turn it
//! into an [`Identity`]. The backend is NOT the OIDC client: web (auth code + PKCE) and Godot (device
//! grant) log in at the IdP themselves and present the access token to `POST /storefront/api/v1/auth/oidc`,
//! which exchanges it for a normal `crk_` session (docs/zitadel-sso.md).
//!
//! Checks (jsonwebtoken): signature against the IdP JWKS (asymmetric algs only), `iss`, `aud` ∩ configured
//! audiences, `exp`, `nbf`. Profile claims come from the token if present, else from the userinfo endpoint
//! (Zitadel JWT access tokens carry no email by default); the userinfo `sub` must match the token `sub`.
//!
//! 🤓 Zitadel apps must use "Access Token Type: JWT"; opaque tokens fail here by design, because an
//! opaque token cannot be audience-checked locally and userinfo alone accepts tokens minted for ANY
//! client of the instance (confused deputy).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use commercerack_core::Error;
use jsonwebtoken::jwk::{Jwk, JwkSet};
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header};
use serde::Deserialize;
use tokio::sync::{Mutex, OnceCell, RwLock};

/// Minimum gap between JWKS refetches triggered by an unknown `kid` (stops token-spray refetch storms).
const JWKS_MIN_REFRESH: Duration = Duration::from_secs(30);
/// Max age of the cached key set (review round 4 F3): after it the set is refetched and replaced, so a key
/// the IdP removed stops verifying within this time, without a restart.
const JWKS_MAX_AGE: Duration = Duration::from_hours(1);
/// How long a userinfo answer is reused (review round 4 F5): a profile per subject, a 401 per token. Bounds
/// IdP calls from a signed-but-unlinkable token used as the storefront bearer to one per user per TTL.
const USERINFO_TTL: Duration = Duration::from_mins(1);
/// Entries kept at most; when full, expired ones are dropped, then everything.
const USERINFO_CACHE_MAX: usize = 10_000;
const HTTP_TIMEOUT: Duration = Duration::from_secs(10);
/// Asymmetric only: an HS* token would let anyone holding a JWK "secret" forge identities.
const ALLOWED: [Algorithm; 7] = [
    Algorithm::RS256,
    Algorithm::RS384,
    Algorithm::RS512,
    Algorithm::PS256,
    Algorithm::ES256,
    Algorithm::ES384,
    Algorithm::EdDSA,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OidcConfig {
    /// Exact `iss` value, e.g. `https://auth.app4.dog` (no trailing slash unless the IdP uses one).
    pub issuer: String,
    /// Accepted `aud` values (Zitadel: the project id and/or client ids). Must be non-empty.
    pub audiences: Vec<String>,
}

impl OidcConfig {
    /// From `CRK_OIDC_ISSUER` / `CRK_OIDC_AUDIENCES` (comma-separated). Empty issuer → disabled (`None`).
    pub fn from_parts(issuer: &str, audiences: &str) -> Result<Option<Self>, Error> {
        let issuer = issuer.trim();
        if issuer.is_empty() {
            return Ok(None);
        }
        let audiences: Vec<String> = audiences
            .split(',')
            .map(str::trim)
            .filter(|a| !a.is_empty())
            .map(String::from)
            .collect();
        if audiences.is_empty() {
            return Err(Error::invalid(
                "CRK_OIDC_AUDIENCES is required when CRK_OIDC_ISSUER is set",
            ));
        }
        Ok(Some(Self {
            issuer: issuer.to_owned(),
            audiences,
        }))
    }
}

/// A verified IdP user. `(issuer, subject)` is the stable key; email is only trusted when verified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub issuer: String,
    pub subject: String,
    pub email: Option<String>,
    pub email_verified: bool,
    pub given_name: String,
    pub family_name: String,
    /// Token `iat` (unix seconds): compared with revocations (crate::revoke).
    pub issued_at: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct Discovery {
    issuer: String,
    jwks_uri: String,
    userinfo_endpoint: Option<String>,
}

/// Claims read from the access token (the standard ones are validated by jsonwebtoken).
#[derive(Debug, Deserialize)]
struct Claims {
    sub: String,
    #[serde(default)]
    iat: Option<i64>,
    #[serde(flatten)]
    profile: Profile,
}

#[derive(Debug, Default, Clone, Deserialize)]
struct Profile {
    email: Option<String>,
    #[serde(default, deserialize_with = "lenient_bool")]
    email_verified: bool,
    #[serde(default)]
    given_name: String,
    #[serde(default)]
    family_name: String,
}

#[derive(Debug, Deserialize)]
struct UserInfo {
    sub: String,
    #[serde(flatten)]
    profile: Profile,
}

/// Some IdPs send `"email_verified": "true"`.
fn lenient_bool<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::Bool(b) => b,
        serde_json::Value::String(s) => s.eq_ignore_ascii_case("true"),
        _ => false,
    })
}

/// A cached userinfo answer.
#[derive(Debug, Clone)]
enum Learned {
    Profile(Profile),
    /// The IdP answered 401 for this token.
    Refused,
}

struct Keys {
    set: JwkSet,
    /// Last successful fetch.
    fetched: Option<Instant>,
    /// Last fetch attempt (successful or not): the refetch throttle.
    attempted: Option<Instant>,
}

/// Verifies IdP access tokens. Discovery is lazy (startup never depends on the IdP). The JWKS is cached
/// for at most [`JWKS_MAX_AGE`] (then refetched and replaced: removed keys are dropped; IdP unreachable
/// then = `Internal`, fail closed) and refetched early on an unknown `kid` (key rotation); fetches are at
/// most every [`JWKS_MIN_REFRESH`].
pub struct Verifier {
    cfg: OidcConfig,
    http: reqwest::Client,
    meta: OnceCell<Discovery>,
    keys: RwLock<Keys>,
    /// Single-flight JWKS fetch; held across the HTTP call instead of `keys`, so cached keys keep verifying.
    fetching: Mutex<()>,
    min_refresh: Duration,
    max_age: Duration,
    /// `"sub:<sub>"` → profile, `"tok:<sha256>"` → refused, with the time it was learned.
    userinfo_cache: std::sync::Mutex<HashMap<String, (Instant, Learned)>>,
    userinfo_ttl: Duration,
}

/// The JWK for `kid`; without a `kid` only an unambiguous single-key set.
fn pick(set: &JwkSet, kid: Option<&str>) -> Option<Jwk> {
    match kid {
        Some(k) => set.find(k).cloned(),
        None if set.keys.len() == 1 => set.keys.first().cloned(),
        None => None,
    }
}

fn upstream(e: impl std::fmt::Display) -> Error {
    tracing::warn!(error = %e, "oidc provider request failed");
    Error::Internal("identity provider unavailable".into())
}

impl Verifier {
    pub fn new(cfg: OidcConfig) -> Result<Self, Error> {
        // reqwest is built with `rustls-no-provider`; sqlx already uses ring, so pin ring process-wide.
        // Err = a provider is already installed, which is fine. 🤓 deprecated since rustls 0.23.48 (no PQ kx);
        // switching to aws-lc-rs must be workspace-wide (mixing providers panics), so not here.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let http = reqwest::Client::builder()
            .timeout(HTTP_TIMEOUT)
            .build()
            .map_err(|e| Error::Internal(format!("oidc http client: {e}")))?;
        Ok(Self {
            cfg,
            http,
            meta: OnceCell::new(),
            keys: RwLock::new(Keys {
                set: JwkSet { keys: vec![] },
                fetched: None,
                attempted: None,
            }),
            fetching: Mutex::new(()),
            min_refresh: JWKS_MIN_REFRESH,
            max_age: JWKS_MAX_AGE,
            userinfo_cache: std::sync::Mutex::default(),
            userinfo_ttl: USERINFO_TTL,
        })
    }

    /// Override how long userinfo answers are reused (tests; default 60s).
    #[must_use]
    pub fn with_userinfo_ttl(mut self, d: Duration) -> Self {
        self.userinfo_ttl = d;
        self
    }

    /// Override the key-set max age (tests; default 1h).
    #[must_use]
    pub fn with_jwks_max_age(mut self, d: Duration) -> Self {
        self.max_age = d;
        self
    }

    /// Override the unknown-`kid` refetch throttle (tests; default 30s).
    #[must_use]
    pub fn with_jwks_min_refresh(mut self, d: Duration) -> Self {
        self.min_refresh = d;
        self
    }

    #[must_use]
    pub fn config(&self) -> &OidcConfig {
        &self.cfg
    }

    async fn meta(&self) -> Result<&Discovery, Error> {
        self.meta
            .get_or_try_init(|| async {
                let url = format!(
                    "{}/.well-known/openid-configuration",
                    self.cfg.issuer.trim_end_matches('/')
                );
                let d: Discovery = self
                    .http
                    .get(url)
                    .send()
                    .await
                    .and_then(reqwest::Response::error_for_status)
                    .map_err(upstream)?
                    .json()
                    .await
                    .map_err(upstream)?;
                // OIDC Discovery §4.3: the document's issuer MUST equal the configured one.
                if d.issuer != self.cfg.issuer {
                    return Err(Error::Internal(format!(
                        "oidc discovery issuer mismatch: {} != {}",
                        d.issuer, self.cfg.issuer
                    )));
                }
                Ok(d)
            })
            .await
    }

    /// The cached set may be used: fetched within the max age (never shorter than the refetch throttle).
    fn is_fresh(&self, keys: &Keys) -> bool {
        keys.fetched
            .is_some_and(|t| t.elapsed() < self.max_age.max(self.min_refresh))
    }

    /// Refetch throttle; checked before and again under the write lock (a concurrent miss may have
    /// just refetched).
    fn recently_attempted(&self, keys: &Keys) -> bool {
        keys.attempted
            .is_some_and(|t| t.elapsed() < self.min_refresh)
    }

    /// Without fetching: the key, `Err` when the answer is final, `Ok(None)` when a fetch is due.
    fn cached(&self, keys: &Keys, kid: Option<&str>) -> Result<Option<Jwk>, Error> {
        let fresh = self.is_fresh(keys);
        if fresh && let Some(k) = pick(&keys.set, kid) {
            return Ok(Some(k));
        }
        if self.recently_attempted(keys) {
            // fresh set without this kid: unknown key; stale set after a failed fetch: IdP down
            return Err(if fresh {
                Error::Unauthorized
            } else {
                Error::Internal("identity provider unavailable".into())
            });
        }
        Ok(None)
    }

    async fn key(&self, kid: Option<&str>) -> Result<Jwk, Error> {
        if let Some(k) = self.cached(&*self.keys.read().await, kid)? {
            return Ok(k);
        }
        // one fetch at a time; `keys` is only locked briefly, so cached keys keep verifying meanwhile
        let _fetch = self.fetching.lock().await;
        let attempted = {
            let mut keys = self.keys.write().await;
            // another task may have refreshed while we waited
            if let Some(k) = self.cached(&keys, kid)? {
                return Ok(k);
            }
            let now = Instant::now();
            keys.attempted = Some(now);
            now
        };
        let uri = &self.meta().await?.jwks_uri;
        let set: JwkSet = self
            .http
            .get(uri)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(upstream)?
            .json()
            .await
            .map_err(upstream)?;
        let mut keys = self.keys.write().await;
        // replaced, not merged: keys absent from the latest set are no longer trusted
        keys.set = set;
        keys.fetched = Some(attempted);
        pick(&keys.set, kid).ok_or(Error::Unauthorized)
    }

    /// Verify `token` and resolve the user's profile. Any token defect → `Unauthorized`;
    /// IdP unreachable → `Internal`.
    /// Signature (JWKS), `iss`, `aud`, `exp`, `nbf`, `sub` checked; returns the token's claims as `T`.
    /// Any token defect → `Unauthorized`; IdP unreachable → `Internal`.
    pub async fn verify_claims<T: serde::de::DeserializeOwned>(
        &self,
        token: &str,
    ) -> Result<T, Error> {
        let header = decode_header(token).map_err(|_| Error::Unauthorized)?;
        if !ALLOWED.contains(&header.alg) {
            return Err(Error::Unauthorized);
        }
        let jwk = self.key(header.kid.as_deref()).await?;
        let key = DecodingKey::from_jwk(&jwk).map_err(|_| Error::Unauthorized)?;
        let mut v = Validation::new(header.alg);
        v.set_issuer(&[&self.cfg.issuer]);
        v.set_audience(&self.cfg.audiences);
        v.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
        v.validate_nbf = true;
        v.leeway = 30;
        Ok(decode::<T>(token, &key, &v)
            .map_err(|e| {
                tracing::debug!(error = %e, "oidc token rejected");
                Error::Unauthorized
            })?
            .claims)
    }

    /// Verify `token` and resolve the user's profile (token claims, else userinfo).
    pub async fn verify(&self, token: &str) -> Result<Identity, Error> {
        let claims: Claims = self.verify_claims(token).await?;
        let profile = if claims.profile.email.is_some() {
            claims.profile
        } else {
            self.userinfo(token, &claims.sub).await?
        };
        Ok(Identity {
            issuer: self.cfg.issuer.clone(),
            subject: claims.sub,
            email: profile
                .email
                .map(|e| e.trim().to_owned())
                .filter(|e| !e.is_empty()),
            email_verified: profile.email_verified,
            given_name: profile.given_name,
            family_name: profile.family_name,
            issued_at: claims.iat,
        })
    }

    fn cache_get(&self, key: &str) -> Option<Learned> {
        let cache = self.userinfo_cache.lock().ok()?;
        cache
            .get(key)
            .filter(|(at, _)| at.elapsed() < self.userinfo_ttl)
            .map(|(_, p)| p.clone())
    }

    fn cache_put(&self, key: String, v: Learned) {
        let Ok(mut cache) = self.userinfo_cache.lock() else {
            return;
        };
        if cache.len() >= USERINFO_CACHE_MAX {
            let ttl = self.userinfo_ttl;
            cache.retain(|_, (at, _)| at.elapsed() < ttl);
            if cache.len() >= USERINFO_CACHE_MAX {
                cache.clear();
            }
        }
        cache.insert(key, (Instant::now(), v));
    }

    /// Userinfo for a verified token (cached, [`USERINFO_TTL`]).
    async fn userinfo(&self, token: &str, sub: &str) -> Result<Profile, Error> {
        let by_sub = format!("sub:{sub}");
        let by_token = {
            use base64::Engine;
            let d = crate::token::digest(token);
            format!(
                "tok:{}",
                base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(d)
            )
        };
        if let Some(Learned::Refused) = self.cache_get(&by_token) {
            return Err(Error::Unauthorized);
        }
        if let Some(Learned::Profile(p)) = self.cache_get(&by_sub) {
            return Ok(p);
        }
        match self.fetch_userinfo(token, sub).await {
            Ok(p) => {
                self.cache_put(by_sub, Learned::Profile(p.clone()));
                Ok(p)
            }
            Err(Error::Unauthorized) => {
                self.cache_put(by_token, Learned::Refused);
                Err(Error::Unauthorized)
            }
            Err(e) => Err(e), // IdP unreachable: not cached
        }
    }

    async fn fetch_userinfo(&self, token: &str, sub: &str) -> Result<Profile, Error> {
        let Some(url) = self.meta().await?.userinfo_endpoint.as_deref() else {
            return Ok(Profile::default());
        };
        let r = self
            .http
            .get(url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(upstream)?;
        if r.status() == reqwest::StatusCode::UNAUTHORIZED {
            return Err(Error::Unauthorized); // revoked at the IdP
        }
        let u: UserInfo = r
            .error_for_status()
            .map_err(upstream)?
            .json()
            .await
            .map_err(upstream)?;
        // OIDC Core §5.3.2: userinfo sub MUST match, else the response must not be used.
        if u.sub != sub {
            return Err(Error::Unauthorized);
        }
        Ok(u.profile)
    }
}

/// `(issuer, audiences)`.
type CacheKey = (String, Vec<String>);

/// Per-shop OIDC issuers. Each shop uses its `shop_identity_providers` row, else the deployment default
/// (`CRK_OIDC_ISSUER`). A shop may only pick an issuer the operator allows (`CRK_OIDC_ISSUERS` + the
/// default): issuers are fetched server-side (discovery, JWKS, userinfo), so letting a shop owner name any
/// URL would be SSRF into the API's network.
pub struct Registry {
    default: Option<Arc<Verifier>>,
    allowed: Vec<String>,
    cache: std::sync::Mutex<HashMap<CacheKey, Arc<Verifier>>>,
}

impl Registry {
    /// `extra_issuers`: comma-separated, from `CRK_OIDC_ISSUERS`.
    #[must_use]
    pub fn new(default: Option<Verifier>, extra_issuers: &str) -> Self {
        let mut allowed: Vec<String> = extra_issuers
            .split(',')
            .map(str::trim)
            .filter(|i| !i.is_empty())
            .map(String::from)
            .collect();
        allowed.extend(default.as_ref().map(|v| v.config().issuer.clone()));
        Self {
            default: default.map(Arc::new),
            allowed,
            cache: std::sync::Mutex::default(),
        }
    }

    #[must_use]
    pub fn default_verifier(&self) -> Option<&Arc<Verifier>> {
        self.default.as_ref()
    }

    #[must_use]
    pub fn is_allowed(&self, issuer: &str) -> bool {
        self.allowed.iter().any(|a| a == issuer)
    }

    /// Verifier for `cfg` (shared per issuer + audiences: one JWKS cache each). Not allowed → `Invalid`.
    pub fn get(&self, cfg: OidcConfig) -> Result<Arc<Verifier>, Error> {
        if !self.is_allowed(&cfg.issuer) {
            return Err(Error::invalid(format!(
                "issuer {} is not in CRK_OIDC_ISSUERS",
                cfg.issuer
            )));
        }
        if cfg.audiences.is_empty() {
            return Err(Error::invalid("audiences required"));
        }
        if let Some(d) = self.default.as_ref().filter(|d| *d.config() == cfg) {
            return Ok(d.clone());
        }
        let mut cache = self
            .cache
            .lock()
            .map_err(|_| Error::Internal("oidc registry poisoned".into()))?;
        if let Some(v) = cache.get(&(cfg.issuer.clone(), cfg.audiences.clone())) {
            return Ok(v.clone());
        }
        let key = (cfg.issuer.clone(), cfg.audiences.clone());
        let v = Arc::new(Verifier::new(cfg)?);
        cache.insert(key, v.clone());
        Ok(v)
    }

    /// The verifier for this shop: its own provider, else the default; `None` = SSO off for the shop.
    pub async fn for_shop(
        &self,
        pool: &sqlx::PgPool,
        shop_id: commercerack_core::Id,
    ) -> Result<Option<Arc<Verifier>>, Error> {
        use commercerack_db::DbResultExt;
        let mut tx = commercerack_db::tenant_tx(pool, shop_id).await.db()?;
        let row: Option<(String, Vec<String>)> =
            sqlx::query_as("SELECT issuer, audiences FROM shop_identity_providers")
                .fetch_optional(&mut *tx)
                .await
                .db()?;
        tx.commit().await.db()?;
        match row {
            // an issuer the operator removed from the allowlist locks the shop's SSO, loudly
            Some((issuer, audiences)) => self
                .get(OidcConfig { issuer, audiences })
                .map(Some)
                .map_err(|e| {
                    tracing::error!(shop_id = %shop_id, error = %e, "shop identity provider not usable");
                    Error::Unauthorized
                }),
            None => Ok(self.default.clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{OidcConfig, Registry, Verifier};
    use std::sync::Arc;

    fn cfg(i: &str, a: &str) -> OidcConfig {
        OidcConfig {
            issuer: i.into(),
            audiences: vec![a.into()],
        }
    }

    #[test]
    fn registry_allowlist_and_cache() {
        let d = Verifier::new(cfg("https://a", "pa")).expect("v");
        let r = Registry::new(Some(d), " https://b , ");
        assert!(r.is_allowed("https://a") && r.is_allowed("https://b"));
        assert!(!r.is_allowed("https://c") && !r.is_allowed(""));
        assert!(r.get(cfg("https://c", "p")).is_err(), "not allowlisted");
        assert!(
            r.get(OidcConfig {
                issuer: "https://b".into(),
                audiences: vec![]
            })
            .is_err()
        );
        let d1 = r.get(cfg("https://a", "pa")).expect("default");
        assert!(
            Arc::ptr_eq(&d1, r.default_verifier().expect("d")),
            "default reused"
        );
        let b1 = r.get(cfg("https://b", "pb")).expect("b");
        assert!(
            Arc::ptr_eq(&b1, &r.get(cfg("https://b", "pb")).expect("b")),
            "cached"
        );
        assert!(
            !Arc::ptr_eq(&b1, &r.get(cfg("https://b", "other")).expect("b2")),
            "per audience"
        );
        assert!(!Arc::ptr_eq(
            &d1,
            &r.get(cfg("https://a", "other")).expect("a2")
        ));
        let none = Registry::new(None, "");
        assert!(none.default_verifier().is_none() && !none.is_allowed("https://a"));
    }

    #[test]
    fn config_parse() {
        assert_eq!(OidcConfig::from_parts("  ", "x").ok(), Some(None));
        assert!(OidcConfig::from_parts("https://idp", " , ").is_err());
        let c = OidcConfig::from_parts("https://idp", "p1, c2,")
            .ok()
            .flatten();
        assert_eq!(
            c.map(|c| c.audiences),
            Some(vec!["p1".to_owned(), "c2".to_owned()])
        );
    }

    /// Review round 4 F5: the userinfo cache is bounded; when full, expired answers go first, then all.
    #[test]
    fn userinfo_cache_expires_and_is_bounded() {
        use super::{Learned, USERINFO_CACHE_MAX, Verifier};
        use std::time::{Duration, Instant};
        let v = Verifier::new(OidcConfig {
            issuer: "https://idp.test".into(),
            audiences: vec!["a".into()],
        })
        .expect("verifier");
        let old = Instant::now()
            .checked_sub(Duration::from_secs(61))
            .expect("uptime");
        {
            let mut c = v.userinfo_cache.lock().expect("lock");
            for i in 0..USERINFO_CACHE_MAX - 1 {
                c.insert(format!("old{i}"), (old, Learned::Refused));
            }
        }
        v.cache_put("fresh".into(), Learned::Refused);
        assert!(v.cache_get("old0").is_none(), "expired after 60s");
        assert!(matches!(v.cache_get("fresh"), Some(Learned::Refused)));
        assert_eq!(
            v.userinfo_cache.lock().expect("lock").len(),
            USERINFO_CACHE_MAX
        );
        v.cache_put("new".into(), Learned::Refused);
        assert_eq!(
            v.userinfo_cache.lock().expect("lock").len(),
            2,
            "full: expired dropped first"
        );
        {
            let mut c = v.userinfo_cache.lock().expect("lock");
            for i in 0..USERINFO_CACHE_MAX - 2 {
                c.insert(format!("live{i}"), (Instant::now(), Learned::Refused));
            }
        }
        v.cache_put("last".into(), Learned::Refused);
        assert_eq!(
            v.userinfo_cache.lock().expect("lock").len(),
            1,
            "full of live answers: cleared"
        );
    }
}
