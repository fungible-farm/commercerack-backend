//! PayPal against real Postgres and a stub PayPal (wiremock). Run: `just api-test` (needs DATABASE_URL).

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use commercerack_core::new_id;
use commercerack_db::MIGRATOR;
use commercerack_payments::ledger::{self, NewIntent, Provider};
use commercerack_payments::status::{IntentStatus, Transition, Txn, TxnKind, TxnStatus};
use commercerack_payments::sweep::Sweeper;
use commercerack_payments::{Config, PaymentsState, storefront_routes, webhook_routes};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;
use wiremock::matchers::{body_partial_json, body_string, header, header_exists, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const DOMAIN: &str = "pay.test";
const ORD: &str = "5O190127TN364715T";
const CAP: &str = "3C679366HH908993F";

struct T {
    app: Router,
    pool: PgPool,
    pp: MockServer,
    cfg: Config,
    shop: Uuid,
    order: Uuid,
    cart: Uuid,
}

fn capture(t: &T, status: &str) -> Value {
    json!({
        "id": CAP, "status": status,
        "amount": { "currency_code": "AUD", "value": "20.00" },
        "custom_id": format!("{}:{}", t.shop, t.order),
        "supplementary_data": { "related_ids": { "order_id": ORD } },
        "links": [{ "rel": "up", "href": format!("https://x/v2/checkout/orders/{ORD}"), "method": "GET" }]
    })
}

fn paypal_order(captures: &[Value]) -> Value {
    json!({ "id": ORD, "status": "COMPLETED",
            "purchase_units": [{ "payments": { "captures": captures } }] })
}

fn issue(status: u16, issue: &str) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_json(json!({
        "name": "UNPROCESSABLE_ENTITY", "details": [{ "issue": issue }]
    }))
}

/// A shop with an open A$20.00 order, and a PayPal stub that logs in and creates orders.
async fn setup(pool: PgPool) -> T {
    let pp = MockServer::start().await;
    let cfg = Config {
        paypal_client_id: "cid".into(),
        paypal_client_secret: "sec".into(),
        paypal_webhook_id: "WH1".into(),
        paypal_api_base: Some(pp.uri()),
        ..Config::default()
    };
    let (shop, order, customer, cart) = (new_id(), new_id(), new_id(), Uuid::new_v4());
    for sql in [
        "INSERT INTO shops (id, handle, name) VALUES ($1, 'pay', 'Pay & Co')",
        "INSERT INTO shop_domains (domain, shop_id, is_primary) VALUES ('pay.test', $1, true)",
    ] {
        sqlx::query(sql).bind(shop).execute(&pool).await.expect(sql);
    }
    for (sql, id) in [
        (
            "INSERT INTO customers (id, shop_id, email) VALUES ($1, $2, 'ada@x.test')",
            customer,
        ),
        (
            "INSERT INTO carts (id, shop_id, email, currency, status) VALUES ($1, $2, 'ada@x.test', 'AUD', 'completed')",
            cart,
        ),
    ] {
        sqlx::query(sql)
            .bind(id)
            .bind(shop)
            .execute(&pool)
            .await
            .expect(sql);
    }
    sqlx::query(
        "INSERT INTO orders (id, shop_id, number, cart_id, customer_id, email, currency, subtotal_minor, total_minor) \
         VALUES ($1, $2, 1001, $3, $4, 'ada@x.test', 'AUD', 2000, 2000)",
    )
    .bind(order)
    .bind(shop)
    .bind(cart)
    .bind(customer)
    .execute(&pool)
    .await
    .expect("order");
    Mock::given(method("POST"))
        .and(path("/v1/oauth2/token"))
        .and(header("authorization", "Basic Y2lkOnNlYw==")) // cid:sec
        .and(body_string("grant_type=client_credentials"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "access_token": "tok", "expires_in": 32400 })),
        )
        .mount(&pp)
        .await;
    Mock::given(method("POST"))
        .and(path("/v2/checkout/orders"))
        .and(header("authorization", "Bearer tok"))
        .and(header_exists("paypal-request-id"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "id": ORD, "status": "PAYER_ACTION_REQUIRED" })),
        )
        .mount(&pp)
        .await;
    T {
        app: app(&pool, &cfg),
        pool,
        pp,
        cfg,
        shop,
        order,
        cart,
    }
}

