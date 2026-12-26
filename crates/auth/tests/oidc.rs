//! `oidc::Verifier` against a mock OIDC provider (wiremock: discovery, JWKS, userinfo).
//! Keys in tests/fixtures are throwaway, test-only RSA keys (never used outside these tests).

use std::time::{SystemTime, UNIX_EPOCH};

use commercerack_auth::oidc::{OidcConfig, Verifier};
use commercerack_core::Error;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use serde_json::{Value, json};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const IDP_KEY: &str = include_str!("fixtures/test-only-idp-key.pem");
const OTHER_KEY: &str = include_str!("fixtures/test-only-other-key.pem");
const JWKS: &str = include_str!("fixtures/jwks.json");
const JWKS_ROTATED: &str = include_str!("fixtures/jwks-rotated.json");
const AUD: &str = "project-123";

fn now() -> i64 {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_secs(),
    )
    .expect("i64")
}

fn sign(pem: &str, kid: &str, claims: &Value) -> String {
    let mut h = Header::new(Algorithm::RS256);
    h.kid = Some(kid.into());
    encode(
        &h,
        claims,
        &EncodingKey::from_rsa_pem(pem.as_bytes()).expect("pem"),
    )
    .expect("sign")
}

struct Idp {
    server: MockServer,
}

impl Idp {
    async fn start(jwks: &str) -> Self {
        let idp = Self {
            server: MockServer::start().await,
        };
        idp.jwks(jwks).await;
        idp
    }

    async fn jwks(&self, body: &str) {
        self.server.reset().await;
        let iss = self.iss();
        Mock::given(method("GET"))
            .and(path("/.well-known/openid-configuration"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "issuer": iss,
                "jwks_uri": format!("{iss}/oauth/v2/keys"),
                "userinfo_endpoint": format!("{iss}/oidc/v1/userinfo"),
            })))
            .mount(&self.server)
            .await;
        Mock::given(method("GET"))
            .and(path("/oauth/v2/keys"))
            .respond_with(
                ResponseTemplate::new(200).set_body_raw(body.to_owned(), "application/json"),
            )
            .mount(&self.server)
            .await;
    }

    /// Like `jwks`, but the key set answers after `delay` (a slow IdP).
    async fn jwks_slow(&self, body: &str, delay: std::time::Duration) {
        let iss = self.iss();
        Mock::given(method("GET"))
            .and(path("/.well-known/openid-configuration"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "issuer": iss,
                "jwks_uri": format!("{iss}/oauth/v2/keys"),
                "userinfo_endpoint": format!("{iss}/oidc/v1/userinfo"),
            })))
            .mount(&self.server)
            .await;
        Mock::given(method("GET"))
            .and(path("/oauth/v2/keys"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_raw(body.to_owned(), "application/json")
                    .set_delay(delay),
            )
            .mount(&self.server)
            .await;
    }

    fn iss(&self) -> String {
        self.server.uri()
    }

    fn claims(&self, sub: &str) -> Value {
        json!({"iss": self.iss(), "sub": sub, "aud": [AUD, "client-web"], "exp": now() + 300, "iat": now()})
    }

    fn verifier(&self) -> Verifier {
        Verifier::new(OidcConfig {
            issuer: self.iss(),
            audiences: vec![AUD.into()],
        })
        .expect("verifier")
    }
}

#[tokio::test]
async fn token_with_email_claims_needs_no_userinfo() {
    let idp = Idp::start(JWKS).await;
    let mut c = idp.claims("u1");
    c["email"] = json!("Dog@App4.dog");
    c["email_verified"] = json!(true);
    c["given_name"] = json!("Rex");
    let id = idp
        .verifier()
        .verify(&sign(IDP_KEY, "k1", &c))
        .await
        .expect("verify");
    assert_eq!(id.subject, "u1");
    assert_eq!(id.issuer, idp.iss());
    assert_eq!(id.email.as_deref(), Some("Dog@App4.dog"));
    assert!(id.email_verified);
    assert_eq!(id.given_name, "Rex");
}

