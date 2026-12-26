//! Per-shop customer SSO issuers: two mock IdPs (wiremock) + real Postgres.
//! Run: `just sso-test` (needs DATABASE_URL). Keys: crates/auth/tests/fixtures (throwaway, test-only).

use std::time::{SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use commercerack_api::bootstrap::{NewShop, create_shop};
use commercerack_api::{AppState, app};
use commercerack_auth::oidc::{OidcConfig, Verifier};
use commercerack_core::Currency;
use commercerack_core::config::Config;
use commercerack_db::MIGRATOR;
use http_body_util::BodyExt;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const IDP_KEY: &str = include_str!("../../auth/tests/fixtures/test-only-idp-key.pem");
const JWKS: &str = include_str!("../../auth/tests/fixtures/jwks.json");
const ME: &str = "/storefront/api/v1/customers/me";
const PW: &str = "owner-password-123";

async fn idp() -> MockServer {
    let s = MockServer::start().await;
    let iss = s.uri();
    Mock::given(method("GET"))
        .and(path("/.well-known/openid-configuration"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"issuer": iss, "jwks_uri": format!("{iss}/keys")})),
        )
        .mount(&s)
        .await;
    Mock::given(method("GET"))
        .and(path("/keys"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(JWKS, "application/json"))
        .mount(&s)
        .await;
    s
}

fn token(iss: &str, aud: &str, sub: &str) -> String {
    let now = i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_secs(),
    )
    .expect("i64");
    let mut h = Header::new(Algorithm::RS256);
    h.kid = Some("k1".into());
    let c = json!({"iss": iss, "sub": sub, "aud": [aud], "exp": now + 300, "iat": now - 1,
        "email": format!("{sub}@x.test"), "email_verified": true});
    encode(
        &h,
        &c,
        &EncodingKey::from_rsa_pem(IDP_KEY.as_bytes()).expect("pem"),
    )
    .expect("sign")
}

