//! End-to-end API tests against a real Postgres (sqlx::test makes a fresh DB per test).
//! Run: `just api-test` (needs DATABASE_URL).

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

fn mem_cfg() -> Config {
    Config {
        media_store: "memory:".into(),
        ..Config::default()
    }
}

struct T {
    app: Router,
    pool: PgPool,
}

impl T {
    async fn new(pool: PgPool) -> Self {
        Self::with_cfg(pool, mem_cfg()).await
    }

    async fn with_cfg(pool: PgPool, cfg: Config) -> Self {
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
        let app = app(AppState::new(pool.clone(), cfg).expect("state"));
        T { app, pool }
    }

    /// Like `new`, with Stripe at `stripe_api` (a wiremock server).
    async fn with_stripe(pool: PgPool, stripe_api: String) -> Self {
        let t = Self::new(pool).await;
        let cfg = commercerack_payments::Config {
            stripe_secret_key: "sk_test_x".into(),
            stripe_webhook_secret: "whsec_x".into(),
            stripe_api_base: Some(stripe_api),
            ..commercerack_payments::Config::default()
        };
        let pay = commercerack_payments::PaymentsState::new(t.pool.clone(), cfg).expect("pay");
        let st = AppState::new(t.pool.clone(), mem_cfg()).expect("state");
        T {
            app: commercerack_api::app_with(st, Some(pay)),
            pool: t.pool,
        }
    }

    /// Order of `qty` tees in shop-a, placed by a guest; returns the staff view.
    async fn order(&self, tok: &str, variant: &str, qty: i64) -> Value {
        let cart = self.cart("a.test", None, variant, qty).await;
        let (s, o) = self
            .call(
                "POST",
                &format!("/storefront/api/v1/carts/{cart}/checkout"),
                Some("a.test"),
                None,
                None,
            )
            .await;
        assert_eq!(s, StatusCode::CREATED, "{o}");
        let (s, o) = self.desk(tok, "GET", &o, "", None).await;
        assert_eq!(s, StatusCode::OK, "{o}");
        o
    }