#[tokio::test]
async fn profile_from_userinfo_when_token_has_none() {
    let idp = Idp::start(JWKS).await;
    let t = sign(IDP_KEY, "k1", &idp.claims("u2"));
    Mock::given(method("GET"))
        .and(path("/oidc/v1/userinfo"))
        .and(header("authorization", format!("Bearer {t}").as_str()))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"sub": "u2", "email": "a@b.co", "email_verified": "true", "family_name": "Doe"}),
        ))
        .expect(1)
        .mount(&idp.server)
        .await;
    let id = idp.verifier().verify(&t).await.expect("verify");
    assert_eq!(id.email.as_deref(), Some("a@b.co"));
    assert!(id.email_verified, "string \"true\" accepted");
    assert_eq!(id.family_name, "Doe");
}

#[tokio::test]
async fn userinfo_sub_mismatch_rejected() {
    let idp = Idp::start(JWKS).await;
    Mock::given(method("GET"))
        .and(path("/oidc/v1/userinfo"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"sub": "someone-else", "email": "x@y.z", "email_verified": true}),
        ))
        .mount(&idp.server)
        .await;
    let r = idp
        .verifier()
        .verify(&sign(IDP_KEY, "k1", &idp.claims("u3")))
        .await;
    assert!(matches!(r, Err(Error::Unauthorized)), "{r:?}");
}

#[tokio::test]
async fn revoked_at_idp_rejected() {
    let idp = Idp::start(JWKS).await;
    Mock::given(method("GET"))
        .and(path("/oidc/v1/userinfo"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&idp.server)
        .await;
    let r = idp
        .verifier()
        .verify(&sign(IDP_KEY, "k1", &idp.claims("u4")))
        .await;
    assert!(matches!(r, Err(Error::Unauthorized)), "{r:?}");
}

/// Review round 4 F5: a validly signed token whose user cannot be linked (unverified email) used as the
/// storefront bearer re-ran userinfo on every request. Userinfo answers are cached briefly: per subject
/// (any token of that user) and, for a 401, per token.
#[tokio::test]
async fn userinfo_answers_are_cached_briefly() {
    let idp = Idp::start(JWKS).await;
    let tok = |sub: &str, n: i64| {
        let mut c = idp.claims(sub);
        c["jti"] = json!(n);
        sign(IDP_KEY, "k1", &c)
    };
    let refused = tok("u8", 0);
    Mock::given(method("GET"))
        .and(path("/oidc/v1/userinfo"))
        .and(header(
            "authorization",
            format!("Bearer {refused}").as_str(),
        ))
        .respond_with(ResponseTemplate::new(401))
        .with_priority(1)
        .mount(&idp.server)
        .await;
    Mock::given(method("GET"))
        .and(path("/oidc/v1/userinfo"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"sub": "u7", "email": "u@n.v", "email_verified": false})),
        )
        .mount(&idp.server)
        .await;
    let calls = async || {
        idp.server
            .received_requests()
            .await
            .expect("recorded")
            .iter()
            .filter(|r| r.url.path() == "/oidc/v1/userinfo")
            .count()
    };
    let v = idp.verifier();
    for n in 0..3 {
        let id = v.verify(&tok("u7", n)).await.expect("verify");
        assert!(!id.email_verified);
    }
    assert_eq!(calls().await, 1, "one userinfo call per subject per TTL");
    for _ in 0..3 {
        assert!(matches!(v.verify(&refused).await, Err(Error::Unauthorized)));
    }
    assert_eq!(calls().await, 2, "a refused token is not re-asked");

    // TTL zero: every verify asks again
    let uncached = idp.verifier().with_userinfo_ttl(std::time::Duration::ZERO);
    uncached.verify(&tok("u7", 10)).await.expect("verify");
    uncached.verify(&tok("u7", 11)).await.expect("verify");
    assert_eq!(calls().await, 4);
}