fn app(pool: &PgPool, cfg: &Config) -> Router {
    let st = PaymentsState::new(pool.clone(), cfg.clone()).expect("state");
    let (api, _) = storefront_routes::<()>(st.clone()).split_for_parts();
    Router::new()
        .nest("/storefront/api/v1/payments", api)
        .merge(webhook_routes(st))
}

async fn send(app: &Router, req: Request<Body>) -> (StatusCode, Value) {
    let res = app.clone().oneshot(req).await.expect("resp");
    let code = res.status();
    let body = res.into_body().collect().await.expect("body").to_bytes();
    (code, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

impl T {
    async fn post(&self, route: &str, cart: Uuid) -> (StatusCode, Value) {
        let req = Request::post(format!("/storefront/api/v1/payments{route}"))
            .header("content-type", "application/json")
            .header("x-shop-domain", DOMAIN)
            .body(Body::from(
                json!({ "order_id": self.order, "cart_id": cart }).to_string(),
            ))
            .expect("req");
        send(&self.app, req).await
    }

    async fn create(&self) -> (StatusCode, Value) {
        self.post("/paypal/orders", self.cart).await
    }

    async fn capture(&self) -> (StatusCode, Value) {
        self.post(&format!("/paypal/orders/{ORD}/capture"), self.cart)
            .await
    }

    async fn stub_capture(&self, res: ResponseTemplate) {
        Mock::given(method("POST"))
            .and(path(format!("/v2/checkout/orders/{ORD}/capture")))
            .and(header("prefer", "return=representation"))
            .respond_with(res)
            .up_to_n_times(1)
            .mount(&self.pp)
            .await;
    }

    async fn stub_get(&self, route: String, res: ResponseTemplate) {
        Mock::given(method("GET"))
            .and(path(route))
            .respond_with(res)
            .mount(&self.pp)
            .await;
    }

    async fn stub_verify(&self, res: ResponseTemplate) {
        Mock::given(method("POST"))
            .and(path("/v1/notifications/verify-webhook-signature"))
            .respond_with(res)
            .mount(&self.pp)
            .await;
    }

    async fn verified(&self) {
        self.stub_verify(
            ResponseTemplate::new(200).set_body_json(json!({ "verification_status": "SUCCESS" })),
        )
        .await;
    }

    async fn hook(&self, payload: String) -> (StatusCode, Value) {
        let mut req = Request::post("/webhooks/paypal");
        for (k, v) in [
            ("paypal-transmission-id", "tid"),
            ("paypal-transmission-time", "2026-12-25T00:00:00Z"),
            ("paypal-transmission-sig", "c2ln"),
            ("paypal-cert-url", "https://api.paypal.com/cert"),
            ("paypal-auth-algo", "SHA256withRSA"),
        ] {
            req = req.header(k, v);
        }
        send(&self.app, req.body(Body::from(payload)).expect("req")).await
    }

    async fn fin(&self) -> (String, i64, i64) {
        sqlx::query_as(
            "SELECT financial_status, paid_minor, refunded_minor FROM orders WHERE id = $1",
        )
        .bind(self.order)
        .fetch_one(&self.pool)
        .await
        .expect("order")
    }

    async fn intent(&self) -> (String, String, i64) {
        sqlx::query_as(
            "SELECT provider, status::text, refund_due_minor FROM payment_intents WHERE stripe_intent_id = $1",
        )
        .bind(ORD)
        .fetch_one(&self.pool)
        .await
        .expect("intent")
    }

    async fn sql(&self, sql: &'static str) {
        sqlx::query(sql).execute(&self.pool).await.expect(sql);
    }

    /// Requests PayPal got on paths containing `part`.
    async fn calls(&self, part: &str) -> usize {
        let all = self.pp.received_requests().await.expect("recorded");
        all.iter().filter(|r| r.url.path().contains(part)).count()
    }

    /// Pay the order in full with a Stripe intent, as its webhook would.
    async fn paid_with_stripe(&self) {
        let i = NewIntent {
            id: new_id(),
            shop_id: self.shop,
            order_id: self.order,
            provider: Provider::Stripe,
            stripe_intent_id: "pi_1".into(),
            amount_minor: 2000,
            currency: "AUD".into(),
            livemode: false,
        };
        ledger::insert_intent(&self.pool, &i).await.expect("intent");
        let t = Transition {
            stripe_intent_id: "pi_1".into(),
            shop_id: Some(self.shop),
            status: Some(IntentStatus::Succeeded),
            txn: Some(Txn {
                kind: TxnKind::Sale,
                status: TxnStatus::Success,
                amount_minor: 2000,
                currency: "AUD".into(),
                stripe_object_id: "pi_1".into(),
                failure_code: None,
            }),
        };
        ledger::apply_event(
            &self.pool,
            self.shop,
            "evt_1",
            "payment_intent.succeeded",
            &t,
        )
        .await
        .expect("paid");
    }
}

fn event(id: &str, kind: &str, resource: &Value) -> String {
    json!({ "id": id, "event_type": kind, "resource": resource }).to_string()
}

fn refund(id: &str, value: &str) -> Value {
    json!({
        "id": id, "status": "COMPLETED",
        "amount": { "currency_code": "AUD", "value": value },
        "links": [{ "rel": "up", "href": format!("https://x/v2/payments/captures/{CAP}") }]
    })
}

fn paid() -> (String, i64, i64) {
    ("paid".into(), 2000, 0)
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn buyer_approves_and_the_capture_pays_the_order(pool: PgPool) {
    let t = setup(pool).await;
    let (code, body) = t.create().await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(
        body,
        json!({ "paypal_order_id": ORD, "amount_minor": 2000, "currency": "AUD" })
    );
    let sent = t.pp.received_requests().await.expect("recorded");
    let sent: Value = sent
        .iter()
        .find(|r| r.url.path() == "/v2/checkout/orders")
        .expect("create")
        .body_json()
        .expect("json");
    assert_eq!(sent["intent"], "CAPTURE");
    let unit = &sent["purchase_units"][0];
    assert_eq!(
        unit["amount"],
        json!({ "currency_code": "AUD", "value": "20.00" })
    );
    assert_eq!(unit["custom_id"], format!("{}:{}", t.shop, t.order));
    let ctx = &sent["payment_source"]["paypal"]["experience_context"];
    assert_eq!(ctx["brand_name"], "Pay & Co");
    assert_eq!(
        t.intent().await,
        ("paypal".into(), "requires_payment_method".into(), 0)
    );
    assert_eq!(t.fin().await.0, "pending", "approval alone pays nothing");

    t.stub_capture(
        ResponseTemplate::new(201).set_body_json(paypal_order(&[capture(&t, "COMPLETED")])),
    )
    .await;
    let (code, body) = t.capture().await;
    assert_eq!(
        (code, body),
        (
            StatusCode::OK,
            json!({ "status": "succeeded", "code": null })
        )
    );
    assert_eq!(t.fin().await, paid());
    assert_eq!(t.intent().await.1, "succeeded");

    // the browser repeats itself, then PayPal's webhook for the same capture arrives
    let (code, body) = t.capture().await;
    assert_eq!(
        (code, &body["status"]),
        (StatusCode::OK, &json!("succeeded"))
    );
    assert_eq!(t.calls("/capture").await, 1, "captured once");
    t.verified().await;
    let (code, body) = t
        .hook(event(
            "WH-1",
            "PAYMENT.CAPTURE.COMPLETED",
            &capture(&t, "COMPLETED"),
        ))
        .await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(body["result"]["applied"], "stale");
    assert_eq!(t.fin().await, paid(), "not counted twice");
    assert_eq!(t.calls("/oauth2/token").await, 1, "token is reused");
    assert_eq!(t.create().await.0, StatusCode::CONFLICT, "already paid");
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn only_the_payer_may_create_or_capture(pool: PgPool) {
    let t = setup(pool).await;
    let stranger = Uuid::new_v4();
    let (code, _) = t.post("/paypal/orders", stranger).await;
    assert_eq!(code, StatusCode::NOT_FOUND);
    assert_eq!(t.calls("/").await, 0, "PayPal not asked");
    t.create().await;
    let route = format!("/paypal/orders/{ORD}/capture");
    assert_eq!(t.post(&route, stranger).await.0, StatusCode::NOT_FOUND);
    // a PayPal order this shop order never had
    let (code, _) = t.post("/paypal/orders/OTHER/capture", t.cart).await;
    assert_eq!(code, StatusCode::NOT_FOUND);
    assert_eq!(t.calls("/capture").await, 0);
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn declined_buyer_can_try_again(pool: PgPool) {
    let t = setup(pool).await;
    t.create().await;
    t.stub_capture(issue(422, "INSTRUMENT_DECLINED")).await;
    let (code, body) = t.capture().await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(
        body,
        json!({ "status": "declined", "code": "INSTRUMENT_DECLINED" })
    );
    // a capture PayPal made and then declined is the same answer
    let mut c = capture(&t, "DECLINED");
    c["status_details"] = json!({ "reason": "TRANSACTION_REFUSED" });
    t.stub_capture(ResponseTemplate::new(201).set_body_json(paypal_order(&[c])))
        .await;
    let (_, body) = t.capture().await;
    assert_eq!(
        body,
        json!({ "status": "declined", "code": "TRANSACTION_REFUSED" })
    );
    assert_eq!(t.fin().await.0, "pending");
    assert_eq!(t.create().await.0, StatusCode::OK, "still payable");
    // PayPal had in fact captured it: the order is read back instead of failing
    t.stub_capture(issue(422, "ORDER_ALREADY_CAPTURED")).await;
    t.stub_get(
        format!("/v2/checkout/orders/{ORD}"),
        ResponseTemplate::new(200).set_body_json(paypal_order(&[
            capture(&t, "DECLINED"),
            capture(&t, "COMPLETED"),
        ])),
    )
    .await;
    assert_eq!(t.capture().await.1["status"], "succeeded");
    assert_eq!(t.fin().await, paid());
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn paypal_outage_is_an_error_not_a_decline(pool: PgPool) {
    let t = setup(pool).await;
    t.create().await;
    t.stub_capture(issue(401, "invalid_token")).await;
    assert_eq!(t.capture().await.0, StatusCode::INTERNAL_SERVER_ERROR);
    t.stub_capture(ResponseTemplate::new(503)).await;
    assert_eq!(t.capture().await.0, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        t.calls("/oauth2/token").await,
        2,
        "a refused token is renewed"
    );
    assert_eq!(t.fin().await.0, "pending");
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn changed_or_cancelled_orders_are_not_captured(pool: PgPool) {
    let t = setup(pool).await;
    t.create().await;
    t.sql("UPDATE orders SET total_minor = 2500, subtotal_minor = 2500")
        .await;
    let (code, body) = t.capture().await;
    assert_eq!(code, StatusCode::CONFLICT, "{body}");
    t.sql("UPDATE orders SET total_minor = 2000, subtotal_minor = 2000, status = 'cancelled'")
        .await;
    assert_eq!(t.capture().await.0, StatusCode::CONFLICT);
    assert_eq!(t.create().await.0, StatusCode::CONFLICT);
    assert_eq!(t.calls("/capture").await, 0, "no money moved");
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn currency_paypal_does_not_take_is_422(pool: PgPool) {
    let t = setup(pool).await;
    t.sql("UPDATE orders SET currency = 'INR'").await;
    assert_eq!(t.create().await.0, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(t.calls("/").await, 0);
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn pending_capture_blocks_a_second_payment_until_the_webhook(pool: PgPool) {
    let mut t = setup(pool).await;
    t.cfg.stripe_secret_key = "sk_test_1".into();
    t.cfg.stripe_api_base = Some("http://127.0.0.1:9".into()); // never reached
    t.app = app(&t.pool, &t.cfg);
    t.create().await;
    t.stub_capture(
        ResponseTemplate::new(201).set_body_json(paypal_order(&[capture(&t, "PENDING")])),
    )
    .await;
    assert_eq!(t.capture().await.1["status"], "processing");
    assert_eq!(t.capture().await.1["status"], "processing", "repeat");
    assert_eq!(t.create().await.0, StatusCode::CONFLICT);
    assert_eq!(t.post("/intents", t.cart).await.0, StatusCode::CONFLICT);
    assert_eq!(t.fin().await.0, "pending");
    t.verified().await;
    t.hook(event(
        "WH-1",
        "PAYMENT.CAPTURE.COMPLETED",
        &capture(&t, "COMPLETED"),
    ))
    .await;
    assert_eq!(t.fin().await, paid());
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn webhooks_are_verified_with_paypal(pool: PgPool) {
    let t = setup(pool).await;
    t.create().await;
    // odd spacing on purpose: PayPal must get the event back byte for byte
    let payload = format!(
        "{{ \"id\":\"WH-1\",  \"event_type\":\"PAYMENT.CAPTURE.COMPLETED\", \"resource\": {} }}",
        capture(&t, "COMPLETED")
    );
    let bare = Request::post("/webhooks/paypal")
        .body(Body::from(payload.clone()))
        .expect("req");
    assert_eq!(
        send(&t.app, bare).await.0,
        StatusCode::BAD_REQUEST,
        "unsigned"
    );
    assert_eq!(
        t.hook("{".into()).await.0,
        StatusCode::BAD_REQUEST,
        "not JSON"
    );
    for (res, want) in [
        (
            ResponseTemplate::new(200).set_body_json(json!({ "verification_status": "FAILURE" })),
            StatusCode::BAD_REQUEST,
        ),
        (issue(400, "VALIDATION_ERROR"), StatusCode::BAD_REQUEST),
        (issue(422, "INVALID"), StatusCode::BAD_REQUEST),
        (
            ResponseTemplate::new(503),
            StatusCode::INTERNAL_SERVER_ERROR,
        ), // PayPal retries later
    ] {
        Mock::given(path("/v1/notifications/verify-webhook-signature"))
            .respond_with(res)
            .up_to_n_times(1)
            .mount(&t.pp)
            .await;
        assert_eq!(t.hook(payload.clone()).await.0, want);
    }
    assert_eq!(t.fin().await.0, "pending", "nothing applied");
    Mock::given(path("/v1/notifications/verify-webhook-signature"))
        .and(body_partial_json(json!({
            "transmission_id": "tid", "transmission_time": "2026-12-25T00:00:00Z",
            "transmission_sig": "c2ln", "cert_url": "https://api.paypal.com/cert",
            "auth_algo": "SHA256withRSA", "webhook_id": "WH1"
        })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "verification_status": "SUCCESS" })),
        )
        .mount(&t.pp)
        .await;
    assert_eq!(
        t.hook(payload.clone()).await.1["result"]["applied"],
        "updated"
    );
    assert_eq!(
        t.fin().await,
        paid(),
        "the buyer's browser never came back: still paid"
    );
    assert_eq!(
        t.hook(payload.clone()).await.1["result"]["applied"],
        "duplicate"
    );
    let sent = t.pp.received_requests().await.expect("recorded");
    let last = String::from_utf8(sent.last().expect("verify").body.clone()).expect("utf-8");
    assert!(last.contains(&payload), "{last}");
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn refunds_and_reversals_reach_the_order(pool: PgPool) {
    let t = setup(pool).await;
    t.create().await;
    t.verified().await;
    let looked_up = format!("/v2/payments/captures/{CAP}");
    let e = event("WH-2", "PAYMENT.CAPTURE.REFUNDED", &refund("REF1", "5.00"));
    // the refund's capture can't be looked up yet → 5xx, PayPal delivers it again
    assert_eq!(t.hook(e.clone()).await.0, StatusCode::INTERNAL_SERVER_ERROR);
    t.stub_get(
        looked_up,
        ResponseTemplate::new(200).set_body_json(capture(&t, "PARTIALLY_REFUNDED")),
    )
    .await;
    // refund before its capture: kept, then replayed
    assert_eq!(t.hook(e).await.1["result"]["applied"], "deferred");
    t.hook(event(
        "WH-1",
        "PAYMENT.CAPTURE.COMPLETED",
        &capture(&t, "COMPLETED"),
    ))
    .await;
    assert_eq!(t.fin().await, ("partially_refunded".into(), 2000, 500));
    t.hook(event(
        "WH-3",
        "PAYMENT.CAPTURE.REFUNDED",
        &refund("REF2", "3.00"),
    ))
    .await;
    assert_eq!(t.fin().await.2, 800, "each refund is its own row");
    t.hook(event(
        "WH-4",
        "PAYMENT.CAPTURE.REVERSED",
        &refund("REV1", "12.00"),
    ))
    .await;
    assert_eq!(t.fin().await, ("refunded".into(), 2000, 2000));
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT stripe_object_id, kind::text FROM payment_transactions WHERE kind <> 'sale' ORDER BY 1",
    )
    .fetch_all(&t.pool)
    .await
    .expect("rows");
    let rows: Vec<_> = rows.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    assert_eq!(
        rows,
        [("REF1", "refund"), ("REF2", "refund"), ("REV1", "dispute")]
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn foreign_and_unreadable_events(pool: PgPool) {
    let t = setup(pool).await;
    t.verified().await;
    let (code, body) = t
        .hook(event(
            "WH-1",
            "CHECKOUT.ORDER.APPROVED",
            &json!({ "id": ORD }),
        ))
        .await;
    assert_eq!((code, &body["result"]), (StatusCode::OK, &Value::Null));
    // another app on the same PayPal account
    let mut c = capture(&t, "COMPLETED");
    c["custom_id"] = json!("INV-7");
    let (code, body) = t.hook(event("WH-2", "PAYMENT.CAPTURE.COMPLETED", &c)).await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(body["result"]["applied"], "unknown_intent");
    for (id, kind) in [
        ("WH-3", "PAYMENT.CAPTURE.COMPLETED"),
        ("WH-4", "PAYMENT.CAPTURE.REFUNDED"),
    ] {
        let (code, _) = t.hook(event(id, kind, &json!({ "id": 1 }))).await;
        assert_eq!(code, StatusCode::INTERNAL_SERVER_ERROR, "{kind}: retried");
    }
    let (code, _) = t
        .hook(json!({ "id": "WH-5", "event_type": "X" }).to_string())
        .await;
    assert_eq!(code, StatusCode::OK, "unreadable but irrelevant");
    let kept: Vec<(String, String)> =
        sqlx::query_as("SELECT id, event_type FROM stripe_unparsed_events ORDER BY id")
            .fetch_all(&t.pool)
            .await
            .expect("kept");
    let kept: Vec<_> = kept.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    assert_eq!(
        kept,
        [
            ("WH-3", "PAYMENT.CAPTURE.COMPLETED"),
            ("WH-4", "PAYMENT.CAPTURE.REFUNDED"),
            ("WH-5", "X")
        ]
    );
}

/// Paid by card in one tab and by PayPal in another: the second payment is given back, once.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn double_payment_is_refunded_through_paypal(pool: PgPool) {
    let t = setup(pool).await;
    t.create().await;
    t.paid_with_stripe().await;
    assert_eq!(
        t.capture().await.0,
        StatusCode::CONFLICT,
        "refused up front"
    );
    // … unless PayPal had already captured it
    t.verified().await;
    t.hook(event(
        "WH-1",
        "PAYMENT.CAPTURE.COMPLETED",
        &capture(&t, "COMPLETED"),
    ))
    .await;
    assert_eq!(t.fin().await, paid());
    assert_eq!(t.intent().await.2, 2000, "owed back");
    // PayPal not configured any more: the debt waits, nothing is marked refunded
    let off = Sweeper::new(t.pool.clone(), &Config::default()).expect("sweeper");
    assert_eq!(off.run_once().await.expect("sweep").refunded, 0);

    let sweeper = Sweeper::new(t.pool.clone(), &t.cfg).expect("sweeper");
    let route = format!("/v2/payments/captures/{CAP}/refund");
    Mock::given(path(route.clone()))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(1)
        .mount(&t.pp)
        .await;
    assert_eq!(
        sweeper.run_once().await.expect("sweep").refunded,
        0,
        "retried"
    );
    Mock::given(method("POST"))
        .and(path(route))
        .and(header(
            "paypal-request-id",
            format!("crk-refund-{ORD}-2000"),
        ))
        .and(body_partial_json(
            json!({ "amount": { "currency_code": "AUD", "value": "20.00" } }),
        ))
        .respond_with(ResponseTemplate::new(201).set_body_json(refund("REF1", "20.00")))
        .mount(&t.pp)
        .await;
    assert_eq!(sweeper.run_once().await.expect("sweep").refunded, 1);
    assert_eq!(sweeper.run_once().await.expect("sweep").refunded, 0, "once");
    // the refund's own webhook does not touch the paid order
    t.stub_get(
        format!("/v2/payments/captures/{CAP}"),
        ResponseTemplate::new(200).set_body_json(capture(&t, "REFUNDED")),
    )
    .await;
    t.hook(event(
        "WH-2",
        "PAYMENT.CAPTURE.REFUNDED",
        &refund("REF1", "20.00"),
    ))
    .await;
    assert_eq!(t.fin().await, paid());
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn sweep_finds_a_missed_capture(pool: PgPool) {
    let t = setup(pool).await;
    t.create().await;
    t.sql("UPDATE payment_intents SET created_at = now() - interval '1 hour'")
        .await;
    let off = Sweeper::new(t.pool.clone(), &Config::default()).expect("sweeper");
    assert_eq!(off.run_once().await.expect("sweep").reconciled, 0);
    let sweeper = Sweeper::new(t.pool.clone(), &t.cfg).expect("sweeper");
    let route = format!("/v2/checkout/orders/{ORD}");
    for (res, checked) in [
        (ResponseTemplate::new(503), 0),
        (issue(404, "INVALID_RESOURCE_ID"), 1), // expired unpaid
        (
            ResponseTemplate::new(200).set_body_json(json!({ "id": ORD, "status": "APPROVED" })),
            1,
        ),
    ] {
        Mock::given(method("GET"))
            .and(path(route.clone()))
            .respond_with(res)
            .up_to_n_times(1)
            .mount(&t.pp)
            .await;
        assert_eq!(sweeper.run_once().await.expect("sweep").reconciled, checked);
        t.sql("UPDATE payment_intents SET reconciled_at = NULL")
            .await;
        assert_eq!(t.fin().await.0, "pending");
    }
    t.stub_get(
        route,
        ResponseTemplate::new(200).set_body_json(paypal_order(&[capture(&t, "COMPLETED")])),
    )
    .await;
    assert_eq!(sweeper.run_once().await.expect("sweep").reconciled, 1);
    assert_eq!(t.fin().await, paid());
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn sweep_closes_paypal_orders_of_cancelled_orders(pool: PgPool) {
    let t = setup(pool).await;
    t.create().await;
    t.sql("UPDATE orders SET status = 'cancelled'").await;
    let sweeper = Sweeper::new(t.pool.clone(), &t.cfg).expect("sweeper");
    assert_eq!(sweeper.run_once().await.expect("sweep").cancelled, 1);
    assert_eq!(t.intent().await.1, "canceled");
    assert_eq!(
        t.calls("/").await,
        2,
        "login + create only: PayPal has nothing to cancel"
    );
    assert_eq!(sweeper.run_once().await.expect("sweep").cancelled, 0);
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn each_provider_works_without_the_other(pool: PgPool) {
    let t = setup(pool).await;
    let config = |app: Router| async move {
        let req = Request::get("/storefront/api/v1/payments/config")
            .body(Body::empty())
            .expect("req");
        send(&app, req).await.1
    };
    assert_eq!(
        config(t.app.clone()).await,
        json!({ "publishable_key": "", "manual_capture": false,
                "paypal": { "client_id": "cid", "environment": "sandbox" } })
    );
    assert_eq!(t.post("/intents", t.cart).await.0, StatusCode::NOT_FOUND);
    let hook = Request::post("/webhooks/stripe")
        .body(Body::empty())
        .expect("req");
    assert_eq!(send(&t.app, hook).await.0, StatusCode::NOT_FOUND);

    let live = Config {
        paypal_env: Some("live".into()),
        ..t.cfg.clone()
    };
    assert_eq!(
        config(app(&t.pool, &live)).await["paypal"]["environment"],
        "live"
    );

    let stripe = Config {
        stripe_secret_key: "sk_test_1".into(),
        ..Config::default()
    };
    let t = T {
        app: app(&t.pool, &stripe),
        ..t
    };
    assert_eq!(config(t.app.clone()).await["paypal"], Value::Null);
    assert_eq!(t.create().await.0, StatusCode::NOT_FOUND);
    assert_eq!(t.capture().await.0, StatusCode::NOT_FOUND);
    assert_eq!(t.hook("{}".into()).await.0, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn staff_refund_through_paypal(pool: PgPool) {
    use commercerack_payments::desk::{self, NewRefund, RefundMethod, RefundStatus};
    let t = setup(pool).await;
    t.create().await;
    t.verified().await;
    t.hook(event(
        "WH-1",
        "PAYMENT.CAPTURE.COMPLETED",
        &capture(&t, "COMPLETED"),
    ))
    .await;
    let n = NewRefund {
        id: new_id(),
        method: RefundMethod::Original,
        amount_minor: 500,
        reason: String::new(),
        restock: vec![],
    };
    let route = format!("/v2/payments/captures/{CAP}/refund");
    let mut waiting = refund("REF1", "5.00");
    waiting["status"] = json!("PENDING");
    // no answer, then "pending", then done: always the same request id
    for res in [
        ResponseTemplate::new(503),
        ResponseTemplate::new(201).set_body_json(waiting),
        ResponseTemplate::new(200).set_body_json(refund("REF1", "5.00")),
    ] {
        Mock::given(method("POST"))
            .and(path(route.clone()))
            .and(header(
                "paypal-request-id",
                format!("crk-staff-refund-{}", n.id),
            ))
            .and(body_partial_json(
                json!({ "amount": { "currency_code": "AUD", "value": "5.00" } }),
            ))
            .respond_with(res)
            .up_to_n_times(1)
            .mount(&t.pp)
            .await;
    }
    let desk = PaymentsState::new(t.pool.clone(), t.cfg.clone())
        .expect("state")
        .desk();
    let mut seen = Vec::new();
    for _ in 0..3 {
        let mut tx = commercerack_db::tenant_tx(&t.pool, t.shop)
            .await
            .expect("tx");
        desk::begin(&mut tx, t.shop, t.order, "ada", &n)
            .await
            .expect("begin");
        tx.commit().await.expect("commit");
        desk.finish(t.shop, n.id).await.expect("finish");
        let mut tx = commercerack_db::tenant_tx(&t.pool, t.shop)
            .await
            .expect("tx");
        let m = desk::money_side(&mut tx, t.order).await.expect("money");
        assert_eq!(m.refunds.len(), 1);
        assert_eq!(m.refundable.original.amount_minor, 1500, "held or gone");
        seen.push((m.refunds[0].status, t.fin().await.2));
    }
    assert_eq!(
        seen,
        [
            (RefundStatus::Pending, 0),
            (RefundStatus::Pending, 0),
            (RefundStatus::Succeeded, 500)
        ]
    );
    // PayPal's webhook for the same refund changes nothing
    t.stub_get(
        format!("/v2/payments/captures/{CAP}"),
        ResponseTemplate::new(200).set_body_json(capture(&t, "PARTIALLY_REFUNDED")),
    )
    .await;
    t.hook(event(
        "WH-2",
        "PAYMENT.CAPTURE.REFUNDED",
        &refund("REF1", "5.00"),
    ))
    .await;
    assert_eq!(t.fin().await, ("partially_refunded".into(), 2000, 500));

    // PayPal gives one up: nothing was paid back, and the money can be refunded again
    for status in ["FAILED", "CANCELLED"] {
        let n = NewRefund {
            id: new_id(),
            ..n.clone()
        };
        let mut given_up = refund("REF2", "5.00");
        given_up["status"] = json!(status);
        Mock::given(method("POST"))
            .and(path(route.clone()))
            .and(header(
                "paypal-request-id",
                format!("crk-staff-refund-{}", n.id),
            ))
            .respond_with(ResponseTemplate::new(201).set_body_json(given_up))
            .mount(&t.pp)
            .await;
        let mut tx = commercerack_db::tenant_tx(&t.pool, t.shop)
            .await
            .expect("tx");
        desk::begin(&mut tx, t.shop, t.order, "ada", &n)
            .await
            .expect("begin");
        tx.commit().await.expect("commit");
        desk.finish(t.shop, n.id).await.expect("finish");
        let mut tx = commercerack_db::tenant_tx(&t.pool, t.shop)
            .await
            .expect("tx");
        let m = desk::money_side(&mut tx, t.order).await.expect("money");
        let last = m.refunds.iter().find(|r| r.id == n.id).expect("refund");
        assert_eq!(last.status, RefundStatus::Failed, "{status}");
        assert_eq!(m.refundable.original.amount_minor, 1500);
        assert_eq!(t.fin().await.2, 500);
    }
}
