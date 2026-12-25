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

    /// shop-a's tenant tx: staff tables have forced RLS (also right for a non-superuser login role).
    async fn shop_tx(&self) -> commercerack_db::Tx {
        let shop: uuid::Uuid = sqlx::query_scalar("SELECT id FROM shops WHERE handle = 'shop-a'")
            .fetch_one(&self.pool)
            .await
            .expect("shop");
        commercerack_db::tenant_tx(&self.pool, shop)
            .await
            .expect("tx")
    }

    async fn staff(&self, email: &str) -> Vec<(uuid::Uuid, String)> {
        let mut tx = self.shop_tx().await;
        sqlx::query_as("SELECT id, role FROM staff_users WHERE email = $1")
            .bind(email)
            .fetch_all(&mut *tx)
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
    // the admin UI's identity, and the sign-in + change recorded under her name
    let (_, me) = t.call("GET", "/admin/api/v1/me", Some(&tok), None).await;
    assert_eq!(
        (&me["name"], &me["role"]),
        (&json!("alice@corp.test"), &json!("admin"))
    );
    let (_, log) = t
        .call("GET", "/admin/api/v1/audit-log", Some(&tok), None)
        .await;
    let got: Vec<_> = log
        .as_array()
        .expect("list")
        .iter()
        .map(|e| (&e["actor_name"], &e["action"], &e["subject"]))
        .collect();
    let alice = json!("alice@corp.test");
    assert_eq!(
        got,
        [
            (&alice, &json!("POST /locations"), &json!("/locations")),
            (&alice, &json!("sign_in"), &json!("entra")),
        ]
    );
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
async fn agents_get_own_principal(pool: PgPool) {
    let t = T::new(pool, true).await;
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
    /// A password staff row (as an owner would create it).
    async fn add_password_staff(&self, email: &str, role: &str) {
        let hash = commercerack_auth::password::hash_async("staff-password-123")
            .await
            .expect("hash");
        let shop: uuid::Uuid = sqlx::query_scalar("SELECT id FROM shops WHERE handle = 'shop-a'")
            .fetch_one(&self.pool)
            .await
            .expect("shop");
        let mut tx = self.shop_tx().await;
        sqlx::query("INSERT INTO staff_users (id, shop_id, email, password_hash, role) VALUES ($1, $2, $3, $4, $5)")
            .bind(uuid::Uuid::now_v7())
            .bind(shop)
            .bind(email)
            .bind(hash)
            .bind(role)
            .execute(&mut *tx)
            .await
            .expect("staff");
        tx.commit().await.expect("commit");
    }

    async fn password_login(&self, email: &str, password: &str) -> (StatusCode, Option<String>) {
        let (s, v) = self
            .call(
                "POST",
                "/admin/api/v1/auth/login",
                None,
                Some(json!({"shop": "shop-a", "email": email, "password": password})),
            )
            .await;
        (s, v["token"].as_str().map(str::to_owned))
    }

    async fn link(&self, session: &str, extra: &Value) -> StatusCode {
        self.call(
            "POST",
            "/admin/api/v1/auth/entra/link",
            Some(session),
            Some(json!({"access_token": self.token(extra)})),
        )
        .await
        .0
    }

    async fn identities(&self) -> i64 {
        let mut tx = self.shop_tx().await;
        sqlx::query_scalar("SELECT count(*) FROM staff_identities")
            .fetch_one(&mut *tx)
            .await
            .expect("count")
    }
}

/// Review round 4 F1: a sign-in name (`preferred_username`, mutable in Entra) never adopts an existing
/// password staff row: not to raise it (Bob's password login would keep Owner after Entra drops the
/// role) and not to lower it (a Staff-only principal named like the owner would demote the owner).
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn password_rows_are_not_adopted_by_sign_in_name(pool: PgPool) {
    let t = T::new(pool, true).await;
    t.add_password_staff("bob@corp.test", "staff").await;
    let owner = t.staff("owner@corp.test").await;
    let bob = t.staff("bob@corp.test").await;

    let (s, _) = t
        .login("shop-a", &json!({"oid": "oid-bob", "preferred_username": "bob@corp.test", "roles": ["Commerce.Owner"]}))
        .await;
    assert_eq!(
        s,
        StatusCode::FORBIDDEN,
        "name taken: explicit link required"
    );
    assert_eq!(t.staff("bob@corp.test").await, bob, "role not raised");
    let (s, _) = t
        .login("shop-a", &json!({"oid": "oid-x", "preferred_username": "OWNER@corp.test", "roles": ["Commerce.Staff"]}))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(t.staff("owner@corp.test").await, owner, "owner not demoted");
    assert_eq!(t.identities().await, 0, "nothing linked");
    let (s, tok) = t
        .password_login("bob@corp.test", "staff-password-123")
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        t.can_write(&tok.expect("t")).await,
        StatusCode::FORBIDDEN,
        "still staff"
    );
}