#[tokio::test]
async fn bad_tokens_rejected() {
    let idp = Idp::start(JWKS).await;
    let v = idp.verifier();
    let mut cases: Vec<(&str, String)> = vec![];
    let mut c = idp.claims("u");
    c["aud"] = json!("other-project");
    cases.push(("wrong aud", sign(IDP_KEY, "k1", &c)));
    let mut c = idp.claims("u");
    c["iss"] = json!("https://evil.example");
    cases.push(("wrong iss", sign(IDP_KEY, "k1", &c)));
    let mut c = idp.claims("u");
    c["exp"] = json!(now() - 3600);
    cases.push(("expired", sign(IDP_KEY, "k1", &c)));
    let mut c = idp.claims("u");
    c["nbf"] = json!(now() + 3600);
    cases.push(("not yet valid", sign(IDP_KEY, "k1", &c)));
    cases.push((
        "forged with other key, known kid",
        sign(OTHER_KEY, "k1", &idp.claims("u")),
    ));
    cases.push(("unknown kid", sign(OTHER_KEY, "k9", &idp.claims("u"))));
    let hs = encode(
        &Header::new(Algorithm::HS256),
        &idp.claims("u"),
        &EncodingKey::from_secret(b"k").expect("hs key"),
    )
    .expect("hs");
    cases.push(("HS256", hs));
    cases.push(("garbage", "not.a.jwt".into()));
    cases.push(("opaque crk token", "crk_abc".into()));
    for (name, t) in cases {
        let r = v.verify(&t).await;
        assert!(matches!(r, Err(Error::Unauthorized)), "{name}: {r:?}");
    }
}

#[tokio::test]
async fn key_rotation_refetches_jwks() {
    let idp = Idp::start(JWKS).await;
    let mut c = idp.claims("u5");
    c["email"] = json!("r@o.t");
    let (k1, k2) = (sign(IDP_KEY, "k1", &c), sign(OTHER_KEY, "k2", &c));

    // default: an unknown kid right after a fetch is refused without refetching (no refetch storms)
    let throttled = idp.verifier();
    throttled.verify(&k1).await.expect("k1");
    idp.jwks(JWKS_ROTATED).await;
    assert!(matches!(
        throttled.verify(&k2).await,
        Err(Error::Unauthorized)
    ));

    // past the refresh window: the unknown kid triggers one refetch and the rotated key verifies
    idp.jwks(JWKS).await;
    let v = idp
        .verifier()
        .with_jwks_min_refresh(std::time::Duration::ZERO);
    v.verify(&k1).await.expect("k1 before rotation");
    idp.jwks(JWKS_ROTATED).await;
    v.verify(&k2).await.expect("k2 after rotation");
}

/// Review issue 5 (owner, 2026-12-26): a slow JWKS refetch (unknown kid) must not stall requests whose key
/// is already cached; the fetch runs outside the key-set lock.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn slow_jwks_refetch_does_not_block_cached_keys() {
    use std::time::{Duration, Instant};
    let idp = Idp::start(JWKS).await;
    let mut c = idp.claims("u7");
    c["email"] = json!("r@o.t");
    let (k1, k2) = (sign(IDP_KEY, "k1", &c), sign(OTHER_KEY, "k2", &c));
    let v = idp.verifier().with_jwks_min_refresh(Duration::ZERO);
    v.verify(&k1).await.expect("k1 warms the cache");
    idp.server.reset().await;
    idp.jwks_slow(JWKS_ROTATED, Duration::from_secs(3)).await;
    let rotate = v.verify(&k2);
    let cached = async {
        tokio::time::sleep(Duration::from_millis(300)).await; // the k2 refetch is in flight
        let t = Instant::now();
        v.verify(&k1).await.expect("k1 while refetching");
        t.elapsed()
    };
    let (rotated, waited) = tokio::join!(rotate, cached);
    rotated.expect("k2 after the slow refetch");
    assert!(
        waited < Duration::from_secs(1),
        "cached key waited {waited:?} for the refetch"
    );
}