async fn call(
    app: &Router,
    m: &str,
    uri: &str,
    domain: Option<&str>,
    bearer: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut b = Request::builder().method(m).uri(uri);
    if let Some(d) = domain {
        b = b.header("x-shop-domain", d);
    }
    if let Some(t) = bearer {
        b = b.header("authorization", format!("Bearer {t}"));
    }
    let req = match body {
        Some(v) => b
            .header("content-type", "application/json")
            .body(Body::from(v.to_string())),
        None => b.body(Body::empty()),
    }
    .expect("req");
    let res = app.clone().oneshot(req).await.expect("res");
    let s = res.status();
    let bytes = res.into_body().collect().await.expect("body").to_bytes();
    (s, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn shops_choose_their_own_issuer(pool: PgPool) {
    for (h, d) in [("shop-a", "a.test"), ("shop-b", "b.test")] {
        create_shop(
            &pool,
            &NewShop {
                handle: h,
                name: h,
                currency: Currency::USD,
                domain: d,
                owner_email: "owner@x.test",
                owner_password: PW,
            },
        )
        .await
        .expect("shop");
    }
    let (a, b, rogue) = (idp().await, idp().await, idp().await);
    let cfg = Config {
        media_store: "memory:".into(),
        oidc_issuers: b.uri(), // operator allows B as an extra issuer; `rogue` is not allowed
        ..Config::default()
    };
    let default = Verifier::new(OidcConfig {
        issuer: a.uri(),
        audiences: vec!["pa".into()],
    })
    .expect("verifier");
    let app = app(AppState::new(pool, cfg)
        .expect("state")
        .with_oidc(Some(default)));

    // no provider row: every shop uses the default issuer A
    let (s, _) = call(
        &app,
        "GET",
        ME,
        Some("b.test"),
        Some(&token(&a.uri(), "pa", "u1")),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::OK);

    let (_, l) = call(
        &app,
        "POST",
        "/admin/api/v1/auth/login",
        None,
        None,
        Some(json!({"shop": "shop-b", "email": "owner@x.test", "password": PW})),
    )
    .await;
    let owner = l["token"].as_str().expect("owner").to_owned();
    let (_, k) = call(
        &app,
        "POST",
        "/admin/api/v1/api-keys",
        None,
        Some(&owner),
        Some(json!({"name": "ops", "role": "admin"})),
    )
    .await;
    let admin = k["token"].as_str().expect("admin key").to_owned();
    let idp_url = "/admin/api/v1/identity-provider";
    assert_eq!(
        call(&app, "GET", idp_url, None, Some(&owner), None).await.0,
        StatusCode::NOT_FOUND
    );

    // only the owner may switch, and only to an allowed issuer (no SSRF to arbitrary URLs)
    let to_b = json!({"issuer": b.uri(), "audiences": [" pb ", ""]});
    assert_eq!(
        call(&app, "PUT", idp_url, None, Some(&admin), Some(to_b.clone()))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    let (s, _) = call(
        &app,
        "PUT",
        idp_url,
        None,
        Some(&owner),
        Some(json!({"issuer": rogue.uri(), "audiences": ["pb"]})),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, _) = call(
        &app,
        "PUT",
        idp_url,
        None,
        Some(&owner),
        Some(json!({"issuer": b.uri(), "audiences": [" "]})),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "audiences required");
    let (s, v) = call(&app, "PUT", idp_url, None, Some(&owner), Some(to_b)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["audiences"], json!(["pb"]));
    assert_eq!(
        call(&app, "GET", idp_url, None, Some(&admin), None).await.1["issuer"],
        json!(b.uri())
    );

    // shop-b now takes B tokens only; shop-a still the default A only
    let (tb, ta) = (token(&b.uri(), "pb", "u2"), token(&a.uri(), "pa", "u3"));
    assert_eq!(
        call(&app, "GET", ME, Some("b.test"), Some(&tb), None)
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        call(&app, "GET", ME, Some("b.test"), Some(&ta), None)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(&app, "GET", ME, Some("a.test"), Some(&ta), None)
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        call(&app, "GET", ME, Some("a.test"), Some(&tb), None)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    // B token with A's audience is not B's project
    let wrong_aud = token(&b.uri(), "pa", "u2");
    assert_eq!(
        call(&app, "GET", ME, Some("b.test"), Some(&wrong_aud), None)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    // the exchange follows the shop's issuer too
    let (s, _) = call(
        &app,
        "POST",
        "/storefront/api/v1/auth/oidc",
        Some("b.test"),
        None,
        Some(json!({"access_token": tb})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);

    // back to default
    assert_eq!(
        call(&app, "DELETE", idp_url, None, Some(&admin), None)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(&app, "DELETE", idp_url, None, Some(&owner), None)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(&app, "GET", ME, Some("b.test"), Some(&ta), None)
            .await
            .0,
        StatusCode::OK
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn webhook_key_selects_the_issuer(pool: PgPool) {
    let (a, b) = (idp().await, idp().await);
    let cfg = Config {
        media_store: "memory:".into(),
        oidc_issuers: b.uri(),
        oidc_webhook_signing_key: "key-a".into(),
        oidc_webhook_keys: format!("{}|key-b, https://not-allowed.example|key-x", b.uri()).into(),
        ..Config::default()
    };
    let default = Verifier::new(OidcConfig {
        issuer: a.uri(),
        audiences: vec!["pa".into()],
    })
    .expect("verifier");
    let app = app(AppState::new(pool.clone(), cfg)
        .expect("state")
        .with_oidc(Some(default)));
    let hook = |key: &str| {
        let body =
            json!({"aggregateID": "u9", "aggregateType": "user", "event_type": "user.locked"})
                .to_string();
        let t = chrono::Utc::now().timestamp();
        let k = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, key.as_bytes());
        let sig = hex::encode(ring::hmac::sign(&k, format!("{t}.{body}").as_bytes()).as_ref());
        Request::post("/webhooks/zitadel")
            .header("zitadel-signature", format!("t={t},v1={sig}"))
            .body(Body::from(body))
            .expect("req")
    };
    let revoked = |pool: PgPool| async move {
        let v: Vec<String> =
            sqlx::query_scalar("SELECT issuer FROM oidc_revocations ORDER BY issuer")
                .fetch_all(&pool)
                .await
                .expect("rows");
        v
    };
    assert_eq!(
        app.clone()
            .oneshot(hook("key-b"))
            .await
            .expect("r")
            .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        revoked(pool.clone()).await,
        vec![b.uri()],
        "B's key → B's user"
    );
    assert_eq!(
        app.clone()
            .oneshot(hook("key-x"))
            .await
            .expect("r")
            .status(),
        StatusCode::UNAUTHORIZED,
        "issuer not allowed"
    );
    assert_eq!(
        app.clone()
            .oneshot(hook("key-a"))
            .await
            .expect("r")
            .status(),
        StatusCode::NO_CONTENT
    );
    let mut want = vec![a.uri(), b.uri()];
    want.sort();
    assert_eq!(revoked(pool).await, want);
}
