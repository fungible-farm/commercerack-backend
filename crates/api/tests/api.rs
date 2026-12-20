//! End-to-end API tests against a real Postgres (sqlx::test makes a fresh DB per test).
//! Run: `just api-test` (needs DATABASE_URL).

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use commercerack_api::bootstrap::{NewShop, create_shop};
use commercerack_api::{AppState, app};
use commercerack_core::Currency;
use commercerack_core::config::Config;
use commercerack_db::MIGRATOR;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const PW: &str = "owner-password-123";

struct T {
    app: Router,
    pool: PgPool,
}

impl T {
    async fn new(pool: PgPool) -> Self {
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
        let app = app(AppState {
            pool: pool.clone(),
            cfg: Arc::new(Config::default()),
        });
        T { app, pool }
    }

    async fn call(
        &self,
        method: &str,
        uri: &str,
        domain: Option<&str>,
        token: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut b = Request::builder().method(method).uri(uri);
        if let Some(d) = domain {
            b = b.header("x-shop-domain", d);
        }
        if let Some(t) = token {
            b = b.header("authorization", format!("Bearer {t}"));
        }
        let req = match body {
            Some(v) => b
                .header("content-type", "application/json")
                .body(Body::from(v.to_string())),
            None => b.body(Body::empty()),
        }
        .expect("request");
        let res = self.app.clone().oneshot(req).await.expect("response");
        let status = res.status();
        let bytes = res.into_body().collect().await.expect("body").to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn admin(&self, shop: &str) -> String {
        let (s, v) = self
            .call(
                "POST",
                "/admin/api/v1/auth/login",
                None,
                None,
                Some(json!({"shop": shop, "email": "owner@x.test", "password": PW})),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v["token"].as_str().expect("token").to_owned()
    }

    async fn product(&self, tok: &str) -> Value {
        let body: Value =
            serde_json::from_str(include_str!("fixtures/tee_product.json")).expect("fixture");
        let (s, v) = self
            .call(
                "POST",
                "/admin/api/v1/products",
                None,
                Some(tok),
                Some(body),
            )
            .await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
        v
    }

    /// cart with `qty` of `variant`, email + address set; returns cart id
    async fn cart(&self, domain: &str, tok: Option<&str>, variant: &str, qty: i64) -> String {
        let (s, c) = self
            .call("POST", "/storefront/api/v1/carts", Some(domain), tok, None)
            .await;
        assert_eq!(s, StatusCode::CREATED, "{c}");
        let id = c["id"].as_str().expect("id").to_owned();
        let (s, v) = self
            .call(
                "POST",
                &format!("/storefront/api/v1/carts/{id}/lines"),
                Some(domain),
                tok,
                Some(json!({"variant_id": variant, "quantity": qty})),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let addr: Value =
            serde_json::from_str(include_str!("fixtures/address.json")).expect("addr");
        let (s, v) = self
            .call(
                "PATCH",
                &format!("/storefront/api/v1/carts/{id}"),
                Some(domain),
                tok,
                Some(json!({"email": "ada@x.test", "shipping_address": addr})),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        id
    }

    async fn available(&self, tok: &str, variant: &str) -> (i64, i64) {
        let (s, v) = self
            .call(
                "GET",
                &format!("/admin/api/v1/variants/{variant}/inventory"),
                None,
                Some(tok),
                None,
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        (
            v["levels"][0]["available"].as_i64().expect("a"),
            v["levels"][0]["committed"].as_i64().expect("c"),
        )
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn browse_cart_checkout_pay_fulfill(pool: PgPool) {
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    let p = t.product(&tok).await;
    assert_eq!(p["handle"], "organic-tee");
    assert_eq!(p["variants"][0]["title"], "S");
    assert_eq!(
        p["variants"][1]["compare_at_price"],
        json!({"amount_minor": 3000, "currency": "USD"})
    );
    let small = p["variants"][0]["id"].as_str().expect("v").to_owned();

    // storefront sees it on shop A only
    let (s, list) = t
        .call(
            "GET",
            "/storefront/api/v1/products",
            Some("a.test"),
            None,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(list["items"].as_array().expect("items").len(), 1);
    assert_eq!(list["items"][0]["variants"][0]["available"], 5);
    let (_, other) = t
        .call(
            "GET",
            "/storefront/api/v1/products",
            Some("b.test"),
            None,
            None,
        )
        .await;
    assert_eq!(other["items"], json!([]));
    let (s, _) = t
        .call(
            "GET",
            "/storefront/api/v1/products/organic-tee",
            Some("b.test"),
            None,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let cart = t.cart("a.test", None, &small, 2).await;
    let (s, o) = t
        .call(
            "POST",
            &format!("/storefront/api/v1/carts/{cart}/checkout"),
            Some("a.test"),
            None,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{o}");
    assert_eq!(o["number"], 1001);
    assert_eq!(o["total"]["amount_minor"], 5000);
    assert_eq!(o["financial_status"], "pending");
    assert_eq!(o["shipping_address"]["city"], "London");
    assert_eq!(t.available(&tok, &small).await, (3, 2));

    // idempotent checkout; cart is closed for edits
    let (s, again) = t
        .call(
            "POST",
            &format!("/storefront/api/v1/carts/{cart}/checkout"),
            Some("a.test"),
            None,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(again["id"], o["id"]);
    assert_eq!(t.available(&tok, &small).await, (3, 2));
    let (s, _) = t
        .call(
            "POST",
            &format!("/storefront/api/v1/carts/{cart}/lines"),
            Some("a.test"),
            None,
            Some(json!({"variant_id": small, "quantity": 1})),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, g) = t
        .call(
            "GET",
            &format!("/storefront/api/v1/carts/{cart}/order"),
            Some("a.test"),
            None,
            None,
        )
        .await;
    assert_eq!((s, &g["id"]), (StatusCode::OK, &o["id"]));

    // pay offline, then fulfill
    let oid = o["id"].as_str().expect("oid");
    let (s, paid) = t
        .call(
            "POST",
            &format!("/admin/api/v1/orders/{oid}/transactions"),
            None,
            Some(&tok),
            Some(json!({"event": {"type": "captured", "amount_minor": 5000}, "reference": "cash"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{paid}");
    assert_eq!(paid["financial_status"], "paid");
    let (s, _) = t
        .call(
            "POST",
            &format!("/admin/api/v1/orders/{oid}/transactions"),
            None,
            Some(&tok),
            Some(json!({"event": {"type": "refunded", "amount_minor": 9999}, "reference": "x"})),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "over-refund rejected");
    let (s, f) = t
        .call(
            "POST",
            &format!("/admin/api/v1/orders/{oid}/fulfill"),
            None,
            Some(&tok),
            Some(json!({"tracking": "1Z"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{f}");
    assert_eq!(f["fulfillment_status"], "fulfilled");
    assert_eq!(t.available(&tok, &small).await, (3, 0));
    let kinds: Vec<&str> = f["events"]
        .as_array()
        .expect("ev")
        .iter()
        .filter_map(|e| e["kind"].as_str())
        .collect();
    assert_eq!(
        kinds,
        ["placed", "payment", "fulfilled"],
        "rejected manual txn rolls back"
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn oversell_rejected_and_cancel_restocks(pool: PgPool) {
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    let p = t.product(&tok).await;
    let medium = p["variants"][1]["id"].as_str().expect("v").to_owned(); // stock 1

    let big = t.cart("a.test", None, &medium, 2).await;
    let (s, e) = t
        .call(
            "POST",
            &format!("/storefront/api/v1/carts/{big}/checkout"),
            Some("a.test"),
            None,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "{e}");
    assert_eq!(e["error"]["code"], "conflict");
    assert_eq!(
        t.available(&tok, &medium).await,
        (1, 0),
        "failed checkout rolled back"
    );

    // two carts race for the last unit: exactly one wins
    let (c1, c2) = (
        t.cart("a.test", None, &medium, 1).await,
        t.cart("a.test", None, &medium, 1).await,
    );
    let (u1, u2) = (
        format!("/storefront/api/v1/carts/{c1}/checkout"),
        format!("/storefront/api/v1/carts/{c2}/checkout"),
    );
    let (r1, r2) = tokio::join!(
        t.call("POST", &u1, Some("a.test"), None, None),
        t.call("POST", &u2, Some("a.test"), None, None)
    );
    let mut codes = [r1.0, r2.0];
    codes.sort();
    assert_eq!(codes, [StatusCode::CREATED, StatusCode::CONFLICT]);
    let won = if r1.0 == StatusCode::CREATED {
        r1.1
    } else {
        r2.1
    };
    assert_eq!(t.available(&tok, &medium).await, (0, 1));

    let oid = won["id"].as_str().expect("id");
    let (s, c) = t
        .call(
            "POST",
            &format!("/admin/api/v1/orders/{oid}/cancel"),
            None,
            Some(&tok),
            Some(json!({"reason": "customer"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{c}");
    assert_eq!(
        (c["status"].as_str(), c["financial_status"].as_str()),
        (Some("cancelled"), Some("voided"))
    );
    assert_eq!(t.available(&tok, &medium).await, (1, 0));
    let (s, _) = t
        .call(
            "POST",
            &format!("/admin/api/v1/orders/{oid}/fulfill"),
            None,
            Some(&tok),
            Some(json!({})),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn customers_and_cart_ownership(pool: PgPool) {
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    let p = t.product(&tok).await;
    let small = p["variants"][0]["id"].as_str().expect("v").to_owned();

    let reg = json!({"email": "Bob@X.test", "password": "bob-password-1", "first_name": "Bob"});
    let (s, b) = t
        .call(
            "POST",
            "/storefront/api/v1/customers",
            Some("a.test"),
            None,
            Some(reg.clone()),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{b}");
    let bob = b["token"].as_str().expect("t").to_owned();
    let (s, _) = t
        .call(
            "POST",
            "/storefront/api/v1/customers",
            Some("a.test"),
            None,
            Some(reg),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, _) = t
        .call(
            "POST",
            "/storefront/api/v1/auth/login",
            Some("a.test"),
            None,
            Some(json!({"email": "bob@x.test", "password": "nope-nope-nope"})),
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, l) = t
        .call(
            "POST",
            "/storefront/api/v1/auth/login",
            Some("a.test"),
            None,
            Some(json!({"email": "bob@x.test", "password": "bob-password-1"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{l}");
    // token from shop A is not valid on shop B
    let (s, _) = t
        .call(
            "GET",
            "/storefront/api/v1/customers/me",
            Some("b.test"),
            Some(&bob),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    let (s, a) = t
        .call(
            "POST",
            "/storefront/api/v1/customers/me/addresses",
            Some("a.test"),
            Some(&bob),
            Some(serde_json::from_str(include_str!("fixtures/address.json")).expect("addr")),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{a}");
    assert_eq!(a["is_default"], true);

    let cart = t.cart("a.test", Some(&bob), &small, 1).await;
    let (s, _) = t
        .call(
            "GET",
            &format!("/storefront/api/v1/carts/{cart}"),
            Some("a.test"),
            None,
            None,
        )
        .await;
    assert_eq!(
        s,
        StatusCode::NOT_FOUND,
        "customer cart hidden from anonymous"
    );
    let (s, o) = t
        .call(
            "POST",
            &format!("/storefront/api/v1/carts/{cart}/checkout"),
            Some("a.test"),
            Some(&bob),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{o}");
    let (s, mine) = t
        .call(
            "GET",
            "/storefront/api/v1/customers/me/orders",
            Some("a.test"),
            Some(&bob),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(mine[0]["id"], o["id"]);
    let (s, _) = t
        .call(
            "POST",
            "/storefront/api/v1/auth/logout",
            Some("a.test"),
            Some(&bob),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = t
        .call(
            "GET",
            "/storefront/api/v1/customers/me",
            Some("a.test"),
            Some(&bob),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    // guest checkout creates an unregistered customer visible to admin
    let guest = t.cart("a.test", None, &small, 1).await;
    let (s, _) = t
        .call(
            "POST",
            &format!("/storefront/api/v1/carts/{guest}/checkout"),
            Some("a.test"),
            None,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::CREATED);
    let (_, cs) = t
        .call(
            "GET",
            "/admin/api/v1/customers?email=ADA@x.test",
            None,
            Some(&tok),
            None,
        )
        .await;
    assert_eq!(cs[0]["registered"], false);
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn rbac_and_tenant_isolation(pool: PgPool) {
    let t = T::new(pool).await;
    let a = t.admin("shop-a").await;
    let b = t.admin("shop-b").await;
    let p = t.product(&a).await;
    let pid = p["id"].as_str().expect("id");

    let (s, _) = t
        .call("GET", "/admin/api/v1/products", None, None, None)
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _) = t
        .call(
            "GET",
            &format!("/admin/api/v1/products/{pid}"),
            None,
            Some(&b),
            None,
        )
        .await;
    assert_eq!(
        s,
        StatusCode::NOT_FOUND,
        "shop B cannot read shop A's product"
    );
    let (s, _) = t
        .call(
            "DELETE",
            &format!("/admin/api/v1/products/{pid}"),
            None,
            Some(&b),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let (s, k) = t
        .call(
            "POST",
            "/admin/api/v1/api-keys",
            None,
            Some(&a),
            Some(json!({"name": "picker", "role": "staff"})),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{k}");
    let key = k["token"].as_str().expect("key");
    let (s, _) = t
        .call("GET", "/admin/api/v1/orders", None, Some(key), None)
        .await;
    assert_eq!(s, StatusCode::OK, "staff can read");
    let body: Value =
        serde_json::from_str(include_str!("fixtures/tee_product.json")).expect("fixture");
    let (s, e) = t
        .call(
            "POST",
            "/admin/api/v1/products",
            None,
            Some(key),
            Some(body),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{e}");
    let (s, _) = t
        .call(
            "POST",
            "/admin/api/v1/api-keys",
            None,
            Some(key),
            Some(json!({"name": "x", "role": "staff"})),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "keys cannot mint keys");

    // duplicate handle → 409, bad body → 422 JSON envelope
    let body: Value =
        serde_json::from_str(include_str!("fixtures/tee_product.json")).expect("fixture");
    let (s, _) = t
        .call("POST", "/admin/api/v1/products", None, Some(&a), Some(body))
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, e) = t
        .call(
            "POST",
            "/admin/api/v1/products",
            None,
            Some(&a),
            Some(json!({"title": ""})),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["error"]["code"], "invalid");
    t.pool.close().await;
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn openapi_served(pool: PgPool) {
    let t = T::new(pool).await;
    let (s, spec) = t.call("GET", "/openapi.json", None, None, None).await;
    assert_eq!(s, StatusCode::OK);
    let paths = spec["paths"].as_object().expect("paths");
    for p in [
        "/admin/api/v1/products",
        "/storefront/api/v1/carts/{id}/checkout",
        "/storefront/api/v1/products/{handle}",
    ] {
        assert!(paths.contains_key(p), "missing {p}");
    }
    assert!(spec["components"]["schemas"]["Money"].is_object());
}

async fn register_ada(t: &T, pw: &str) -> (StatusCode, Value) {
    let body = json!({"email": "ada@x.test", "password": pw, "first_name": "Eve"});
    t.call(
        "POST",
        "/storefront/api/v1/customers",
        Some("a.test"),
        None,
        Some(body),
    )
    .await
}

async fn my_orders(t: &T, tok: &str) -> usize {
    let (s, v) = t
        .call(
            "GET",
            "/storefront/api/v1/customers/me/orders",
            Some("a.test"),
            Some(tok),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v.as_array().expect("array").len()
}

async fn guest_checkout(t: &T, variant: &str) {
    let cart = t.cart("a.test", None, variant, 1).await;
    let (s, o) = t
        .call(
            "POST",
            &format!("/storefront/api/v1/carts/{cart}/checkout"),
            Some("a.test"),
            None,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{o}");
}

/// Unverified email must never link order history across accounts (guest ↔ registered).
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn guest_email_cannot_be_claimed_or_preempted(pool: PgPool) {
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    let p = t.product(&tok).await;
    let small = p["variants"][0]["id"].as_str().expect("v").to_owned();

    // A: victim checks out as guest first, attacker registers the same email afterwards.
    guest_checkout(&t, &small).await;
    let (s, b) = register_ada(&t, "attacker-pw-1").await;
    assert_eq!(s, StatusCode::CREATED, "{b}");
    let eve = b["token"].as_str().expect("t").to_owned();
    assert_eq!(my_orders(&t, &eve).await, 0, "claimed guest history");

    // B: the email is now registered; a later guest checkout must not attach to that account.
    guest_checkout(&t, &small).await;
    assert_eq!(
        my_orders(&t, &eve).await,
        0,
        "guest order leaked to registered account"
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn fulfilled_order_cannot_be_cancelled(pool: PgPool) {
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    let p = t.product(&tok).await;
    let small = p["variants"][0]["id"].as_str().expect("v").to_owned();
    let cart = t.cart("a.test", None, &small, 1).await;
    let (s, o) = t
        .call(
            "POST",
            &format!("/storefront/api/v1/carts/{cart}/checkout"),
            Some("a.test"),
            None,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{o}");
    let oid = o["id"].as_str().expect("id");
    let (s, v) = t
        .call(
            "POST",
            &format!("/admin/api/v1/orders/{oid}/fulfill"),
            None,
            Some(&tok),
            Some(json!({})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, v) = t
        .call(
            "POST",
            &format!("/admin/api/v1/orders/{oid}/cancel"),
            None,
            Some(&tok),
            Some(json!({"reason": "oops"})),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    let (_, committed) = t.available(&tok, &small).await;
    assert_eq!(committed, 0, "shipped stock not double-counted");
}
