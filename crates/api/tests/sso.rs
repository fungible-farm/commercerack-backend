//! SSO (Zitadel OIDC) token exchange, end to end: mock IdP (wiremock) + real Postgres.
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
const AUD: &str = "app4dog-project";
const SSO: &str = "/storefront/api/v1/auth/oidc";
const HOOK_KEY: &str = "zitadel-target-signing-key";

struct T {
    app: Router,
    pool: PgPool,
    idp: MockServer,
}

impl T {
    async fn new(pool: PgPool, oidc: bool) -> Self {
        for (h, d) in [("shop-a", "shop.app4.test"), ("shop-b", "sh0p.app4.test")] {
            create_shop(
                &pool,
                &NewShop {
                    handle: h,
                    name: h,
                    currency: Currency::USD,
                    domain: d,
                    owner_email: "owner@x.test",
                    owner_password: "owner-password-123",
                },
            )
            .await
            .expect("shop");
        }
        let idp = MockServer::start().await;
        let iss = idp.uri();
        Mock::given(method("GET"))
            .and(path("/.well-known/openid-configuration"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "issuer": iss, "jwks_uri": format!("{iss}/keys"), "userinfo_endpoint": format!("{iss}/userinfo"),
            })))
            .mount(&idp)
            .await;
        Mock::given(method("GET"))
            .and(path("/keys"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(JWKS, "application/json"))
            .mount(&idp)
            .await;
        let cfg = Config {
            media_store: "memory:".into(),
            oidc_webhook_signing_key: HOOK_KEY.into(),
            ..Config::default()
        };
        let v = oidc.then(|| {
            Verifier::new(OidcConfig {
                issuer: iss.clone(),
                audiences: vec![AUD.into()],
            })
            .expect("verifier")
        });
        let state = AppState::new(pool.clone(), cfg)
            .expect("state")
            .with_oidc(v);
        T {
            app: app(state),
            pool,
            idp,
        }
    }

    /// Access token for IdP user `sub` with `email` (verified or not) in the token claims.
    fn token(&self, sub: &str, email: &str, verified: bool) -> String {
        self.token_iat(sub, email, verified, None)
    }

    /// Same with an `iat` claim (unix seconds).
    fn token_iat(&self, sub: &str, email: &str, verified: bool, iat: Option<i64>) -> String {
        let now = i64::try_from(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_secs(),
        )
        .expect("i64");
        let mut h = Header::new(Algorithm::RS256);
        h.kid = Some("k1".into());
        let mut c = json!({"iss": self.idp.uri(), "sub": sub, "aud": [AUD], "exp": now + 300,
            "email": email, "email_verified": verified, "given_name": "Rex"});
        if let Some(i) = iat {
            c["iat"] = json!(i);
        }
        encode(
            &h,
            &c,
            &EncodingKey::from_rsa_pem(IDP_KEY.as_bytes()).expect("pem"),
        )
        .expect("sign")
    }

    /// Access token with only the standard claims (no email/profile).
    fn token_without_profile(&self, sub: &str) -> String {
        let now = i64::try_from(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_secs(),
        )
        .expect("i64");
        let mut h = Header::new(Algorithm::RS256);
        h.kid = Some("k1".into());
        let c = json!({"iss": self.idp.uri(), "sub": sub, "aud": [AUD], "exp": now + 300});
        encode(
            &h,
            &c,
            &EncodingKey::from_rsa_pem(IDP_KEY.as_bytes()).expect("pem"),
        )
        .expect("sign")
    }

    async fn call(
        &self,
        uri: &str,
        domain: &str,
        bearer: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut b = Request::builder()
            .method(if body.is_some() { "POST" } else { "GET" })
            .uri(uri)
            .header("x-shop-domain", domain);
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
        let res = self.app.clone().oneshot(req).await.expect("res");
        let s = res.status();
        let bytes = res.into_body().collect().await.expect("body").to_bytes();
        (s, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    async fn sso(&self, domain: &str, tok: &str, session: Option<&str>) -> (StatusCode, Value) {
        self.call(SSO, domain, session, Some(json!({"access_token": tok})))
            .await
    }
}

fn id(v: &Value) -> String {
    v["customer"]["id"]
        .as_str()
        .expect("customer id")
        .to_owned()
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn one_login_one_customer_per_shop(pool: PgPool) {
    let t = T::new(pool, true).await;
    let tok = t.token("zitadel-user-1", "dog@app4.test", true);

    let (s, a1) = t.sso("shop.app4.test", &tok, None).await;
    assert_eq!(s, StatusCode::OK, "{a1}");
    assert_eq!(
        a1["customer"]["registered"], true,
        "SSO-only account counts as registered"
    );
    assert_eq!(
        a1["customer"]["first_name"], "Rex",
        "profile seeded from IdP claims"
    );
    let session = a1["token"].as_str().expect("crk token");
    assert!(session.starts_with("crk_"));
    let (s, me) = t
        .call(
            "/storefront/api/v1/customers/me",
            "shop.app4.test",
            Some(session),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(me["email"], "dog@app4.test");

    // same IdP user again → same customer; another shop → its own customer (shops stay isolated)
    let (_, a2) = t.sso("shop.app4.test", &tok, None).await;
    assert_eq!(id(&a1), id(&a2));
    let (s, b1) = t.sso("sh0p.app4.test", &tok, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_ne!(id(&a1), id(&b1));
    // a shop-a session is useless on shop-b
    let (s, _) = t
        .call(
            "/storefront/api/v1/customers/me",
            "sh0p.app4.test",
            Some(session),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn verified_email_adopts_guest_never_password_account(pool: PgPool) {
    let t = T::new(pool, true).await;
    let shop: uuid::Uuid = sqlx::query_scalar("SELECT id FROM shops WHERE handle = 'shop-a'")
        .fetch_one(&t.pool)
        .await
        .expect("shop");
    let guest = uuid::Uuid::now_v7();
    sqlx::query("INSERT INTO customers (id, shop_id, email) VALUES ($1, $2, 'Guest@App4.test')")
        .bind(guest)
        .bind(shop)
        .execute(&t.pool)
        .await
        .expect("guest");
    // an attacker pre-registers a password account with the victim's (unverified) email
    let (s, pw) = t
        .call(
            "/storefront/api/v1/customers",
            "shop.app4.test",
            None,
            Some(json!({"email": "guest@app4.test", "password": "attacker-pass-1"})),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{pw}");

    let (s, v) = t
        .sso(
            "shop.app4.test",
            &t.token("u-guest", "guest@app4.test", true),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        id(&v),
        guest.to_string(),
        "verified email adopts the guest record"
    );
    assert_ne!(id(&v), id(&pw), "never auto-linked to a password account");

    // unverified email: no account is created or adopted
    let (s, _) = t
        .sso(
            "shop.app4.test",
            &t.token("u-unverified", "x@app4.test", false),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM customers WHERE email = 'x@app4.test'")
        .fetch_one(&t.pool)
        .await
        .expect("count");
    assert_eq!(n, 0);
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn logged_in_password_account_links_explicitly(pool: PgPool) {
    let t = T::new(pool, true).await;
    let (s, pw) = t
        .call(
            "/storefront/api/v1/customers",
            "shop.app4.test",
            None,
            Some(json!({"email": "bob@app4.test", "password": "bob-password-1"})),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED);
    let bob_session = pw["token"].as_str().expect("t").to_owned();
    // IdP email differs on purpose: holding both credentials is the proof, not the email
    let tok = t.token("u-bob", "bob.other@app4.test", false);
    let (s, l) = t.sso("shop.app4.test", &tok, Some(&bob_session)).await;
    assert_eq!(s, StatusCode::OK, "{l}");
    assert_eq!(id(&l), id(&pw));
    // from now on SSO alone reaches Bob's account
    let (_, again) = t.sso("shop.app4.test", &tok, None).await;
    assert_eq!(id(&again), id(&pw));
    // re-linking to the account it is already linked to is a no-op, not a conflict
    let (s, same) = t.sso("shop.app4.test", &tok, Some(&bob_session)).await;
    assert_eq!(s, StatusCode::OK, "{same}");
    assert_eq!(id(&same), id(&pw));

    // the same IdP login cannot be re-linked to a different account
    let (_, other) = t
        .call(
            "/storefront/api/v1/customers",
            "shop.app4.test",
            None,
            Some(json!({"email": "eve@app4.test", "password": "eve-password-1"})),
        )
        .await;
    let (s, _) = t.sso("shop.app4.test", &tok, other["token"].as_str()).await;
    assert_eq!(s, StatusCode::CONFLICT);
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn rejects_bad_tokens_and_off_when_unconfigured(pool: PgPool) {
    let t = T::new(pool.clone(), true).await;
    let (s, _) = t.sso("shop.app4.test", "not-a-jwt", None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    // a valid crk session is not an IdP token
    let (_, pw) = t
        .call(
            "/storefront/api/v1/customers",
            "shop.app4.test",
            None,
            Some(json!({"email": "c@app4.test", "password": "c-password-1"})),
        )
        .await;
    let (s, _) = t
        .sso("shop.app4.test", pw["token"].as_str().expect("t"), None)
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    let off = T::new_unconfigured(pool).await;
    let (s, _) = off
        .sso("shop.app4.test", &off.token("u", "a@b.test", true), None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

impl T {
    /// Same app with `CRK_OIDC_ISSUER` unset (shops already exist in this DB).
    async fn new_unconfigured(pool: PgPool) -> Self {
        let cfg = Config {
            media_store: "memory:".into(),
            ..Config::default()
        };
        let state = AppState::new(pool.clone(), cfg).expect("state");
        T {
            app: app(state),
            pool,
            idp: MockServer::start().await,
        }
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn zitadel_token_is_the_storefront_bearer(pool: PgPool) {
    let t = T::new(pool.clone(), true).await;
    let me = "/storefront/api/v1/customers/me";
    // no /auth/oidc call: the first request with the Zitadel token links the customer
    let tok = t.token("u-direct", "direct@app4.test", true);
    let (s, a) = t.call(me, "shop.app4.test", Some(&tok), None).await;
    assert_eq!(s, StatusCode::OK, "{a}");
    assert_eq!(a["email"], "direct@app4.test");
    let (_, again) = t.call(me, "shop.app4.test", Some(&tok), None).await;
    assert_eq!(again["id"], a["id"]);
    // same customer the exchange endpoint resolves to
    let (_, ex) = t.sso("shop.app4.test", &tok, None).await;
    assert_eq!(ex["customer"]["id"], a["id"]);
    // other shop: its own customer
    let (_, b) = t.call(me, "sh0p.app4.test", Some(&tok), None).await;
    assert_ne!(b["id"], a["id"]);
    // forged / garbage / unverified-first-sight tokens
    let (s, _) = t
        .call(me, "shop.app4.test", Some("eyJhbGciOi.x.y"), None)
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _) = t
        .call(
            me,
            "shop.app4.test",
            Some(&t.token("u-unv", "unv@app4.test", false)),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    // anonymous requests stay anonymous; OIDC off → an IdP token is just an invalid bearer
    let (s, _) = t
        .call("/storefront/api/v1/shop", "shop.app4.test", None, None)
        .await;
    assert_eq!(s, StatusCode::OK);
    let off = T::new_unconfigured(pool).await;
    let (s, _) = off.call(me, "shop.app4.test", Some(&tok), None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn userinfo_only_on_first_sight(pool: PgPool) {
    let t = T::new(pool, true).await;
    // a token without profile claims (Zitadel default): profile comes from userinfo, once
    let tok = t.token_without_profile("u-lean");
    Mock::given(method("GET"))
        .and(path("/userinfo"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"sub": "u-lean", "email": "lean@app4.test", "email_verified": true}),
        ))
        .expect(1)
        .mount(&t.idp)
        .await;
    for _ in 0..3 {
        let (s, v) = t
            .call(
                "/storefront/api/v1/customers/me",
                "shop.app4.test",
                Some(&tok),
                None,
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!(v["email"], "lean@app4.test");
    }
    t.idp.verify().await;
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn payments_accept_zitadel_bearer(pool: PgPool) {
    let t = T::new(pool.clone(), true).await;
    let pay = commercerack_payments::PaymentsState::new(
        pool.clone(),
        commercerack_payments::Config {
            stripe_secret_key: "sk_test_x".into(),
            stripe_publishable_key: "pk_test_x".into(),
            stripe_webhook_secret: "whsec_x".into(),
            stripe_api_base: Some("http://127.0.0.1:9".into()), // never reached
            ..Default::default()
        },
    )
    .expect("payments");
    let v = Verifier::new(OidcConfig {
        issuer: t.idp.uri(),
        audiences: vec![AUD.into()],
    })
    .expect("verifier");
    let cfg = Config {
        media_store: "memory:".into(),
        ..Config::default()
    };
    let app = commercerack_api::app_with(
        AppState::new(pool, cfg).expect("state").with_oidc(Some(v)),
        Some(pay),
    );
    let intent = |bearer: String| {
        Request::post("/storefront/api/v1/payments/intents")
            .header("x-shop-domain", "shop.app4.test")
            .header("authorization", format!("Bearer {bearer}"))
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"order_id": uuid::Uuid::now_v7()}).to_string(),
            ))
            .expect("req")
    };
    // the payer is authenticated by the Zitadel token (unknown order → not found, not unauthorized)
    let tok = t.token("u-pay", "pay@app4.test", true);
    let res = app.clone().oneshot(intent(tok)).await.expect("res");
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let res = app.oneshot(intent("garbage".into())).await.expect("res");
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

fn now_secs() -> i64 {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_secs(),
    )
    .expect("i64")
}

impl T {
    /// Zitadel Actions v2 event delivery, signed like Zitadel (`t=…,v1=hmac(t.body)`) with `key`.
    async fn hook(&self, event_type: &str, user: &str, key: &str) -> StatusCode {
        let (sig, body) = signed_event(event_type, user, key, now_secs());
        self.deliver(&sig, &body).await
    }

    /// POST an already signed delivery (`ZITADEL-Signature` header value, body) as is.
    async fn deliver(&self, sig: &str, body: &str) -> StatusCode {
        let req = Request::post("/webhooks/zitadel")
            .header("zitadel-signature", sig)
            .header("content-type", "application/json")
            .body(Body::from(body.to_owned()))
            .expect("req");
        self.app.clone().oneshot(req).await.expect("res").status()
    }

    async fn revoked_at(&self, user: &str) -> i64 {
        sqlx::query_scalar::<_, chrono::DateTime<chrono::Utc>>(
            "SELECT revoked_at FROM oidc_revocations WHERE subject = $1",
        )
        .bind(user)
        .fetch_one(&self.pool)
        .await
        .expect("revoked_at")
        .timestamp()
    }
}

/// `(ZITADEL-Signature header, body)` of an Actions v2 user event signed at unix time `t` with `key`.
fn signed_event(event_type: &str, user: &str, key: &str, t: i64) -> (String, String) {
    let body = json!({"aggregateID": user, "aggregateType": "user", "event_type": event_type,
        "instanceID": "i1", "sequence": 7, "event_payload": "e30="})
    .to_string();
    let k = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, key.as_bytes());
    let sig = hex::encode(ring::hmac::sign(&k, format!("{t}.{body}").as_bytes()).as_ref());
    (format!("t={t},v1={sig}"), body)
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn zitadel_event_revokes_sessions_and_direct_tokens(pool: PgPool) {
    let t = T::new(pool.clone(), true).await;
    let me = "/storefront/api/v1/customers/me";
    let before = now_secs() - 5;
    let tok = t.token_iat("u-rev", "rev@app4.test", true, Some(before));
    let (_, a) = t.sso("shop.app4.test", &tok, None).await;
    let (_, b) = t.sso("sh0p.app4.test", &tok, None).await;
    let (sa, sb) = (
        a["token"].as_str().expect("a"),
        b["token"].as_str().expect("b"),
    );
    // a password session on another account is untouched by the IdP event
    let (_, pw) = t
        .call(
            "/storefront/api/v1/customers",
            "shop.app4.test",
            None,
            Some(json!({"email": "pw@app4.test", "password": "pw-password-1"})),
        )
        .await;
    let pw = pw["token"].as_str().expect("pw").to_owned();
    for (d, s) in [("shop.app4.test", sa), ("sh0p.app4.test", sb)] {
        assert_eq!(t.call(me, d, Some(s), None).await.0, StatusCode::OK);
    }
    assert_eq!(
        t.call(me, "shop.app4.test", Some(&tok), None).await.0,
        StatusCode::OK
    );

    // unrelated / wrongly signed events change nothing
    assert_eq!(
        t.hook("user.human.added", "u-rev", HOOK_KEY).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        t.hook("user.locked", "u-rev", "wrong-key").await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        t.call(me, "shop.app4.test", Some(sa), None).await.0,
        StatusCode::OK
    );

    // Zitadel locks the user: every shop session from that login ends now, direct tokens too
    assert_eq!(
        t.hook("user.locked", "u-rev", HOOK_KEY).await,
        StatusCode::NO_CONTENT
    );
    for (d, s) in [("shop.app4.test", sa), ("sh0p.app4.test", sb)] {
        assert_eq!(
            t.call(me, d, Some(s), None).await.0,
            StatusCode::UNAUTHORIZED,
            "{d}"
        );
    }
    assert_eq!(
        t.call(me, "shop.app4.test", Some(&tok), None).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        t.sso("shop.app4.test", &tok, None).await.0,
        StatusCode::UNAUTHORIZED,
        "no re-exchange"
    );
    assert_eq!(
        t.call(me, "shop.app4.test", Some(&pw), None).await.0,
        StatusCode::OK
    );

    // unlocked + fresh login (later iat) works again, same customer
    let fresh = t.token_iat("u-rev", "rev@app4.test", true, Some(now_secs() + 2));
    let (s, again) = t.call(me, "shop.app4.test", Some(&fresh), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(again["id"], a["customer"]["id"]);

    let off = T::new_unconfigured(pool).await;
    assert_eq!(
        off.hook("user.locked", "u-rev", HOOK_KEY).await,
        StatusCode::NOT_FOUND
    );
}

/// Replay hardening: a captured signed delivery, sent again inside the window (also with a reshaped
/// header), is acknowledged and dropped: `revoked_at` stays at the signed `t` and sessions from a
/// fresh login after it survive.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn replayed_zitadel_event_is_dropped(pool: PgPool) {
    let t = T::new(pool, true).await;
    // a record from long outside the signature window: pruned by the next delivery
    sqlx::query(
        "INSERT INTO oidc_webhook_events (issuer, id, signed_at) \
         VALUES ('old', '\\x00', now() - interval '1 hour')",
    )
    .execute(&t.pool)
    .await
    .expect("stale");
    let signed = now_secs() - 60;
    let (sig, body) = signed_event("user.locked", "u-replay", HOOK_KEY, signed);
    assert_eq!(t.deliver(&sig, &body).await, StatusCode::NO_CONTENT);
    let kept: Vec<String> = sqlx::query_scalar("SELECT issuer FROM oidc_webhook_events")
        .fetch_all(&t.pool)
        .await
        .expect("events");
    assert_eq!(
        kept,
        [t.idp.uri()],
        "stale record pruned, this delivery kept"
    );
    assert_eq!(
        t.revoked_at("u-replay").await,
        signed,
        "the signed t, not now()"
    );

    // unlocked, logs in again (iat after the event)
    let fresh = t.token_iat("u-replay", "replay@app4.test", true, Some(now_secs()));
    let (s, a) = t.sso("shop.app4.test", &fresh, None).await;
    assert_eq!(s, StatusCode::OK);
    let session = a["token"].as_str().expect("session").to_owned();

    let me = "/storefront/api/v1/customers/me";
    let reshaped = sig.replacen(",v1=", ",v1=00ff,v1=", 1);
    for (replay, what) in [(&sig, "identical"), (&reshaped, "extra v1")] {
        assert_eq!(
            t.deliver(replay, &body).await,
            StatusCode::NO_CONTENT,
            "{what}"
        );
        assert_eq!(t.revoked_at("u-replay").await, signed, "{what}");
        assert_eq!(
            t.call(me, "shop.app4.test", Some(&session), None).await.0,
            StatusCode::OK,
            "{what}: replay must not end the new session"
        );
        assert_eq!(
            t.call(me, "shop.app4.test", Some(&fresh), None).await.0,
            StatusCode::OK,
            "{what}: nor refuse the fresh token"
        );
    }
}

/// An older signed event delivered after a newer one never moves `revoked_at` backwards.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn older_zitadel_event_never_moves_revoked_at_back(pool: PgPool) {
    let t = T::new(pool, true).await;
    let newer = now_secs() - 10;
    let (sig, body) = signed_event("user.locked", "u-order", HOOK_KEY, newer);
    assert_eq!(t.deliver(&sig, &body).await, StatusCode::NO_CONTENT);
    let (sig, body) = signed_event("user.deactivated", "u-order", HOOK_KEY, newer - 100);
    assert_eq!(t.deliver(&sig, &body).await, StatusCode::NO_CONTENT);
    assert_eq!(t.revoked_at("u-order").await, newer);
    let event: String =
        sqlx::query_scalar("SELECT event_type FROM oidc_revocations WHERE subject = 'u-order'")
            .fetch_one(&t.pool)
            .await
            .expect("event");
    assert_eq!(
        event, "user.locked",
        "the latest event names the revocation"
    );
}