/// Review round 4 F1: explicit link (password session + Entra token for the same person) makes the row
/// Entra-managed: password cleared, role from Entra, and when Entra stops granting a role the row is
/// demoted and its sessions end.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn explicit_link_then_role_loss_demotes(pool: PgPool) {
    let t = T::new(pool, true).await;
    t.add_password_staff("bob@corp.test", "staff").await;
    let bob = t.staff("bob@corp.test").await;
    let (_, pw) = t
        .password_login("bob@corp.test", "staff-password-123")
        .await;
    let pw = pw.expect("pw session");
    let as_bob = |roles: Value| json!({"oid": "oid-bob", "preferred_username": "robert@corp.test", "roles": roles});

    assert_eq!(
        t.link(&pw, &as_bob(json!([]))).await,
        StatusCode::FORBIDDEN,
        "no Entra role: link would lock him out"
    );
    assert_eq!(
        t.link("crk_bogus", &as_bob(json!(["Commerce.Admin"])))
            .await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        t.link(&pw, &as_bob(json!(["Commerce.Admin"]))).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        t.staff("bob@corp.test").await,
        vec![(bob[0].0, "admin".to_owned())]
    );
    assert_eq!(
        t.link(&pw, &as_bob(json!(["Commerce.Admin"]))).await,
        StatusCode::CONFLICT,
        "already linked"
    );
    let (s, _) = t
        .password_login("bob@corp.test", "staff-password-123")
        .await;
    assert_eq!(
        s,
        StatusCode::UNAUTHORIZED,
        "Entra-managed: password cleared"
    );

    let (s, tok) = t.login("shop-a", &as_bob(json!(["Commerce.Owner"]))).await;
    assert_eq!(s, StatusCode::OK, "linked by oid, not by name");
    let tok = tok.expect("t");
    assert_eq!(t.staff("bob@corp.test").await[0].1, "owner");
    assert_eq!(t.can_write(&tok).await, StatusCode::CREATED);

    // Entra role removed (offboarding / JIT elevation ended): 403, row demoted, sessions ended
    let (s, _) = t.login("shop-a", &as_bob(json!([]))).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(t.staff("bob@corp.test").await[0].1, "staff");
    assert_eq!(
        t.can_write(&tok).await,
        StatusCode::UNAUTHORIZED,
        "session revoked"
    );
    assert_eq!(
        t.call("GET", "/admin/api/v1/shop", Some(&pw), None).await.0,
        StatusCode::UNAUTHORIZED
    );
}

/// Review round 4 F1: the shop owner may link Entra too, but SSO never demotes or locks out the owner
/// (their password stays the break-glass login).
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn owner_link_is_never_demoted_by_sso(pool: PgPool) {
    let t = T::new(pool, true).await;
    let owner = t.staff("owner@corp.test").await;
    let (_, pw) = t
        .password_login("owner@corp.test", "owner-password-123")
        .await;
    let as_owner = |roles: Value| json!({"oid": "oid-owner", "preferred_username": "owner@corp.test", "roles": roles});
    assert_eq!(
        t.link(&pw.expect("pw"), &as_owner(json!(["Commerce.Staff"])))
            .await,
        StatusCode::NO_CONTENT
    );
    let (s, tok) = t
        .login("shop-a", &as_owner(json!(["Commerce.Staff"])))
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(t.staff("owner@corp.test").await, owner, "still owner");
    assert_eq!(t.can_write(&tok.expect("t")).await, StatusCode::CREATED);
    let (s, _) = t.login("shop-a", &as_owner(json!([]))).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(
        t.staff("owner@corp.test").await,
        owner,
        "role loss does not demote the owner"
    );
    let (s, _) = t
        .password_login("owner@corp.test", "owner-password-123")
        .await;
    assert_eq!(s, StatusCode::OK, "break-glass password kept");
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
