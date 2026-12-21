//! Staff SSO with Microsoft Entra ID, end to end: mock Entra issuer (wiremock) + real Postgres.
//! Run: `just sso-test` (needs DATABASE_URL). Keys: crates/auth/tests/fixtures (throwaway, test-only).

use std::time::{SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use commercerack_api::bootstrap::{NewShop, create_shop};
use commercerack_api::{AppState, app};
use commercerack_auth::entra::{Entra, Policy};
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
const API_APP: &str = "11111111-2222-3333-4444-555555555555";
const TENANT: &str = "1fd87b50-0000-0000-0000-000000000000";
const ADMIN_GROUP: &str = "aaaaaaaa-0000-0000-0000-000000000001";
const LOGIN: &str = "/admin/api/v1/auth/entra";

struct T {
    app: Router,
    pool: PgPool,
    iss: String,
    _idp: MockServer,
}

impl T {
    async fn new(pool: PgPool, on: bool) -> Self {
        create_shop(
            &pool,
            &NewShop {
                handle: "shop-a",
                name: "shop-a",
                currency: Currency::USD,
                domain: "a.test",
                owner_email: "owner@corp.test",
                owner_password: "owner-password-123",
            },
        )
        .await
        .expect("shop");
        let idp = MockServer::start().await;
        // Entra's issuer is `https://login.microsoftonline.com/<tenant>/v2.0`; the mock mirrors the shape
        let iss = format!("{}/{TENANT}/v2.0", idp.uri());
        Mock::given(method("GET"))
            .and(path(format!(
                "/{TENANT}/v2.0/.well-known/openid-configuration"
            )))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "issuer": iss, "jwks_uri": format!("{}/{TENANT}/discovery/v2.0/keys", idp.uri()),
            })))
            .mount(&idp)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/{TENANT}/discovery/v2.0/keys")))
            .respond_with(ResponseTemplate::new(200).set_body_raw(JWKS, "application/json"))
            .mount(&idp)
            .await;
        let entra = on.then(|| Entra {
            verifier: Verifier::new(OidcConfig {
                issuer: iss.clone(),
                audiences: vec![API_APP.into()],
            })
            .expect("verifier"),
            policy: Policy::parse(&format!("{ADMIN_GROUP}=admin")).expect("policy"),
        });
        let cfg = Config {
            media_store: "memory:".into(),
            ..Config::default()
        };
        let state = AppState::new(pool.clone(), cfg)
            .expect("state")
            .with_entra(entra);
        T {
            app: app(state),
            pool,
            iss,
            _idp: idp,
        }
    }

    fn token(&self, extra: &Value) -> String {
        let now = i64::try_from(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_secs(),
        )
        .expect("i64");
        let mut c = json!({"iss": self.iss, "aud": API_APP, "sub": "pairwise-sub", "tid": TENANT,
            "oid": "oid-alice", "preferred_username": "alice@corp.test", "exp": now + 300});
        for (k, v) in extra.as_object().expect("obj") {
            c[k] = v.clone();
        }
        let mut h = Header::new(Algorithm::RS256);
        h.kid = Some("k1".into());
        encode(
            &h,
            &c,
            &EncodingKey::from_rsa_pem(IDP_KEY.as_bytes()).expect("pem"),
        )
        .expect("sign")
    }

    async fn call(
        &self,
        m: &str,
        uri: &str,
        bearer: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut b = Request::builder().method(m).uri(uri);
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

    async fn login(&self, shop: &str, extra: &Value) -> (StatusCode, Option<String>) {
        let (s, v) = self
            .call(
                "POST",
                LOGIN,
                None,
                Some(json!({"shop": shop, "access_token": self.token(extra)})),
            )
            .await;
        (s, v["token"].as_str().map(str::to_owned))
    }

    async fn can_write(&self, tok: &str) -> StatusCode {
        self.call(
            "POST",
            "/admin/api/v1/locations",
            Some(tok),
            Some(json!({"name": "wh"})),
        )
        .await
        .0
    }

    async fn staff(&self, email: &str) -> Vec<(uuid::Uuid, String)> {
        sqlx::query_as("SELECT id, role FROM staff_users WHERE email = $1")
            .bind(email)
            .fetch_all(&self.pool)
            .await
            .expect("staff")
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn app_role_from_managed_group_controls_access(pool: PgPool) {
    let t = T::new(pool, true).await;
    let (s, tok) = t
        .login("shop-a", &json!({"roles": ["Commerce.Admin"]}))
        .await;
    assert_eq!(s, StatusCode::OK);
    let tok = tok.expect("crk token");
    assert_eq!(
        t.call("GET", "/admin/api/v1/shop", Some(&tok), None)
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(t.can_write(&tok).await, StatusCode::CREATED);
    let first = t.staff("alice@corp.test").await;
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].1, "admin");

    // Entra demotes her (group → Commerce.Staff): same staff user, role follows at next sign-in,
    // and the role is read live, so even her older session loses write access
    let (_, staff_tok) = t
        .login("shop-a", &json!({"roles": ["Commerce.Staff"]}))
        .await;
    assert_eq!(
        t.staff("alice@corp.test").await,
        vec![(first[0].0, "staff".to_owned())]
    );
    assert_eq!(
        t.can_write(&staff_tok.expect("t")).await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(t.can_write(&tok).await, StatusCode::FORBIDDEN);

    // removed from every group / role → denied, nothing provisioned
    let (s, _) = t
        .login(
            "shop-a",
            &json!({"oid": "oid-bob", "preferred_username": "bob@corp.test"}),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(
        t.staff("bob@corp.test").await,
        vec![],
        "nothing provisioned"
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn groups_claim_overage_and_errors(pool: PgPool) {
    let t = T::new(pool.clone(), true).await;
    let (s, tok) = t.login("shop-a", &json!({"groups": [ADMIN_GROUP]})).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(t.can_write(&tok.expect("t")).await, StatusCode::CREATED);
    let (s, _) = t
        .login(
            "shop-a",
            &json!({"oid": "oid-carol", "_claim_names": {"groups": "src1"}}),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "overage without an app role");
    let (s, _) = t
        .login("no-such-shop", &json!({"roles": ["Commerce.Admin"]}))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = t
        .login(
            "shop-a",
            &json!({"aud": "some-other-api", "roles": ["Commerce.Owner"]}),
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "token for another API");
    let (s, _) = t.login("shop-a", &json!({"iss": "https://login.microsoftonline.com/evil/v2.0", "roles": ["Commerce.Owner"]})).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "other tenant");

    let off = T::new_off(pool).await;
    let (s, _) = off
        .login("shop-a", &json!({"roles": ["Commerce.Admin"]}))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn links_owner_row_and_agents_get_own_principal(pool: PgPool) {
    let t = T::new(pool, true).await;
    let owner = t.staff("owner@corp.test").await;
    let (s, _) = t
        .login("shop-a", &json!({"oid": "oid-owner", "preferred_username": "owner@corp.test", "roles": ["Commerce.Owner"]}))
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        t.staff("owner@corp.test").await,
        owner,
        "linked, not duplicated"
    );
    // password login still works for the linked row
    let (s, _) = t
        .call("POST", "/admin/api/v1/auth/login", None,
            Some(json!({"shop": "shop-a", "email": "owner@corp.test", "password": "owner-password-123"})))
        .await;
    assert_eq!(s, StatusCode::OK);

    // app-only token (agent / daemon via client credentials): own principal, synthetic name
    let (s, tok) = t
        .login(
            "shop-a",
            &json!({"oid": "oid-agent", "idtyp": "app", "azp": "agent-client",
            "preferred_username": null, "roles": ["Commerce.Staff"]}),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(t.staff("oid-agent@entra-app.invalid").await.len(), 1);
    assert_eq!(
        t.can_write(&tok.expect("t")).await,
        StatusCode::FORBIDDEN,
        "staff role reads only"
    );
    // an Entra-only (passwordless) staff row is not reachable by password login
    let (s, _) = t
        .call(
            "POST",
            "/admin/api/v1/auth/login",
            None,
            Some(json!({"shop": "shop-a", "email": "oid-agent@entra-app.invalid", "password": ""})),
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

impl T {
    async fn new_off(pool: PgPool) -> Self {
        let cfg = Config {
            media_store: "memory:".into(),
            ..Config::default()
        };
        let idp = MockServer::start().await;
        T {
            app: app(AppState::new(pool.clone(), cfg).expect("state")),
            pool,
            iss: format!("{}/{TENANT}/v2.0", idp.uri()),
            _idp: idp,
        }
    }
}