/// Review round 4 F3: the key set expires. A key the IdP removed from its JWKS (compromise response, key
/// roll) is no longer trusted once the cached set is older than the max age, without a restart; a fresh
/// set is used as is, and an IdP outage past the max age fails closed (503-ish `Internal`).
#[tokio::test]
async fn removed_jwks_key_is_dropped_after_max_age() {
    use std::time::Duration;
    let idp = Idp::start(JWKS_ROTATED).await; // k1 + k2
    let mut c = idp.claims("u6");
    c["email"] = json!("r@o.t");
    let (k1, k2) = (sign(IDP_KEY, "k1", &c), sign(OTHER_KEY, "k2", &c));
    let only_k2 = {
        let mut set: Value = serde_json::from_str(JWKS_ROTATED).expect("jwks");
        set["keys"]
            .as_array_mut()
            .expect("keys")
            .retain(|k| k["kid"] == "k2");
        set.to_string()
    };

    // within the max age the cached set is used as is (no refetch per token)
    let cached = idp.verifier();
    cached.verify(&k1).await.expect("k1");
    idp.jwks(&only_k2).await;
    cached
        .verify(&k1)
        .await
        .expect("k1 still cached (default max age)");

    // past the max age: refetched, k1 is gone, k2 verifies
    idp.jwks(JWKS_ROTATED).await;
    let v = idp
        .verifier()
        .with_jwks_min_refresh(Duration::ZERO)
        .with_jwks_max_age(Duration::ZERO);
    v.verify(&k1).await.expect("k1 before removal");
    idp.jwks(&only_k2).await;
    assert!(
        matches!(v.verify(&k1).await, Err(Error::Unauthorized)),
        "removed key no longer trusted"
    );
    v.verify(&k2).await.expect("k2");

    // IdP down past the max age: fail closed, not on the stale set
    idp.server.reset().await;
    assert!(matches!(v.verify(&k2).await, Err(Error::Internal(_))));
}

#[tokio::test]
async fn discovery_issuer_mismatch_is_config_error() {
    let idp = Idp::start(JWKS).await;
    let v = Verifier::new(OidcConfig {
        issuer: format!("{}/", idp.iss()), // trailing slash ≠ advertised issuer
        audiences: vec![AUD.into()],
    })
    .expect("verifier");
    let r = v.verify(&sign(IDP_KEY, "k1", &idp.claims("u"))).await;
    assert!(matches!(r, Err(Error::Internal(_))), "{r:?}");
}

#[tokio::test]
async fn idp_down_is_internal_not_unauthorized() {
    let v = Verifier::new(OidcConfig {
        issuer: "http://127.0.0.1:9".into(),
        audiences: vec![AUD.into()],
    })
    .expect("verifier");
    let c = json!({"iss": "http://127.0.0.1:9", "sub": "u", "aud": AUD, "exp": now() + 60});
    let r = v.verify(&sign(IDP_KEY, "k1", &c)).await;
    assert!(matches!(r, Err(Error::Internal(_))), "{r:?}");
}

#[tokio::test]
async fn token_without_kid_only_with_a_single_key() {
    let no_kid = |idp: &Idp| {
        let mut c = idp.claims("u6");
        c["email"] = json!("n@k.id");
        encode(
            &Header::new(Algorithm::RS256),
            &c,
            &EncodingKey::from_rsa_pem(IDP_KEY.as_bytes()).expect("pem"),
        )
        .expect("sign")
    };
    let one = Idp::start(JWKS).await;
    one.verifier()
        .verify(&no_kid(&one))
        .await
        .expect("single key: unambiguous");
    // two keys: which one is meant is ambiguous → reject rather than guess
    let two = Idp::start(JWKS_ROTATED).await;
    let r = two.verifier().verify(&no_kid(&two)).await;
    assert!(matches!(r, Err(Error::Unauthorized)), "{r:?}");
}