    /// `/orders/{id}{path}` as staff.
    async fn desk(
        &self,
        tok: &str,
        method: &str,
        order: &Value,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let id = order["id"].as_str().expect("order id");
        let uri = format!("/admin/api/v1/orders/{id}{path}");
        self.call(method, &uri, None, Some(tok), body).await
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

    /// Raw request → (status, content-type, body bytes).
    async fn raw(&self, req: Request<Body>) -> (StatusCode, String, Vec<u8>) {
        let res = self.app.clone().oneshot(req).await.expect("response");
        let ct = res
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        let status = res.status();
        let b = res.into_body().collect().await.expect("body").to_bytes();
        (status, ct, b.to_vec())
    }

    /// Multipart upload of `bytes` as part `file` (declared `ct`) + `alt`.
    async fn upload(
        &self,
        product: &str,
        tok: &str,
        ct: &str,
        bytes: &[u8],
        alt: &str,
    ) -> (StatusCode, Value) {
        let mut body = Vec::new();
        body.extend_from_slice(
            format!("--XB\r\nContent-Disposition: form-data; name=\"alt\"\r\n\r\n{alt}\r\n")
                .as_bytes(),
        );
        body.extend_from_slice(format!("--XB\r\nContent-Disposition: form-data; name=\"file\"; filename=\"f\"\r\nContent-Type: {ct}\r\n\r\n").as_bytes());
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\r\n--XB--\r\n");
        let req = Request::post(format!("/admin/api/v1/products/{product}/media"))
            .header("authorization", format!("Bearer {tok}"))
            .header("content-type", "multipart/form-data; boundary=XB")
            .body(Body::from(body))
            .expect("req");
        let (s, _, b) = self.raw(req).await;
        (s, serde_json::from_slice(&b).unwrap_or(Value::Null))
    }

    /// Outbox topics for an aggregate, oldest first (superuser pool: bypasses RLS).
    async fn outbox(&self, aggregate: &str) -> Vec<String> {
        sqlx::query_scalar(
            "SELECT topic FROM outbox_events WHERE aggregate_id = $1::uuid ORDER BY id",
        )
        .bind(aggregate)
        .fetch_all(&self.pool)
        .await
        .expect("outbox")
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
    // 🦨 was ["placed", "payment", "fulfilled"] ("rejected manual txn rolls back"); PR 6 follow-up: the
    // rejected over-refund keeps its timeline (audit) entry, state unchanged (rejected_payment_event_keeps_audit_record)
    assert_eq!(
        kinds,
        ["placed", "payment", "payment", "fulfilled"],
        "rejected manual txn keeps its audit entry"
    );
    let (s, _) = t
        .call(
            "POST",
            &format!("/admin/api/v1/orders/{oid}/fulfill"),
            None,
            Some(&tok),
            Some(json!({})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "re-fulfill is a no-op");
    assert_eq!(
        t.outbox(oid).await,
        [
            "order.created",
            "email.order_confirmation",
            "order.paid",
            "order.fulfilled"
        ],
        "one outbox event per state change, none for rejected/no-op calls"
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
    assert_eq!(t.outbox(oid).await, ["order.created", "order.cancelled"]);
    let lost = if r1.0 == StatusCode::CREATED { c2 } else { c1 };
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM outbox_events")
        .fetch_one(&t.pool)
        .await
        .expect("n");
    assert_eq!(n, 2, "failed checkouts ({lost}, oversell) leave no event");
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

    // qwen4 review: a late capture on a cancelled order is rejected, not booked as paid
    let (s, _) = t
        .call(
            "POST",
            &format!("/admin/api/v1/orders/{oid}/transactions"),
            None,
            Some(&tok),
            Some(json!({"event": {"type": "captured", "amount_minor": 2700}, "reference": "late"})),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "late capture on cancelled order");
    let (_, o) = t
        .call(
            "GET",
            &format!("/admin/api/v1/orders/{oid}"),
            None,
            Some(&tok),
            None,
        )
        .await;
    assert_eq!(o["financial_status"], "voided");
    // qwen4 review: set_available delta overflow → 422, not a panic/500
    let (s, e) = t
        .call(
            "PUT",
            &format!("/admin/api/v1/variants/{medium}/inventory"),
            None,
            Some(&tok),
            Some(json!({"available": i32::MIN})),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
    assert_eq!(t.available(&tok, &medium).await, (1, 0));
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
    // qwen4 review: negative initial stock is rejected
    let mut neg: Value =
        serde_json::from_str(include_str!("fixtures/tee_product.json")).expect("fixture");
    neg["handle"] = json!("neg-stock");
    neg["variants"][0]["inventory_quantity"] = json!(-1);
    let (s, _) = t
        .call("POST", "/admin/api/v1/products", None, Some(&a), Some(neg))
        .await;
    assert_eq!(
        s,
        StatusCode::UNPROCESSABLE_ENTITY,
        "negative inventory_quantity"
    );
    t.pool.close().await;
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn openapi_served(pool: PgPool) {
    let cfg = Config {
        serve_docs: true,
        ..mem_cfg()
    };
    let t = T::with_cfg(pool, cfg).await;
    let (s, spec) = t.call("GET", "/openapi.json", None, None, None).await;
    assert_eq!(s, StatusCode::OK);
    let paths = spec["paths"].as_object().expect("paths");
    for p in [
        "/admin/api/v1/products",
        "/storefront/api/v1/carts/{id}/checkout",
        "/storefront/api/v1/products/{handle}",
        "/storefront/api/v1/carts/{id}/shipping_rates",
        "/admin/api/v1/shipping_zones/{id}",
        "/admin/api/v1/shipping_rates",
        "/admin/api/v1/tax_rates/{id}",
        "/storefront/api/v1/payments/intents",
        "/storefront/api/v1/payments/config",
        "/admin/api/v1/products/{id}/media",
        "/admin/api/v1/products/{id}/media/{media_id}",
        "/storefront/api/v1/carts/{id}/discount_codes",
        "/storefront/api/v1/carts/{id}/discount_codes/{code}",
        "/storefront/api/v1/carts/{id}/gift_cards",
        "/storefront/api/v1/carts/{id}/gift_cards/{gift_card_id}",
        "/admin/api/v1/discount_codes/{id}",
        "/admin/api/v1/gift_cards/{id}/adjustments",
    ] {
        assert!(paths.contains_key(p), "missing {p}");
    }
    assert!(spec["components"]["schemas"]["Money"].is_object());
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn shipping_and_tax_flow_into_checkout(pool: PgPool) {
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    let p = t.product(&tok).await;
    let small = p["variants"][0]["id"].as_str().expect("v").to_owned();
    let (s, v) = t
        .call(
            "PATCH",
            &format!("/admin/api/v1/variants/{small}"),
            None,
            Some(&tok),
            Some(json!({"weight_g": 3000})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");

    // admin setup from fixture
    let f: Value = serde_json::from_str(include_str!("fixtures/shipping_tax.json")).expect("fx");
    let mut zones = std::collections::HashMap::new();
    for z in f["zones"].as_array().expect("zones") {
        let (s, v) = t
            .call(
                "POST",
                "/admin/api/v1/shipping_zones",
                None,
                Some(&tok),
                Some(z.clone()),
            )
            .await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
        zones.insert(v["name"].as_str().expect("n").to_owned(), v["id"].clone());
    }
    assert_eq!(zones.len(), 2);
    let mut rates = std::collections::HashMap::new();
    for r in f["rates"].as_array().expect("rates") {
        let mut body = r.clone();
        body["zone_id"] = zones[r["zone"].as_str().expect("zone")].clone();
        let (s, v) = t
            .call(
                "POST",
                "/admin/api/v1/shipping_rates",
                None,
                Some(&tok),
                Some(body),
            )
            .await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
        rates.insert(v["name"].as_str().expect("n").to_owned(), v["id"].clone());
    }
    for r in f["tax_rates"].as_array().expect("tax") {
        let (s, v) = t
            .call(
                "POST",
                "/admin/api/v1/tax_rates",
                None,
                Some(&tok),
                Some(r.clone()),
            )
            .await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
    }
    let (s, _) = t
        .call(
            "POST",
            "/admin/api/v1/tax_rates",
            None,
            Some(&tok),
            Some(f["tax_rates"][0].clone()),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "one rate per country/province");
    let (s, e) = t
        .call(
            "POST",
            "/admin/api/v1/shipping_zones",
            None,
            Some(&tok),
            Some(json!({"name": "Nowhere", "countries": ["ZZ"]})),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");

    // staff key reads, cannot write; shop B sees nothing
    let (_, k) = t
        .call(
            "POST",
            "/admin/api/v1/api-keys",
            None,
            Some(&tok),
            Some(json!({"name": "s", "role": "staff"})),
        )
        .await;
    let key = k["token"].as_str().expect("key");
    let (s, list) = t
        .call("GET", "/admin/api/v1/shipping_rates", None, Some(key), None)
        .await;
    assert_eq!(
        (s, list.as_array().map(Vec::len)),
        (StatusCode::OK, Some(5))
    );
    let (s, _) = t
        .call(
            "POST",
            "/admin/api/v1/tax_rates",
            None,
            Some(key),
            Some(json!({"country": "FR", "rate_bps": 2000, "name": "TVA"})),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let b = t.admin("shop-b").await;
    let (_, other) = t
        .call("GET", "/admin/api/v1/shipping_zones", None, Some(&b), None)
        .await;
    assert_eq!(other, json!([]));

    // storefront: no address → 422
    let (_, c) = t
        .call(
            "POST",
            "/storefront/api/v1/carts",
            Some("a.test"),
            None,
            None,
        )
        .await;
    let bare = c["id"].as_str().expect("id");
    let (s, _) = t
        .call(
            "GET",
            &format!("/storefront/api/v1/carts/{bare}/shipping_rates"),
            Some("a.test"),
            None,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    // GB cart: 2 × 2500, 6000 g
    let cart = t.cart("a.test", None, &small, 2).await;
    let (s, q) = t
        .call(
            "GET",
            &format!("/storefront/api/v1/carts/{cart}/shipping_rates"),
            Some("a.test"),
            None,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{q}");
    let quoted: Vec<(&str, i64)> = q
        .as_array()
        .expect("quotes")
        .iter()
        .map(|r| {
            (
                r["name"].as_str().expect("n"),
                r["price"]["amount_minor"].as_i64().expect("p"),
            )
        })
        .collect();
    assert_eq!(
        quoted,
        [
            ("Standard", 500),
            ("Express", 1500),
            ("Heavy freight", 3000)
        ]
    );

    // the admin's preview: the shared rules on the lists as the admin reads them
    let list = async |path: &str| t.adm(&tok, StatusCode::OK, "GET", path, None).await;
    let estimates = commercerack_rules::quote::estimate::<String>(
        &serde_json::from_value(json!(
            {"subtotal_minor": 5000, "weight_g": 6000, "country": "GB", "province": ""}
        ))
        .expect("basket"),
        &serde_json::from_value::<Vec<_>>(list("/shipping_zones").await).expect("zones"),
        &serde_json::from_value::<Vec<_>>(list("/shipping_rates").await).expect("rates"),
        &serde_json::from_value::<Vec<_>>(list("/tax_rates").await).expect("taxes"),
    )
    .expect("estimates");
    let estimates: Vec<_> = estimates
        .iter()
        .map(|e| {
            let q = e.shipping.as_ref().expect("ships");
            (
                &*q.name,
                q.price_minor,
                e.taxes[0].amount_minor,
                e.total_minor,
            )
        })
        .collect();
    assert_eq!(
        estimates,
        [
            ("Standard", 500, 1100, 6600), // = the checkout below
            ("Express", 1500, 1300, 7800),
            ("Heavy freight", 3000, 1600, 9600)
        ]
    );

    let checkout = format!("/storefront/api/v1/carts/{cart}/checkout");
    let (s, e) = t.call("POST", &checkout, Some("a.test"), None, None).await;
    assert_eq!(
        s,
        StatusCode::UNPROCESSABLE_ENTITY,
        "rate required once rates exist: {e}"
    );
    let patch = format!("/storefront/api/v1/carts/{cart}");
    let (s, _) = t
        .call(
            "PATCH",
            &patch,
            Some("a.test"),
            None,
            Some(json!({"shipping_rate_id": rates["Ground"]})),
        )
        .await;
    assert_eq!(
        s,
        StatusCode::UNPROCESSABLE_ENTITY,
        "US rate not valid for a GB address"
    );
    let (s, c) = t
        .call(
            "PATCH",
            &patch,
            Some("a.test"),
            None,
            Some(json!({"shipping_rate_id": rates["Standard"]})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{c}");
    assert_eq!(c["shipping_rate"]["name"], "Standard");
    assert_eq!(c["weight_g"], 6000);
    assert_eq!(c["tax_lines"][0]["name"], "VAT");
    let amounts = |v: &Value| {
        ["subtotal", "shipping", "tax", "total"].map(|k| v[k]["amount_minor"].as_i64().expect(k))
    };
    // VAT 20% on 5000 + 500 shipping = 1100
    assert_eq!(amounts(&c["totals"]), [5000, 500, 1100, 6600]);

    let (s, o) = t.call("POST", &checkout, Some("a.test"), None, None).await;
    assert_eq!(s, StatusCode::CREATED, "{o}");
    assert_eq!(amounts(&o), [5000, 500, 1100, 6600]);
    assert_eq!(o["events"][0]["data"]["shipping_rate"]["name"], "Standard");

    // payment: amount due = order total incl. shipping + tax (Stripe stubbed by wiremock)
    let order_id = o["id"].as_str().expect("order id");
    let stripe = wiremock::MockServer::start().await;
    wiremock::Mock::given(wiremock::matchers::path("/v1/payment_intents"))
        .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(json!({
            "id": "pi_e2e", "object": "payment_intent", "amount": 6600, "currency": "usd",
            "client_secret": "pi_e2e_secret_x", "livemode": false, "status": "requires_payment_method",
            "capture_method": "automatic", "confirmation_method": "automatic", "created": 1,
            "metadata": {}, "payment_method_types": ["card"], "amount_capturable": 0, "amount_received": 0
        })))
        .mount(&stripe)
        .await;
    let pay = commercerack_payments::PaymentsState::new(
        t.pool.clone(),
        commercerack_payments::Config {
            stripe_secret_key: "sk_test_x".into(),
            stripe_publishable_key: "pk_test_x".into(),
            stripe_webhook_secret: "whsec_x".into(),
            stripe_api_base: Some(stripe.uri()),
            ..Default::default()
        },
    )
    .expect("payments");
    let app = commercerack_api::app_with(
        AppState::new(t.pool.clone(), mem_cfg()).expect("state"),
        Some(pay),
    );
    let req = Request::post("/storefront/api/v1/payments/intents")
        .header("x-shop-domain", "a.test")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({ "order_id": order_id, "cart_id": cart }).to_string(), // guest: cart id is the capability
        ))
        .expect("req");
    let res = app.oneshot(req).await.expect("resp");
    let st = res.status();
    let body: Value =
        serde_json::from_slice(&res.into_body().collect().await.expect("b").to_bytes())
            .unwrap_or(Value::Null);
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(body["amount_minor"], 6600);
    let sent = stripe.received_requests().await.expect("rec");
    let form = String::from_utf8_lossy(&sent[0].body).into_owned();
    assert!(form.split('&').any(|kv| kv == "amount=6600"), "{form}");
}

fn strs(v: &Value) -> Vec<String> {
    serde_json::from_value(v.clone()).expect("string array")
}

fn handles(v: &Value) -> Vec<String> {
    v.as_array()
        .expect("array")
        .iter()
        .map(|p| p["handle"].as_str().expect("handle").to_owned())
        .collect()
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn collection_order_and_search(pool: PgPool) {
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    let f: Value = serde_json::from_str(include_str!("fixtures/search_catalog.json")).expect("fx");
    let mut ids = std::collections::HashMap::new();
    for p in f["products"].as_array().expect("products") {
        let (s, v) = t
            .call(
                "POST",
                "/admin/api/v1/products",
                None,
                Some(&tok),
                Some(p.clone()),
            )
            .await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
        ids.insert(v["handle"].as_str().expect("h").to_owned(), v["id"].clone());
    }
    let (s, c) = t
        .call(
            "POST",
            "/admin/api/v1/collections",
            None,
            Some(&tok),
            Some(f["collection"].clone()),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{c}");
    let order: Vec<Value> = f["collection_order"]
        .as_array()
        .expect("order")
        .iter()
        .map(|h| ids[h.as_str().expect("h")].clone())
        .collect();
    let (s, v) = t
        .call(
            "PUT",
            &format!(
                "/admin/api/v1/collections/{}/products",
                c["id"].as_str().expect("id")
            ),
            None,
            Some(&tok),
            Some(json!({"product_ids": order})),
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT, "{v}");
    let want = strs(&f["storefront_collection_order"]);

    // /products?collection= follows admin position (not id order), keyset pages included
    let tr = &t;
    let sf = |uri: String| async move { tr.call("GET", &uri, Some("a.test"), None, None).await };
    let (s, all) = sf("/storefront/api/v1/products?collection=featured".into()).await;
    assert_eq!(s, StatusCode::OK, "{all}");
    assert_eq!(handles(&all["items"]), want);
    let (_, p1) = sf("/storefront/api/v1/products?collection=FEATURED&limit=2".into()).await;
    assert_eq!(handles(&p1["items"]), want[..2]);
    let after = p1["next"].as_str().expect("next");
    let (_, p2) = sf(format!(
        "/storefront/api/v1/products?collection=featured&limit=2&after={after}"
    ))
    .await;
    assert_eq!(handles(&p2["items"]), want[2..]);
    assert_eq!(p2["next"], Value::Null);

    // collection detail embeds the first page of products in the same order and shape
    let (s, d) = sf("/storefront/api/v1/collections/featured".into()).await;
    assert_eq!(s, StatusCode::OK, "{d}");
    assert_eq!(d["handle"], "featured");
    assert_eq!(handles(&d["products"]), want);
    assert_eq!(d["products"][0], all["items"][0]);
    assert_eq!(d["products_next"], Value::Null);
    let (_, d1) = sf("/storefront/api/v1/collections/featured?limit=1".into()).await;
    assert_eq!(handles(&d1["products"]), want[..1]);
    assert_eq!(d1["products_next"], d1["products"][0]["id"]);

    // search: title, description, tags (full-text) + SKU substring
    for c in f["search"].as_array().expect("search") {
        let q = c["q"].as_str().expect("q");
        let enc: String = q
            .bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() {
                    (b as char).to_string()
                } else {
                    format!("%{b:02X}")
                }
            })
            .collect();
        let (s, r) = sf(format!("/storefront/api/v1/products?q={enc}")).await;
        assert_eq!(s, StatusCode::OK, "{r}");
        assert_eq!(
            handles(&r["items"]),
            strs(&c["want"]),
            "q={q} ({})",
            c["why"]
        );
    }
    for c in f["admin_search"].as_array().expect("admin") {
        let (s, r) = t
            .call(
                "GET",
                &format!("/admin/api/v1/products?q={}", c["q"].as_str().expect("q")),
                None,
                Some(&tok),
                None,
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{r}");
        let mut got = handles(&r["items"]);
        got.sort();
        let mut want = strs(&c["want"]);
        want.sort();
        assert_eq!(got, want);
    }
    // other tenant sees nothing
    let (_, b) = t
        .call(
            "GET",
            "/storefront/api/v1/products?q=tee",
            Some("b.test"),
            None,
            None,
        )
        .await;
    assert_eq!(b["items"], json!([]));
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn payments_mounted_only_when_configured(pool: PgPool) {
    let state = AppState::new(pool.clone(), mem_cfg()).expect("state");
    let get = |app: Router| async move {
        let req = Request::get("/storefront/api/v1/payments/config")
            .body(Body::empty())
            .expect("req");
        app.oneshot(req).await.expect("resp").status()
    };
    assert_eq!(get(app(state.clone())).await, StatusCode::NOT_FOUND);
    let cfg = commercerack_payments::Config {
        stripe_secret_key: "sk_test_123".into(),
        stripe_publishable_key: "pk_test_123".into(),
        stripe_webhook_secret: "whsec_x".into(),
        ..Default::default()
    };
    let p = commercerack_payments::PaymentsState::new(pool, cfg).expect("payments");
    let mounted = commercerack_api::app_with(state, Some(p));
    assert_eq!(get(mounted.clone()).await, StatusCode::OK);
    let hook = Request::post("/webhooks/stripe")
        .header("stripe-signature", "t=1,v1=00")
        .body(Body::from("{}"))
        .expect("req");
    assert_eq!(
        mounted.oneshot(hook).await.expect("resp").status(),
        StatusCode::BAD_REQUEST
    );
}

fn png(w: u32, h: u32) -> Vec<u8> {
    let img = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        w,
        h,
        image::Rgb([200, 30, 30]),
    ));
    let mut b = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut b), image::ImageFormat::Png)
        .expect("png");
    b
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn product_media_upload_serve_delete(pool: PgPool) {
    let cfg = Config {
        media_max_bytes: 64 * 1024,
        ..mem_cfg()
    };
    let t = T::with_cfg(pool, cfg).await;
    let tok = t.admin("shop-a").await;
    let p = t.product(&tok).await;
    let pid = p["id"].as_str().expect("id");
    assert_eq!(p["media"], json!([]), "additive field present and empty");
    let img = png(800, 400);

    // rejections: type allow-list, magic bytes, size, auth, tenant
    let jpeg_magic = [0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10];
    for (ct, bytes, why) in [
        ("image/png", &jpeg_magic[..], "declared png, bytes jpeg"),
        (
            "image/svg+xml",
            b"<svg onload=alert(1)>".as_slice(),
            "svg not allowed",
        ),
        ("text/html", b"<html>".as_slice(), "html"),
        ("image/png", b"<html>".as_slice(), "html claiming png"),
        ("image/png", &[0u8; 0][..], "empty"),
    ] {
        let (s, e) = t.upload(pid, &tok, ct, bytes, "x").await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{why}: {e}");
    }
    let big = vec![0x89u8; 70 * 1024];
    let (s, e) = t.upload(pid, &tok, "image/png", &big, "x").await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
    assert!(
        e["error"]["message"]
            .as_str()
            .expect("m")
            .contains("limit is 65536"),
        "{e}"
    );
    let (_, k) = t
        .call(
            "POST",
            "/admin/api/v1/api-keys",
            None,
            Some(&tok),
            Some(json!({"name": "s", "role": "staff"})),
        )
        .await;
    let (s, _) = t
        .upload(
            pid,
            k["token"].as_str().expect("key"),
            "image/png",
            &img,
            "x",
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let b = t.admin("shop-b").await;
    let (s, _) = t.upload(pid, &b, "image/png", &img, "x").await;
    assert_eq!(s, StatusCode::NOT_FOUND, "other shop's product");

    // accepted
    let (s, m) = t.upload(pid, &tok, "image/png", &img, "Red tee").await;
    assert_eq!(s, StatusCode::CREATED, "{m}");
    assert_eq!(
        (m["width"].as_i64(), m["height"].as_i64(), m["alt"].as_str()),
        (Some(800), Some(400), Some("Red tee"))
    );
    let url = m["url"].as_str().expect("url").to_owned();
    assert!(
        url.starts_with("/media/") && url.rsplit_once('.').map(|x| x.1) == Some("png"),
        "{url}"
    );
    let (s, m2) = t.upload(pid, &tok, "image/png", &png(10, 10), "").await;
    assert_eq!(s, StatusCode::CREATED, "{m2}");

    // storefront JSON (Vue storefront): media in upload order, {url, alt, width, height}
    let (s, sp) = t
        .call(
            "GET",
            "/storefront/api/v1/products/organic-tee",
            Some("a.test"),
            None,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{sp}");
    assert_eq!(sp["media"].as_array().map(Vec::len), Some(2));
    assert_eq!(sp["media"][0], m);
    let (_, list) = t
        .call(
            "GET",
            "/storefront/api/v1/products",
            Some("a.test"),
            None,
            None,
        )
        .await;
    assert_eq!(list["items"][0]["media"][1]["id"], m2["id"]);

    // served from the local store
    let (s, ct, body) = t
        .raw(Request::get(&url).body(Body::empty()).expect("r"))
        .await;
    assert_eq!((s, ct.as_str()), (StatusCode::OK, "image/png"));
    assert_eq!(body, img);
    let thumb = m["thumbnail_url"].as_str().expect("thumb");
    let (s, _, tb) = t
        .raw(Request::get(thumb).body(Body::empty()).expect("r"))
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        commercerack_media::dimensions(&tb, commercerack_media::sniff(&tb).expect("img")),
        Ok((400, 200))
    );
    for bad in ["/media/../etc/passwd", "/media/x/y.txt", "/media/nope.png"] {
        let (s, _, _) = t
            .raw(Request::get(bad).body(Body::empty()).expect("r"))
            .await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{bad}");
    }

    // delete removes row + objects
    let mid = m["id"].as_str().expect("mid");
    let del = format!("/admin/api/v1/products/{pid}/media/{mid}");
    let (s, _) = t.call("DELETE", &del, None, Some(&tok), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = t.call("DELETE", &del, None, Some(&tok), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _, _) = t
        .raw(Request::get(&url).body(Body::empty()).expect("r"))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (_, sp) = t
        .call(
            "GET",
            "/storefront/api/v1/products/organic-tee",
            Some("a.test"),
            None,
            None,
        )
        .await;
    assert_eq!(sp["media"].as_array().map(Vec::len), Some(1));
    // deleting the product removes the remaining objects
    let (s, _) = t
        .call(
            "DELETE",
            &format!("/admin/api/v1/products/{pid}"),
            None,
            Some(&tok),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _, _) = t
        .raw(
            Request::get(m2["url"].as_str().expect("u"))
                .body(Body::empty())
                .expect("r"),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

/// [subtotal, discount, shipping, tax, total]
fn five(v: &Value) -> [i64; 5] {
    ["subtotal", "discount", "shipping", "tax", "total"]
        .map(|k| v[k]["amount_minor"].as_i64().expect(k))
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
#[allow(clippy::too_many_lines)] // one storyline: setup → pricing order → tender → limits → cancel
async fn discounts_and_gift_cards(pool: PgPool) {
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    let p = t.product(&tok).await;
    let small = p["variants"][0]["id"].as_str().expect("v").to_owned();
    let f: Value = serde_json::from_str(include_str!("fixtures/promo.json")).expect("fx");
    let st: Value = serde_json::from_str(include_str!("fixtures/shipping_tax.json")).expect("fx");
    let admin = |m: &'static str, u: String, b: Option<Value>| {
        let tok = tok.clone();
        let t = &t;
        async move { t.call(m, &u, None, Some(&tok), b).await }
    };

    // shipping (UK Standard 500, free over 10000) + VAT 20% incl. shipping
    let (_, z) = admin(
        "POST",
        "/admin/api/v1/shipping_zones".into(),
        Some(st["zones"][0].clone()),
    )
    .await;
    let mut rate = st["rates"][0].clone();
    rate["zone_id"] = z["id"].clone();
    let (_, std_rate) = admin("POST", "/admin/api/v1/shipping_rates".into(), Some(rate)).await;
    let (s, _) = admin(
        "POST",
        "/admin/api/v1/tax_rates".into(),
        Some(st["tax_rates"][0].clone()),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);

    // admin discount CRUD
    for d in f["discounts"].as_array().expect("d") {
        let (s, v) = admin(
            "POST",
            "/admin/api/v1/discount_codes".into(),
            Some(d.clone()),
        )
        .await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
    }
    for c in f["invalid_discounts"].as_array().expect("inv") {
        let (s, v) = admin(
            "POST",
            "/admin/api/v1/discount_codes".into(),
            Some(c["body"].clone()),
        )
        .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{}: {v}", c["why"]);
    }
    let (s, _) = admin(
        "POST",
        "/admin/api/v1/discount_codes".into(),
        Some(f["discounts"][0].clone()),
    )
    .await;
    assert_eq!(
        s,
        StatusCode::CONFLICT,
        "codes are unique per shop, case-insensitive"
    );
    let (_, list) = admin("GET", "/admin/api/v1/discount_codes".into(), None).await;
    let codes: Vec<&str> = list
        .as_array()
        .expect("l")
        .iter()
        .filter_map(|d| d["code"].as_str())
        .collect();
    assert_eq!(codes, ["SAVE10", "FIVER", "ONCE", "LATER"]);
    let (_, k) = admin(
        "POST",
        "/admin/api/v1/api-keys".into(),
        Some(json!({"name": "s", "role": "staff"})),
    )
    .await;
    let (s, _) = t
        .call(
            "POST",
            "/admin/api/v1/discount_codes",
            None,
            k["token"].as_str(),
            Some(json!({"code": "S", "kind": "fixed", "value": 1})),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let b = t.admin("shop-b").await;
    let (_, other) = t
        .call("GET", "/admin/api/v1/discount_codes", None, Some(&b), None)
        .await;
    assert_eq!(other, json!([]), "tenant isolated");

    // pricing order: discount → shipping → tax
    let cart = t.cart("a.test", None, &small, 4).await;
    let cu = format!("/storefront/api/v1/carts/{cart}");
    let sf = |m: &'static str, u: String, b: Option<Value>| {
        let t = &t;
        async move { t.call(m, &u, Some("a.test"), None, b).await }
    };
    let (_, c) = sf(
        "PATCH",
        cu.clone(),
        Some(json!({"shipping_rate_id": std_rate["id"]})),
    )
    .await;
    assert_eq!(
        five(&c["totals"]).to_vec(),
        strs_i64(&f["ordering"]["before"])
    );
    let (s, c) = sf(
        "POST",
        format!("{cu}/discount_codes"),
        Some(json!({"code": " save10 "})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{c}");
    assert_eq!(
        five(&c["totals"]).to_vec(),
        strs_i64(&f["ordering"]["after"]),
        "{}",
        f["ordering"]["why"]
    );
    assert_eq!(c["discount_codes"][0]["code"], "SAVE10");
    assert_eq!(c["discount_codes"][0]["applicable"], true);
    assert_eq!(c["shipping_rate"]["price"]["amount_minor"], 500);
    let (_, q) = sf("GET", format!("{cu}/shipping_rates"), None).await;
    assert_eq!(
        q[0]["price"]["amount_minor"], 500,
        "quotes use the discounted subtotal"
    );
    for (code, why) in [
        ("LATER", "not active yet"),
        ("NOPE", "unknown discount code"),
    ] {
        let (s, e) = sf(
            "POST",
            format!("{cu}/discount_codes"),
            Some(json!({"code": code})),
        )
        .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
        assert!(
            e["error"]["message"].as_str().expect("m").contains(why),
            "{e}"
        );
    }
    let (_, c) = sf("GET", cu.clone(), None).await;
    assert_eq!(
        c["discount_codes"][0]["code"], "SAVE10",
        "failed apply rolled back"
    );

    // gift card: issued once with code, applied as tender
    let (s, g) = admin(
        "POST",
        "/admin/api/v1/gift_cards".into(),
        Some(json!({"initial_minor": 5000, "note": "promo"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{g}");
    let code = g["code"].as_str().expect("code").to_owned();
    let gid = g["id"].as_str().expect("gid").to_owned();
    let (_, gl) = admin("GET", "/admin/api/v1/gift_cards".into(), None).await;
    assert!(gl[0].get("code").is_none(), "code never listed");
    let typed = code.replace('-', "").to_lowercase();
    let (s, c) = sf(
        "POST",
        format!("{cu}/gift_cards"),
        Some(json!({"code": typed})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{c}");
    assert_eq!(c["gift_cards"][0]["amount"]["amount_minor"], 5000);
    assert_eq!(
        (
            c["totals"]["gift_cards"]["amount_minor"].as_i64(),
            c["totals"]["due"]["amount_minor"].as_i64()
        ),
        (Some(5000), Some(6400))
    );
    let (s, _) = sf(
        "POST",
        format!("{cu}/gift_cards"),
        Some(json!({"code": "AAAA-BBBB-CCCC-DDDD"})),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    // checkout: discount redeemed, gift card debited and captured
    let (s, o) = sf("POST", format!("{cu}/checkout"), None).await;
    assert_eq!(s, StatusCode::CREATED, "{o}");
    assert_eq!(five(&o).to_vec(), strs_i64(&f["ordering"]["after"]));
    assert_eq!(
        (
            o["paid"]["amount_minor"].as_i64(),
            o["financial_status"].as_str()
        ),
        (Some(5000), Some("partially_paid"))
    );
    let oid = o["id"].as_str().expect("oid").to_owned();
    let (_, gd) = admin("GET", format!("/admin/api/v1/gift_cards/{gid}"), None).await;
    assert_eq!(gd["balance"]["amount_minor"], 0);
    let (_, d) = admin(
        "GET",
        format!(
            "/admin/api/v1/discount_codes/{}",
            list[0]["id"].as_str().expect("id")
        ),
        None,
    )
    .await;
    assert_eq!(d["usage_count"], 1);
    assert_eq!(
        t.outbox(&oid).await,
        ["order.created", "email.order_confirmation"],
        "partially paid: no order.paid"
    );

    // cancel credits the gift card back
    let (s, c) = admin(
        "POST",
        format!("/admin/api/v1/orders/{oid}/cancel"),
        Some(json!({"reason": "test"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{c}");
    assert_eq!(c["financial_status"], "refunded");
    let (_, gd) = admin("GET", format!("/admin/api/v1/gift_cards/{gid}"), None).await;
    assert_eq!(gd["balance"]["amount_minor"], 5000);
    let kinds: Vec<(&str, i64)> = gd["transactions"]
        .as_array()
        .expect("tx")
        .iter()
        .map(|x| {
            (
                x["kind"].as_str().expect("k"),
                x["amount"]["amount_minor"].as_i64().expect("a"),
            )
        })
        .collect();
    assert_eq!(kinds, [("redeem", -5000), ("refund", 5000)]);

    // once per customer: keyed on the signed-in account (owner decision 2026-12-26); a guest cart is refused
    let c4 = t.cart("a.test", None, &small, 1).await;
    let (s, e) = sf(
        "POST",
        format!("/storefront/api/v1/carts/{c4}/discount_codes"),
        Some(json!({"code": "fiver"})),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
    assert!(
        e["error"]["message"]
            .as_str()
            .is_some_and(|m| m.contains("sign in")),
        "{e}"
    );
    // a code already on a guest cart that becomes once-per-customer: shown not applicable, checkout refused
    let mut late = json!({"code": "LATE1", "kind": "fixed", "value": 100});
    let (s, ld) = admin(
        "POST",
        "/admin/api/v1/discount_codes".into(),
        Some(late.clone()),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{ld}");
    let (s, v) = sf(
        "POST",
        format!("/storefront/api/v1/carts/{c4}/discount_codes"),
        Some(json!({"code": "late1"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    late["once_per_customer"] = json!(true);
    let lid = ld["id"].as_str().expect("id");
    let (s, v) = admin(
        "PUT",
        format!("/admin/api/v1/discount_codes/{lid}"),
        Some(late),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, g) = sf("GET", format!("/storefront/api/v1/carts/{c4}"), None).await;
    assert_eq!(s, StatusCode::OK, "{g}");
    assert_eq!(g["discount_codes"][0]["code"], "LATE1", "{g}");
    assert_eq!(g["discount_codes"][0]["applicable"], false, "{g}");
    assert!(
        g["discount_codes"][0]["message"]
            .as_str()
            .is_some_and(|m| m.contains("sign in")),
        "{g}"
    );
    sf(
        "PATCH",
        format!("/storefront/api/v1/carts/{c4}"),
        Some(json!({"shipping_rate_id": std_rate["id"]})),
    )
    .await;
    let (s, e) = sf(
        "POST",
        format!("/storefront/api/v1/carts/{c4}/checkout"),
        None,
    )
    .await;
    assert_eq!(
        s,
        StatusCode::CONFLICT,
        "preflight: code no longer applies: {e}"
    );
    assert!(e.to_string().contains("sign in"), "{e}");
    let (s, reg) = sf(
        "POST",
        "/storefront/api/v1/customers".into(),
        Some(json!({"email": "ada@x.test", "password": "ada-password-1", "first_name": "Ada", "last_name": "L"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{reg}");
    let ada = reg["token"].as_str().expect("token").to_owned();
    let ada_sf = |m: &'static str, u: String, b: Option<Value>| {
        let t = &t;
        let ada = ada.clone();
        async move { t.call(m, &u, Some("a.test"), Some(&ada), b).await }
    };
    let c4 = t.cart("a.test", Some(&ada), &small, 1).await;
    ada_sf(
        "PATCH",
        format!("/storefront/api/v1/carts/{c4}"),
        Some(json!({"shipping_rate_id": std_rate["id"]})),
    )
    .await;
    let (s, v) = ada_sf(
        "POST",
        format!("/storefront/api/v1/carts/{c4}/discount_codes"),
        Some(json!({"code": "fiver"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["discount_codes"][0]["applicable"], true, "{v}");
    let (s, o) = ada_sf(
        "POST",
        format!("/storefront/api/v1/carts/{c4}/checkout"),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{o}");
    // same customer again, even under another cart email: refused
    let c5 = t.cart("a.test", Some(&ada), &small, 1).await;
    let (s, v) = ada_sf(
        "PATCH",
        format!("/storefront/api/v1/carts/{c5}"),
        Some(json!({"email": "someone-else@y.test"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, e) = ada_sf(
        "POST",
        format!("/storefront/api/v1/carts/{c5}/discount_codes"),
        Some(json!({"code": "FIVER"})),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
    assert!(
        e["error"]["message"]
            .as_str()
            .expect("m")
            .contains("already used by this customer"),
        "{e}"
    );

    // usage limit 1 under a concurrent race: exactly one checkout wins
    let (r1, r2) = (
        t.cart("a.test", None, &small, 1).await,
        t.cart("a.test", None, &small, 1).await,
    );
    for r in [&r1, &r2] {
        sf(
            "PATCH",
            format!("/storefront/api/v1/carts/{r}"),
            Some(json!({"shipping_rate_id": std_rate["id"]})),
        )
        .await;
        let (s, v) = sf(
            "POST",
            format!("/storefront/api/v1/carts/{r}/discount_codes"),
            Some(json!({"code": "ONCE"})),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{v}");
    }
    let (u1, u2) = (
        format!("/storefront/api/v1/carts/{r1}/checkout"),
        format!("/storefront/api/v1/carts/{r2}/checkout"),
    );
    let (a, b2) = tokio::join!(
        t.call("POST", &u1, Some("a.test"), None, None),
        t.call("POST", &u2, Some("a.test"), None, None)
    );
    let mut codes = [a.0, b2.0];
    codes.sort();
    assert_eq!(
        codes,
        [StatusCode::CREATED, StatusCode::CONFLICT],
        "{} / {}",
        a.1,
        b2.1
    );
    let loser = if a.0 == StatusCode::CONFLICT {
        &a.1
    } else {
        &b2.1
    };
    assert!(
        loser["error"]["message"]
            .as_str()
            .expect("m")
            .contains("usage limit"),
        "{loser}"
    );
    let n: i32 = sqlx::query_scalar("SELECT usage_count FROM discount_codes WHERE code = 'ONCE'")
        .fetch_one(&t.pool)
        .await
        .expect("n");
    assert_eq!(n, 1);

    // one gift card (5000) on two carts of 3600 each, checked out concurrently: never overspent
    let (g1, g2) = (
        t.cart("a.test", None, &small, 1).await,
        t.cart("a.test", None, &small, 1).await,
    );
    for r in [&g1, &g2] {
        sf(
            "PATCH",
            format!("/storefront/api/v1/carts/{r}"),
            Some(json!({"shipping_rate_id": std_rate["id"]})),
        )
        .await;
        let (s, v) = sf(
            "POST",
            format!("/storefront/api/v1/carts/{r}/gift_cards"),
            Some(json!({"code": code})),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!(
            v["totals"]["due"]["amount_minor"], 0,
            "card covers the whole order"
        );
    }
    let (u1, u2) = (
        format!("/storefront/api/v1/carts/{g1}/checkout"),
        format!("/storefront/api/v1/carts/{g2}/checkout"),
    );
    let (a, b2) = tokio::join!(
        t.call("POST", &u1, Some("a.test"), None, None),
        t.call("POST", &u2, Some("a.test"), None, None)
    );
    assert_eq!(
        (a.0, b2.0),
        (StatusCode::CREATED, StatusCode::CREATED),
        "{} / {}",
        a.1,
        b2.1
    );
    let mut paid = [&a.1, &b2.1].map(|o| {
        (
            o["paid"]["amount_minor"].as_i64().expect("p"),
            o["financial_status"].as_str().expect("f").to_owned(),
        )
    });
    paid.sort();
    assert_eq!(
        paid,
        [
            (1400, "partially_paid".to_owned()),
            (3600, "paid".to_owned())
        ],
        "second order covers only the rest"
    );
    let (_, gd) = admin("GET", format!("/admin/api/v1/gift_cards/{gid}"), None).await;
    assert_eq!(gd["balance"]["amount_minor"], 0);
    let full = if a.1["financial_status"] == "paid" {
        &a.1
    } else {
        &b2.1
    };
    assert_eq!(
        t.outbox(full["id"].as_str().expect("id")).await,
        ["order.created", "email.order_confirmation", "order.paid"]
    );
}

fn strs_i64(v: &Value) -> Vec<i64> {
    serde_json::from_value(v.clone()).expect("ints")
}

// ------------------------------------------------------------------ review findings (docs/review-log.md)

/// Review B1: registering with a guest shopper's email must not adopt the guest record or its orders,
/// and later guest checkouts with that email must not land in the registered account.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn register_over_guest_email_does_not_expose_orders(pool: PgPool) {
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    let p = t.product(&tok).await;
    let small = p["variants"][0]["id"].as_str().expect("v").to_owned();
    let checkout = |cart: String| {
        let t = &t;
        async move {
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
            o
        }
    };
    // victim checks out as a guest (cart email ada@x.test)
    let before = checkout(t.cart("a.test", None, &small, 1).await).await;
    // attacker registers the victim's email
    let (s, reg) = t
        .call(
            "POST",
            "/storefront/api/v1/customers",
            Some("a.test"),
            None,
            Some(json!({"email": "ADA@x.test", "password": "attacker-password"})),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{reg}");
    let mallory = reg["token"].as_str().expect("token").to_owned();
    assert_ne!(
        reg["customer"]["id"], before["customer_id"],
        "registration must not adopt the guest record"
    );
    // victim checks out as a guest again
    let after = checkout(t.cart("a.test", None, &small, 1).await).await;
    assert_ne!(after["customer_id"], reg["customer"]["id"]);
    let (s, mine) = t
        .call(
            "GET",
            "/storefront/api/v1/customers/me/orders",
            Some("a.test"),
            Some(&mallory),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{mine}");
    assert_eq!(mine, json!([]), "guest orders leaked to a new registration");
    // the registered account still logs in; the guest record cannot be logged into
    let (s, _) = t
        .call(
            "POST",
            "/storefront/api/v1/auth/login",
            Some("a.test"),
            None,
            Some(json!({"email": "ada@x.test", "password": "attacker-password"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
}

/// Review B2: production logs in as a non-superuser (member of crk_app + crk_relay + crk_platform). Staff bearer
/// auth must not read RLS-forced tables outside a tenant tx (superuser test pools hid this).
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn non_superuser_login_role_serves_admin_and_checkout(pool: PgPool) {
    sqlx::query(
        "DO $$ BEGIN CREATE ROLE crk_test_login LOGIN PASSWORD 'crk-test-login'; \
         EXCEPTION WHEN duplicate_object OR unique_violation THEN NULL; END $$",
    )
    .execute(&pool)
    .await
    .expect("role");
    sqlx::query("GRANT crk_app, crk_relay, crk_platform TO crk_test_login")
        .execute(&pool)
        .await
        .expect("grant");
    let su = T::new(pool.clone()).await; // shops created by the migrating (owner) role
    let opts = pool
        .connect_options()
        .as_ref()
        .clone()
        .username("crk_test_login")
        .password("crk-test-login");
    let restricted = sqlx::postgres::PgPoolOptions::new()
        .max_connections(4)
        .connect_with(opts)
        .await
        .expect("connect as crk_test_login");
    let is_super: bool =
        sqlx::query_scalar("SELECT rolsuper FROM pg_roles WHERE rolname = current_user")
            .fetch_one(&restricted)
            .await
            .expect("rolsuper");
    assert!(!is_super);
    let t = T {
        app: app(AppState::new(restricted.clone(), mem_cfg()).expect("state")),
        pool: restricted,
    };
    let tok = t.admin("shop-a").await;
    let (s, v) = t
        .call("GET", "/admin/api/v1/shop", None, Some(&tok), None)
        .await;
    assert_eq!(
        s,
        StatusCode::OK,
        "staff session rejected for non-superuser: {v}"
    );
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
    settings_are_edited(&t, &tok).await;
    let tok = t.admin("shop-a").await; // the settings signed everyone out
    customer_is_erased(&t, &su.pool, &tok, &small).await;
}

/// Payments under the production role split (crk_app + crk_relay + crk_platform, non-superuser): a guest
/// (cart id) and a signed-in customer (bearer) each create a PaymentIntent, a stranger with only the order
/// id gets 404, and the capture webhook path (stripe_events dedup, ledger, order) pays the order.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn non_superuser_login_role_takes_payment(pool: PgPool) {
    sqlx::query(
        "DO $$ BEGIN CREATE ROLE crk_test_login LOGIN PASSWORD 'crk-test-login'; \
         EXCEPTION WHEN duplicate_object OR unique_violation THEN NULL; END $$",
    )
    .execute(&pool)
    .await
    .expect("role");
    sqlx::query("GRANT crk_app, crk_relay, crk_platform TO crk_test_login")
        .execute(&pool)
        .await
        .expect("grant");
    let su = T::new(pool.clone()).await;
    let opts = pool
        .connect_options()
        .as_ref()
        .clone()
        .username("crk_test_login")
        .password("crk-test-login");
    let restricted = sqlx::postgres::PgPoolOptions::new()
        .max_connections(4)
        .connect_with(opts)
        .await
        .expect("connect as crk_test_login");
    let stripe = wiremock::MockServer::start().await;
    let n = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    wiremock::Mock::given(wiremock::matchers::path("/v1/payment_intents"))
        .respond_with(move |_: &wiremock::Request| {
            let id = format!(
                "pi_ns{}",
                n.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            );
            wiremock::ResponseTemplate::new(200).set_body_json(json!({
                "id": id, "object": "payment_intent", "amount": 1, "currency": "usd",
                "client_secret": format!("{id}_secret_x"), "livemode": false,
                "status": "requires_payment_method", "capture_method": "automatic",
                "confirmation_method": "automatic", "created": 1, "metadata": {},
                "payment_method_types": ["card"], "amount_capturable": 0, "amount_received": 0
            }))
        })
        .mount(&stripe)
        .await;
    let pay = commercerack_payments::PaymentsState::new(
        restricted.clone(),
        commercerack_payments::Config {
            stripe_secret_key: "sk_test_x".into(),
            stripe_publishable_key: "pk_test_x".into(),
            stripe_webhook_secret: "whsec_x".into(),
            stripe_api_base: Some(stripe.uri()),
            ..Default::default()
        },
    )
    .expect("payments");
    let t = T {
        app: commercerack_api::app_with(
            AppState::new(restricted.clone(), mem_cfg()).expect("state"),
            Some(pay),
        ),
        pool: restricted.clone(),
    };
    let tok = t.admin("shop-a").await;
    let p = t.product(&tok).await;
    let small = p["variants"][0]["id"].as_str().expect("v").to_owned();
    let checkout = |cart: String, bearer: Option<String>| {
        let t = &t;
        async move {
            let (s, o) = t
                .call(
                    "POST",
                    &format!("/storefront/api/v1/carts/{cart}/checkout"),
                    Some("a.test"),
                    bearer.as_deref(),
                    None,
                )
                .await;
            assert_eq!(s, StatusCode::CREATED, "{o}");
            o["id"].as_str().expect("order id").to_owned()
        }
    };
    let pay_req = |body: Value, bearer: Option<&str>| {
        let mut r = Request::post("/storefront/api/v1/payments/intents")
            .header("x-shop-domain", "a.test")
            .header("content-type", "application/json");
        if let Some(b) = bearer {
            r = r.header("authorization", format!("Bearer {b}"));
        }
        r.body(Body::from(body.to_string())).expect("req")
    };
    let send = |req: Request<Body>| {
        let app = t.app.clone();
        async move {
            let res = app.oneshot(req).await.expect("resp");
            let st = res.status();
            let b = res.into_body().collect().await.expect("b").to_bytes();
            (
                st,
                serde_json::from_slice::<Value>(&b).unwrap_or(Value::Null),
            )
        }
    };
    // guest: order id alone → 404, with its cart id → intent
    let guest_cart = t.cart("a.test", None, &small, 1).await;
    let guest_order = checkout(guest_cart.clone(), None).await;
    let (s, _) = send(pay_req(json!({ "order_id": guest_order }), None)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, v) = send(pay_req(
        json!({ "order_id": guest_order, "cart_id": guest_cart }),
        None,
    ))
    .await;
    assert_eq!(s, StatusCode::OK, "guest intent as non-superuser: {v}");
    // signed-in customer: bearer lookup (crk_platform) + ownership check (crk_app, RLS)
    let (s, reg) = t
        .call(
            "POST",
            "/storefront/api/v1/customers",
            Some("a.test"),
            None,
            Some(json!({"email": "bob@x.test", "password": "bob-password-1"})),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{reg}");
    let bob = reg["token"].as_str().expect("token").to_owned();
    let bob_cart = t.cart("a.test", Some(&bob), &small, 1).await;
    let bob_order = checkout(bob_cart, Some(bob.clone())).await;
    let (s, v) = send(pay_req(json!({ "order_id": bob_order }), Some(&bob))).await;
    assert_eq!(s, StatusCode::OK, "customer intent as non-superuser: {v}");
    let due = v["amount_minor"].as_i64().expect("amount");
    // capture webhook path under crk_app (stripe_events is insert-only now)
    let shop: uuid::Uuid = sqlx::query_scalar("SELECT id FROM shops WHERE handle = 'shop-a'")
        .fetch_one(&su.pool)
        .await
        .expect("shop");
    let capture = commercerack_payments::status::Transition {
        stripe_intent_id: v["stripe_intent_id"].as_str().expect("pi").to_owned(),
        shop_id: Some(shop),
        status: Some(commercerack_payments::status::IntentStatus::Succeeded),
        txn: Some(commercerack_payments::status::Txn {
            kind: commercerack_payments::status::TxnKind::Sale,
            status: commercerack_payments::status::TxnStatus::Success,
            amount_minor: due,
            currency: "USD".into(),
            stripe_object_id: v["stripe_intent_id"].as_str().expect("pi").to_owned(),
            failure_code: None,
        }),
    };
    for _ in 0..2 {
        commercerack_payments::ledger::apply_event(
            &restricted,
            shop,
            "evt_ns",
            "payment_intent.succeeded",
            &capture,
        )
        .await
        .expect("apply as non-superuser");
    }
    let fin: String = sqlx::query_scalar("SELECT financial_status FROM orders WHERE id = $1::uuid")
        .bind(&bob_order)
        .fetch_one(&su.pool)
        .await
        .expect("order");
    assert_eq!(fin, "paid");
}

/// Review: a 100 % discount (or gift cards covering everything) leaves nothing to collect; the order is
/// paid at checkout and `order.paid` fires (it used to stay `pending` forever).
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn zero_total_order_is_paid_at_checkout(pool: PgPool) {
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    let p = t.product(&tok).await;
    let small = p["variants"][0]["id"].as_str().expect("v").to_owned();
    let (s, d) = t
        .call(
            "POST",
            "/admin/api/v1/discount_codes",
            None,
            Some(&tok),
            Some(json!({"code": "FREE", "kind": "percentage", "value": 10000})),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{d}");
    let cart = t.cart("a.test", None, &small, 1).await;
    let (s, c) = t
        .call(
            "POST",
            &format!("/storefront/api/v1/carts/{cart}/discount_codes"),
            Some("a.test"),
            None,
            Some(json!({"code": "free"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{c}");
    assert_eq!(c["totals"]["total"]["amount_minor"], 0, "{c}");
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
    assert_eq!(o["financial_status"], "paid", "{o}");
    let oid = o["id"].as_str().expect("id");
    assert_eq!(
        t.outbox(oid).await,
        ["order.created", "email.order_confirmation", "order.paid"]
    );
}

/// Review (left-over K6): cancelling an order gives its discount use back (usage count and the
/// once-per-customer slot), so a cancelled or expired order does not burn a limited code.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn cancel_gives_discount_use_back(pool: PgPool) {
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    let p = t.product(&tok).await;
    let small = p["variants"][0]["id"].as_str().expect("v").to_owned();
    let (s, d) = t
        .call(
            "POST",
            "/admin/api/v1/discount_codes",
            None,
            Some(&tok),
            Some(json!({"code": "ONE", "kind": "fixed", "value": 100, "usage_limit": 1, "once_per_customer": true})),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{d}");
    // once-per-customer codes need a signed-in customer (owner decision 2026-12-26)
    let (s, reg) = t
        .call(
            "POST",
            "/storefront/api/v1/customers",
            Some("a.test"),
            None,
            Some(json!({"email": "ada@x.test", "password": "ada-password-1", "first_name": "Ada", "last_name": "L"})),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{reg}");
    let ada = reg["token"].as_str().expect("token").to_owned();
    let order_with_code = || {
        let t = &t;
        let small = small.clone();
        let ada = ada.clone();
        async move {
            let cart = t.cart("a.test", Some(&ada), &small, 1).await;
            let (s, c) = t
                .call(
                    "POST",
                    &format!("/storefront/api/v1/carts/{cart}/discount_codes"),
                    Some("a.test"),
                    Some(&ada),
                    Some(json!({"code": "ONE"})),
                )
                .await;
            assert_eq!(s, StatusCode::OK, "{c}");
            t.call(
                "POST",
                &format!("/storefront/api/v1/carts/{cart}/checkout"),
                Some("a.test"),
                Some(&ada),
                None,
            )
            .await
        }
    };
    let (s, o) = order_with_code().await;
    assert_eq!(s, StatusCode::CREATED, "{o}");
    let (s, c) = t
        .call(
            "POST",
            &format!(
                "/admin/api/v1/orders/{}/cancel",
                o["id"].as_str().expect("id")
            ),
            None,
            Some(&tok),
            Some(json!({"reason": "test"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{c}");
    assert!(
        c["events"]
            .as_array()
            .expect("events")
            .iter()
            .all(|e| e["kind"] != "payment"),
        "no gift card tender: nothing to credit back, no payment entry: {c}"
    );
    let (_, d) = t
        .call(
            "GET",
            &format!(
                "/admin/api/v1/discount_codes/{}",
                d["id"].as_str().expect("id")
            ),
            None,
            Some(&tok),
            None,
        )
        .await;
    assert_eq!(d["usage_count"], 0, "{d}");
    let (s, o2) = order_with_code().await;
    assert_eq!(
        s,
        StatusCode::CREATED,
        "same customer may use the code again: {o2}"
    );
}

/// Cart state that went stale after it was added is re-checked: an archived product blocks checkout,
/// a disabled gift card covers nothing (and is not redeemed), a discount code can be removed again.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
#[allow(clippy::too_many_lines)] // one storyline per stale item
async fn stale_cart_items_are_rechecked(pool: PgPool) {
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    let sf = |m: &'static str, u: String, b: Option<Value>| {
        let t = &t;
        async move { t.call(m, &u, Some("a.test"), None, b).await }
    };
    let admin = |m: &'static str, u: String, b: Option<Value>| {
        let tok = tok.clone();
        let t = &t;
        async move { t.call(m, &u, None, Some(&tok), b).await }
    };
    let p = t.product(&tok).await;
    let small = p["variants"][0]["id"].as_str().expect("v").to_owned();

    // discount code: removed by code (any case), unknown or already removed → 404
    let (s, _) = admin(
        "POST",
        "/admin/api/v1/discount_codes".into(),
        Some(json!({"code": "TEN", "kind": "fixed", "value": 1000})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    let cart = t.cart("a.test", None, &small, 1).await;
    let cu = format!("/storefront/api/v1/carts/{cart}");
    let (s, c) = sf(
        "POST",
        format!("{cu}/discount_codes"),
        Some(json!({"code": "TEN"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{c}");
    assert_eq!(c["totals"]["total"]["amount_minor"], 1500, "{c}");
    let (s, _) = sf("DELETE", format!("{cu}/discount_codes/NOPE"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, c) = sf("DELETE", format!("{cu}/discount_codes/ten"), None).await;
    assert_eq!(s, StatusCode::OK, "{c}");
    assert_eq!(c["discount_codes"], json!([]), "{c}");
    assert_eq!(c["totals"]["total"]["amount_minor"], 2500, "{c}");
    let (s, _) = sf("DELETE", format!("{cu}/discount_codes/TEN"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "already removed");

    // gift card disabled after it was applied: covers nothing, checkout goes through without it
    let (_, g) = admin(
        "POST",
        "/admin/api/v1/gift_cards".into(),
        Some(json!({"initial_minor": 1000})),
    )
    .await;
    let gid = g["id"].as_str().expect("gid").to_owned();
    let (s, c) = sf(
        "POST",
        format!("{cu}/gift_cards"),
        Some(json!({"code": g["code"]})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{c}");
    assert_eq!(c["gift_cards"][0]["amount"]["amount_minor"], 1000);
    let (s, v) = admin(
        "PATCH",
        format!("/admin/api/v1/gift_cards/{gid}"),
        Some(json!({"active": false})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (_, c) = sf("GET", cu.clone(), None).await;
    assert_eq!(c["gift_cards"][0]["amount"]["amount_minor"], 0, "{c}");
    assert_eq!(c["totals"]["due"]["amount_minor"], 2500, "{c}");
    let (s, o) = sf("POST", format!("{cu}/checkout"), None).await;
    assert_eq!(s, StatusCode::CREATED, "{o}");
    assert_eq!(o["financial_status"], "pending", "{o}");
    let (_, gd) = admin("GET", format!("/admin/api/v1/gift_cards/{gid}"), None).await;
    assert_eq!(gd["balance"]["amount_minor"], 1000, "{gd}");

    // product archived after it was added: checkout refuses the cart
    let cart = t.cart("a.test", None, &small, 1).await;
    let (s, v) = admin(
        "PATCH",
        format!("/admin/api/v1/products/{}", p["id"].as_str().expect("pid")),
        Some(json!({"status": "archived"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, e) = sf(
        "POST",
        format!("/storefront/api/v1/carts/{cart}/checkout"),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
    assert!(
        e["error"]["message"]
            .as_str()
            .expect("m")
            .contains("unavailable products"),
        "{e}"
    );
}

/// A gift card spent by a concurrent tx after the cart was priced covers only what is left (the rest
/// stays due); one emptied concurrently fails the checkout with 409 and debits nothing.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn gift_card_spent_during_checkout_covers_less(pool: PgPool) {
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    let p = t.product(&tok).await;
    let small = p["variants"][0]["id"].as_str().expect("v").to_owned();
    // cart of 2500 (free shipping, no tax) with cards of 1000 then 5000; the 1000 card's balance is
    // set to `left` by another tx that holds its row lock until checkout waits on it
    let race = |left: i64| {
        let t = &t;
        let tok = tok.clone();
        let small = small.clone();
        async move {
            let cart = t.cart("a.test", None, &small, 1).await;
            let mut cards = Vec::new();
            for minor in [1000, 5000] {
                let (s, g) = t
                    .call(
                        "POST",
                        "/admin/api/v1/gift_cards",
                        None,
                        Some(&tok),
                        Some(json!({"initial_minor": minor})),
                    )
                    .await;
                assert_eq!(s, StatusCode::CREATED, "{g}");
                let (s, c) = t
                    .call(
                        "POST",
                        &format!("/storefront/api/v1/carts/{cart}/gift_cards"),
                        Some("a.test"),
                        None,
                        Some(json!({"code": g["code"]})),
                    )
                    .await;
                assert_eq!(s, StatusCode::OK, "{c}");
                cards.push(
                    g["id"]
                        .as_str()
                        .expect("id")
                        .parse::<uuid::Uuid>()
                        .expect("uuid"),
                );
            }
            let mut other = t.pool.begin().await.expect("tx");
            sqlx::query("UPDATE gift_cards SET balance_minor = $2 WHERE id = $1")
                .bind(cards[0])
                .bind(left)
                .execute(&mut *other)
                .await
                .expect("spend");
            let uri = format!("/storefront/api/v1/carts/{cart}/checkout");
            let release = async {
                // bounded: a checkout that never waits (a broken build) must fail, not hang the suite
                for _ in 0..1500 {
                    let waiting: i64 = sqlx::query_scalar(
                        "SELECT count(*) FROM pg_stat_activity WHERE wait_event_type = 'Lock' AND datname = current_database()",
                    )
                    .fetch_one(&t.pool)
                    .await
                    .expect("activity");
                    if waiting > 0 {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                }
                other.commit().await.expect("commit");
            };
            let ((s, o), ()) =
                tokio::join!(t.call("POST", &uri, Some("a.test"), None, None), release);
            let balances: Vec<i64> = sqlx::query_scalar(
                "SELECT balance_minor FROM gift_cards WHERE id = ANY($1) ORDER BY initial_minor",
            )
            .bind(&cards)
            .fetch_all(&t.pool)
            .await
            .expect("balances");
            (s, o, balances)
        }
    };
    let (s, o, balances) = race(400).await;
    assert_eq!(s, StatusCode::CREATED, "{o}");
    assert_eq!(
        (
            o["paid"]["amount_minor"].as_i64(),
            o["financial_status"].as_str()
        ),
        (Some(1900), Some("partially_paid")),
        "priced 1000 + 1500, the first card only had 400 left: {o}"
    );
    assert_eq!(balances, [0, 3500]);
    let (s, o, balances) = race(0).await;
    assert_eq!(s, StatusCode::CONFLICT, "{o}");
    assert_eq!(balances, [0, 5000], "nothing debited");
}

/// Review: unpaid orders reserved stock forever (anonymous checkout could sell out the catalog). The
/// worker's expiry sweep cancels open orders with no card/wallet money after `CRK_ORDER_PENDING_TTL`,
/// releasing stock, the discount use and gift card debits.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn unpaid_orders_expire_and_release_holds(pool: PgPool) {
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    let p = t.product(&tok).await;
    let small = p["variants"][0]["id"].as_str().expect("v").to_owned();
    let stock = t.available(&tok, &small).await.0;
    let admin_post = |u: &'static str, b: Value| {
        let t = &t;
        let tok = tok.clone();
        async move {
            let (s, v) = t.call("POST", u, None, Some(&tok), Some(b)).await;
            assert_eq!(s, StatusCode::CREATED, "{v}");
            v
        }
    };
    let d = admin_post(
        "/admin/api/v1/discount_codes",
        json!({"code": "ONE", "kind": "fixed", "value": 100, "usage_limit": 1}),
    )
    .await;
    let g = admin_post("/admin/api/v1/gift_cards", json!({"initial_minor": 1000})).await;
    let place = |code: Option<&'static str>, gift: Option<String>| {
        let t = &t;
        let small = small.clone();
        async move {
            let cart = t.cart("a.test", None, &small, 1).await;
            let sf = |u: String, b: Value| async move {
                let (s, v) = t.call("POST", &u, Some("a.test"), None, Some(b)).await;
                assert_eq!(s, StatusCode::OK, "{v}");
            };
            if let Some(c) = code {
                sf(
                    format!("/storefront/api/v1/carts/{cart}/discount_codes"),
                    json!({"code": c}),
                )
                .await;
            }
            if let Some(g) = gift {
                sf(
                    format!("/storefront/api/v1/carts/{cart}/gift_cards"),
                    json!({"code": g}),
                )
                .await;
            }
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
            o["id"].as_str().expect("id").to_owned()
        }
    };
    let stale = place(Some("ONE"), g["code"].as_str().map(str::to_owned)).await;
    let fresh = place(None, None).await;
    let paying = place(None, None).await; // a card payment is in flight: never expired under it
    let card_paid = place(None, None).await;
    for o in [&stale, &paying, &card_paid] {
        sqlx::query(
            "UPDATE orders SET created_at = now() - interval '2 hours' WHERE id = $1::uuid",
        )
        .bind(o)
        .execute(&t.pool)
        .await
        .expect("backdate");
    }
    sqlx::query(
        "INSERT INTO payment_intents (id, shop_id, order_id, stripe_intent_id, amount_minor, currency, livemode, status) \
         SELECT gen_random_uuid(), shop_id, id, 'pi_processing', total_minor, currency, false, 'processing' FROM orders WHERE id = $1::uuid",
    )
    .bind(&paying)
    .execute(&t.pool)
    .await
    .expect("intent");
    sqlx::query("UPDATE orders SET paid_minor = 100, financial_status = 'partially_paid' WHERE id = $1::uuid")
        .bind(&card_paid)
        .execute(&t.pool)
        .await
        .expect("partial card payment");
    assert_eq!(t.available(&tok, &small).await.0, stock - 4);

    let n = commercerack_jobs::expire_pending(&t.pool, std::time::Duration::from_mins(30))
        .await
        .expect("expire");
    assert_eq!(n, 1);
    let order = |id: String| {
        let t = &t;
        let tok = tok.clone();
        async move {
            t.call(
                "GET",
                &format!("/admin/api/v1/orders/{id}"),
                None,
                Some(&tok),
                None,
            )
            .await
            .1
        }
    };
    let o = order(stale.clone()).await;
    assert_eq!(
        (o["status"].as_str(), o["financial_status"].as_str()),
        (Some("cancelled"), Some("refunded")),
        "gift card tender credited back: {o}"
    );
    for keep in [fresh, paying, card_paid] {
        assert_eq!(order(keep).await["status"], "open");
    }
    assert_eq!(
        t.available(&tok, &small).await.0,
        stock - 3,
        "stale order's 2 units released"
    );
    let (_, d) = t
        .call(
            "GET",
            &format!(
                "/admin/api/v1/discount_codes/{}",
                d["id"].as_str().expect("id")
            ),
            None,
            Some(&tok),
            None,
        )
        .await;
    assert_eq!(d["usage_count"], 0, "{d}");
    let (_, g) = t
        .call(
            "GET",
            &format!("/admin/api/v1/gift_cards/{}", g["id"].as_str().expect("id")),
            None,
            Some(&tok),
            None,
        )
        .await;
    assert_eq!(g["balance"]["amount_minor"], 1000, "{g}");
    assert_eq!(
        commercerack_jobs::expire_pending(&t.pool, std::time::Duration::from_mins(30))
            .await
            .expect("again"),
        0,
        "idempotent"
    );
}

/// Review (performance): the per-shop order number was taken first in the checkout tx, so the `shops`
/// row lock was held while the tx waited on inventory / discount / gift card locks and every checkout in
/// the shop queued behind it. Checkout B (another product, another shopper) must not wait for checkout A
/// that is blocked on a stock row.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn checkout_does_not_serialise_on_shop_row(pool: PgPool) {
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    let p = t.product(&tok).await;
    let small = p["variants"][0]["id"].as_str().expect("v").to_owned();
    let medium = p["variants"][1]["id"].as_str().expect("v").to_owned();
    let cart_a: uuid::Uuid = t
        .cart("a.test", None, &small, 1)
        .await
        .parse()
        .expect("uuid");
    let cart_b: uuid::Uuid = t
        .cart("a.test", None, &medium, 1)
        .await
        .parse()
        .expect("uuid");
    let (s, v) = t
        .call(
            "PATCH",
            &format!("/storefront/api/v1/carts/{cart_b}"),
            Some("a.test"),
            None,
            Some(json!({"email": "bea@x.test"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let shop: uuid::Uuid = sqlx::query_scalar("SELECT id FROM shops WHERE handle = 'shop-a'")
        .fetch_one(&t.pool)
        .await
        .expect("shop");
    // C holds the stock row of `small`
    let mut c = commercerack_db::tenant_tx(&t.pool, shop).await.expect("tx");
    sqlx::query(
        "SELECT 1 FROM inventory_levels l JOIN inventory_items i ON i.id = l.inventory_item_id \
         WHERE i.variant_id = $1::uuid FOR UPDATE OF l",
    )
    .bind(&small)
    .execute(&mut *c)
    .await
    .expect("lock stock");
    // A blocks on it inside checkout
    let pool = t.pool.clone();
    let a = tokio::spawn(async move {
        let mut tx = commercerack_db::tenant_tx(&pool, shop).await.expect("tx");
        let o = commercerack_order::checkout(&mut tx, shop, cart_a, None).await;
        tx.commit().await.expect("commit");
        o
    });
    for _ in 0..200 {
        let waiting: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() AND wait_event_type = 'Lock'",
        )
        .fetch_one(&t.pool)
        .await
        .expect("activity");
        if waiting > 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    // B must get through while A waits
    let mut b = commercerack_db::tenant_tx(&t.pool, shop).await.expect("tx");
    sqlx::query("SET LOCAL lock_timeout = '2s'")
        .execute(&mut *b)
        .await
        .expect("timeout");
    let ob = commercerack_order::checkout(&mut b, shop, cart_b, None)
        .await
        .expect("checkout B waited on checkout A's shop row lock");
    b.commit().await.expect("commit B");
    c.rollback().await.expect("release");
    let oa = a.await.expect("join").expect("checkout A");
    assert_ne!(oa.number, ob.number);
    let mut nums = [oa.number, ob.number];
    nums.sort_unstable();
    assert_eq!(nums, [1001, 1002], "numbers stay gapless");
}

/// Owner request: `commercerack bootstrap --if-missing` is idempotent, so a demo can run it on every
/// start (no separate build/setup stage). An existing handle returns its id and changes nothing.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn bootstrap_if_missing_is_idempotent(pool: PgPool) {
    use commercerack_api::bootstrap::ensure_shop;
    let s = NewShop {
        handle: "demo",
        name: "Demo",
        currency: Currency::USD,
        domain: "localhost",
        owner_email: "owner@x.test",
        owner_password: PW,
    };
    let (id, created) = ensure_shop(&pool, &s).await.expect("first");
    assert!(created);
    let other = NewShop {
        owner_password: "a-different-password",
        ..s
    };
    let (again, created) = ensure_shop(&pool, &other).await.expect("second");
    assert_eq!((again, created), (id, false));
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM shops")
        .fetch_one(&pool)
        .await
        .expect("n");
    assert_eq!(n, 1);
    let t = T {
        app: app(AppState::new(pool, mem_cfg()).expect("state")),
        pool: sqlx::PgPool::connect_lazy("postgres://unused@localhost/x").expect("lazy"),
    };
    let (st, v) = t
        .call(
            "POST",
            "/admin/api/v1/auth/login",
            None,
            None,
            Some(json!({"shop": "demo", "email": "owner@x.test", "password": PW})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "owner password unchanged: {v}");
}

/// Review (SUGGEST, owner asked to fix): online guessing of staff/customer passwords and gift card codes
/// is throttled per client IP and per account → 429.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn login_and_code_guessing_is_rate_limited(pool: PgPool) {
    let t = T::with_cfg(
        pool,
        Config {
            rate_login_account_per_min: 3,
            rate_login_ip_per_min: 5,
            rate_codes_per_min: 3,
            trusted_proxy_hops: 1,
            ..mem_cfg()
        },
    )
    .await;
    let staff = |email: &'static str, pw: &'static str, ip: &'static str| {
        let t = &t;
        async move {
            let req = Request::post("/admin/api/v1/auth/login")
                .header("content-type", "application/json")
                .header("x-forwarded-for", ip)
                .body(Body::from(
                    json!({"shop": "shop-a", "email": email, "password": pw}).to_string(),
                ))
                .expect("req");
            t.raw(req).await.0
        }
    };
    // per (account, client): 3 attempts, then even the right password is refused for a while
    for _ in 0..3 {
        assert_eq!(
            staff("owner@x.test", "wrong-password", "10.0.0.1").await,
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(
        staff("owner@x.test", PW, "10.0.0.1").await,
        StatusCode::TOO_MANY_REQUESTS
    );
    // per IP: 5 attempts across accounts (10.0.0.1 used 4)
    assert_eq!(
        staff("a@x.test", "wrong-password", "10.0.0.1").await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        staff("c@x.test", "wrong-password", "10.0.0.1").await,
        StatusCode::TOO_MANY_REQUESTS
    );
    // customer login shares the IP budget
    let req = Request::post("/storefront/api/v1/auth/login")
        .header("content-type", "application/json")
        .header("x-shop-domain", "a.test")
        .header("x-forwarded-for", "10.0.0.1")
        .body(Body::from(
            json!({"email": "d@x.test", "password": "wrong-password"}).to_string(),
        ))
        .expect("req");
    assert_eq!(t.raw(req).await.0, StatusCode::TOO_MANY_REQUESTS);
    // gift card / discount code guesses per IP
    let (_, c) = t
        .call(
            "POST",
            "/storefront/api/v1/carts",
            Some("a.test"),
            None,
            None,
        )
        .await;
    let cart = c["id"].as_str().expect("cart").to_owned();
    let guess = |ip: &'static str| {
        let t = &t;
        let cart = cart.clone();
        async move {
            let req = Request::post(format!("/storefront/api/v1/carts/{cart}/gift_cards"))
                .header("content-type", "application/json")
                .header("x-shop-domain", "a.test")
                .header("x-forwarded-for", ip)
                .body(Body::from(
                    json!({"code": "AAAA-BBBB-CCCC-DDDD"}).to_string(),
                ))
                .expect("req");
            t.raw(req).await.0
        }
    };
    for _ in 0..3 {
        assert_eq!(guess("10.0.0.9").await, StatusCode::UNPROCESSABLE_ENTITY);
    }
    assert_eq!(guess("10.0.0.9").await, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        guess("10.0.0.8").await,
        StatusCode::UNPROCESSABLE_ENTITY,
        "other IPs unaffected"
    );
}

/// Review round 2 F3: the per-account login key is the email as login matches it (trimmed, case-folded),
/// so leading whitespace or case changes do not buy a fresh account budget.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn account_limit_key_normalises_email_like_login(pool: PgPool) {
    let t = T::with_cfg(
        pool,
        Config {
            rate_login_account_per_min: 3,
            rate_login_ip_per_min: 0,
            ..mem_cfg()
        },
    )
    .await;
    let (st, v) = t
        .call(
            "POST",
            "/storefront/api/v1/customers",
            Some("a.test"),
            None,
            Some(json!({"email": "ada@x.test", "password": PW})),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    let login = |email: &'static str, pw: &'static str| {
        let t = &t;
        async move {
            t.call(
                "POST",
                "/storefront/api/v1/auth/login",
                Some("a.test"),
                None,
                Some(json!({"email": email, "password": pw})),
            )
            .await
            .0
        }
    };
    for e in ["  ada@x.test", "\tADA@x.test"] {
        assert_eq!(
            login(e, "wrong-password").await,
            StatusCode::UNAUTHORIZED,
            "{e:?}"
        );
    }
    assert_eq!(
        login("   Ada@X.test ", PW).await,
        StatusCode::TOO_MANY_REQUESTS,
        "same account, budget spent"
    );
}

/// Review round 2 F4: a third party guessing at an account from its own addresses spends its own
/// (account, IP) budget, not the victim's; IPv6 clients are keyed by /64 so one prefix is one client.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn third_party_cannot_lock_out_account_and_ipv6_keyed_by_64(pool: PgPool) {
    let t = T::with_cfg(
        pool,
        Config {
            rate_login_account_per_min: 3,
            rate_login_ip_per_min: 3,
            trusted_proxy_hops: 1,
            ..mem_cfg()
        },
    )
    .await;
    let staff = |pw: &'static str, ip: &'static str| {
        let t = &t;
        async move {
            let req = Request::post("/admin/api/v1/auth/login")
                .header("content-type", "application/json")
                .header("x-forwarded-for", ip)
                .body(Body::from(
                    json!({"shop": "shop-a", "email": "owner@x.test", "password": pw}).to_string(),
                ))
                .expect("req");
            t.raw(req).await.0
        }
    };
    for ip in ["10.0.0.1", "10.0.0.2", "10.0.0.3", "10.0.0.4"] {
        assert_eq!(staff("wrong-password", ip).await, StatusCode::UNAUTHORIZED);
    }
    assert_eq!(
        staff(PW, "10.9.9.9").await,
        StatusCode::OK,
        "the owner's own address still gets in"
    );
    // one /64: three addresses share the per-IP budget of 3
    for ip in ["2001:db8:1:2::1", "2001:db8:1:2::2", "2001:db8:1:2:ffff::3"] {
        assert_eq!(staff("wrong-password", ip).await, StatusCode::UNAUTHORIZED);
    }
    assert_eq!(
        staff("wrong-password", "2001:db8:1:2:abcd::4").await,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(
        staff("wrong-password", "2001:db8:1:3::1").await,
        StatusCode::UNAUTHORIZED,
        "next /64 is another client"
    );
}

fn totals4(c: &Value) -> [i64; 4] {
    ["subtotal", "discount", "shipping", "total"]
        .map(|k| c["totals"][k]["amount_minor"].as_i64().expect("minor"))
}

fn want4(v: &Value) -> [i64; 4] {
    ["subtotal", "discount", "shipping", "total"].map(|k| v[k].as_i64().expect("want"))
}

/// App4.Dog giveaway (docs/app4dog-giveaway.md): a product-scoped fixed code equal to the toy's price
/// makes one toy free while shipping & handling is still charged; it does nothing for other products,
/// and once-per-customer stops a second free toy for the same email.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn giveaway_toy_free_shipping_charged(pool: PgPool) {
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    let f: Value = serde_json::from_str(include_str!("fixtures/giveaway.json")).expect("fx");
    let (s, toy) = t
        .call(
            "POST",
            "/admin/api/v1/products",
            None,
            Some(&tok),
            Some(f["toy"].clone()),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{toy}");
    let toy_v = toy["variants"][0]["id"].as_str().expect("v").to_owned();
    let tee_v = t.product(&tok).await["variants"][0]["id"]
        .as_str()
        .expect("v")
        .to_owned();
    let (s, z) = t
        .call(
            "POST",
            "/admin/api/v1/shipping_zones",
            None,
            Some(&tok),
            Some(f["zone"].clone()),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{z}");
    let mut rate = f["rate"].clone();
    rate["zone_id"] = z["id"].clone();
    let (s, r) = t
        .call(
            "POST",
            "/admin/api/v1/shipping_rates",
            None,
            Some(&tok),
            Some(rate),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{r}");
    // unknown (or another shop's) product → 422; duplicates collapse
    let mut bad = f["discount"].clone();
    bad["product_ids"] = json!([toy["id"], "01a27000-0000-7000-8000-000000000000"]);
    let (s, v) = t
        .call(
            "POST",
            "/admin/api/v1/discount_codes",
            None,
            Some(&tok),
            Some(bad),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    let mut code = f["discount"].clone();
    code["product_ids"] = json!([toy["id"], toy["id"]]);
    let (s, d) = t
        .call(
            "POST",
            "/admin/api/v1/discount_codes",
            None,
            Some(&tok),
            Some(code),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{d}");
    assert_eq!(d["product_ids"], json!([toy["id"]]), "{d}");

    // once-per-customer codes need a signed-in customer (owner decision 2026-12-26): every shopper here
    // registers, and the bearer token is the customer
    let sign_in = |email: Value| {
        let t = &t;
        async move {
            let (s, reg) = t
                .call(
                    "POST",
                    "/storefront/api/v1/customers",
                    Some("a.test"),
                    None,
                    Some(json!({"email": email, "password": "toy-password-1", "first_name": "T", "last_name": "S"})),
                )
                .await;
            assert_eq!(s, StatusCode::CREATED, "{reg}");
            reg["token"].as_str().expect("token").to_owned()
        }
    };
    let ada = sign_in(json!("ada@x.test")).await;
    let apply = |cart: String, tok: Option<String>| {
        let t = &t;
        let r = r["id"].clone();
        async move {
            let (s, c) = t
                .call(
                    "PATCH",
                    &format!("/storefront/api/v1/carts/{cart}"),
                    Some("a.test"),
                    tok.as_deref(),
                    Some(json!({"shipping_rate_id": r})),
                )
                .await;
            assert_eq!(s, StatusCode::OK, "{c}");
            t.call(
                "POST",
                &format!("/storefront/api/v1/carts/{cart}/discount_codes"),
                Some("a.test"),
                tok.as_deref(),
                Some(json!({"code": "freetoy"})),
            )
            .await
        }
    };

    // other product only: code refused
    let tee_cart = t.cart("a.test", Some(&ada), &tee_v, 1).await;
    let (s, v) = apply(tee_cart.clone(), Some(ada.clone())).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert!(
        v["error"]["message"]
            .as_str()
            .is_some_and(|m| m.contains(f["tee_only_error"].as_str().expect("e"))),
        "{v}"
    );

    // toy + tee: only the toy is free
    let mixed = t.cart("a.test", Some(&ada), &toy_v, 1).await;
    let (s, v) = t
        .call(
            "POST",
            &format!("/storefront/api/v1/carts/{mixed}/lines"),
            Some("a.test"),
            Some(&ada),
            Some(json!({"variant_id": tee_v, "quantity": 1})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, c) = apply(mixed, Some(ada.clone())).await;
    assert_eq!(s, StatusCode::OK, "{c}");
    assert_eq!(totals4(&c), want4(&f["toy_and_tee"]), "{c}");

    // toy only: pay shipping & handling; order pending for that amount (Stripe PI amount = total − paid)
    let cart = t.cart("a.test", Some(&ada), &toy_v, 1).await;
    let (s, c) = apply(cart.clone(), Some(ada.clone())).await;
    assert_eq!(s, StatusCode::OK, "{c}");
    assert_eq!(totals4(&c), want4(&f["toy_only"]), "{c}");
    let (s, o) = t
        .call(
            "POST",
            &format!("/storefront/api/v1/carts/{cart}/checkout"),
            Some("a.test"),
            Some(&ada),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{o}");
    assert_eq!(o["financial_status"], "pending", "{o}");
    assert_eq!(o["total"]["amount_minor"], f["toy_only"]["total"], "{o}");

    // same customer again: once per customer
    let again = t.cart("a.test", Some(&ada), &toy_v, 1).await;
    let (s, v) = apply(again, Some(ada.clone())).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert!(
        v.to_string().contains("already used by this customer"),
        "{v}"
    );
    // a guest cannot use it at all
    let guest = t.cart("a.test", None, &toy_v, 1).await;
    let (s, v) = apply(guest, None).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert!(v.to_string().contains("sign in"), "{v}");

    // re-address a fresh toy cart of customer `tok`: (email, shipping_address) patch → apply code status
    let attempt = |tok: String, email: Value, addr: Option<Value>| {
        let t = &t;
        let toy_v = toy_v.clone();
        let apply = &apply;
        async move {
            let cart = t.cart("a.test", Some(&tok), &toy_v, 1).await;
            let mut patch = json!({"email": email});
            if let Some(a) = addr {
                patch["shipping_address"] = a;
            }
            let (s, v) = t
                .call(
                    "PATCH",
                    &format!("/storefront/api/v1/carts/{cart}"),
                    Some("a.test"),
                    Some(&tok),
                    Some(patch),
                )
                .await;
            assert_eq!(s, StatusCode::OK, "{v}");
            let (s, v) = apply(cart.clone(), Some(tok)).await;
            (s, v, cart)
        }
    };
    // the same customer under other cart emails (aliases or not) is still the same customer
    for e in f["alias_emails"].as_array().expect("aliases") {
        let (s, v, _) = attempt(ada.clone(), e.clone(), None).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}: {v}");
        assert!(v.to_string().contains("already used"), "{v}");
    }
    // a new email at the same shipping address: once per address
    let carol = sign_in(f["same_address_other_email"].clone()).await;
    let (s, v, _) = attempt(carol, f["same_address_other_email"].clone(), None).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert!(v.to_string().contains("shipping address"), "{v}");
    // a genuinely new household gets its toy
    let h = &f["second_household"];
    let bob = sign_in(h["email"].clone()).await;
    let (s, c, cart) = attempt(
        bob.clone(),
        h["email"].clone(),
        Some(h["shipping_address"].clone()),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{c}");
    assert_eq!(totals4(&c), want4(&f["toy_only"]), "{c}");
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

    // race: two customers, one address, concurrent checkouts both pass preflight → the address unique
    // index lets one order through; the other is 409 "… for this shipping address"
    let r = &f["race_household"];
    let mut carts = vec![];
    for e in r["emails"].as_array().expect("emails") {
        let who = sign_in(e.clone()).await;
        let (s, c, cart) =
            attempt(who.clone(), e.clone(), Some(r["shipping_address"].clone())).await;
        assert_eq!(s, StatusCode::OK, "{c}");
        carts.push((cart, who));
    }
    let (u0, u1) = (
        format!("/storefront/api/v1/carts/{}/checkout", carts[0].0),
        format!("/storefront/api/v1/carts/{}/checkout", carts[1].0),
    );
    let (a, b) = tokio::join!(
        t.call("POST", &u0, Some("a.test"), Some(&carts[0].1), None),
        t.call("POST", &u1, Some("a.test"), Some(&carts[1].1), None)
    );
    let mut got = [(a.0, a.1.to_string()), (b.0, b.1.to_string())];
    got.sort_by_key(|g| g.0.as_u16()); // 201 before 409
    assert_eq!(got[0].0, StatusCode::CREATED, "{}", got[0].1);
    assert_eq!(got[1].0, StatusCode::CONFLICT, "{}", got[1].1);
    assert!(got[1].1.contains("shipping address"), "{}", got[1].1);

    // the unique index itself (what a checkout racing past preflight hits): redeeming for another order
    // at a used address → 409 naming the address, not the email
    let (s, tee_order) = t
        .call(
            "POST",
            &format!("/storefront/api/v1/carts/{tee_cart}/checkout"),
            Some("a.test"),
            Some(&ada),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{tee_order}");
    let shop: uuid::Uuid = sqlx::query_scalar("SELECT id FROM shops WHERE handle = 'shop-a'")
        .fetch_one(&t.pool)
        .await
        .expect("shop");
    let id = |v: &Value| v.as_str().expect("id").parse::<uuid::Uuid>().expect("uuid");
    let addr: commercerack_core::Address =
        serde_json::from_value(r["shipping_address"].clone()).expect("addr");
    let mut tx = commercerack_db::tenant_tx(&t.pool, shop).await.expect("tx");
    let err = commercerack_discount::repo::redeem(
        &mut tx,
        shop,
        id(&d["id"]),
        id(&tee_order["id"]),
        Some(uuid::Uuid::now_v7()), // some other signed-in customer
        &addr,
        0,
    )
    .await
    .expect_err("address already redeemed");
    assert!(err.to_string().contains("shipping address"), "{err}");
    drop(tx);

    // review round 4 F4: a street line with nothing left after normalisation has no address key: the code
    // is refused (not lumped together with every such address in the postcode), at apply and at redeem
    let blank =
        json!({"line1": " -- . ", "city": "London", "postal_code": "SW1A 1AA", "country": "GB"});
    let dash = sign_in(json!("dash@q.test")).await;
    let (s, v, _) = attempt(dash, json!("dash@q.test"), Some(blank.clone())).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert!(v.to_string().contains("street line"), "{v}");
    let blank: commercerack_core::Address = serde_json::from_value(blank).expect("addr");
    let mut tx = commercerack_db::tenant_tx(&t.pool, shop).await.expect("tx");
    let err = commercerack_discount::repo::redeem(
        &mut tx,
        shop,
        id(&d["id"]),
        id(&tee_order["id"]),
        Some(uuid::Uuid::now_v7()),
        &blank,
        0,
    )
    .await
    .expect_err("no address key");
    assert!(err.to_string().contains("street line"), "{err}");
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

/// (available, committed) at `loc` for `variant`.
async fn level_at(t: &T, tok: &str, variant: &str, loc: &str) -> (i64, i64) {
    let (s, v) = t
        .call(
            "GET",
            &format!("/admin/api/v1/variants/{variant}/inventory"),
            None,
            Some(tok),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let l = v["levels"]
        .as_array()
        .expect("levels")
        .iter()
        .find(|l| l["location_id"] == loc)
        .unwrap_or_else(|| panic!("no level at {loc}: {v}"));
    (
        l["available"].as_i64().expect("a"),
        l["committed"].as_i64().expect("c"),
    )
}

/// PR 6 follow-up: stock at any active location is sellable; checkout draws from the default location
/// first, then the others, and cancel / fulfill give back where the order drew from. Inactive
/// locations are not sellable.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn sellable_stock_spans_active_locations(pool: PgPool) {
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    let p = t.product(&tok).await;
    let medium = p["variants"][1]["id"].as_str().expect("v").to_owned(); // stock 1 at default
    let (s, locs) = t
        .call("GET", "/admin/api/v1/locations", None, Some(&tok), None)
        .await;
    assert_eq!(s, StatusCode::OK, "{locs}");
    let home = locs[0]["id"].as_str().expect("default").to_owned();
    let (s, w) = t
        .call(
            "POST",
            "/admin/api/v1/locations",
            None,
            Some(&tok),
            Some(json!({"name": "Warehouse"})),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{w}");
    let wh = w["id"].as_str().expect("id").to_owned();
    let (s, v) = t
        .call(
            "PUT",
            &format!("/admin/api/v1/variants/{medium}/inventory"),
            None,
            Some(&tok),
            Some(json!({"location_id": wh, "available": 3})),
        )
        .await;
    assert_eq!(
        s,
        StatusCode::OK,
        "level created at a non-default location: {v}"
    );
    let (s, v) = t
        .call(
            "POST",
            &format!("/admin/api/v1/variants/{medium}/inventory/adjustments"),
            None,
            Some(&tok),
            Some(json!({"location_id": uuid::Uuid::now_v7(), "delta": 1, "reason": "received"})),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND, "unknown location: {v}");

    let cart = t.cart("a.test", None, &medium, 4).await;
    let (s, o) = t
        .call(
            "POST",
            &format!("/storefront/api/v1/carts/{cart}/checkout"),
            Some("a.test"),
            None,
            None,
        )
        .await;
    assert_eq!(
        s,
        StatusCode::CREATED,
        "4 = 1 (default) + 3 (warehouse): {o}"
    );
    assert_eq!(level_at(&t, &tok, &medium, &home).await, (0, 1));
    assert_eq!(level_at(&t, &tok, &medium, &wh).await, (0, 3));
    let oid = o["id"].as_str().expect("id");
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
    assert_eq!(level_at(&t, &tok, &medium, &home).await, (1, 0));
    assert_eq!(
        level_at(&t, &tok, &medium, &wh).await,
        (3, 0),
        "back where it came from"
    );
    let (_, inv) = t
        .call(
            "GET",
            &format!("/admin/api/v1/variants/{medium}/inventory"),
            None,
            Some(&tok),
            None,
        )
        .await;
    let back: Vec<(String, i64)> = inv["history"]
        .as_array()
        .expect("history")
        .iter()
        .filter(|a| a["reason"] == "order_cancelled")
        .map(|a| {
            (
                a["location_id"].as_str().expect("loc").to_owned(),
                a["committed_delta"].as_i64().expect("c"),
            )
        })
        .collect();
    assert_eq!(
        back.len(),
        2,
        "one ledger row per drawn location, no empty rows: {back:?}"
    );
    assert!(back.contains(&(home.clone(), -1)) && back.contains(&(wh.clone(), -3)));

    // fulfillment ships from the locations the order drew from
    let cart = t.cart("a.test", None, &medium, 3).await;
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
    let (s, f) = t
        .call(
            "POST",
            &format!("/admin/api/v1/orders/{oid}/fulfill"),
            None,
            Some(&tok),
            Some(json!({})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{f}");
    assert_eq!(level_at(&t, &tok, &medium, &home).await, (0, 0));
    assert_eq!(level_at(&t, &tok, &medium, &wh).await, (1, 0));

    // an inactive location's stock is not sellable
    sqlx::query("UPDATE locations SET active = false WHERE id = $1::uuid")
        .bind(&wh)
        .execute(&t.pool)
        .await
        .expect("deactivate");
    let (s, pv) = t
        .call(
            "GET",
            &format!(
                "/storefront/api/v1/products/{}",
                p["handle"].as_str().expect("h")
            ),
            Some("a.test"),
            None,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{pv}");
    let sellable = pv["variants"]
        .as_array()
        .expect("variants")
        .iter()
        .find(|v| v["id"] == medium.as_str())
        .expect("medium")
        .clone();
    assert_eq!(
        sellable["available"], 0,
        "inactive warehouse not counted: {sellable}"
    );
}

/// PR 6 follow-up: a rejected manual transaction answers 409 but its timeline (audit) entry stays.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn rejected_payment_event_keeps_audit_record(pool: PgPool) {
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
    let (s, e) = t
        .call(
            "POST",
            &format!("/admin/api/v1/orders/{oid}/transactions"),
            None,
            Some(&tok),
            Some(json!({"event": {"type": "refunded", "amount_minor": 100}, "reference": "nothing paid"})),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "{e}");
    let (s, g) = t
        .call(
            "GET",
            &format!("/admin/api/v1/orders/{oid}"),
            None,
            Some(&tok),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{g}");
    assert_eq!(g["financial_status"], "pending", "state unchanged");
    let rejected: Vec<&Value> = g["events"]
        .as_array()
        .expect("events")
        .iter()
        .filter(|e| e["kind"] == "payment" && e["data"]["outcome"] == "rejected")
        .collect();
    assert_eq!(rejected.len(), 1, "audit record kept: {g}");
    assert_eq!(rejected[0]["data"]["reference"], "manual:nothing paid");
}

/// Phase 0 of the admin UI: who am I, and an append-only record of who changed what.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn me_and_audit_log(pool: PgPool) {
    let t = T::new(pool).await;
    let a = t.admin("shop-a").await;
    let b = t.admin("shop-b").await;
    let get = async |uri: &str, tok: Option<&str>| t.call("GET", uri, None, tok, None).await;

    let (s, me) = get("/admin/api/v1/me", Some(&a)).await;
    assert_eq!(s, StatusCode::OK, "{me}");
    assert_eq!(
        (&me["name"], &me["role"], &me["via_api_key"]),
        (&json!("owner@x.test"), &json!("owner"), &json!(false))
    );
    assert_eq!(me["shop"]["handle"], "shop-a");
    let (s, _) = get("/admin/api/v1/me", None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    // a key acts under its own name and role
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
    let (_, me) = get("/admin/api/v1/me", Some(key)).await;
    assert_eq!(
        (&me["name"], &me["role"], &me["via_api_key"], &me["id"]),
        (&json!("picker"), &json!("staff"), &json!(true), &k["id"])
    );
    let (s, _) = get("/admin/api/v1/audit-log", Some(key)).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "staff cannot read the audit log");

    let p = t.product(&a).await;
    let vid = p["variants"][0]["id"].as_str().expect("variant");
    let (s, _) = t
        .call(
            "PUT",
            &format!("/admin/api/v1/variants/{vid}/inventory"),
            None,
            Some(key),
            Some(json!({"available": 7})),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    // refused or failed changes leave nothing behind
    for (m, uri, tok, body, want) in [
        (
            "POST",
            "/admin/api/v1/products",
            key,
            serde_json::from_str(include_str!("fixtures/tee_product.json")).expect("fixture"),
            StatusCode::FORBIDDEN,
        ),
        (
            "PATCH",
            "/admin/api/v1/products/00000000-0000-0000-0000-000000000000",
            &a,
            json!({"title": "x"}),
            StatusCode::NOT_FOUND,
        ),
    ] {
        let (s, _) = t.call(m, uri, None, Some(tok), Some(body)).await;
        assert_eq!(s, want, "{m} {uri}");
    }

    let (s, l) = get("/admin/api/v1/audit-log", Some(&a)).await;
    assert_eq!(s, StatusCode::OK, "{l}");
    let got: Vec<[&str; 3]> = l
        .as_array()
        .expect("list")
        .iter()
        .map(|e| ["actor_name", "action", "subject"].map(|f| e[f].as_str().expect("text")))
        .collect();
    let stock = format!("/variants/{vid}/inventory");
    assert_eq!(
        got,
        [
            ["picker", "PUT /variants/{id}/inventory", &stock],
            ["owner@x.test", "POST /products", "/products"],
            ["owner@x.test", "POST /api-keys", "/api-keys"],
            ["owner@x.test", "sign_in", "password"],
        ]
    );
    assert_eq!(
        l[0]["actor"],
        format!("api_key:{}", k["id"].as_str().expect("id"))
    );
    assert!(l[1]["actor"].as_str().expect("actor").starts_with("staff:"));

    // paging, and no other shop's entries
    let (_, first) = get("/admin/api/v1/audit-log?limit=1", Some(&a)).await;
    assert_eq!(first.as_array().map(Vec::len), Some(1));
    let before = first[0]["id"].as_str().expect("id");
    let (_, rest) = get(
        &format!("/admin/api/v1/audit-log?before={before}"),
        Some(&a),
    )
    .await;
    assert_eq!(
        rest.as_array().expect("list")[..],
        l.as_array().expect("list")[1..]
    );
    let (_, other) = get("/admin/api/v1/audit-log", Some(&b)).await;
    assert_eq!(other.as_array().map(Vec::len), Some(1), "{other}");
    t.pool.close().await;
}

// ------------------------------------------------------------------ order desk (admin plan, phase 1)

fn uuid() -> String {
    uuid::Uuid::now_v7().to_string()
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn orders_are_found_by_number_email_name_sku_tag_and_status(pool: PgPool) {
    let t = T::new(pool).await;
    let a = t.admin("shop-a").await;
    let p = t.product(&a).await;
    let (small, medium) = (
        p["variants"][0]["id"].as_str().expect("v"),
        p["variants"][1]["id"].as_str().expect("v"),
    );
    let first = t.order(&a, small, 1).await;
    let second = t.order(&a, medium, 1).await;
    let (s, o) = t
        .desk(
            &a,
            "PATCH",
            &second,
            "",
            Some(json!({"email": "Grace@X.test", "tags": ["Rush", "gift"]})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{o}");
    assert_eq!(
        (&o["email"], &o["tags"]),
        (&json!("grace@x.test"), &json!(["gift", "rush"]))
    );

    let numbers = async |query: &str| -> Vec<i64> {
        let uri = format!("/admin/api/v1/orders?{query}");
        let (s, l) = t.call("GET", &uri, None, Some(&a), None).await;
        assert_eq!(s, StatusCode::OK, "{l}");
        l.as_array()
            .expect("list")
            .iter()
            .map(|o| o["number"].as_i64().expect("number"))
            .collect()
    };
    for (query, want) in [
        ("", vec![1002, 1001]),
        ("q=1001", vec![1001]),
        ("q=%231002", vec![1002]),
        ("q=100", vec![]), // a number matches whole
        ("q=GRACE%40", vec![1002]),
        ("q=tee-m", vec![1002]),
        ("q=TEE", vec![1002, 1001]),
        ("q=ada%20love", vec![1002, 1001]), // recipient
        ("q=%25", vec![]),                  // no wildcards
        ("q=%20", vec![1002, 1001]),
        ("tag=rush", vec![1002]),
        ("tag=rus", vec![]),
        ("fulfillment_status=unfulfilled", vec![1002, 1001]),
        ("fulfillment_status=fulfilled", vec![]),
        ("status=cancelled", vec![]),
        ("financial_status=pending&q=tee-s", vec![1001]),
        ("limit=1", vec![1002]),
        ("from=2020-01-01T00:00:00Z", vec![1002, 1001]),
        ("from=2100-01-01T00:00:00Z", vec![]),
        ("to=2020-01-01T00:00:00Z", vec![]),
        ("customer_id=00000000-0000-0000-0000-000000000000", vec![]),
    ] {
        assert_eq!(numbers(query).await, want, "{query}");
    }
    assert_eq!(
        numbers(&format!("before={}", second["id"].as_str().expect("id"))).await,
        [1001]
    );
    // other tenants see and find nothing
    let b = t.admin("shop-b").await;
    let (_, l) = t
        .call("GET", "/admin/api/v1/orders?q=tee", None, Some(&b), None)
        .await;
    assert_eq!(l, json!([]));
    assert_eq!(
        t.desk(&b, "GET", &first, "", None).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        t.desk(&b, "POST", &first, "/notes", Some(json!({"body": "x"})))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn notes_and_tags_stay_with_staff(pool: PgPool) {
    let t = T::new(pool).await;
    let a = t.admin("shop-a").await;
    let p = t.product(&a).await;
    let v = p["variants"][0]["id"].as_str().expect("v");
    let cart = t.cart("a.test", None, v, 1).await;
    let checkout = format!("/storefront/api/v1/carts/{cart}/checkout");
    let (_, o) = t.call("POST", &checkout, Some("a.test"), None, None).await;
    let (s, seen) = t
        .desk(
            &a,
            "POST",
            &o,
            "/notes",
            Some(json!({"body": " difficult customer "})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{seen}");
    assert_eq!(seen["notes"][0]["body"], "difficult customer");
    assert_eq!(seen["notes"][0]["author"], "owner@x.test");
    let (s, _) = t
        .desk(&a, "PATCH", &o, "", Some(json!({"tags": ["secret-tag"]})))
        .await;
    assert_eq!(s, StatusCode::OK);
    for body in [json!({"body": " "}), json!({"body": "x".repeat(5001)})] {
        let (s, r) = t.desk(&a, "POST", &o, "/notes", Some(body)).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(r.to_string().contains("1 to 5000 characters"), "{r}");
    }
    let longest = json!({"body": "x".repeat(5000)});
    let (s, _) = t.desk(&a, "POST", &o, "/notes", Some(longest)).await;
    assert_eq!(s, StatusCode::OK);
    // an operator-only timeline entry (owner decision 2026-12-26: shoppers see an allow-list of events)
    let shop: uuid::Uuid = sqlx::query_scalar("SELECT id FROM shops WHERE handle = 'shop-a'")
        .fetch_one(&t.pool)
        .await
        .expect("shop");
    let oid: uuid::Uuid = o["id"].as_str().expect("id").parse().expect("uuid");
    let mut tx = commercerack_db::tenant_tx(&t.pool, shop).await.expect("tx");
    commercerack_order::annotate(
        &mut tx,
        shop,
        oid,
        "payment_anomaly",
        json!({"kind": "staff-eyes-only"}),
    )
    .await
    .expect("annotate");
    tx.commit().await.expect("commit");
    // the shopper's view of the same order
    let uri = format!("/storefront/api/v1/carts/{cart}/order");
    let (s, shopper) = t.call("GET", &uri, Some("a.test"), None, None).await;
    assert_eq!(s, StatusCode::OK);
    let text = shopper.to_string();
    for secret in [
        "difficult",
        "secret-tag",
        "notes",
        "\"tags\"",
        "refunds",
        "payment_anomaly",
        "staff-eyes-only",
    ] {
        assert!(!text.contains(secret), "{secret} leaks: {text}");
    }
    assert_eq!(
        shopper["events"][0]["kind"], "placed",
        "shopper events stay: {text}"
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn ships_part_then_the_rest(pool: PgPool) {
    let t = T::new(pool).await;
    let a = t.admin("shop-a").await;
    let p = t.product(&a).await;
    let v = p["variants"][0]["id"].as_str().expect("v");
    let o = t.order(&a, v, 3).await;
    let line = &o["lines"][0]["id"];
    assert_eq!(t.available(&a, v).await, (2, 3));
    let ship = async |body: Value| t.desk(&a, "POST", &o, "/fulfillments", Some(body)).await;

    let addr: Value = serde_json::from_str(include_str!("fixtures/address.json")).expect("addr");
    let mut moved = addr.clone();
    moved["city"] = json!("Perth");
    let (s, r) = t
        .desk(
            &a,
            "PATCH",
            &o,
            "",
            Some(json!({"shipping_address": moved})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["shipping_address"]["city"], "Perth");

    let first = json!({"id": uuid(), "lines": [{"line_id": line, "quantity": 1}], "tracking": " 1Z ", "carrier": "AusPost"});
    for _ in 0..2 {
        // the second press changes nothing
        let (s, r) = ship(first.clone()).await;
        assert_eq!(s, StatusCode::OK, "{r}");
        assert_eq!(r["fulfillment_status"], "partially_fulfilled");
        assert_eq!(r["lines"][0]["fulfilled_quantity"], 1);
        assert_eq!(r["fulfillments"].as_array().expect("f").len(), 1);
        assert_eq!(r["fulfillments"][0]["tracking"], "1Z");
        assert_eq!(
            r["fulfillments"][0]["lines"],
            json!([{"line_id": line, "quantity": 1}])
        );
    }
    assert_eq!(
        t.available(&a, v).await,
        (2, 2),
        "only one unit left the building"
    );
    for (body, want) in [
        (
            json!({"lines": [{"line_id": line, "quantity": 3}]}),
            StatusCode::CONFLICT,
        ),
        (json!({"lines": []}), StatusCode::UNPROCESSABLE_ENTITY),
        (
            json!({"lines": [{"line_id": uuid(), "quantity": 1}]}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
    ] {
        assert_eq!(ship(body.clone()).await.0, want, "{body}");
    }
    let (s, _) = t
        .desk(&a, "PATCH", &o, "", Some(json!({"shipping_address": addr})))
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "part of it is on its way");
    let (s, _) = t.desk(&a, "POST", &o, "/cancel", Some(json!({}))).await;
    assert_eq!(s, StatusCode::CONFLICT);

    let (s, r) = ship(json!({"id": uuid(), "tracking": "1Z2"})).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["fulfillment_status"], "fulfilled");
    assert_eq!(r["fulfillments"][1]["lines"][0]["quantity"], 2);
    assert_eq!(t.available(&a, v).await, (2, 0));
    let (s, _) = ship(json!({"id": uuid()})).await;
    assert_eq!(s, StatusCode::CONFLICT, "nothing left");
    let id = o["id"].as_str().expect("id");
    assert_eq!(
        t.outbox(id).await,
        ["order.created", "order.fulfilled", "order.fulfilled"],
        "one email per parcel"
    );
    // a shipment id is not reusable on another order
    let other = t.order(&a, v, 1).await;
    let (s, _) = t
        .desk(&a, "POST", &other, "/fulfillments", Some(first))
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, _) = t
        .desk(
            &a,
            "POST",
            &other,
            "/emails",
            Some(json!({"email": "shipped"})),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "nothing has shipped");
    let again = json!({"email": "shipped"});
    let (s, r) = t.desk(&a, "POST", &o, "/emails", Some(again)).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(
        t.outbox(id).await.last().map(String::as_str),
        Some("email.shipped")
    );
    let (s, r) = t
        .desk(
            &a,
            "POST",
            &o,
            "/emails",
            Some(json!({"email": "confirmation"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(
        t.outbox(id).await.last().map(String::as_str),
        Some("email.order_confirmation")
    );
}

/// Mark an order paid by the card intent `pi`, as the Stripe webhook does.
async fn pay_by_card(t: &T, order: &Value, pi: &str) {
    use commercerack_payments::ledger::{NewIntent, Provider, apply_event, insert_intent};
    use commercerack_payments::status::{IntentStatus, Transition, Txn, TxnKind, TxnStatus};
    let order_id: uuid::Uuid = order["id"].as_str().expect("id").parse().expect("uuid");
    let shop_id: uuid::Uuid = sqlx::query_scalar("SELECT shop_id FROM orders WHERE id = $1")
        .bind(order_id)
        .fetch_one(&t.pool)
        .await
        .expect("shop");
    let amount_minor = order["total"]["amount_minor"].as_i64().expect("total");
    insert_intent(
        &t.pool,
        &NewIntent {
            id: uuid::Uuid::now_v7(),
            shop_id,
            order_id,
            provider: Provider::Stripe,
            stripe_intent_id: pi.into(),
            amount_minor,
            currency: "USD".into(),
            livemode: false,
        },
    )
    .await
    .expect("intent");
    let paid = Transition {
        stripe_intent_id: pi.into(),
        shop_id: Some(shop_id),
        status: Some(IntentStatus::Succeeded),
        txn: Some(Txn {
            kind: TxnKind::Sale,
            status: TxnStatus::Success,
            amount_minor,
            currency: "USD".into(),
            stripe_object_id: pi.into(),
            failure_code: None,
        }),
    };
    apply_event(
        &t.pool,
        shop_id,
        &format!("evt_{pi}"),
        "payment_intent.succeeded",
        &paid,
    )
    .await
    .expect("paid");
}

/// Stripe that refunds like the real one: one refund per idempotency key, a running total per charge.
async fn refunding_stripe() -> wiremock::MockServer {
    use wiremock::matchers::{method, path};
    let refund: Value = serde_json::from_str(include_str!(
        "../../payments/tests/fixtures/objects/refund.json"
    ))
    .expect("fixture");
    let charge: Value = serde_json::from_str(include_str!(
        "../../payments/tests/fixtures/objects/charge.json"
    ))
    .expect("fixture");
    let seen = std::sync::Mutex::new(Vec::<(String, Value)>::new());
    let server = wiremock::MockServer::start().await;
    wiremock::Mock::given(method("POST"))
        .and(path("/v1/refunds"))
        .respond_with(move |req: &wiremock::Request| {
            let key = req.headers["idempotency-key"]
                .to_str()
                .expect("key")
                .to_owned();
            let form: std::collections::HashMap<String, String> =
                form_urlencoded::parse(&req.body).into_owned().collect();
            let mut seen = seen.lock().expect("lock");
            if let Some((_, r)) = seen.iter().find(|(k, _)| *k == key) {
                return wiremock::ResponseTemplate::new(200).set_body_json(r);
            }
            let amount: i64 = form["amount"].parse().expect("amount");
            let before: i64 = seen
                .iter()
                .map(|(_, r)| r["amount"].as_i64().unwrap_or(0))
                .sum();
            let mut r = refund.clone();
            r["id"] = json!(format!("re_{}", seen.len() + 1));
            r["amount"] = json!(amount);
            r["charge"] = charge.clone();
            r["charge"]["id"] = json!("ch_1");
            r["charge"]["amount_refunded"] = json!(before + amount);
            seen.push((key, r.clone()));
            wiremock::ResponseTemplate::new(200).set_body_json(r)
        })
        .mount(&server)
        .await;
    server
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn card_refund_reaches_stripe_once_and_never_exceeds_what_was_paid(pool: PgPool) {
    let stripe = refunding_stripe().await;
    let t = T::with_stripe(pool, stripe.uri()).await;
    let a = t.admin("shop-a").await;
    let p = t.product(&a).await;
    let v = p["variants"][0]["id"].as_str().expect("v");
    let o = t.order(&a, v, 2).await;
    assert_eq!(o["total"]["amount_minor"], 5000);
    let refund = async |body: &Value| t.desk(&a, "POST", &o, "/refunds", Some(body.clone())).await;
    let line = &o["lines"][0]["id"];
    let half = json!({"id": uuid(), "method": "original", "amount_minor": 2500, "reason": "torn",
        "restock": [{"line_id": line, "quantity": 1}]});
    assert_eq!(
        refund(&half).await.0,
        StatusCode::CONFLICT,
        "nothing paid yet"
    );
    pay_by_card(&t, &o, "pi_1").await;
    assert_eq!(
        refund(&half).await.0,
        StatusCode::CONFLICT,
        "nothing shipped to restock"
    );
    t.desk(&a, "POST", &o, "/fulfillments", Some(json!({})))
        .await;
    assert_eq!(t.available(&a, v).await, (3, 0));

    // pressed twice, at the same time
    let (one, two) = tokio::join!(refund(&half), refund(&half));
    for (s, r) in [one, two, refund(&half).await] {
        assert_eq!(s, StatusCode::OK, "{r}");
        assert_eq!(r["refunds"].as_array().expect("refunds").len(), 1);
    }
    let (_, r) = t.desk(&a, "GET", &o, "", None).await;
    assert_eq!(r["financial_status"], "partially_refunded");
    assert_eq!(r["refunded"]["amount_minor"], 2500);
    let got = &r["refunds"][0];
    assert_eq!(
        (&got["status"], &got["reason"], &got["actor"], &got["error"]),
        (
            &json!("succeeded"),
            &json!("torn"),
            &json!("owner@x.test"),
            &Value::Null
        )
    );
    assert_eq!(r["refundable"]["original"]["amount_minor"], 2500);
    assert_eq!(r["refundable"]["provider"], "stripe");
    assert_eq!(t.available(&a, v).await, (4, 0), "restocked once");
    let keys: std::collections::HashSet<String> = stripe
        .received_requests()
        .await
        .expect("requests")
        .iter()
        .map(|r| {
            r.headers["idempotency-key"]
                .to_str()
                .expect("key")
                .to_owned()
        })
        .collect();
    assert_eq!(keys.len(), 1, "one refund at Stripe: {keys:?}");

    let mut again = half.clone();
    again["amount_minor"] = json!(100);
    assert_eq!(
        refund(&again).await.0,
        StatusCode::CONFLICT,
        "same id, other amount"
    );
    for (body, want) in [
        (
            json!({"id": uuid(), "method": "original", "amount_minor": 2501}),
            StatusCode::CONFLICT,
        ),
        (
            json!({"id": uuid(), "method": "manual", "amount_minor": 2501}),
            StatusCode::CONFLICT,
        ),
        (
            json!({"id": uuid(), "method": "gift_card", "amount_minor": 1}),
            StatusCode::CONFLICT,
        ),
        (
            json!({"id": uuid(), "method": "manual", "amount_minor": 1, "reason": "x".repeat(501)}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({"id": uuid(), "method": "original", "amount_minor": 0}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({"id": uuid(), "method": "original", "amount_minor": 1,
            "restock": [{"line_id": line, "quantity": 2}]}),
            StatusCode::CONFLICT,
        ),
        // one shipped item cannot come back twice in one refund, and "none" is not a restock
        (
            json!({"id": uuid(), "method": "original", "amount_minor": 1,
            "restock": [{"line_id": line, "quantity": 1}, {"line_id": line, "quantity": 1}]}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({"id": uuid(), "method": "original", "amount_minor": 1,
            "restock": [{"line_id": line, "quantity": 0}]}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
    ] {
        assert_eq!(refund(&body).await.0, want, "{body}");
    }
    // the rest of the money, and the last of the two shipped items
    let rest = json!({"id": uuid(), "method": "original", "amount_minor": 2500,
        "restock": [{"line_id": line, "quantity": 1}]});
    let (s, r) = refund(&rest).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(t.available(&a, v).await, (5, 0));
    assert_eq!(r["financial_status"], "refunded");
    assert_eq!(r["refundable"]["total"]["amount_minor"], 0);

    // staff may ship and annotate, not refund
    let (_, k) = t
        .call(
            "POST",
            "/admin/api/v1/api-keys",
            None,
            Some(&a),
            Some(json!({"name": "k", "role": "staff"})),
        )
        .await;
    let key = k["token"].as_str().expect("key");
    let (s, _) = t.desk(key, "POST", &o, "/refunds", Some(half)).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(
        t.desk(key, "POST", &o, "/capture", None).await.0,
        StatusCode::FORBIDDEN
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn unclear_refund_is_finished_later_and_a_refusal_is_shown(pool: PgPool) {
    use wiremock::matchers::method;
    let down = wiremock::MockServer::start().await;
    let refusal =
        json!({"error": {"type": "invalid_request_error", "message": "Charge ch_1 is disputed."}});
    for (code, body) in [
        (500, json!({"error": {"type": "api_error"}})),
        (400, refusal),
    ] {
        // Stripe's client may retry a 500 by itself: answer it until the mock is replaced
        wiremock::Mock::given(method("POST"))
            .respond_with(wiremock::ResponseTemplate::new(code).set_body_json(body))
            .with_priority(if code == 500 { 1 } else { 2 })
            .up_to_n_times(if code == 500 { 1 } else { 100 })
            .mount(&down)
            .await;
    }
    let t = T::with_stripe(pool, down.uri()).await;
    let a = t.admin("shop-a").await;
    let p = t.product(&a).await;
    let v = p["variants"][0]["id"].as_str().expect("v");
    let o = t.order(&a, v, 1).await;
    pay_by_card(&t, &o, "pi_1").await;
    let body = json!({"id": uuid(), "method": "original", "amount_minor": 2500});
    let (s, r) = t.desk(&a, "POST", &o, "/refunds", Some(body.clone())).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["refunds"][0]["status"], "pending", "{r}");
    assert_eq!(r["refunded"]["amount_minor"], 0);
    assert_eq!(
        r["refundable"]["total"]["amount_minor"], 0,
        "a pending refund holds its money"
    );

    // the worker picks it up once Stripe answers
    let stripe = refunding_stripe().await;
    let cfg = commercerack_payments::Config {
        stripe_secret_key: "sk_test_x".into(),
        stripe_api_base: Some(stripe.uri()),
        ..commercerack_payments::Config::default()
    };
    let sweep =
        |cfg| commercerack_payments::sweep::Sweeper::new(t.pool.clone(), cfg).expect("sweeper");
    assert_eq!(
        sweep(&cfg).run_once().await.expect("sweep").staff_refunds,
        0,
        "too fresh"
    );
    sqlx::query("UPDATE refunds SET created_at = now() - interval '2 minutes'")
        .execute(&t.pool)
        .await
        .expect("age");
    let off = commercerack_payments::Config::default();
    assert_eq!(
        sweep(&off).run_once().await.expect("sweep").staff_refunds,
        0,
        "not set up here"
    );
    assert_eq!(
        sweep(&cfg).run_once().await.expect("sweep").staff_refunds,
        1
    );
    assert_eq!(
        sweep(&cfg).run_once().await.expect("sweep").staff_refunds,
        0
    );
    let (_, r) = t.desk(&a, "GET", &o, "", None).await;
    assert_eq!(r["refunds"][0]["status"], "succeeded");
    assert_eq!(r["financial_status"], "refunded");

    // a refusal frees the money again and says why
    let o = t.order(&a, v, 1).await;
    pay_by_card(&t, &o, "pi_2").await;
    let body = json!({"id": uuid(), "method": "original", "amount_minor": 2500});
    let (_, r) = t.desk(&a, "POST", &o, "/refunds", Some(body)).await;
    assert_eq!(r["refunds"][0]["status"], "failed", "{r}");
    assert_eq!(r["refunds"][0]["error"], "Charge ch_1 is disputed.");
    assert_eq!(r["refundable"]["original"]["amount_minor"], 2500);

    // Stripe forgets keys after a day: no blind repeat
    let o = t.order(&a, v, 1).await;
    pay_by_card(&t, &o, "pi_3").await;
    sqlx::query(
        "INSERT INTO refunds (id, shop_id, order_id, method, payment_intent_id, amount_minor, actor, created_at) \
         SELECT gen_random_uuid(), shop_id, order_id, 'original', id, 100, 'x', now() - interval '24 hours' \
         FROM payment_intents WHERE stripe_intent_id = 'pi_3'",
    )
    .execute(&t.pool)
    .await
    .expect("old");
    let before = stripe.received_requests().await.expect("requests").len();
    assert_eq!(
        sweep(&cfg).run_once().await.expect("sweep").staff_refunds,
        1
    );
    assert_eq!(
        stripe.received_requests().await.expect("requests").len(),
        before
    );
    let (_, r) = t.desk(&a, "GET", &o, "", None).await;
    assert_eq!(r["refunds"][0]["status"], "failed");
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn offline_payment_is_refunded_by_hand(pool: PgPool) {
    let t = T::new(pool).await;
    let a = t.admin("shop-a").await;
    let p = t.product(&a).await;
    let v = p["variants"][0]["id"].as_str().expect("v");
    let o = t.order(&a, v, 1).await;
    let pay = json!({"event": {"type": "captured", "amount_minor": 2500}, "reference": "bank"});
    let (s, _) = t.desk(&a, "POST", &o, "/transactions", Some(pay)).await;
    assert_eq!(s, StatusCode::OK);
    let card = json!({"id": uuid(), "method": "original", "amount_minor": 1});
    let (s, _) = t.desk(&a, "POST", &o, "/refunds", Some(card)).await;
    assert_eq!(s, StatusCode::CONFLICT, "no card paid");
    let hand =
        json!({"id": uuid(), "method": "manual", "amount_minor": 1000, "reason": "x".repeat(500)});
    for _ in 0..2 {
        let (s, r) = t.desk(&a, "POST", &o, "/refunds", Some(hand.clone())).await;
        assert_eq!(s, StatusCode::OK, "{r}");
        assert_eq!(r["refunded"]["amount_minor"], 1000);
        assert_eq!(r["refundable"]["total"]["amount_minor"], 1500);
        assert_eq!(r["refunds"][0]["status"], "succeeded");
    }
    assert_eq!(
        t.desk(&a, "POST", &o, "/capture", None).await.0,
        StatusCode::CONFLICT
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn authorized_card_is_captured_from_the_desk(pool: PgPool) {
    use commercerack_payments::ledger::{NewIntent, Provider, insert_intent};
    use wiremock::matchers::{header, method, path};
    let stripe = wiremock::MockServer::start().await;
    let mut pi: Value = serde_json::from_str(include_str!(
        "../../payments/tests/fixtures/objects/payment_intent.json"
    ))
    .expect("fixture");
    pi["id"] = json!("pi_1");
    pi["status"] = json!("succeeded");
    pi["capture_method"] = json!("manual");
    pi["amount_received"] = json!(2500);
    wiremock::Mock::given(method("POST"))
        .and(path("/v1/payment_intents/pi_1/capture"))
        .and(header("idempotency-key", "crk-capture-pi_1"))
        .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(pi))
        .expect(1)
        .mount(&stripe)
        .await;
    // the bank says no the first time
    wiremock::Mock::given(method("POST"))
        .and(path("/v1/payment_intents/pi_1/capture"))
        .respond_with(wiremock::ResponseTemplate::new(400).set_body_json(json!({
            "error": {"type": "invalid_request_error", "message": "The authorization has expired."}
        })))
        .with_priority(1)
        .up_to_n_times(1)
        .mount(&stripe)
        .await;
    let t = T::with_stripe(pool, stripe.uri()).await;
    let a = t.admin("shop-a").await;
    let p = t.product(&a).await;
    let o = t
        .order(&a, p["variants"][0]["id"].as_str().expect("v"), 1)
        .await;
    let order_id: uuid::Uuid = o["id"].as_str().expect("id").parse().expect("uuid");
    let shop_id = sqlx::query_scalar("SELECT shop_id FROM orders")
        .fetch_one(&t.pool)
        .await
        .expect("shop");
    insert_intent(
        &t.pool,
        &NewIntent {
            id: uuid::Uuid::now_v7(),
            shop_id,
            order_id,
            provider: Provider::Stripe,
            stripe_intent_id: "pi_1".into(),
            amount_minor: 2500,
            currency: "USD".into(),
            livemode: false,
        },
    )
    .await
    .expect("intent");
    sqlx::query("UPDATE payment_intents SET status = 'requires_capture'")
        .execute(&t.pool)
        .await
        .expect("authorized");
    assert_eq!(t.desk(&a, "GET", &o, "", None).await.1["capturable"], true);
    let (s, r) = t.desk(&a, "POST", &o, "/capture", None).await;
    assert_eq!(s, StatusCode::CONFLICT);
    let why = r.to_string();
    assert!(why.contains("authorization has expired"), "{why}");
    let (s, r) = t.desk(&a, "POST", &o, "/capture", None).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(
        (&r["financial_status"], &r["capturable"]),
        (&json!("paid"), &json!(false))
    );
    assert_eq!(
        t.desk(&a, "POST", &o, "/capture", None).await.0,
        StatusCode::CONFLICT,
        "once"
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn gift_card_money_goes_back_to_the_card(pool: PgPool) {
    let t = T::new(pool).await;
    let a = t.admin("shop-a").await;
    let p = t.product(&a).await;
    let v = p["variants"][0]["id"].as_str().expect("v");
    let card = async |method: &str, path: &str, body: Option<Value>| {
        let uri = format!("/admin/api/v1/gift_cards{path}");
        t.call(method, &uri, None, Some(&a), body).await.1
    };
    let g = card("POST", "", Some(json!({"initial_minor": 4000}))).await;
    let cart = t.cart("a.test", None, v, 1).await;
    let shop = async |path: &str, body: Option<Value>| {
        let uri = format!("/storefront/api/v1/carts/{cart}{path}");
        t.call("POST", &uri, Some("a.test"), None, body).await
    };
    let (s, c) = shop("/gift_cards", Some(json!({"code": g["code"]}))).await;
    assert_eq!(s, StatusCode::OK, "{c}");
    let (s, o) = shop("/checkout", None).await;
    assert_eq!(s, StatusCode::CREATED, "{o}");
    let (_, r) = t.desk(&a, "GET", &o, "", None).await;
    assert_eq!(r["refundable"]["gift_card"]["amount_minor"], 2500, "{r}");
    let part = json!({"id": uuid(), "method": "gift_card", "amount_minor": 1000});
    for _ in 0..2 {
        let (s, r) = t.desk(&a, "POST", &o, "/refunds", Some(part.clone())).await;
        assert_eq!(s, StatusCode::OK, "{r}");
        assert_eq!(r["refundable"]["gift_card"]["amount_minor"], 1500);
    }
    let id = g["gift_card"]["id"]
        .as_str()
        .or(g["id"].as_str())
        .expect("id");
    let now = card("GET", &format!("/{id}"), None).await;
    assert!(
        now.to_string().contains("\"amount_minor\":2500"),
        "4000 - 2500 + 1000: {now}"
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn stock_is_listed_and_corrections_name_who_and_why(pool: PgPool) {
    const NONE: [String; 0] = [];
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    let p = t.product(&tok).await;
    let variants = p["variants"].as_array().expect("variants").clone();
    let first = variants[0]["id"].as_str().expect("id").to_owned();
    let get = async |path: String| {
        let (s, v) = t
            .call(
                "GET",
                &format!("/admin/api/v1{path}"),
                None,
                Some(&tok),
                None,
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{path}: {v}");
        v
    };
    let send = async |method: &str, path: String, body: Option<Value>| {
        t.call(
            method,
            &format!("/admin/api/v1{path}"),
            None,
            Some(&tok),
            body,
        )
        .await
    };

    // a correction shows who, when and why
    let (s, l) = send(
        "PUT",
        format!("/variants/{first}/inventory"),
        Some(json!({"available": 3, "reference": "shelf count"})),
    )
    .await;
    assert_eq!(
        (s, l["available"].as_i64()),
        (StatusCode::OK, Some(3)),
        "{l}"
    );
    let h = &get(format!("/variants/{first}/inventory")).await["history"][0];
    assert_eq!(
        (
            h["reason"].as_str(),
            h["reference"].as_str(),
            h["actor"].as_str()
        ),
        (
            Some("correction"),
            Some("shelf count"),
            Some("owner@x.test")
        ),
        "{h}"
    );
    assert!(h["created_at"].is_string());
    let second = variants[1]["id"].as_str().expect("id");
    let (s, _) = send(
        "PUT",
        format!("/variants/{second}/inventory"),
        Some(json!({"available": 50})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    // checkout moves stock too, but nobody on staff did
    t.order(&tok, &first, 1).await;
    let h = &get(format!("/variants/{first}/inventory")).await["history"][0];
    assert_eq!(
        (h["reason"].as_str(), &h["actor"]),
        (Some("order_placed"), &Value::Null)
    );

    // the list: every variant once across pages, in product order
    let all = get("/inventory".into()).await;
    let ids = |v: &Value| -> Vec<String> {
        v["items"]
            .as_array()
            .expect("items")
            .iter()
            .map(|r| r["variant_id"].as_str().expect("id").to_owned())
            .collect()
    };
    let want: Vec<String> = variants
        .iter()
        .map(|v| v["id"].as_str().expect("id").to_owned())
        .collect();
    assert_eq!(ids(&all), want);
    assert_eq!(all["next"], Value::Null);
    let (mut paged, mut after) = (vec![], String::new());
    loop {
        let page = get(format!("/inventory?limit=1{after}")).await;
        paged.extend(ids(&page));
        match page["next"].as_str() {
            Some(n) => after = format!("&after={n}"),
            None => break,
        }
    }
    assert_eq!(paged, want);
    let full = get(format!("/inventory?limit={}", want.len())).await;
    assert_eq!(full["next"], Value::Null, "a full last page is the last");
    let row = &all["items"][0];
    assert_eq!(
        (
            row["available"].as_i64(),
            row["levels"][0]["committed"].as_i64()
        ),
        (Some(2), Some(1)),
        "{row}"
    );

    // search and low stock; an untracked variant is never low
    let sku = variants[0]["sku"].as_str().expect("sku").to_lowercase();
    assert_eq!(
        ids(&get(format!("/inventory?q={sku}")).await),
        std::slice::from_ref(&first)
    );
    assert_eq!(ids(&get("/inventory?q=nothing-like-it".into()).await), NONE);
    assert_eq!(
        ids(&get("/inventory?max_available=2".into()).await),
        std::slice::from_ref(&first)
    );
    assert_eq!(ids(&get("/inventory?max_available=1".into()).await), NONE);
    let pid = p["id"].as_str().expect("id");
    assert_eq!(
        ids(&get(format!("/inventory?product_id={pid}")).await),
        want
    );
    let (s, _) = send(
        "PATCH",
        format!("/variants/{first}"),
        Some(json!({"track_inventory": false})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let row = &get("/inventory".into()).await["items"][0];
    assert_eq!(
        (row["tracked"].as_bool(), row["allow_backorder"].as_bool()),
        (Some(false), Some(false))
    );
    assert_eq!(ids(&get("/inventory?max_available=2".into()).await), NONE);

    // another shop sees none of it
    let b = t.admin("shop-b").await;
    let (_, other) = t
        .call("GET", "/admin/api/v1/inventory", None, Some(&b), None)
        .await;
    assert_eq!(other["items"], json!([]));
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn locations_are_renamed_closed_and_deleted_when_empty(pool: PgPool) {
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    let variant = t.product(&tok).await["variants"][0]["id"]
        .as_str()
        .expect("id")
        .to_owned();
    let send = async |method: &str, path: String, body: Option<Value>| {
        t.call(
            method,
            &format!("/admin/api/v1{path}"),
            None,
            Some(&tok),
            body,
        )
        .await
    };
    let (_, all) = send("GET", "/locations".into(), None).await;
    let main = all[0]["id"].as_str().expect("id").to_owned();
    let (_, l) = send("POST", "/locations".into(), Some(json!({"name": "Annex"}))).await;
    let annex = l["id"].as_str().expect("id").to_owned();
    let patch =
        async |id: &str, body: Value| send("PATCH", format!("/locations/{id}"), Some(body)).await;

    let (s, l) = patch(&annex, json!({"name": " Warehouse "})).await;
    assert_eq!(
        (s, l["name"].as_str()),
        (StatusCode::OK, Some("Warehouse")),
        "{l}"
    );
    assert_eq!(
        patch(&annex, json!({"name": " "})).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        patch(&uuid(), json!({"name": "x"})).await.0,
        StatusCode::NOT_FOUND
    );
    let (_, all) = send("GET", "/locations".into(), None).await;
    assert_eq!(all[0]["is_default"], true, "still the first one: {all}");

    // stock at a closed location is not for sale, but still counted there
    let (s, _) = send(
        "PUT",
        format!("/variants/{variant}/inventory"),
        Some(json!({"location_id": annex, "available": 7})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let total = async || {
        let (_, v) = send("GET", "/inventory".into(), None).await;
        v["items"][0]["available"].as_i64().expect("available")
    };
    let open = total().await;
    let (s, l) = patch(&annex, json!({"active": false})).await;
    assert_eq!((s, l["active"].as_bool()), (StatusCode::OK, Some(false)));
    assert_eq!(total().await, open - 7);
    let (_, at) = send("GET", format!("/inventory?location_id={annex}"), None).await;
    assert_eq!(at["items"][0]["available"], 7);
    assert_eq!(at["items"][0]["levels"].as_array().map(Vec::len), Some(2));

    // a closed location cannot become the default; the default cannot close, stop or go
    assert_eq!(
        patch(&annex, json!({"is_default": true})).await.0,
        StatusCode::CONFLICT
    );
    let (s, l) = patch(&annex, json!({"is_default": true, "active": true})).await;
    assert_eq!(
        (s, l["is_default"].as_bool()),
        (StatusCode::OK, Some(true)),
        "{l}"
    );
    let (_, all) = send("GET", "/locations".into(), None).await;
    assert_eq!(
        (all[0]["id"].as_str(), all[1]["is_default"].as_bool()),
        (Some(annex.as_str()), Some(false))
    );
    assert_eq!(
        patch(&annex, json!({"active": false})).await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        patch(&annex, json!({"is_default": false})).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        patch(&main, json!({"is_default": false})).await.0,
        StatusCode::OK
    );
    let del = async |id: &str| send("DELETE", format!("/locations/{id}"), None).await.0;
    assert_eq!(del(&annex).await, StatusCode::CONFLICT, "default");
    assert_eq!(del(&main).await, StatusCode::CONFLICT, "has stock");
    let (_, l) = send("POST", "/locations".into(), Some(json!({"name": "Empty"}))).await;
    let empty = l["id"].as_str().expect("id").to_owned();
    assert_eq!(del(&empty).await, StatusCode::NO_CONTENT);
    assert_eq!(del(&empty).await, StatusCode::NOT_FOUND);
}

// ------------------------------------------------------------------ catalog desk

impl T {
    /// Admin call that must answer `want`.
    async fn adm(
        &self,
        tok: &str,
        want: StatusCode,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Value {
        let uri = format!("/admin/api/v1{path}");
        let (s, v) = self.call(method, &uri, None, Some(tok), body).await;
        assert_eq!(s, want, "{method} {path}: {v}");
        v
    }

    async fn shopper(&self, path: &str) -> (StatusCode, Value) {
        let uri = format!("/storefront/api/v1{path}");
        self.call("GET", &uri, Some("a.test"), None, None).await
    }
}

/// Field `key` of every item, as text.
fn each(items: &Value, key: &str) -> Vec<String> {
    items
        .as_array()
        .expect("array")
        .iter()
        .map(|i| {
            i[key]
                .as_str()
                .map_or_else(|| i[key].to_string(), str::to_owned)
        })
        .collect()
}

fn id(v: &Value) -> String {
    v["id"].as_str().expect("id").to_owned()
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn products_are_filtered_sorted_and_counted(pool: PgPool) {
    const OK: StatusCode = StatusCode::OK;
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    for (title, vendor, kind, tag, status) in [
        ("Mug", "Kiln", "Kitchen", "gift", "active"),
        ("Apron", "Loom", "Kitchen", "linen", "draft"),
        ("Zine 100%", "Press", "Print", "gift", "active"),
        ("Bowl", "Kiln", "Kitchen", "gift", "archived"),
    ] {
        t.adm(&tok, StatusCode::CREATED, "POST", "/products", Some(json!({
            "title": title, "vendor": vendor, "product_type": kind, "tags": [tag], "status": status,
            "variants": [{"price_minor": 100, "sku": format!("SKU-{title}")}],
        }))).await;
    }
    for (query, want, total) in [
        ("", vec!["Bowl", "Zine 100%", "Apron", "Mug"], 4),
        ("sort=oldest", vec!["Mug", "Apron", "Zine 100%", "Bowl"], 4),
        ("sort=title", vec!["Apron", "Bowl", "Mug", "Zine 100%"], 4),
        ("vendor=Kiln", vec!["Bowl", "Mug"], 2),
        ("product_type=Print", vec!["Zine 100%"], 1),
        ("tag=gift&status=active", vec!["Zine 100%", "Mug"], 2),
        ("q=sku-bo", vec!["Bowl"], 1),
        ("q=%20mug%20", vec!["Mug"], 1),
        ("q=0%25", vec!["Zine 100%"], 1),
        ("q=%20", vec!["Bowl", "Zine 100%", "Apron", "Mug"], 4),
        ("vendor=Nobody", vec![], 0),
    ] {
        let l = t
            .adm(&tok, OK, "GET", &format!("/products?{query}"), None)
            .await;
        assert_eq!(each(&l["items"], "title"), want, "{query}");
        assert_eq!(l["total"], total, "{query}");
        assert_eq!(l["next"], Value::Null, "{query}");
    }
    // pages of one, in every order, with the total of all pages
    for (sort, want) in [
        ("newest", ["Bowl", "Zine 100%", "Apron", "Mug"]),
        ("oldest", ["Mug", "Apron", "Zine 100%", "Bowl"]),
        ("title", ["Apron", "Bowl", "Mug", "Zine 100%"]),
    ] {
        let (mut seen, mut after) = (vec![], String::new());
        loop {
            let l = t
                .adm(
                    &tok,
                    OK,
                    "GET",
                    &format!("/products?sort={sort}&limit=1{after}"),
                    None,
                )
                .await;
            assert_eq!(l["total"], 4);
            assert_eq!(
                l["items"].as_array().map(Vec::len),
                Some(1),
                "no empty page"
            );
            seen.extend(each(&l["items"], "title"));
            let Some(n) = l["next"].as_str() else { break };
            after = format!("&after={n}");
        }
        assert_eq!(seen, want, "{sort}");
    }
    let f = t.adm(&tok, OK, "GET", "/products/facets", None).await;
    assert_eq!(
        f,
        json!({"vendors": ["Kiln", "Loom", "Press"], "product_types": ["Kitchen", "Print"], "tags": ["gift", "linen"]})
    );
    let b = t.admin("shop-b").await;
    assert_eq!(t.adm(&b, OK, "GET", "/products", None).await["total"], 0);
    assert_eq!(
        t.adm(&b, OK, "GET", "/products/facets", None).await["vendors"],
        json!([])
    );
}

/// Acceptance: 2 sizes × 3 colors = 6 variants, in the store once published; then the grid is edited.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn options_and_variants_are_edited_as_one_grid(pool: PgPool) {
    const OK: StatusCode = StatusCode::OK;
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    let p = t.adm(&tok, StatusCode::CREATED, "POST", "/products", Some(json!({
        "title": "Cap", "seo_title": "Caps", "variants": [{"price_minor": 1500, "sku": "CAP", "inventory_quantity": 4}],
    }))).await;
    let (pid, first) = (id(&p), id(&p["variants"][0]));
    let path = format!("/products/{pid}/options");
    let options = json!([{"name": "Size", "values": ["S", "M"]}, {"name": "Color", "values": ["Red", "Blue", "Green"]}]);
    let mut rows: Vec<Value> = vec![];
    for s in ["S", "M"] {
        for c in ["Red", "Blue", "Green"] {
            rows.push(json!({"options": [s, c], "price_minor": 1500, "sku": format!("CAP-{s}-{c}"), "inventory_quantity": 2}));
        }
    }
    rows[0]["id"] = json!(first);
    rows[0]["inventory_quantity"] = json!(99); // not how stock changes
    rows[0]["track_inventory"] = json!(true);
    let p = t
        .adm(
            &tok,
            OK,
            "PUT",
            &path,
            Some(json!({"options": options, "variants": rows})),
        )
        .await;
    assert_eq!(
        each(&p["variants"], "title"),
        [
            "S / Red",
            "S / Blue",
            "S / Green",
            "M / Red",
            "M / Blue",
            "M / Green"
        ]
    );
    assert_eq!(id(&p["variants"][0]), first, "the old variant goes on");
    assert_eq!(
        each(&p["variants"], "available"),
        ["4", "2", "2", "2", "2", "2"]
    );
    assert_eq!(p["options"][1]["values"], json!(["Red", "Blue", "Green"]));

    // a draft is not in the store; published, it is there with all six
    assert_eq!(t.shopper("/products/cap").await.0, StatusCode::NOT_FOUND);
    t.adm(
        &tok,
        OK,
        "PATCH",
        &format!("/products/{pid}"),
        Some(json!({"status": "active", "seo_description": "Warm"})),
    )
    .await;
    let (s, sp) = t.shopper("/products/cap").await;
    assert_eq!((s, sp["variants"].as_array().map(Vec::len)), (OK, Some(6)));
    assert_eq!(
        (sp["seo_title"].as_str(), sp["seo_description"].as_str()),
        (Some("Caps"), Some("Warm"))
    );

    // drop Green, swap two SKUs, reorder, change price and flags, all at once
    let v = |i: usize| id(&p["variants"][i]);
    let edit = json!({
        "options": [{"name": "Colour", "values": ["Blue", "Red"]}, {"name": "Size", "values": ["S", "M"]}],
        "variants": [
            {"id": v(1), "options": ["Blue", "S"], "price_minor": 1600, "compare_at_minor": 2000, "sku": "CAP-S-Red", "weight_g": 90, "barcode": "123"},
            {"id": first, "options": ["Red", "S"], "price_minor": 1500, "sku": "CAP-S-Blue", "allow_backorder": true},
            {"options": ["Red", "M"], "price_minor": 1700, "title": "Big red", "inventory_quantity": 1},
        ],
    });
    let q = t.adm(&tok, OK, "PUT", &path, Some(edit.clone())).await;
    let vs = &q["variants"];
    assert_eq!(each(vs, "title"), ["Blue / S", "Red / S", "Big red"]);
    assert_eq!(each(vs, "sku"), ["CAP-S-Red", "CAP-S-Blue", "null"]);
    assert_eq!(each(vs, "position"), ["0", "1", "2"]);
    assert_eq!(
        each(vs, "available"),
        ["2", "null", "1"],
        "backorder = unlimited"
    );
    assert_eq!(
        (
            &vs[0]["price"]["amount_minor"],
            &vs[0]["compare_at_price"]["amount_minor"],
            &vs[0]["weight_g"],
            &vs[0]["barcode"]
        ),
        (&json!(1600), &json!(2000), &json!(90), &json!("123"))
    );
    assert_eq!(q["options"][0]["name"], "Colour");

    // refused, and then nothing has changed
    let bad = |f: &dyn Fn(&mut Value)| {
        let mut e = edit.clone();
        f(&mut e);
        e
    };
    for (body, want) in [
        (
            bad(&|e| e["variants"][0]["id"] = json!(v(5))),
            StatusCode::CONFLICT,
        ), // deleted above
        (
            bad(&|e| e["variants"][2]["id"] = json!(first)),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            bad(&|e| e["variants"][2]["options"] = json!(["Red", "S"])),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            bad(&|e| e["variants"][2]["price_minor"] = json!(-1)),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            bad(&|e| e["options"][0]["name"] = json!("")),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            bad(&|e| e["variants"] = json!([])),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
    ] {
        t.adm(&tok, want, "PUT", &path, Some(body)).await;
    }
    let now = t
        .adm(&tok, OK, "GET", &format!("/products/{pid}"), None)
        .await;
    assert_eq!(now["variants"], q["variants"]);
    t.adm(
        &tok,
        StatusCode::NOT_FOUND,
        "PUT",
        &format!("/products/{}/options", uuid()),
        Some(json!({"options": [], "variants": [{"price_minor": 1}]})),
    )
    .await;

    // clearing single fields
    let one = format!("/variants/{first}");
    let c = t
        .adm(
            &tok,
            OK,
            "PATCH",
            &one,
            Some(json!({"sku": "", "barcode": "", "allow_backorder": false})),
        )
        .await;
    assert_eq!(
        (&c["variants"][1]["sku"], &c["variants"][1]["available"]),
        (&Value::Null, &json!(4))
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn a_duplicate_is_a_draft_with_its_own_images(pool: PgPool) {
    const OK: StatusCode = StatusCode::OK;
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    let p = t.product(&tok).await;
    let pid = id(&p);
    t.adm(
        &tok,
        OK,
        "PATCH",
        &format!("/variants/{}", id(&p["variants"][1])),
        Some(json!({"track_inventory": false})),
    )
    .await;
    for alt in ["front", "back"] {
        assert_eq!(
            t.upload(&pid, &tok, "image/png", &png(9, 9), alt).await.0,
            StatusCode::CREATED
        );
    }
    let path = format!("/products/{pid}/duplicate");
    let c = t.adm(&tok, StatusCode::CREATED, "POST", &path, None).await;
    assert_eq!(
        (
            c["title"].as_str(),
            c["handle"].as_str(),
            c["status"].as_str()
        ),
        (
            Some("Organic Tee (copy)"),
            Some("organic-tee-copy"),
            Some("draft")
        )
    );
    assert_eq!(
        (&c["description"], &c["vendor"], &c["tags"]),
        (&p["description"], &p["vendor"], &p["tags"])
    );
    assert_eq!(each(&c["variants"], "title"), ["S", "M"]);
    assert_eq!(each(&c["variants"], "sku"), ["null", "null"]);
    assert_eq!(each(&c["variants"], "available"), ["0", "null"]);
    assert_eq!(
        c["variants"][1]["compare_at_price"],
        p["variants"][1]["compare_at_price"]
    );
    assert_eq!(each(&c["media"], "alt"), ["front", "back"]);
    for h in ["organic-tee-copy-2", "organic-tee-copy-3"] {
        assert_eq!(
            t.adm(&tok, StatusCode::CREATED, "POST", &path, None).await["handle"],
            h
        );
    }
    // the copy keeps its files when the original goes
    t.adm(
        &tok,
        StatusCode::NO_CONTENT,
        "DELETE",
        &format!("/products/{pid}"),
        None,
    )
    .await;
    for key in ["url", "thumbnail_url"] {
        for url in each(&c["media"], key) {
            let (s, _, _) = t
                .raw(Request::get(&url).body(Body::empty()).expect("r"))
                .await;
            assert_eq!(s, OK, "{url}");
        }
    }
    t.adm(&tok, StatusCode::NOT_FOUND, "POST", &path, None)
        .await;
}

/// Acceptance: a bulk price change touches exactly the selected products, once.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn bulk_edit_changes_exactly_what_was_previewed(pool: PgPool) {
    const OK: StatusCode = StatusCode::OK;
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    let mut ps = vec![];
    for title in ["A", "B", "C"] {
        ps.push(
            t.adm(
                &tok,
                StatusCode::CREATED,
                "POST",
                "/products",
                Some(json!({
                    "title": title, "tags": ["old", "keep"], "variants": [{"price_minor": 1000}],
                })),
            )
            .await,
        );
    }
    let price = |i: usize, from: i64, to: i64| json!({"variant_id": id(&ps[i]["variants"][0]), "from_minor": from, "to_minor": to});
    let state = async || {
        let l = t.adm(&tok, OK, "GET", "/products?sort=title", None).await;
        l["items"]
            .as_array()
            .expect("items")
            .iter()
            .map(|p| {
                format!(
                    "{} {} {}",
                    p["status"].as_str().expect("s"),
                    strs(&p["tags"]).join("+"),
                    p["variants"][0]["price"]["amount_minor"]
                )
            })
            .collect::<Vec<_>>()
    };
    let edit = json!({
        "product_ids": [id(&ps[0]), id(&ps[1]), id(&ps[1])], "status": "active",
        "add_tags": [" sale ", "keep", ""], "remove_tags": ["old"],
        "prices": [price(0, 1000, 900), price(1, 1000, 850)],
    });
    t.adm(
        &tok,
        StatusCode::NO_CONTENT,
        "POST",
        "/products/bulk",
        Some(edit.clone()),
    )
    .await;
    let done = [
        "active keep+sale 900",
        "active keep+sale 850",
        "draft old+keep 1000",
    ];
    assert_eq!(state().await, done);
    // pressed twice; a price outside the selection; a stale price; a deleted product; no selection
    let gone = json!({"product_ids": [id(&ps[0]), uuid()], "status": "archived"});
    for (body, want) in [
        (edit, StatusCode::CONFLICT),
        (
            json!({"product_ids": [id(&ps[0])], "status": "archived", "prices": [price(2, 1000, 1)]}),
            StatusCode::CONFLICT,
        ),
        (
            json!({"product_ids": [id(&ps[0])], "status": "archived", "prices": [price(0, 1000, 1)]}),
            StatusCode::CONFLICT,
        ),
        (
            json!({"product_ids": [id(&ps[0])], "prices": [price(0, 900, -1)]}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (gone, StatusCode::CONFLICT),
        (json!({"product_ids": []}), StatusCode::UNPROCESSABLE_ENTITY),
    ] {
        t.adm(&tok, want, "POST", "/products/bulk", Some(body))
            .await;
    }
    assert_eq!(state().await, done, "all or nothing");
    // status alone leaves tags as they are
    t.adm(
        &tok,
        StatusCode::NO_CONTENT,
        "POST",
        "/products/bulk",
        Some(json!({"product_ids": [id(&ps[2])], "status": "archived"})),
    )
    .await;
    assert_eq!(state().await[2], "archived old+keep 1000");
    let key = t
        .adm(
            &tok,
            StatusCode::CREATED,
            "POST",
            "/api-keys",
            Some(json!({"name": "s", "role": "staff"})),
        )
        .await;
    t.adm(
        key["token"].as_str().expect("t"),
        StatusCode::FORBIDDEN,
        "POST",
        "/products/bulk",
        Some(json!({"product_ids": [id(&ps[2])], "status": "active"})),
    )
    .await;
}

/// Acceptance: reordering images changes the storefront's main image.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn image_order_decides_the_main_image(pool: PgPool) {
    const OK: StatusCode = StatusCode::OK;
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    let pid = id(&t.product(&tok).await);
    let mut m = vec![];
    for alt in ["a", "b", "c"] {
        m.push(id(&t
            .upload(&pid, &tok, "image/png", &png(9, 9), alt)
            .await
            .1));
    }
    let path = format!("/products/{pid}/media");
    let order =
        json!({"media": [{"id": m[2], "alt": "main"}, {"id": m[0], "alt": "a"}, {"id": m[1]}]});
    let out = t.adm(&tok, OK, "PUT", &path, Some(order)).await;
    assert_eq!(each(&out, "alt"), ["main", "a", ""]);
    let (_, sp) = t.shopper("/products/organic-tee").await;
    assert_eq!(
        (id(&sp["media"][0]), sp["media"][0]["alt"].as_str()),
        (m[2].clone(), Some("main"))
    );
    for (body, want) in [
        (
            json!({"media": [{"id": m[0]}, {"id": m[1]}]}),
            StatusCode::CONFLICT,
        ),
        (
            json!({"media": [{"id": m[0]}, {"id": m[1]}, {"id": m[1]}]}),
            StatusCode::CONFLICT,
        ),
        (
            json!({"media": [{"id": m[0], "alt": "x".repeat(513)}, {"id": m[1]}, {"id": m[2]}]}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
    ] {
        t.adm(&tok, want, "PUT", &path, Some(body)).await;
    }
    assert_eq!(
        t.shopper("/products/organic-tee").await.1["media"],
        sp["media"]
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn collections_are_read_edited_and_deleted(pool: PgPool) {
    const OK: StatusCode = StatusCode::OK;
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    let tee = id(&t.product(&tok).await);
    let draft = id(&t
        .adm(
            &tok,
            StatusCode::CREATED,
            "POST",
            "/products",
            Some(json!({"title": "Soon", "variants": [{"price_minor": 1}]})),
        )
        .await);
    t.upload(&tee, &tok, "image/png", &png(9, 9), "").await;
    let c = t
        .adm(
            &tok,
            StatusCode::CREATED,
            "POST",
            "/collections",
            Some(json!({"title": "Summer"})),
        )
        .await;
    let path = format!("/collections/{}", id(&c));
    let products = format!("{path}/products");
    t.adm(
        &tok,
        StatusCode::NO_CONTENT,
        "PUT",
        &products,
        Some(json!({"product_ids": [draft, tee]})),
    )
    .await;
    let l = t.adm(&tok, OK, "GET", &products, None).await;
    assert_eq!(each(&l, "title"), ["Soon", "Organic Tee"]);
    assert_eq!(each(&l, "status"), ["draft", "active"]);
    assert!(
        l[0]["thumbnail_url"].is_null() && l[1]["thumbnail_url"].is_string(),
        "{l}"
    );

    let patch = json!({"title": "Winter", "handle": "Winter Sale", "published": true, "description": "Cold"});
    let c = t.adm(&tok, OK, "PATCH", &path, Some(patch)).await;
    assert_eq!(
        (
            c["title"].as_str(),
            c["handle"].as_str(),
            c["product_count"].as_i64()
        ),
        (Some("Winter"), Some("winter-sale"), Some(2))
    );
    assert_eq!(t.adm(&tok, OK, "GET", &path, None).await, c);
    assert_eq!(
        t.adm(&tok, OK, "GET", "/collections", None).await,
        json!([c])
    );
    let (s, sc) = t.shopper("/collections/winter-sale").await;
    assert_eq!(
        (s, each(&sc["products"], "title")),
        (OK, vec!["Organic Tee".to_owned()])
    );
    t.adm(
        &tok,
        StatusCode::UNPROCESSABLE_ENTITY,
        "PATCH",
        &path,
        Some(json!({"title": ""})),
    )
    .await;

    let b = t.admin("shop-b").await;
    for (m, p, body) in [
        ("GET", &path, None),
        ("GET", &products, None),
        ("PATCH", &path, Some(json!({"title": "Mine"}))),
        ("PUT", &products, Some(json!({"product_ids": []}))),
        ("DELETE", &path, None),
    ] {
        t.adm(&b, StatusCode::NOT_FOUND, m, p, body).await;
    }
    t.adm(&tok, StatusCode::NO_CONTENT, "DELETE", &path, None)
        .await;
    t.adm(&tok, StatusCode::NOT_FOUND, "GET", &path, None).await;
    t.adm(&tok, OK, "GET", &format!("/products/{tee}"), None)
        .await;
}

type Objects =
    std::sync::Arc<std::sync::Mutex<std::collections::BTreeMap<String, (String, Vec<u8>)>>>;

/// Just enough S3 to put, head, get and delete objects; keeps their content type.
struct S3(Objects);

impl wiremock::Respond for S3 {
    fn respond(&self, r: &wiremock::Request) -> wiremock::ResponseTemplate {
        let mut objects = self.0.lock().expect("lock");
        let key = r.url.path().trim_start_matches("/media/").to_owned();
        let answer = wiremock::ResponseTemplate::new;
        match r.method.as_str() {
            "PUT" => {
                let ct = r.headers.get("content-type").and_then(|v| v.to_str().ok());
                objects.insert(key, (ct.unwrap_or_default().to_owned(), r.body.clone()));
                answer(200).insert_header("etag", "\"1\"")
            }
            "DELETE" => {
                objects.remove(&key);
                answer(204)
            }
            _ => objects.get(&key).map_or_else(
                || answer(404),
                |(_, b)| {
                    answer(200)
                        .insert_header("etag", "\"1\"")
                        .insert_header("last-modified", "Thu, 25 Dec 2025 00:00:00 GMT")
                        .set_body_bytes(b.clone())
                },
            ),
        }
    }
}

/// Acceptance: an 8 MB photo uploads, although the API never gets a request of that size.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn a_large_photo_goes_straight_to_storage(pool: PgPool) {
    use object_store::aws::{AmazonS3Builder, AmazonS3ConfigKey};
    // the same provider as commercerack-auth pins, for the reason given there
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let objects = Objects::default();
    let s3 = wiremock::MockServer::start().await;
    wiremock::Mock::given(wiremock::matchers::any())
        .respond_with(S3(objects.clone()))
        .mount(&s3)
        .await;
    let mut t = T::new(pool).await;
    let mut st = AppState::new(t.pool.clone(), mem_cfg()).expect("state");
    st.media = commercerack_media::Store::s3(
        AmazonS3Builder::new()
            .with_endpoint(s3.uri())
            .with_allow_http(true)
            .with_bucket_name("media")
            .with_access_key_id("k")
            .with_secret_access_key("s")
            .with_config(AmazonS3ConfigKey::DisableBulkDelete, "true"),
    )
    .expect("s3");
    t.app = app(st);
    let tok = t.admin("shop-a").await;
    let pid = id(&t.product(&tok).await);
    let path = format!("/products/{pid}/media/uploads");
    let keys = || {
        objects
            .lock()
            .expect("lock")
            .keys()
            .cloned()
            .collect::<Vec<_>>()
    };

    // random pixels do not compress: just over 8 MB
    let mut seed = 1u32;
    let noise = image::RgbImage::from_fn(1700, 1600, |_, _| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let [a, b, c, _] = seed.to_be_bytes();
        image::Rgb([a, b, c])
    });
    let mut photo = Vec::new();
    noise
        .write_to(
            &mut std::io::Cursor::new(&mut photo),
            image::ImageFormat::Png,
        )
        .expect("png");
    assert!(
        (8_000_000..10_000_000).contains(&photo.len()),
        "{}",
        photo.len()
    );

    let ask = json!({"content_type": "image/png", "byte_size": photo.len()});
    let ticket = t
        .adm(&tok, StatusCode::OK, "POST", &path, Some(ask.clone()))
        .await;
    let url = ticket["url"].as_str().expect("url");
    // the type is signed: the ticket is no way to store a web page, say
    assert!(
        url.contains("X-Amz-SignedHeaders=content-type%3Bhost"),
        "{url}"
    );
    assert!(url.contains("X-Amz-Expires=900"), "{url}");
    let finish = format!("{path}/{}", ticket["upload_id"].as_str().expect("id"));
    let done = Some(json!({"content_type": "image/png", "alt": "Big"}));
    t.adm(&tok, StatusCode::NOT_FOUND, "POST", &finish, done.clone())
        .await; // nothing arrived yet
    let send = async |url: &str, bytes: Vec<u8>| {
        let r = reqwest::Client::new()
            .put(url)
            .header("content-type", "image/png")
            .body(bytes)
            .send()
            .await;
        assert!(r.expect("put").status().is_success());
    };
    send(url, photo.clone()).await;
    let b = t.admin("shop-b").await;
    let other = id(&t.product(&b).await);
    let theirs = finish.replace(&pid, &other);
    t.adm(&b, StatusCode::NOT_FOUND, "POST", &theirs, done.clone())
        .await; // another shop's upload

    let m = t
        .adm(&tok, StatusCode::CREATED, "POST", &finish, done.clone())
        .await;
    assert_eq!(
        (m["width"].as_i64(), m["alt"].as_str()),
        (Some(1700), Some("Big"))
    );
    assert_eq!(
        keys().len(),
        2,
        "original + thumbnail, no leftover: {:?}",
        keys()
    );
    for (k, (ct, bytes)) in objects.lock().expect("lock").iter() {
        let jpg = k.ends_with("_thumb.jpg");
        assert_eq!(ct, if jpg { "image/jpeg" } else { "image/png" }, "{k}");
        assert!(jpg || *bytes == photo);
    }
    t.adm(&tok, StatusCode::NOT_FOUND, "POST", &finish, done.clone())
        .await; // used up

    // refused before anything is sent
    for bad in [
        json!({"content_type": "image/svg+xml", "byte_size": 10}),
        json!({"content_type": "image/png", "byte_size": 0}),
        json!({"content_type": "image/png", "byte_size": mem_cfg().media_max_bytes + 1}),
    ] {
        t.adm(
            &tok,
            StatusCode::UNPROCESSABLE_ENTITY,
            "POST",
            &path,
            Some(bad),
        )
        .await;
    }
    // what arrived is not an image: refused and removed
    let ticket = t.adm(&tok, StatusCode::OK, "POST", &path, Some(ask)).await;
    send(ticket["url"].as_str().expect("url"), b"<html>".to_vec()).await;
    assert_eq!(keys().len(), 3);
    let finish = format!("{path}/{}", ticket["upload_id"].as_str().expect("id"));
    t.adm(
        &tok,
        StatusCode::UNPROCESSABLE_ENTITY,
        "POST",
        &finish,
        done,
    )
    .await;
    assert_eq!(keys().len(), 2);
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn a_server_that_keeps_files_itself_offers_no_direct_upload(pool: PgPool) {
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    let path = format!("/products/{}/media/uploads", id(&t.product(&tok).await));
    let ask = Some(json!({"content_type": "image/png", "byte_size": 10}));
    assert_eq!(
        t.adm(&tok, StatusCode::OK, "POST", &path, ask).await,
        Value::Null
    );
}

// ------------------------------------------------------------------ settings (admin plan, phase 3)

const BAD: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;

/// Shop details, domains, email wording, keys and sessions; also run under the production role split.
async fn settings_are_edited(t: &T, tok: &str) {
    const OK: StatusCode = StatusCode::OK;
    const GONE: StatusCode = StatusCode::NO_CONTENT;
    let shop = t
        .adm(
            tok,
            OK,
            "PATCH",
            "/shop",
            Some(json!({"name": " Tea House ", "timezone": "Australia/Sydney", "contact_email": "help@tea.test"})),
        )
        .await;
    let details = |v: &Value| ["name", "timezone", "contact_email"].map(|k| v[k].clone());
    let tea = [
        json!("Tea House"),
        json!("Australia/Sydney"),
        json!("help@tea.test"),
    ];
    assert_eq!(details(&shop), tea);

    let domains = t
        .adm(
            tok,
            StatusCode::CREATED,
            "POST",
            "/domains",
            Some(json!({"domain": "Tea.Example.com"})),
        )
        .await;
    assert_eq!(each(&domains, "domain"), ["a.test", "tea.example.com"]);
    let (s, _) = t
        .call(
            "GET",
            "/storefront/api/v1/shop",
            Some("tea.example.com"),
            None,
            None,
        )
        .await;
    assert_eq!(s, OK, "answers there at once");
    t.adm(tok, GONE, "DELETE", "/domains/tea.example.com", None)
        .await;

    let own = json!({"subject": "Hi {{ order.number }}", "message": "Thanks!"});
    let mail = t
        .adm(tok, OK, "PUT", "/email-templates/shipped", Some(own))
        .await;
    assert_eq!(mail["custom"], true);
    let mail = t
        .adm(tok, OK, "DELETE", "/email-templates/shipped", None)
        .await;
    assert_eq!(mail["custom"], false);

    let k = t
        .adm(
            tok,
            StatusCode::CREATED,
            "POST",
            "/api-keys",
            Some(json!({"name": "till", "role": "staff"})),
        )
        .await;
    let key = k["token"].as_str().expect("key");
    t.adm(key, OK, "GET", "/me", None).await;
    let path = format!("/api-keys/{}", id(&k));
    t.adm(tok, GONE, "DELETE", &path, None).await;
    t.adm(key, StatusCode::UNAUTHORIZED, "GET", "/me", None)
        .await;

    let staff = t.adm(tok, OK, "GET", "/staff", None).await;
    assert_eq!(staff[0]["sessions"], 1, "{staff}");
    let path = format!("/staff/{}/sessions", id(&staff[0]));
    t.adm(tok, GONE, "DELETE", &path, None).await;
    t.adm(tok, StatusCode::UNAUTHORIZED, "GET", "/me", None)
        .await;
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn shop_details_are_checked(pool: PgPool) {
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    let send =
        async |want: StatusCode, body: Value| t.adm(&tok, want, "PATCH", "/shop", Some(body)).await;
    send(BAD, json!({"name": " "})).await;
    send(BAD, json!({"name": "é".repeat(201)})).await;
    send(BAD, json!({"timezone": "Mars/Olympus"})).await;
    send(BAD, json!({"contact_email": "nobody"})).await;
    let long = "é".repeat(200);
    let v = send(StatusCode::OK, json!({"name": long})).await;
    assert_eq!(
        (&v["name"], &v["timezone"], &v["contact_email"]),
        (&json!(long), &json!("UTC"), &Value::Null)
    );
    send(StatusCode::OK, json!({"contact_email": "a@x.test"})).await;
    let v = send(StatusCode::OK, json!({"name": "Tea"})).await;
    assert_eq!(v["contact_email"], "a@x.test", "left out = kept");
    let v = send(StatusCode::OK, json!({"contact_email": ""})).await;
    assert_eq!(v["contact_email"], Value::Null);
    // the other shop is untouched
    let b = t.admin("shop-b").await;
    let v = t.adm(&b, StatusCode::OK, "GET", "/shop", None).await;
    assert_eq!(v["name"], "shop-b");
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn domains_belong_to_one_shop(pool: PgPool) {
    let t = T::new(pool).await;
    let (a, b) = (t.admin("shop-a").await, t.admin("shop-b").await);
    let add = async |tok: &str, want: StatusCode, domain: &str| {
        let body = Some(json!({"domain": domain}));
        t.adm(tok, want, "POST", "/domains", body).await
    };
    add(&a, StatusCode::UNPROCESSABLE_ENTITY, "https://x.test").await;
    let l = add(&a, StatusCode::CREATED, "new.test").await;
    assert_eq!(
        (each(&l, "domain"), each(&l, "is_primary")),
        (
            vec!["a.test".into(), "new.test".into()],
            vec!["true".into(), "false".into()]
        )
    );
    for taken in ["new.test", "a.test", "b.test"] {
        add(&b, StatusCode::CONFLICT, taken).await;
    }
    let l = t.adm(&b, StatusCode::OK, "GET", "/domains", None).await;
    assert_eq!(each(&l, "domain"), ["b.test"], "its own only");
    let del = async |tok: &str, want: StatusCode, domain: &str| {
        t.adm(tok, want, "DELETE", &format!("/domains/{domain}"), None)
            .await
    };
    del(&b, StatusCode::NOT_FOUND, "new.test").await;
    del(&a, StatusCode::CONFLICT, "a.test").await;
    del(&a, StatusCode::NO_CONTENT, "new.test").await;
    del(&a, StatusCode::NOT_FOUND, "new.test").await;
    add(&b, StatusCode::CREATED, "new.test").await;
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn email_wording_is_checked_and_previewed(pool: PgPool) {
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    let base = "/email-templates";
    let l = t.adm(&tok, StatusCode::OK, "GET", base, None).await;
    assert_eq!(
        each(&l, "name"),
        ["order_confirmation", "payment_received", "shipped"]
    );
    let send = async |want: StatusCode, method: &str, path: &str, subject: &str, message: &str| {
        let body = Some(json!({"subject": subject, "message": message}));
        t.adm(&tok, want, method, &format!("{base}/{path}"), body)
            .await
    };
    let p = send(
        StatusCode::OK,
        "POST",
        "shipped/preview",
        "{{ shop.name }} #{{ order.number }}",
        "Track it: {{ tracking }}",
    )
    .await;
    assert_eq!(p["subject"], "shop-a #1001");
    for part in ["text", "html"] {
        let body = p[part].as_str().expect(part);
        assert!(body.contains("Track it: SAMPLE123456"), "{body}");
        assert!(body.contains("66.00 USD"), "{body}");
    }
    let (s300, m10k) = ("é".repeat(300), "é".repeat(10_000));
    for (subject, message) in [
        ("", "x"),
        ("x", " "),
        ("{{ order.nope }}", "x"),
        ("x", "{{ order.number "),
        (&*format!("{s300}x"), "x"),
        ("x", &*format!("{m10k}x")),
    ] {
        send(BAD, "PUT", "shipped", subject, message).await;
        send(BAD, "POST", "shipped/preview", subject, message).await;
    }
    send(StatusCode::NOT_FOUND, "PUT", "nope", "x", "x").await;
    t.adm(
        &tok,
        StatusCode::NOT_FOUND,
        "DELETE",
        "/email-templates/nope",
        None,
    )
    .await;
    let l = t.adm(&tok, StatusCode::OK, "GET", base, None).await;
    assert_eq!(each(&l, "custom"), ["false"; 3], "nothing was saved");

    send(StatusCode::OK, "PUT", "shipped", &s300, &m10k).await;
    send(StatusCode::OK, "PUT", "shipped", " On its way ", "Soon.").await;
    let l = t.adm(&tok, StatusCode::OK, "GET", base, None).await;
    assert_eq!(each(&l, "custom"), ["false", "false", "true"]);
    assert_eq!(l[2]["subject"], "On its way");
    let b = t.admin("shop-b").await;
    let l = t.adm(&b, StatusCode::OK, "GET", base, None).await;
    assert_eq!(each(&l, "custom"), ["false"; 3], "own words stay own");
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn settings_need_the_right_role(pool: PgPool) {
    const NO: StatusCode = StatusCode::FORBIDDEN;
    const OK: StatusCode = StatusCode::OK;
    let t = T::new(pool).await;
    let owner = t.admin("shop-a").await;
    let other = t.admin("shop-b").await;
    let key = async |role: &str| {
        let body = Some(json!({"name": role, "role": role}));
        t.adm(&owner, StatusCode::CREATED, "POST", "/api-keys", body)
            .await
    };
    let (staff_key, admin_key) = (key("staff").await, key("admin").await);
    let (staff, admin) = (
        staff_key["token"].as_str().expect("t"),
        admin_key["token"].as_str().expect("t"),
    );
    let people = t.adm(admin, OK, "GET", "/staff", None).await;
    let p = &people[0];
    assert_eq!(
        (&p["email"], &p["role"], &p["entra"], &p["password"]),
        (
            &json!("owner@x.test"),
            &json!("owner"),
            &json!(false),
            &json!(true)
        )
    );
    assert!(p["last_sign_in"].is_string(), "{p}");
    let sessions = format!("/staff/{}/sessions", id(p));
    let revoke = format!("/api-keys/{}", id(&staff_key));
    let mail = json!({"subject": "x", "message": "x"});
    for (method, path, body) in [
        ("PATCH", "/shop", Some(json!({"name": "x"}))),
        ("GET", "/staff", None),
        ("DELETE", &*sessions, None),
        ("GET", "/api-keys", None),
        ("DELETE", &*revoke, None),
        ("GET", "/domains", None),
        ("POST", "/domains", Some(json!({"domain": "x.test"}))),
        ("DELETE", "/domains/a.test", None),
        ("GET", "/email-templates", None),
        ("PUT", "/email-templates/shipped", Some(mail.clone())),
        ("DELETE", "/email-templates/shipped", None),
        ("POST", "/email-templates/shipped/preview", Some(mail)),
        ("GET", "/payment-providers", None),
    ] {
        t.adm(staff, NO, method, path, body).await;
    }
    // an admin key: neither the owner's sessions, nor keys, nor domains
    t.adm(admin, NO, "DELETE", &sessions, None).await;
    t.adm(admin, NO, "DELETE", &revoke, None).await;
    let new = Some(json!({"domain": "x.test"}));
    t.adm(admin, NO, "POST", "/domains", new).await;
    t.adm(admin, NO, "DELETE", "/domains/a.test", None).await;
    t.adm(admin, OK, "PATCH", "/shop", Some(json!({}))).await;
    // another shop's keys and people do not exist
    for path in [&sessions, &revoke] {
        t.adm(&other, StatusCode::NOT_FOUND, "DELETE", path, None)
            .await;
    }
    let l = t.adm(&other, OK, "GET", "/api-keys", None).await;
    assert_eq!(l, json!([]));

    // working keys first, the revoked one stays listed; revoking again keeps its time
    let gone = StatusCode::NO_CONTENT;
    t.adm(staff, OK, "GET", "/me", None).await;
    t.adm(&owner, gone, "DELETE", &revoke, None).await;
    let l = t.adm(&owner, OK, "GET", "/api-keys", None).await;
    assert_eq!(each(&l, "name"), ["admin", "staff"]);
    assert_eq!(l[0]["revoked_at"], Value::Null);
    assert!(l[1]["revoked_at"].is_string() && l[1]["last_used_at"].is_string());
    assert!(!l.to_string().contains("crk_"), "no secrets: {l}");
    t.adm(&owner, gone, "DELETE", &revoke, None).await;
    let again = t.adm(&owner, OK, "GET", "/api-keys", None).await;
    assert_eq!(again, l);

    let pay = t.adm(admin, OK, "GET", "/payment-providers", None).await;
    assert_eq!(each(&pay, "enabled"), ["false", "false"]);
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn payment_setup_is_shown_without_keys(pool: PgPool) {
    let t = T::with_stripe(pool, "http://127.0.0.1:1".into()).await;
    let a = t.admin("shop-a").await;
    let pay = t
        .adm(&a, StatusCode::OK, "GET", "/payment-providers", None)
        .await;
    assert_eq!(
        pay[0],
        json!({"provider": "stripe", "enabled": true, "live": false, "webhook": true, "capture_later": false})
    );
    assert!(!pay.to_string().contains("sk_"), "{pay}");
}

// ------------------------------------------------------------------ customers (admin plan, phase 4)

/// Tables with a row that names Ada, in every schema (superuser pool: bypasses RLS).
async fn rows_naming_ada(su: &PgPool) -> Vec<String> {
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT format('%I.%I', schemaname, tablename) FROM pg_tables \
         WHERE schemaname NOT IN ('pg_catalog', 'information_schema') ORDER BY 1",
    )
    .fetch_all(su)
    .await
    .expect("tables");
    let mut found = vec![];
    for t in tables {
        let n: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT count(*) FROM {t} x WHERE x::text ~* 'ada@x|lovelace|analytical|adaptable'"
        )))
        .fetch_one(su)
        .await
        .expect("scan");
        if n > 0 {
            found.push(t);
        }
    }
    found
}

/// Ada: two orders, a login, addresses, notes, a once-only discount. Also run under the production role split.
#[allow(clippy::too_many_lines)] // one story: buy, refuse, ship, erase, look everywhere
async fn customer_is_erased(t: &T, su: &PgPool, tok: &str, variant: &str) {
    const OK: StatusCode = StatusCode::OK;
    const NEW: StatusCode = StatusCode::CREATED;
    let login = json!({"email": "ada@x.test", "password": "ada-password-123", "first_name": "Ada", "last_name": "Lovelace"});
    let (s, v) = t
        .call(
            "POST",
            "/storefront/api/v1/customers",
            Some("a.test"),
            None,
            Some(login),
        )
        .await;
    assert_eq!(s, NEW, "{v}");
    let (ada, bearer) = (id(&v["customer"]), v["token"].as_str().expect("t"));
    let code = json!({"code": "ONCE", "kind": "percentage", "value": 1000, "once_per_customer": true, "once_per_address": true});
    t.adm(tok, NEW, "POST", "/discount_codes", Some(code)).await;

    let cart = t.cart("a.test", Some(bearer), variant, 1).await;
    let (s, v) = t
        .call(
            "POST",
            &format!("/storefront/api/v1/carts/{cart}/discount_codes"),
            Some("a.test"),
            Some(bearer),
            Some(json!({"code": "ONCE"})),
        )
        .await;
    assert_eq!(s, OK, "{v}");
    let (s, order) = t
        .call(
            "POST",
            &format!("/storefront/api/v1/carts/{cart}/checkout"),
            Some("a.test"),
            Some(bearer),
            None,
        )
        .await;
    assert_eq!(s, NEW, "{order}");
    t.cart("a.test", Some(bearer), variant, 1).await; // left behind
    t.cart("a.test", None, variant, 1).await; // as a guest, left behind
    let page = format!("/customers/{ada}");
    let addr: Value = serde_json::from_str(include_str!("fixtures/address.json")).expect("addr");
    let note = || Some(json!({"body": "Lovelace is adaptable"}));
    t.adm(tok, NEW, "POST", &format!("{page}/addresses"), Some(addr))
        .await;
    t.adm(tok, NEW, "POST", &format!("{page}/notes"), note())
        .await;
    let at = format!("/orders/{}", id(&order));
    t.adm(tok, OK, "POST", &format!("{at}/notes"), note()).await;
    let total = order["total"]["amount_minor"].as_i64().expect("total");
    let paid = json!({"event": {"type": "captured", "amount_minor": total}, "reference": "cash"});
    t.adm(tok, OK, "POST", &format!("{at}/transactions"), Some(paid))
        .await;
    let refund = json!({"id": uuid(), "method": "manual", "amount_minor": 100, "reason": "Ms Lovelace called"});
    let refunded = t
        .call(
            "POST",
            &format!("/admin/api/v1{at}/refunds"),
            None,
            Some(tok),
            Some(refund),
        )
        .await;
    assert!(refunded.0.is_success(), "{}", refunded.1);
    let seen = t.adm(tok, OK, "GET", &page, None).await;
    assert_eq!(
        (&seen["orders"], &seen["spent_minor"]),
        (&json!(1), &json!(total - 100))
    );

    // the address is still needed
    let why = t
        .adm(tok, StatusCode::CONFLICT, "DELETE", &page, None)
        .await;
    assert!(why.to_string().contains("open orders first: 1"), "{why}");
    t.adm(tok, OK, "POST", &format!("{at}/fulfill"), Some(json!({})))
        .await;
    let before = rows_naming_ada(su).await;
    for table in [
        "public.carts",
        "public.customer_addresses",
        "public.customer_notes",
        "public.customers",
        "public.discount_redemptions",
        "public.order_addresses",
        "public.order_notes",
        "public.orders",
        "public.refunds",
    ] {
        assert!(before.iter().any(|t| t == table), "{table} in {before:?}");
    }
    assert!(
        !before.iter().any(|t| t == "public.outbox_events"),
        "ids only"
    );
    let count = async |sql: &'static str| -> i64 {
        sqlx::query_scalar(sql).fetch_one(su).await.expect("count")
    };
    let others = "SELECT count(*) FROM orders WHERE customer_id IS NOT NULL";
    let orders = count("SELECT count(*) FROM orders").await;
    let (kept, totals) = (
        count(others).await,
        count("SELECT sum(total_minor + refunded_minor)::bigint FROM orders").await,
    );

    t.adm(tok, StatusCode::NO_CONTENT, "DELETE", &page, None)
        .await;
    let left = rows_naming_ada(su).await;
    let guest_orders: Vec<String> = [
        "public.orders",
        "public.order_addresses",
        "public.carts",
        "public.customers",
    ]
    .map(str::to_owned)
    .into();
    // guest orders under the same email belong to another record: nobody proved they are hers
    assert!(kept > 1 || left.is_empty(), "{left:?}");
    assert!(left.iter().all(|t| guest_orders.contains(t)), "{left:?}");
    assert_eq!(count("SELECT count(*) FROM orders").await, orders);
    assert_eq!(count(others).await, kept - 1);
    assert_eq!(
        count("SELECT sum(total_minor + refunded_minor)::bigint FROM orders").await,
        totals
    );

    let o = t.adm(tok, OK, "GET", &at, None).await;
    assert_eq!(o["email"], "erased@erased.invalid");
    assert_eq!(
        o["shipping_address"]["country"], "GB",
        "tax returns need it"
    );
    assert_eq!(o["shipping_address"]["last_name"], "");
    assert_eq!(o["total"], order["total"]);
    let again = Some(json!({"email": "confirmation"}));
    t.adm(
        tok,
        StatusCode::CONFLICT,
        "POST",
        &format!("{at}/emails"),
        again,
    )
    .await;
    t.adm(tok, StatusCode::NOT_FOUND, "GET", &page, None).await;
    t.adm(tok, StatusCode::NOT_FOUND, "DELETE", &page, None)
        .await;
    let me = "/storefront/api/v1/customers/me";
    let (s, _) = t.call("GET", me, Some("a.test"), Some(bearer), None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "signed out everywhere");
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn erasing_a_customer_keeps_their_order_totals(pool: PgPool) {
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    let variant = id(&t.product(&tok).await["variants"][0]);
    customer_is_erased(&t, &t.pool, &tok, &variant).await;
    assert_eq!(rows_naming_ada(&t.pool).await, Vec::<String>::new());

    // no orders: still erased
    let bo = Some(json!({"email": "bo@x.test"}));
    let bo = t
        .adm(&tok, StatusCode::CREATED, "POST", "/customers", bo)
        .await;
    let page = format!("/customers/{}", id(&bo));
    t.adm(&tok, StatusCode::NO_CONTENT, "DELETE", &page, None)
        .await;
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn customers_are_found_and_edited(pool: PgPool) {
    const OK: StatusCode = StatusCode::OK;
    const NEW: StatusCode = StatusCode::CREATED;
    const TAKEN: StatusCode = StatusCode::CONFLICT;
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    let other = t.admin("shop-b").await;
    let variant = id(&t.product(&tok).await["variants"][0]);
    let add = async |body: Value| t.adm(&tok, NEW, "POST", "/customers", Some(body)).await;
    let grace = add(json!({"email": " Grace@X.test ", "first_name": " Grace ", "last_name": "Hopper", "phone": " +61 400 ", "accepts_marketing": true})).await;
    assert_eq!(grace["email"], "grace@x.test");
    assert_eq!(
        (&grace["first_name"], &grace["phone"]),
        (&json!("Grace"), &json!("+61 400"))
    );
    assert_eq!(
        (
            &grace["orders"],
            &grace["spent_minor"],
            &grace["last_order_at"]
        ),
        (&json!(0), &json!(0), &Value::Null)
    );
    let mary = add(json!({"email": "mary@x.test", "last_name": "Hopkins", "phone": " "})).await;
    assert_eq!(mary["phone"], Value::Null);
    let (_, bob) = t
        .call(
            "POST",
            "/storefront/api/v1/customers",
            Some("a.test"),
            None,
            Some(json!({"email": "bob@x.test", "password": "bob-password-123"})),
        )
        .await;
    let bob = &bob["customer"];
    for taken in ["GRACE@x.test", "bob@x.test"] {
        t.adm(
            &tok,
            TAKEN,
            "POST",
            "/customers",
            Some(json!({"email": taken})),
        )
        .await;
    }
    let long = "x".repeat(201);
    for bad in [
        json!({"email": "x"}),
        json!({"email": "a@x.test", "first_name": long}),
        json!({"email": "a@x.test", "phone": "1".repeat(51)}),
    ] {
        t.adm(&tok, BAD, "POST", "/customers", Some(bad)).await;
    }

    // Ada buys twice; the cancelled order does not count
    let kept = t.order(&tok, &variant, 1).await;
    let gone = t.order(&tok, &variant, 1).await;
    let (s, v) = t
        .desk(&tok, "POST", &gone, "/cancel", Some(json!({})))
        .await;
    assert_eq!(s, OK, "{v}");
    let total = kept["total"]["amount_minor"].as_i64().expect("total");
    let paid =
        Some(json!({"event": {"type": "captured", "amount_minor": total}, "reference": "cash"}));
    let (s, v) = t.desk(&tok, "POST", &kept, "/transactions", paid).await;
    assert_eq!(s, OK, "{v}");

    let find = async |q: &str| {
        each(
            &t.adm(&tok, OK, "GET", &format!("/customers?{q}"), None)
                .await,
            "email",
        )
    };
    assert_eq!(
        find("").await,
        ["ada@x.test", "bob@x.test", "mary@x.test", "grace@x.test"]
    );
    assert_eq!(find("q=hop").await, ["mary@x.test", "grace@x.test"]);
    assert_eq!(find("q=grace%20HOP").await, ["grace@x.test"]);
    assert_eq!(find("q=%2B61").await, ["grace@x.test"]);
    assert_eq!(find("q=%25").await, [""; 0]);
    assert_eq!(find("q=%20&limit=1").await, ["ada@x.test"]);
    assert_eq!(find("email=MARY@x.test").await, ["mary@x.test"]);
    assert_eq!(find("accepts_marketing=true").await, ["grace@x.test"]);
    assert_eq!(
        find(&format!("before={}&limit=1", id(bob))).await,
        ["mary@x.test"]
    );
    let ada = &t
        .adm(&tok, OK, "GET", "/customers?email=ada@x.test", None)
        .await[0];
    assert_eq!(
        (&ada["orders"], &ada["spent_minor"]),
        (&json!(1), &json!(total))
    );
    assert!(ada["last_order_at"].is_string());
    let theirs = t
        .adm(
            &tok,
            OK,
            "GET",
            &format!("/orders?customer_id={}", id(ada)),
            None,
        )
        .await;
    assert_eq!(theirs.as_array().expect("orders").len(), 2);

    let page = format!("/customers/{}", id(&grace));
    let set = async |want, body: Value| t.adm(&tok, want, "PATCH", &page, Some(body)).await;
    let v = set(
        OK,
        json!({"tags": ["VIP", " vip "], "last_name": " Murray ", "phone": ""}),
    )
    .await;
    assert_eq!(
        (&v["tags"], &v["last_name"], &v["phone"]),
        (&json!(["vip"]), &json!("Murray"), &Value::Null)
    );
    assert_eq!(
        (&v["first_name"], &v["accepts_marketing"]),
        (&json!("Grace"), &json!(true)),
        "unchanged"
    );
    assert_eq!(find("tag=vip").await, ["grace@x.test"]);
    set(TAKEN, json!({"email": "BOB@x.test"})).await;
    set(BAD, json!({"email": "x"})).await;
    set(BAD, json!({"tags": [""]})).await;
    let v = set(
        OK,
        json!({"email": "gh@x.test", "accepts_marketing": false}),
    )
    .await;
    assert_eq!(
        (&v["email"], &v["accepts_marketing"], &v["tags"]),
        (&json!("gh@x.test"), &json!(false), &json!(["vip"]))
    );
    let bobs = format!("/customers/{}", id(bob));
    t.adm(
        &tok,
        TAKEN,
        "PATCH",
        &bobs,
        Some(json!({"email": "b2@x.test"})),
    )
    .await;
    t.adm(
        &tok,
        OK,
        "PATCH",
        &bobs,
        Some(json!({"email": "bob@x.test", "first_name": "Bob"})),
    )
    .await;

    // another shop sees none of it
    t.adm(&other, StatusCode::NOT_FOUND, "GET", &page, None)
        .await;
    t.adm(
        &other,
        StatusCode::NOT_FOUND,
        "PATCH",
        &page,
        Some(json!({})),
    )
    .await;
    t.adm(&other, StatusCode::NOT_FOUND, "DELETE", &page, None)
        .await;
    assert_eq!(
        t.adm(&other, OK, "GET", "/customers", None).await,
        json!([])
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn customer_addresses_and_notes(pool: PgPool) {
    const OK: StatusCode = StatusCode::OK;
    const NEW: StatusCode = StatusCode::CREATED;
    const NONE: StatusCode = StatusCode::NOT_FOUND;
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    let body = Some(json!({"email": "ada@x.test"}));
    let page = format!(
        "/customers/{}",
        id(&t.adm(&tok, NEW, "POST", "/customers", body).await)
    );
    let nobody = format!("/customers/{}", uuid());
    let addr = |line1: &str, default: bool| {
        let mut a: Value =
            serde_json::from_str(include_str!("fixtures/address.json")).expect("addr");
        a["line1"] = json!(line1);
        a["is_default"] = json!(default);
        Some(a)
    };
    let list = format!("{page}/addresses");
    let home = t.adm(&tok, NEW, "POST", &list, addr("Home", false)).await;
    assert_eq!(home["addresses"][0]["is_default"], true, "the first one");
    let v = t.adm(&tok, NEW, "POST", &list, addr("Work", false)).await;
    let shown = |v: &Value| {
        (
            each(&v["addresses"], "line1"),
            each(&v["addresses"], "is_default"),
        )
    };
    let want = |l: [&str; 2]| {
        (
            l.map(str::to_owned).to_vec(),
            vec!["true".to_owned(), "false".to_owned()],
        )
    };
    assert_eq!(shown(&v), want(["Home", "Work"]));
    let work = format!("{list}/{}", id(&v["addresses"][1]));
    let v = t.adm(&tok, OK, "PUT", &work, addr("Office", false)).await;
    assert_eq!(shown(&v), want(["Home", "Office"]));
    let v = t.adm(&tok, OK, "PUT", &work, addr("Office", true)).await;
    assert_eq!(shown(&v), want(["Office", "Home"]));
    let v = t.adm(&tok, OK, "PUT", &work, addr("Office 2", false)).await;
    assert_eq!(shown(&v), want(["Office 2", "Home"]), "stays the default");
    t.adm(&tok, BAD, "PUT", &work, addr("", false)).await;
    t.adm(
        &tok,
        NONE,
        "PUT",
        &format!("{list}/{}", uuid()),
        addr("x", false),
    )
    .await;
    t.adm(
        &tok,
        NONE,
        "POST",
        &format!("{nobody}/addresses"),
        addr("x", false),
    )
    .await;
    let v = t.adm(&tok, OK, "DELETE", &work, None).await;
    assert_eq!(each(&v["addresses"], "line1"), ["Home"]);
    t.adm(&tok, NONE, "DELETE", &work, None).await;

    let notes = format!("{page}/notes");
    let say = |n: usize| Some(json!({"body": "é".repeat(n)}));
    t.adm(&tok, NEW, "POST", &notes, say(5000)).await;
    for wrong in [say(5001), Some(json!({"body": " "}))] {
        let v = t.adm(&tok, BAD, "POST", &notes, wrong).await;
        // the reason, not only the refusal: the table's own CHECK refuses too
        assert!(v.to_string().contains("1 to 5000 characters"), "{v}");
    }
    t.adm(&tok, NONE, "POST", &format!("{nobody}/notes"), say(1))
        .await;
    let v = t
        .adm(
            &tok,
            NEW,
            "POST",
            &notes,
            Some(json!({"body": " Call first "})),
        )
        .await;
    assert_eq!(v["notes"][1]["body"], "Call first");
    assert_eq!(v["notes"][1]["author"], "owner@x.test");
    assert_eq!(v["notes"].as_array().expect("notes").len(), 2);
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn staff_edit_customers_but_only_admins_erase(pool: PgPool) {
    let t = T::new(pool).await;
    let owner = t.admin("shop-a").await;
    let key = json!({"name": "staff", "role": "staff"});
    let key = t
        .adm(&owner, StatusCode::CREATED, "POST", "/api-keys", Some(key))
        .await;
    let staff = key["token"].as_str().expect("t");
    let body = Some(json!({"email": "ada@x.test"}));
    let c = t
        .adm(staff, StatusCode::CREATED, "POST", "/customers", body)
        .await;
    let page = format!("/customers/{}", id(&c));
    t.adm(staff, StatusCode::FORBIDDEN, "DELETE", &page, None)
        .await;
    t.adm(&owner, StatusCode::NO_CONTENT, "DELETE", &page, None)
        .await;
}

/// qwen4 review + mutants: `amount_due` = total − paid, and fails closed on an unreadable currency.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn amount_due_after_partial_capture(pool: PgPool) {
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    let p = t.product(&tok).await;
    let small = p["variants"][0]["id"].as_str().expect("v").to_owned();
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
    let oid: uuid::Uuid = o["id"].as_str().expect("id").parse().expect("uuid");
    let total = o["total"]["amount_minor"].as_i64().expect("total");
    let (s, v) = t
        .call(
            "POST",
            &format!("/admin/api/v1/orders/{oid}/transactions"),
            None,
            Some(&tok),
            Some(json!({"event": {"type": "captured", "amount_minor": 2000}, "reference": "part"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let shop: uuid::Uuid = sqlx::query_scalar("SELECT id FROM shops WHERE handle = 'shop-a'")
        .fetch_one(&t.pool)
        .await
        .expect("shop");
    let mut tx = commercerack_db::tenant_tx(&t.pool, shop).await.expect("tx");
    let due = commercerack_order::amount_due(&mut tx, oid)
        .await
        .expect("due")
        .expect("payable");
    assert_eq!(
        (due.amount_minor, due.currency),
        (total - 2000, Currency::USD)
    );
    drop(tx);
    sqlx::query("UPDATE orders SET currency = 'ZZZ' WHERE id = $1")
        .bind(oid)
        .execute(&t.pool)
        .await
        .expect("corrupt");
    let mut tx = commercerack_db::tenant_tx(&t.pool, shop).await.expect("tx");
    assert!(
        commercerack_order::amount_due(&mut tx, oid).await.is_err(),
        "unreadable currency must not default to USD"
    );
}

/// A POST to `uri` of shop a from `ip`, behind one proxy.
async fn post_from(t: &T, ip: &str, uri: &str, body: &Value) -> StatusCode {
    let req = Request::post(uri)
        .header("content-type", "application/json")
        .header("x-shop-domain", "a.test")
        .header("x-forwarded-for", ip)
        .body(Body::from(body.to_string()))
        .expect("req");
    t.raw(req).await.0
}

/// Attack surface review: unpaid orders hold stock, so nobody places them without end.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn carts_checkouts_and_payment_calls_are_limited_per_client(pool: PgPool) {
    let cfg = Config {
        rate_carts_ip_per_min: 2,
        rate_checkout_ip_per_hour: 2,
        rate_payments_ip_per_min: 2,
        rate_paypal_webhook_ip_per_min: 2,
        trusted_proxy_hops: 1,
        ..mem_cfg()
    };
    let t = T::with_cfg(pool, cfg.clone()).await;
    let pay = commercerack_payments::Config {
        stripe_secret_key: "sk_test_x".into(),
        stripe_webhook_secret: "whsec_x".into(),
        ..commercerack_payments::Config::default()
    };
    let pay = commercerack_payments::PaymentsState::new(t.pool.clone(), pay).expect("pay");
    let st = AppState::new(t.pool.clone(), cfg).expect("state");
    let t = T {
        app: commercerack_api::app_with(st, Some(pay)),
        pool: t.pool,
    };
    let none = uuid::Uuid::nil();
    let checkout = format!("/storefront/api/v1/carts/{none}/checkout");
    let order = json!({ "order_id": none });
    for (uri, body, allowed) in [
        (
            "/storefront/api/v1/carts",
            &Value::Null,
            StatusCode::CREATED,
        ),
        (checkout.as_str(), &Value::Null, StatusCode::NOT_FOUND),
        (
            "/storefront/api/v1/payments/intents",
            &order,
            StatusCode::NOT_FOUND,
        ),
        ("/webhooks/paypal", &order, StatusCode::NOT_FOUND),
    ] {
        for want in [allowed, allowed, StatusCode::TOO_MANY_REQUESTS] {
            assert_eq!(post_from(&t, "1.1.1.1", uri, body).await, want, "{uri}");
        }
        let other = post_from(&t, "2.2.2.2", uri, body).await;
        assert_eq!(other, allowed, "another client: {uri}");
    }
    for _ in 0..4 {
        // signed, so checked here without a call to the provider
        let s = post_from(&t, "1.1.1.1", "/webhooks/stripe", &order).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "never limited");
        let (s, _) = t
            .call(
                "GET",
                "/storefront/api/v1/payments/config",
                Some("a.test"),
                None,
                None,
            )
            .await;
        assert_eq!(s, StatusCode::OK, "reading is not limited");
    }
}

/// The order over the limit is not placed: its stock is free again. Paid orders do not count.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn one_customer_cannot_pile_up_unpaid_orders(pool: PgPool) {
    let cfg = Config {
        max_unpaid_orders_per_hour: 2,
        ..mem_cfg()
    };
    let t = T::with_cfg(pool, cfg).await;
    let tok = t.admin("shop-a").await;
    let p = t.product(&tok).await;
    let v = p["variants"][0]["id"].as_str().expect("variant");
    let first = t.order(&tok, v, 1).await;
    t.order(&tok, v, 1).await;
    let before = t.available(&tok, v).await;

    let cart = t.cart("a.test", None, v, 1).await;
    let uri = format!("/storefront/api/v1/carts/{cart}/checkout");
    let (s, e) = t.call("POST", &uri, Some("a.test"), None, None).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS, "{e}");
    assert_eq!(t.available(&tok, v).await, before, "nothing is held");

    let id = first["id"].as_str().expect("id");
    assert_eq!(t.outbox(id).await, ["order.created"], "no email yet");
    sqlx::query(
        "UPDATE orders SET financial_status = 'paid', paid_minor = total_minor WHERE id = $1::uuid",
    )
    .bind(id)
    .execute(&t.pool)
    .await
    .expect("paid");
    let (s, o) = t.call("POST", &uri, Some("a.test"), None, None).await;
    assert_eq!(s, StatusCode::CREATED, "{o}");
    let (s, again) = t.call("POST", &uri, Some("a.test"), None, None).await;
    assert_eq!((s, &again["id"]), (StatusCode::CREATED, &o["id"]), "repeat");

    let unlimited = Config {
        max_unpaid_orders_per_hour: 0,
        ..mem_cfg()
    };
    let st = AppState::new(t.pool.clone(), unlimited).expect("state");
    let t = T {
        app: commercerack_api::app_with(st, None),
        pool: t.pool,
    };
    t.order(&tok, v, 1).await; // 0 = no limit
}

/// Password checks queue for the CPU; the shop's database connections must not queue with them.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn password_checks_hold_no_transaction(pool: PgPool) {
    let t = T::new(pool).await;
    let post = |uri: &'static str, n: usize| {
        let body = json!({ "email": format!("n{n}@x.test"), "password": "correct horse battery" });
        let t = &t;
        async move {
            t.call("POST", uri, Some("a.test"), None, Some(body))
                .await
                .0
        }
    };
    let burst = async {
        let mut all = tokio::task::JoinSet::new();
        for n in 0..12 {
            let app = t.app.clone();
            let uri = [
                "/storefront/api/v1/auth/login",
                "/storefront/api/v1/customers",
            ][n % 2];
            let body =
                json!({ "email": format!("n{n}@x.test"), "password": "correct horse battery" });
            let req = Request::post(uri)
                .header("content-type", "application/json")
                .header("x-shop-domain", "a.test")
                .body(Body::from(body.to_string()))
                .expect("req");
            all.spawn(async move { app.oneshot(req).await.expect("response").status() });
        }
        all.join_all().await
    };
    let watch = async {
        let mut longest = 0.0_f64;
        loop {
            let held: Option<f64> = sqlx::query_scalar(
                "SELECT max(extract(epoch FROM clock_timestamp() - state_change))::float8 FROM pg_stat_activity \
                 WHERE datname = current_database() AND state = 'idle in transaction'",
            )
            .fetch_one(&t.pool)
            .await
            .expect("activity");
            longest = longest.max(held.unwrap_or(0.0));
            if longest > 0.2 {
                return longest;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    };
    tokio::select! {
        s = burst => assert!(s.iter().all(|s| *s != StatusCode::INTERNAL_SERVER_ERROR), "{s:?}"),
        held = watch => panic!("a transaction waited {held} s for a password check"),
    }
    assert_eq!(
        post("/storefront/api/v1/auth/login", 1).await,
        StatusCode::OK
    );
    assert_eq!(
        post("/storefront/api/v1/auth/login", 0).await,
        StatusCode::UNAUTHORIZED
    );
}

/// An upload that stalls is answered and dropped.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn a_stalled_request_times_out(pool: PgPool) {
    let cfg = Config {
        request_timeout_secs: 1,
        ..mem_cfg()
    };
    let t = T::with_cfg(pool, cfg).await;
    let (_open, never) = tokio::sync::mpsc::channel::<Result<Vec<u8>, std::io::Error>>(1);
    let stalled = Body::from_stream(tokio_stream::wrappers::ReceiverStream::new(never));
    let req = Request::post("/storefront/api/v1/auth/login")
        .header("content-type", "application/json")
        .header("x-shop-domain", "a.test")
        .body(stalled)
        .expect("req");
    let wait = std::time::Duration::from_secs(10);
    let got = tokio::time::timeout(wait, t.raw(req))
        .await
        .expect("answered");
    assert_eq!(got.0, StatusCode::SERVICE_UNAVAILABLE);
}

/// What `GET uri` answers: status, and the headers that tell browsers what not to do.
async fn hardened(t: &T, uri: &str) -> (StatusCode, [String; 3]) {
    let req = Request::get(uri).body(Body::empty()).expect("req");
    let res = t.app.clone().oneshot(req).await.expect("response");
    let header = |n: &str| {
        let v = res.headers().get(n).map(|v| v.to_str().expect("ascii"));
        v.unwrap_or_default().to_owned()
    };
    let names = [
        "strict-transport-security",
        "x-content-type-options",
        "content-security-policy",
    ];
    (res.status(), names.map(header))
}

/// An instance for shoppers has no admin API; the API description is published on request only.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn admin_and_docs_are_served_by_choice(pool: PgPool) {
    const LOGIN: &str = "/admin/api/v1/auth/login";
    let login = json!({"shop": "shop-a", "email": "owner@x.test", "password": PW});
    let t = T::new(pool).await;
    let (s, _) = t.call("POST", LOGIN, None, None, Some(login.clone())).await;
    assert_eq!(s, StatusCode::OK, "on unless turned off");
    for uri in ["/openapi.json", "/docs"] {
        assert_eq!(hardened(&t, uri).await.0, StatusCode::NOT_FOUND, "{uri}");
    }

    let cfg = Config {
        serve_admin: false,
        serve_docs: true,
        ..mem_cfg()
    };
    let t = T {
        app: app(AppState::new(t.pool.clone(), cfg).expect("state")),
        pool: t.pool,
    };
    let (s, _) = t.call("POST", LOGIN, None, None, Some(login)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (_, spec) = t.call("GET", "/openapi.json", None, None, None).await;
    let paths = spec["paths"].as_object().expect("paths");
    assert!(paths.contains_key("/storefront/api/v1/carts"));
    assert!(!paths.keys().any(|p| p.starts_with("/admin")), "{paths:?}");

    let (s, [_, _, csp]) = hardened(&t, "/docs").await;
    assert_eq!(s, StatusCode::OK);
    assert!(
        csp.contains("script-src 'unsafe-inline' https://cdn.jsdelivr.net"),
        "{csp}"
    );
    for uri in ["/healthz", "/nothing-here", "/storefront/api/v1/products"] {
        let (_, [hsts, sniff, csp]) = hardened(&t, uri).await;
        assert_eq!((&*hsts, &*sniff), ("max-age=31536000", "nosniff"), "{uri}");
        assert!(csp.starts_with("default-src 'none'"), "{uri}: {csp}");
    }
}

/// Move the end of every session, as if time had passed.
async fn sessions_end_in(pool: &PgPool, hours: i32) {
    sqlx::query("UPDATE sessions SET expires_at = now() + $1 * interval '1 hour'")
        .bind(hours)
        .execute(pool)
        .await
        .expect("sessions");
}

/// Hours until the only session ends, rounded.
async fn session_hours(pool: &PgPool) -> i64 {
    sqlx::query_scalar(
        "SELECT round(extract(epoch FROM expires_at - now()) / 3600)::bigint FROM sessions",
    )
    .fetch_one(pool)
    .await
    .expect("one session")
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn an_unused_staff_session_ends(pool: PgPool) {
    let cfg = Config {
        staff_idle_hours: 10,
        session_ttl_hours: 100,
        ..mem_cfg()
    };
    let t = T::with_cfg(pool, cfg).await;
    let tok = t.admin("shop-a").await;
    assert_eq!(session_hours(&t.pool).await, 10);
    let me = || t.call("GET", "/admin/api/v1/me", None, Some(&tok), None);

    sessions_end_in(&t.pool, 4).await;
    assert_eq!(me().await.0, StatusCode::OK);
    assert_eq!(session_hours(&t.pool).await, 10, "use keeps it alive");

    sqlx::query("UPDATE sessions SET ends_at = now() + interval '7 hours', expires_at = now() + interval '4 hours'")
        .execute(&t.pool)
        .await
        .expect("near its end");
    assert_eq!(me().await.0, StatusCode::OK);
    assert_eq!(session_hours(&t.pool).await, 7, "not past its lifetime");

    sessions_end_in(&t.pool, -1).await;
    assert_eq!(me().await.0, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn the_idle_limit_can_be_off_and_never_outlives_the_session(pool: PgPool) {
    let with = |staff_idle_hours, session_ttl_hours| Config {
        staff_idle_hours,
        session_ttl_hours,
        ..mem_cfg()
    };
    let t = T::with_cfg(pool, with(0, 100)).await;
    let tok = t.admin("shop-a").await;
    assert_eq!(session_hours(&t.pool).await, 100);
    sessions_end_in(&t.pool, 4).await;
    let (s, _) = t
        .call("GET", "/admin/api/v1/me", None, Some(&tok), None)
        .await;
    assert_eq!((s, session_hours(&t.pool).await), (StatusCode::OK, 4));

    sqlx::query("DELETE FROM sessions")
        .execute(&t.pool)
        .await
        .expect("sign out");
    let short = T {
        app: app(AppState::new(t.pool.clone(), with(10, 6)).expect("state")),
        pool: t.pool,
    };
    short.admin("shop-a").await;
    assert_eq!(session_hours(&short.pool).await, 6);
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn api_keys_expire(pool: PgPool) {
    const KEYS: &str = "/admin/api/v1/api-keys";
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    let make = |days: Value| {
        let body = json!({"name": "erp", "role": "staff", "expires_in_days": days});
        t.call("POST", KEYS, None, Some(&tok), Some(body))
    };
    for bad in [0, 731] {
        assert_eq!(
            make(bad.into()).await.0,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{bad}"
        );
    }
    let mut key = String::new();
    for (asked, days) in [(json!(730), 730), (json!(1), 1), (Value::Null, 365)] {
        let (s, k) = make(asked).await;
        assert_eq!(s, StatusCode::CREATED, "{k}");
        let at: chrono::DateTime<chrono::Utc> =
            serde_json::from_value(k["expires_at"].clone()).expect("date");
        let left = at - chrono::Utc::now();
        assert_eq!((left + chrono::Duration::hours(1)).num_days(), days);
        k["token"].as_str().expect("token").clone_into(&mut key);
    }
    let me = || t.call("GET", "/admin/api/v1/me", None, Some(&key), None);
    assert_eq!(me().await.0, StatusCode::OK);
    sqlx::query("UPDATE api_keys SET expires_at = NULL")
        .execute(&t.pool)
        .await
        .expect("old");
    assert_eq!(
        me().await.0,
        StatusCode::OK,
        "a key from before keys expired"
    );
    sqlx::query("UPDATE api_keys SET expires_at = now()")
        .execute(&t.pool)
        .await
        .expect("due");
    assert_eq!(me().await.0, StatusCode::UNAUTHORIZED);
}

/// The link with the cart id stops showing the order, the customer's own login does not; and an order whose
/// cart was deleted cannot be opened or paid with the id.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn a_cart_id_opens_the_order_for_a_while(pool: PgPool) {
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    let p = t.product(&tok).await;
    let v = p["variants"][0]["id"].as_str().expect("variant");
    let reg = json!({"email": "ada@x.test", "password": "correct horse battery"});
    let (_, ada) = t
        .call(
            "POST",
            "/storefront/api/v1/customers",
            Some("a.test"),
            None,
            Some(reg),
        )
        .await;
    let ada = ada["token"].as_str().expect("token");
    let mut seen = vec![];
    for who in [None, Some(ada)] {
        let cart = t.cart("a.test", who, v, 1).await;
        let uri = format!("/storefront/api/v1/carts/{cart}");
        let (s, o) = t
            .call(
                "POST",
                &format!("{uri}/checkout"),
                Some("a.test"),
                who,
                None,
            )
            .await;
        assert_eq!(s, StatusCode::CREATED, "{o}");
        for (days, want) in [(89, StatusCode::OK), (91, StatusCode::NOT_FOUND)] {
            sqlx::query("UPDATE orders SET created_at = now() - $1 * interval '1 day'")
                .bind(days)
                .execute(&t.pool)
                .await
                .expect("age");
            let want = if who.is_some() { StatusCode::OK } else { want };
            let (s, _) = t
                .call("GET", &format!("{uri}/order"), Some("a.test"), who, None)
                .await;
            assert_eq!(s, want, "{days} days, signed in: {}", who.is_some());
            let (s, _) = t
                .call(
                    "POST",
                    &format!("{uri}/checkout"),
                    Some("a.test"),
                    who,
                    None,
                )
                .await;
            assert_eq!(
                s.is_success(),
                want == StatusCode::OK,
                "a repeated checkout"
            );
        }
        seen.push((cart, o["id"].as_str().expect("id").to_owned()));
    }
    let may_pay = async |(cart, order): &(String, String)| {
        let shop: uuid::Uuid = sqlx::query_scalar("SELECT id FROM shops WHERE handle = 'shop-a'")
            .fetch_one(&t.pool)
            .await
            .expect("shop");
        let mut tx = commercerack_db::tenant_tx(&t.pool, shop).await.expect("tx");
        let (cart, order) = (cart.parse().expect("id"), order.parse().expect("id"));
        commercerack_order::authorize_payer(&mut tx, order, None, Some(cart))
            .await
            .is_ok()
    };
    assert!(may_pay(&seen[0]).await, "a guest pays with the cart id");
    assert!(!may_pay(&seen[1]).await, "Ada's cart is hers");
    sqlx::query("DELETE FROM carts")
        .execute(&t.pool)
        .await
        .expect("purge");
    for o in &seen {
        assert!(!may_pay(o).await, "no cart, no way in");
    }
}

/// Lists load what belongs to the orders in one go: every order must still get its own lines, address,
/// timeline, tags, notes and parcels, in the same order as on its own page.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn listed_orders_equal_their_own_pages(pool: PgPool) {
    let t = T::new(pool).await;
    let tok = t.admin("shop-a").await;
    let p = t.product(&tok).await;
    for (n, tag) in [(1, "one"), (2, "two"), (3, "three")] {
        let v = p["variants"][usize::from(n == 1)]["id"]
            .as_str()
            .expect("variant");
        let quantity = if n == 1 { 1 } else { 2 };
        let o = t.order(&tok, v, quantity).await;
        t.desk(&tok, "PATCH", &o, "", Some(json!({"tags": [tag]})))
            .await;
        for i in 0..n {
            let note = json!({"body": format!("note {i} of {n}")});
            let (s, e) = t.desk(&tok, "POST", &o, "/notes", Some(note)).await;
            assert!(s.is_success(), "{e}");
        }
        for i in 0..n.min(2) {
            let line = o["lines"][0]["id"].clone();
            let parcel = json!({"tracking": format!("T{n}{i}"), "lines": [{"line_id": line, "quantity": 1}]});
            let (s, e) = t
                .desk(&tok, "POST", &o, "/fulfillments", Some(parcel))
                .await;
            assert!(s.is_success(), "{e}");
        }
    }
    let (_, list) = t
        .call("GET", "/admin/api/v1/orders", None, Some(&tok), None)
        .await;
    let list = list.as_array().expect("orders");
    assert_eq!(list.len(), 3);
    for (listed, n) in list.iter().zip([3, 2, 1]) {
        let uri = format!(
            "/admin/api/v1/orders/{}",
            listed["id"].as_str().expect("id")
        );
        let (_, page) = t.call("GET", &uri, None, Some(&tok), None).await;
        for (field, value) in listed.as_object().expect("order") {
            assert_eq!(value, &page[field], "{field}");
        }
        assert_eq!(listed["notes"].as_array().map(Vec::len), Some(n));
        assert_eq!(listed["lines"].as_array().map(Vec::len), Some(1));
        assert_eq!(
            listed["fulfillments"].as_array().map(Vec::len),
            Some(n.min(2))
        );
        assert!(listed["shipping_address"].is_object());
    }
    let (s, none) = t
        .call(
            "GET",
            "/admin/api/v1/orders?tag=nobody",
            None,
            Some(&tok),
            None,
        )
        .await;
    assert_eq!((s, none), (StatusCode::OK, json!([])));
}

/// Review issue 6 (owner, 2026-12-26): the shop comes from `X-Shop-Domain` (else `Host`), so every
/// response says it varies on that header; a shared cache never serves one shop's answer to another.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn responses_vary_on_the_shop_header(pool: PgPool) {
    let t = T::new(pool).await;
    for (uri, origin) in [
        ("/storefront/api/v1/products", None),
        ("/storefront/api/v1/products", Some("https://a.test")),
        ("/healthz", None),
    ] {
        let mut b = Request::builder()
            .uri(uri)
            .header("x-shop-domain", "a.test");
        if let Some(o) = origin {
            b = b.header("origin", o);
        }
        let res = t
            .app
            .clone()
            .oneshot(b.body(Body::empty()).expect("req"))
            .await
            .expect("res");
        let vary: Vec<String> = res
            .headers()
            .get_all("vary")
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(','))
            .map(|v| v.trim().to_ascii_lowercase())
            .collect();
        assert!(
            vary.iter().any(|v| v == "x-shop-domain"),
            "{uri} {origin:?}: {vary:?}"
        );
    }
}

/// Order (2500) paid by a 4000 gift card; returns the order.
async fn gift_card_order(t: &T, tok: &str) -> Value {
    let product = t.product(tok).await;
    let variant = product["variants"][0]["id"].as_str().expect("v");
    let card = json!({"initial_minor": 4000});
    let (_, card) = t
        .call(
            "POST",
            "/admin/api/v1/gift_cards",
            None,
            Some(tok),
            Some(card),
        )
        .await;
    let basket = t.cart("a.test", None, variant, 1).await;
    let shop = async |path: &str, body: Option<Value>| {
        let uri = format!("/storefront/api/v1/carts/{basket}{path}");
        t.call("POST", &uri, Some("a.test"), None, body).await
    };
    let (s, c) = shop("/gift_cards", Some(json!({"code": card["code"]}))).await;
    assert_eq!(s, StatusCode::OK, "{c}");
    let (s, o) = shop("/checkout", None).await;
    assert_eq!(s, StatusCode::CREATED, "{o}");
    o
}

/// (card balance, order `refunded_minor`)
async fn gift_card_and_refunded(su: &PgPool) -> (i64, i64) {
    sqlx::query_as("SELECT g.balance_minor, o.refunded_minor FROM gift_cards g, orders o")
        .fetch_one(su)
        .await
        .expect("one card, one order")
}

/// Cancelling gives the card only what the order still holds: 2500 paid, 1000 handed back → 1500.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn cancel_after_a_refund_returns_only_the_rest(pool: PgPool) {
    let t = T::new(pool.clone()).await;
    let a = t.admin("shop-a").await;
    let o = gift_card_order(&t, &a).await;
    let hand = json!({"id": uuid(), "method": "manual", "amount_minor": 1000});
    let (s, r) = t.desk(&a, "POST", &o, "/refunds", Some(hand)).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    for _ in 0..2 {
        let why = json!({"reason": "changed mind"});
        let (s, r) = t.desk(&a, "POST", &o, "/cancel", Some(why)).await;
        assert_eq!(s, StatusCode::OK, "{r}");
        assert_eq!(r["status"], "cancelled");
        assert_eq!(r["financial_status"], "refunded");
        assert_eq!(gift_card_and_refunded(&pool).await, (3000, 2500));
    }
}

/// A refund still waiting for its provider keeps its money; if it fails, staff can still refund the rest.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn cancel_leaves_the_money_of_a_pending_refund(pool: PgPool) {
    let t = T::new(pool.clone()).await;
    let a = t.admin("shop-a").await;
    let o = gift_card_order(&t, &a).await;
    sqlx::query(
        "INSERT INTO refunds (id, shop_id, order_id, method, amount_minor, actor) \
         SELECT gen_random_uuid(), shop_id, id, 'manual', 1000, 'test' FROM orders",
    )
    .execute(&pool)
    .await
    .expect("pending refund");
    let (s, r) = t
        .desk(&a, "POST", &o, "/cancel", Some(json!({"reason": "x"})))
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(gift_card_and_refunded(&pool).await, (3000, 1500));
    sqlx::query("UPDATE refunds SET status = 'failed'")
        .execute(&pool)
        .await
        .expect("fail it");
    let rest = json!({"id": uuid(), "method": "gift_card", "amount_minor": 1000});
    let (s, r) = t.desk(&a, "POST", &o, "/refunds", Some(rest)).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(gift_card_and_refunded(&pool).await, (4000, 2500));
}
