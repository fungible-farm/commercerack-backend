//! Payments against real Postgres (sqlx::test: fresh DB per test, all workspace migrations).
//! Signed webhooks → intent status, ledger rows, and the order's financial_status.
//! Object fixtures in tests/fixtures/objects/ were captured from stripe/stripe-mock; Stripe API calls
//! are served by an in-process wiremock server (no network). Run: `just api-test` (needs DATABASE_URL).

#![allow(clippy::needless_pass_by_value)] // test helpers take owned fixtures

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use commercerack_core::new_id;
use commercerack_db::MIGRATOR;
use commercerack_order::PaymentEvent;
use commercerack_payments::ledger::{self, NewIntent, Provider};
use commercerack_payments::status::{Transition, Txn, TxnKind, TxnStatus};
use commercerack_payments::{Config, PaymentsState, storefront_routes, webhook_routes};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use stripe_webhook::Webhook;
use tower::ServiceExt;
use uuid::Uuid;

const WHSEC: &str = "whsec_test_secret";
const PI: &str = "pi_test_1";
const DOMAIN: &str = "pay.test";

struct T {
    app: Router,
    pool: PgPool,
    shop: Uuid,
    order: Uuid,
    /// guest cart the order was placed from: the guest's capability to pay it
    cart: Uuid,
}

fn cfg() -> Config {
    cfg_at("http://127.0.0.1:9") // discard port: any unexpected Stripe call fails fast
}

fn cfg_at(base: &str) -> Config {
    Config {
        stripe_secret_key: "sk_test_123".into(),
        stripe_publishable_key: "pk_test_123".into(),
        stripe_webhook_secret: WHSEC.into(),
        stripe_api_base: Some(base.into()),
        ..Config::default()
    }
}

async fn add_shop(pool: &PgPool, id: Uuid, handle: &str) {
    sqlx::query("INSERT INTO shops (id, handle, name) VALUES ($1, $2, $2)")
        .bind(id)
        .bind(handle)
        .execute(pool)
        .await
        .expect("shop");
}

async fn exec(pool: &PgPool, sql: &'static str, a: Uuid, b: Uuid) {
    sqlx::query(sql)
        .bind(a)
        .bind(b)
        .execute(pool)
        .await
        .expect(sql);
}

/// shop + domain + open order (total 1999 USD) + a linked intent `PI`.
async fn setup(pool: PgPool) -> T {
    setup_with(pool, cfg()).await
}

async fn setup_with(pool: PgPool, cfg: Config) -> T {
    let (shop, order) = (new_id(), new_id());
    add_shop(&pool, shop, "pay").await;
    sqlx::query("INSERT INTO shop_domains (domain, shop_id, is_primary) VALUES ($1, $2, true)")
        .bind(DOMAIN)
        .bind(shop)
        .execute(&pool)
        .await
        .expect("domain");
    let (guest, cart) = (new_id(), Uuid::new_v4());
    exec(
        &pool,
        "INSERT INTO customers (id, shop_id, email) VALUES ($1, $2, 'ada@x.test')",
        guest,
        shop,
    )
    .await;
    exec(
        &pool,
        "INSERT INTO carts (id, shop_id, email, currency, status) VALUES ($1, $2, 'ada@x.test', 'USD', 'completed')",
        cart,
        shop,
    )
    .await;
    sqlx::query(
        "INSERT INTO orders (id, shop_id, number, cart_id, customer_id, email, currency, subtotal_minor, total_minor) \
         VALUES ($1, $2, 1001, $3, $4, 'ada@x.test', 'USD', 1999, 1999)",
    )
    .bind(order)
    .bind(shop)
    .bind(cart)
    .bind(guest)
    .execute(&pool)
    .await
    .expect("order");
    let intent = NewIntent {
        id: new_id(),
        shop_id: shop,
        order_id: order,
        provider: Provider::Stripe,
        stripe_intent_id: PI.into(),
        amount_minor: 1999,
        currency: "USD".into(),
        livemode: false,
    };
    ledger::insert_intent(&pool, &intent).await.expect("intent");
    let st = PaymentsState::new(pool.clone(), cfg).expect("state");
    let (api, _) = storefront_routes::<()>(st.clone()).split_for_parts();
    let app = Router::new()
        .nest("/storefront/api/v1/payments", api)
        .merge(webhook_routes(st));
    T {
        app,
        pool,
        shop,
        order,
        cart,
    }
}

impl T {
    async fn order_fin(&self) -> (String, i64, i64) {
        sqlx::query_as(
            "SELECT financial_status, paid_minor, refunded_minor FROM orders WHERE id = $1",
        )
        .bind(self.order)
        .fetch_one(&self.pool)
        .await
        .expect("order")
    }

    async fn intent_status(&self) -> String {
        sqlx::query_scalar("SELECT status::text FROM payment_intents WHERE stripe_intent_id = $1")
            .bind(PI)
            .fetch_one(&self.pool)
            .await
            .expect("intent")
    }

    async fn txns(&self) -> Vec<(String, String, i64)> {
        sqlx::query_as(
            "SELECT kind::text, status::text, amount_minor FROM payment_transactions ORDER BY created_at, kind",
        )
        .fetch_all(&self.pool)
        .await
        .expect("txns")
    }

    async fn hook(&self, payload: &str, secret: &str) -> (StatusCode, Value) {
        let sig = Webhook::generate_test_header(payload, secret, None);
        let req = Request::post("/webhooks/stripe")
            .header("stripe-signature", sig)
            .body(Body::from(payload.to_owned()))
            .expect("req");
        send(&self.app, req).await
    }
}

fn object(name: &str) -> Value {
    let p = format!(
        "{}/tests/fixtures/objects/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    serde_json::from_str(&std::fs::read_to_string(p).expect("fixture")).expect("json")
}

fn pi(t: &T, status: &str) -> Value {
    let mut o = object("payment_intent");
    o["id"] = json!(PI);
    o["metadata"] = json!({ "shop_id": t.shop, "order_id": t.order });
    o["status"] = json!(status);
    o["amount"] = json!(1999);
    o["amount_received"] = json!(if status == "succeeded" { 1999 } else { 0 });
    o
}

fn event(id: &str, kind: &str, obj: Value) -> String {
    json!({
        "id": id, "object": "event", "api_version": "2025-01-27.acacia", "created": 1_765_000_000,
        "data": { "object": obj }, "livemode": false, "pending_webhooks": 0, "request": null, "type": kind
    })
    .to_string()
}

async fn send(app: &Router, req: Request<Body>) -> (StatusCode, Value) {
    let res = app.clone().oneshot(req).await.expect("resp");
    let code = res.status();
    let body = res.into_body().collect().await.expect("body").to_bytes();
    (code, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

/// `POST /intents` with `body`, optionally signed in (`Authorization: Bearer`).
fn intent_req_as(body: Value, bearer: Option<&str>) -> Request<Body> {
    let mut r = Request::post("/storefront/api/v1/payments/intents")
        .header("content-type", "application/json")
        .header("x-shop-domain", DOMAIN);
    if let Some(b) = bearer {
        r = r.header("authorization", format!("Bearer {b}"));
    }
    r.body(Body::from(body.to_string())).expect("req")
}

/// Guest pays `order` presenting the setup's cart id.
fn intent_req(t: &T, order: Uuid) -> Request<Body> {
    intent_req_as(json!({ "order_id": order, "cart_id": t.cart }), None)
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn bad_signature_is_rejected(pool: PgPool) {
    let t = setup(pool).await;
    let p = event("evt_1", "payment_intent.succeeded", pi(&t, "succeeded"));
    let (code, _) = t.hook(&p, "whsec_wrong").await;
    assert_eq!(code, StatusCode::BAD_REQUEST);
    assert_eq!(t.order_fin().await.0, "pending");
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn succeeded_pays_order_and_replay_is_duplicate(pool: PgPool) {
    let t = setup(pool).await;
    let p = event("evt_1", "payment_intent.succeeded", pi(&t, "succeeded"));
    let (code, body) = t.hook(&p, WHSEC).await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(body["result"]["applied"], "updated");
    assert_eq!(t.intent_status().await, "succeeded");
    assert_eq!(t.order_fin().await, ("paid".into(), 1999, 0));
    assert_eq!(
        t.txns().await,
        vec![("sale".into(), "success".into(), 1999)]
    );
    let (_, body) = t.hook(&p, WHSEC).await;
    assert_eq!(body["result"]["applied"], "duplicate");
    assert_eq!(t.order_fin().await.1, 1999, "no double capture");
    let paid: Vec<String> =
        sqlx::query_scalar("SELECT topic FROM outbox_events WHERE aggregate_id = $1 ORDER BY id")
            .bind(t.order)
            .fetch_all(&t.pool)
            .await
            .expect("outbox");
    assert_eq!(
        paid,
        ["email.order_confirmation", "order.paid"],
        "written once, in the webhook tx"
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn late_processing_does_not_leave_succeeded(pool: PgPool) {
    let t = setup(pool).await;
    t.hook(
        &event("evt_1", "payment_intent.succeeded", pi(&t, "succeeded")),
        WHSEC,
    )
    .await;
    let (_, body) = t
        .hook(
            &event("evt_2", "payment_intent.processing", pi(&t, "processing")),
            WHSEC,
        )
        .await;
    assert_eq!(body["result"]["applied"], "stale");
    assert_eq!(t.intent_status().await, "succeeded");
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn decline_is_ledgered_and_order_stays_pending(pool: PgPool) {
    let t = setup(pool).await;
    let mut o = pi(&t, "requires_payment_method");
    o["last_payment_error"] = json!({"type": "card_error", "code": "card_declined", "decline_code": "insufficient_funds"});
    t.hook(&event("evt_1", "payment_intent.payment_failed", o), WHSEC)
        .await;
    let code: Option<String> = sqlx::query_scalar("SELECT failure_code FROM payment_transactions")
        .fetch_one(&t.pool)
        .await
        .expect("row");
    assert_eq!(code.as_deref(), Some("insufficient_funds"));
    assert_eq!(t.order_fin().await.0, "pending");
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn cumulative_refunds_become_order_increments(pool: PgPool) {
    let t = setup(pool).await;
    t.hook(
        &event("evt_1", "payment_intent.succeeded", pi(&t, "succeeded")),
        WHSEC,
    )
    .await;
    let mut c = object("charge");
    c["payment_intent"] = json!(PI);
    c["metadata"] = json!({ "shop_id": t.shop }); // Stripe copies PI metadata to its Charge
    c["amount_refunded"] = json!(500);
    t.hook(&event("evt_2", "charge.refunded", c.clone()), WHSEC)
        .await;
    assert_eq!(
        t.order_fin().await,
        ("partially_refunded".into(), 1999, 500)
    );
    c["amount_refunded"] = json!(1999); // Stripe reports the running total
    t.hook(&event("evt_3", "charge.refunded", c), WHSEC).await;
    assert_eq!(t.order_fin().await, ("refunded".into(), 1999, 1999));
    let refunds: i64 =
        sqlx::query_scalar("SELECT count(*) FROM payment_transactions WHERE kind = 'refund'")
            .fetch_one(&t.pool)
            .await
            .expect("n");
    assert_eq!(refunds, 1, "one ledger row per charge, upserted");
}

/// Review round 4 F2: a correctly signed event the SDK cannot parse (API-version drift) is kept verbatim
/// for reconciliation. Types the ledger consumes get a 5xx, so Stripe retries (and the sweep reconciles);
/// other types are acked (no 3-day retry loop for events we would ignore anyway).
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn signed_but_unparseable_event_is_kept_and_retried(pool: PgPool) {
    let t = setup(pool).await;
    let drift = event(
        "evt_drift",
        "payment_intent.succeeded",
        json!({ "id": 5, "object": "payment_intent" }),
    );
    let (s, _) = t.hook(&drift, WHSEC).await;
    assert!(
        s.is_server_error(),
        "ledger event: Stripe must retry, got {s}"
    );
    let (s, _) = t.hook(&drift, WHSEC).await;
    assert!(s.is_server_error());
    let kept: Vec<(String, String, i32, Value)> = sqlx::query_as(
        "SELECT id, event_type, attempts, payload FROM stripe_unparsed_events ORDER BY id",
    )
    .fetch_all(&t.pool)
    .await
    .expect("kept");
    assert_eq!(kept.len(), 1);
    assert_eq!(
        (kept[0].0.as_str(), kept[0].1.as_str(), kept[0].2),
        ("evt_drift", "payment_intent.succeeded", 2)
    );
    assert_eq!(kept[0].3["data"]["object"]["id"], 5, "raw payload kept");

    let other = event(
        "evt_other",
        "customer.created",
        json!({ "id": 5, "object": "customer" }),
    );
    let (s, _) = t.hook(&other, WHSEC).await;
    assert_eq!(s, StatusCode::OK, "not a ledger event: ack");
    let (s, _) = t
        .hook(
            &event("evt_x", "payment_intent.succeeded", pi(&t, "succeeded")),
            "whsec_wrong",
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "bad signature still rejected");
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM stripe_unparsed_events")
        .fetch_one(&t.pool)
        .await
        .expect("n");
    assert_eq!(n, 2, "forged events are never stored");
}

/// Review round 4 F2: a capture whose webhook never got applied (dropped, unparseable past Stripe's
/// retries) is found by the sweep: open intents older than 10 minutes are fetched from Stripe and the
/// status applied like a webhook, so the order is paid instead of expiring with the customer charged.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn sweep_reconciles_open_intent_with_stripe(pool: PgPool) {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    let stripe = MockServer::start().await;
    let cfg = cfg_at(&stripe.uri());
    let t = setup_with(pool, cfg.clone()).await;
    Mock::given(method("GET"))
        .and(path(format!("/v1/payment_intents/{PI}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(pi(&t, "succeeded")))
        .mount(&stripe)
        .await;
    let gets = async || {
        stripe
            .received_requests()
            .await
            .expect("recorded")
            .iter()
            .filter(|r| r.method.as_str() == "GET")
            .count()
    };
    let sweeper =
        commercerack_payments::sweep::Sweeper::new(t.pool.clone(), &cfg).expect("sweeper");
    assert_eq!(sweeper.run_once().await.expect("sweep").reconciled, 0);
    assert_eq!(gets().await, 0, "fresh intent: its webhook may still come");

    sqlx::query("UPDATE payment_intents SET created_at = now() - interval '11 minutes'")
        .execute(&t.pool)
        .await
        .expect("age");
    let r = sweeper.run_once().await.expect("sweep");
    assert_eq!(r.reconciled, 1);
    assert_eq!(t.intent_status().await, "succeeded");
    assert_eq!(t.order_fin().await, ("paid".into(), 1999, 0));
    assert_eq!(
        sweeper.run_once().await.expect("sweep").reconciled,
        0,
        "terminal: not fetched again"
    );
    assert_eq!(gets().await, 1);

    // the real webhook arriving later does not pay twice
    let (code, body) = t
        .hook(
            &event("evt_late", "payment_intent.succeeded", pi(&t, "succeeded")),
            WHSEC,
        )
        .await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(t.order_fin().await, ("paid".into(), 1999, 0));
}

/// Review round 4 F2: an intent still open at Stripe is only re-checked every 15 minutes, and Stripe
/// errors are retried on a later sweep.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn sweep_rechecks_open_intents_sparingly(pool: PgPool) {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    let stripe = MockServer::start().await;
    let cfg = cfg_at(&stripe.uri());
    let t = setup_with(pool, cfg.clone()).await;
    sqlx::query("UPDATE payment_intents SET created_at = now() - interval '1 hour'")
        .execute(&t.pool)
        .await
        .expect("age");
    let sweeper =
        commercerack_payments::sweep::Sweeper::new(t.pool.clone(), &cfg).expect("sweeper");
    // Stripe down: nothing applied, retried next sweep
    assert_eq!(sweeper.run_once().await.expect("sweep").reconciled, 0);
    Mock::given(method("GET"))
        .and(path(format!("/v1/payment_intents/{PI}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(pi(&t, "requires_payment_method")))
        .mount(&stripe)
        .await;
    assert_eq!(
        sweeper.run_once().await.expect("sweep").reconciled,
        1,
        "checked"
    );
    assert_eq!(t.intent_status().await, "requires_payment_method");
    assert_eq!(
        sweeper.run_once().await.expect("sweep").reconciled,
        0,
        "not again within 15 min"
    );
    sqlx::query("UPDATE payment_intents SET reconciled_at = now() - interval '16 minutes'")
        .execute(&t.pool)
        .await
        .expect("age");
    assert_eq!(sweeper.run_once().await.expect("sweep").reconciled, 1);
    sqlx::query(
        "UPDATE payment_intents SET created_at = now() - interval '8 days', reconciled_at = NULL",
    )
    .execute(&t.pool)
    .await
    .expect("age");
    assert_eq!(
        sweeper.run_once().await.expect("sweep").reconciled,
        0,
        "abandoned > 7 days: left alone"
    );
}

/// Stripe may deliver refund totals out of order; an older (smaller) running total must not roll the ledger back.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn out_of_order_cumulative_refund_does_not_regress(pool: PgPool) {
    let t = setup(pool).await;
    t.hook(
        &event("evt_1", "payment_intent.succeeded", pi(&t, "succeeded")),
        WHSEC,
    )
    .await;
    let mut c = object("charge");
    c["payment_intent"] = json!(PI);
    c["metadata"] = json!({ "shop_id": t.shop });
    c["amount_refunded"] = json!(1500);
    t.hook(&event("evt_b", "charge.refunded", c.clone()), WHSEC)
        .await;
    c["amount_refunded"] = json!(500); // older event, delivered late
    t.hook(&event("evt_a", "charge.refunded", c.clone()), WHSEC)
        .await;
    assert_eq!(
        t.order_fin().await,
        ("partially_refunded".into(), 1999, 1500)
    );
    c["amount_refunded"] = json!(1999);
    t.hook(&event("evt_c", "charge.refunded", c), WHSEC).await;
    assert_eq!(t.order_fin().await, ("refunded".into(), 1999, 1999));
    let amount: i64 =
        sqlx::query_scalar("SELECT amount_minor FROM payment_transactions WHERE kind = 'refund'")
            .fetch_one(&t.pool)
            .await
            .expect("amount");
    assert_eq!(amount, 1999);
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn lost_dispute_refunds_order(pool: PgPool) {
    // Disputes carry no metadata; the handler resolves the shop via Stripe, so drive the ledger directly.
    let t = setup(pool).await;
    t.hook(
        &event("evt_1", "payment_intent.succeeded", pi(&t, "succeeded")),
        WHSEC,
    )
    .await;
    let dispute = |n: &str, status: TxnStatus| Transition {
        stripe_intent_id: PI.into(),
        shop_id: None,
        status: None,
        txn: Some(Txn {
            kind: TxnKind::Dispute,
            status,
            amount_minor: 1999,
            currency: "USD".into(),
            stripe_object_id: format!("dp_{n}"),
            failure_code: None,
        }),
    };
    let r = ledger::apply_event(
        &t.pool,
        t.shop,
        "evt_2",
        "charge.dispute.created",
        &dispute("1", TxnStatus::Pending),
    )
    .await
    .expect("apply");
    assert_eq!(r.order_event, None);
    assert_eq!(
        t.order_fin().await.0,
        "paid",
        "open dispute changes nothing yet"
    );
    let r = ledger::apply_event(
        &t.pool,
        t.shop,
        "evt_3",
        "charge.dispute.closed",
        &dispute("1", TxnStatus::Failure),
    )
    .await
    .expect("apply");
    assert_eq!(
        r.order_event,
        Some(PaymentEvent::Refunded { amount_minor: 1999 })
    );
    assert_eq!(t.order_fin().await, ("refunded".into(), 1999, 1999));
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn unknown_intent_and_unrelated_events_are_ignored(pool: PgPool) {
    let t = setup(pool).await;
    let mut o = pi(&t, "succeeded");
    o["id"] = json!("pi_not_ours");
    let (code, body) = t
        .hook(&event("evt_1", "payment_intent.succeeded", o), WHSEC)
        .await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(body["result"]["applied"], "unknown_intent");
    // metadata naming another shop cannot reach this shop's intent (RLS)
    let other = new_id();
    add_shop(&t.pool, other, "other").await;
    let mut o = pi(&t, "succeeded");
    o["metadata"] = json!({ "shop_id": other });
    let (_, body) = t
        .hook(&event("evt_2", "payment_intent.succeeded", o), WHSEC)
        .await;
    assert_eq!(body["result"]["applied"], "unknown_intent");
    assert_eq!(t.order_fin().await.0, "pending");
    let (_, body) = t
        .hook(&event("evt_3", "charge.succeeded", object("charge")), WHSEC)
        .await;
    assert_eq!(body["result"], Value::Null);
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn config_exposes_only_publishable_key(pool: PgPool) {
    let t = setup(pool).await;
    let req = Request::get("/storefront/api/v1/payments/config")
        .body(Body::empty())
        .expect("req");
    let (code, body) = send(&t.app, req).await;
    assert_eq!(code, StatusCode::OK);
    let s = body.to_string();
    assert!(s.contains("pk_test_123"));
    assert!(
        !s.contains("sk_test") && !s.contains("whsec"),
        "secret leaked: {s}"
    ); // 🚩
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn intent_is_tenant_scoped(pool: PgPool) {
    let t = setup(pool).await;
    let (code, _) = send(&t.app, intent_req(&t, new_id())).await;
    assert_eq!(code, StatusCode::NOT_FOUND, "unknown order");
    // another shop's order is invisible through RLS
    let other = new_id();
    add_shop(&t.pool, other, "other").await;
    let theirs = new_id();
    exec(
        &t.pool,
        "INSERT INTO orders (id, shop_id, number, email, currency, subtotal_minor, total_minor) \
         VALUES ($1, $2, 1001, 'b@x.test', 'USD', 500, 500)",
        theirs,
        other,
    )
    .await;
    let (code, _) = send(&t.app, intent_req(&t, theirs)).await;
    assert_eq!(code, StatusCode::NOT_FOUND);
    let _ = t.shop;
}

/// Stripe stub: `POST /v1/payment_intents` echoes the requested amount into the fixture intent.
async fn stripe_stub() -> wiremock::MockServer {
    use wiremock::matchers::{header_exists, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/payment_intents"))
        .and(header_exists("idempotency-key"))
        .respond_with(|req: &wiremock::Request| {
            let form: std::collections::HashMap<String, String> =
                form_urlencoded::parse(&req.body).into_owned().collect();
            let mut o = object("payment_intent");
            o["id"] = json!("pi_stub");
            o["amount"] = json!(form["amount"].parse::<i64>().expect("amount"));
            o["currency"] = json!(form["currency"]);
            ResponseTemplate::new(200).set_body_json(o)
        })
        .mount(&server)
        .await;
    server
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn create_intent_charges_amount_due(pool: PgPool) {
    let stripe = stripe_stub().await;
    let t = setup_with(pool, cfg_at(&stripe.uri())).await;
    let (code, body) = send(&t.app, intent_req(&t, t.order)).await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert!(
        body["client_secret"]
            .as_str()
            .is_some_and(|s| s.contains("_secret_"))
    );
    assert_eq!(body["amount_minor"], 1999);
    assert_eq!(body["currency"], "USD");
    let reqs = stripe.received_requests().await.expect("recorded");
    let sent: std::collections::HashMap<String, String> =
        form_urlencoded::parse(&reqs[0].body).into_owned().collect();
    assert_eq!(sent["amount"], "1999");
    assert_eq!(sent["currency"], "usd");
    assert_eq!(sent["metadata[order_id]"], t.order.to_string());
    assert_eq!(sent["metadata[shop_id]"], t.shop.to_string());
    // paid orders are not payable
    t.hook(
        &event("evt_9", "payment_intent.succeeded", pi(&t, "succeeded")),
        WHSEC,
    )
    .await;
    let (code, _) = send(&t.app, intent_req(&t, t.order)).await;
    assert_eq!(code, StatusCode::CONFLICT);
    assert_eq!(
        stripe.received_requests().await.expect("rec").len(),
        1,
        "no Stripe call for a paid order"
    );
}

/// Defence in depth: an intent already authorized (or succeeded) blocks a second one even while the
/// order still reads as payable, so a shopper can never be charged twice for one order.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn authorized_intent_blocks_a_second_intent(pool: PgPool) {
    let t = setup(pool).await; // Stripe at a discard port: any call would fail with 500
    sqlx::query(
        "UPDATE payment_intents SET status = 'requires_capture' WHERE stripe_intent_id = $1",
    )
    .bind(PI)
    .execute(&t.pool)
    .await
    .expect("status");
    assert_eq!(t.order_fin().await.0, "pending");
    let (code, body) = send(&t.app, intent_req(&t, t.order)).await;
    assert_eq!(code, StatusCode::CONFLICT, "{body}");
}

/// A Stripe payment still `processing` does not lock the shopper out of the card form: Stripe replays the
/// same intent (idempotency key), it does not start a second payment.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn processing_stripe_intent_is_replayed(pool: PgPool) {
    let stripe = stripe_stub().await;
    let t = setup_with(pool, cfg_at(&stripe.uri())).await;
    sqlx::query("UPDATE payment_intents SET status = 'processing'")
        .execute(&t.pool)
        .await
        .expect("status");
    let (code, body) = send(&t.app, intent_req(&t, t.order)).await;
    assert_eq!(code, StatusCode::OK, "{body}");
}

/// Stripe re-sends the same state under a new event id (e.g. `amount_capturable_updated` after
/// `succeeded`): new money only comes from cumulative kinds, so a repeated capture is stale.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn same_state_under_new_event_id_is_stale(pool: PgPool) {
    let t = setup(pool).await;
    let (_, body) = t
        .hook(
            &event("evt_1", "payment_intent.succeeded", pi(&t, "succeeded")),
            WHSEC,
        )
        .await;
    assert_eq!(body["result"]["order_event"]["type"], "captured", "{body}");
    let (_, body) = t
        .hook(
            &event("evt_2", "payment_intent.succeeded", pi(&t, "succeeded")),
            WHSEC,
        )
        .await;
    assert_eq!(body["result"]["applied"], "stale", "{body}");
    assert_eq!(body["result"]["order_event"], Value::Null, "{body}");
    assert_eq!(t.order_fin().await, ("paid".into(), 1999, 0));
    assert_eq!(anomalies(&t).await, Vec::<i64>::new(), "no over-capture");
    // a ledger-only change (no intent status in the event) is still an update
    let mut c = object("charge");
    c["payment_intent"] = json!(PI);
    c["metadata"] = json!({ "shop_id": t.shop });
    c["amount_refunded"] = json!(500);
    let (_, body) = t
        .hook(&event("evt_3", "charge.refunded", c.clone()), WHSEC)
        .await;
    assert_eq!(body["result"]["applied"], "updated", "{body}");
    let (_, body) = t.hook(&event("evt_4", "charge.refunded", c), WHSEC).await;
    assert_eq!(body["result"]["applied"], "stale", "{body}");
    assert_eq!(body["result"]["order_event"], Value::Null, "{body}");
    assert_eq!(
        t.order_fin().await,
        ("partially_refunded".into(), 1999, 500)
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn over_capture_is_rejected_by_order(pool: PgPool) {
    let t = setup(pool).await;
    let mut o = pi(&t, "succeeded");
    o["amount_received"] = json!(5000); // > order total 1999
    let (code, body) = t
        .hook(&event("evt_1", "payment_intent.succeeded", o), WHSEC)
        .await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(body["result"]["order_outcome"], "rejected", "{body}");
    assert_eq!(t.order_fin().await, ("pending".into(), 0, 0));
}

#[test]
fn openapi_lists_storefront_paths() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("rt");
    let _guard = rt.enter();
    let pool = sqlx::postgres::PgPoolOptions::new()
        .connect_lazy("postgres://unused@localhost/x")
        .expect("lazy");
    let st = PaymentsState::new(pool, cfg()).expect("state");
    let (_, spec) = storefront_routes::<()>(st).split_for_parts();
    let paths: Vec<&String> = spec.paths.paths.keys().collect();
    assert!(
        paths.iter().any(|p| *p == "/intents") && paths.iter().any(|p| *p == "/config"),
        "{paths:?}"
    );
}

// ------------------------------------------------------------------ review: cancel ↔ Stripe

/// Stripe stub for the worker sweep: intent cancel → `canceled`, refund create → succeeded refund.
async fn sweep_stub() -> wiremock::MockServer {
    use wiremock::matchers::{method, path, path_regex};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path_regex(r"^/v1/payment_intents/[^/]+/cancel$"))
        .respond_with(|req: &wiremock::Request| {
            let id = req
                .url
                .path()
                .split('/')
                .nth(3)
                .unwrap_or_default()
                .to_owned();
            let mut o = object("payment_intent");
            o["id"] = json!(id);
            o["status"] = json!("canceled");
            ResponseTemplate::new(200).set_body_json(o)
        })
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/refunds"))
        .respond_with(ResponseTemplate::new(200).set_body_json(object("refund")))
        .mount(&server)
        .await;
    server
}

async fn cancel_order(t: &T) {
    exec(
        &t.pool,
        "INSERT INTO locations (id, shop_id, name, is_default) VALUES ($1, $2, 'Default', true) ON CONFLICT DO NOTHING",
        new_id(),
        t.shop,
    )
    .await;
    let mut tx = commercerack_db::tenant_tx(&t.pool, t.shop)
        .await
        .expect("tx");
    commercerack_order::cancel(&mut tx, t.shop, t.order, "test")
        .await
        .expect("cancel");
    tx.commit().await.expect("commit");
}

fn sent_forms(
    reqs: &[wiremock::Request],
    p: &str,
) -> Vec<std::collections::HashMap<String, String>> {
    reqs.iter()
        .filter(|r| r.url.path() == p)
        .map(|r| form_urlencoded::parse(&r.body).into_owned().collect())
        .collect()
}

/// Review B3: cancelling an order cancels its open PaymentIntent with Stripe (worker sweep), so the
/// shopper's still-mounted Payment Element can no longer take money.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn cancelled_order_cancels_open_intent(pool: PgPool) {
    let stripe = sweep_stub().await;
    let cfg = cfg_at(&stripe.uri());
    let t = setup_with(pool, cfg.clone()).await;
    let sweeper =
        commercerack_payments::sweep::Sweeper::new(t.pool.clone(), &cfg).expect("sweeper");
    assert_eq!(
        sweeper.run_once().await.expect("sweep").cancelled,
        0,
        "open order: intent kept"
    );
    cancel_order(&t).await;
    let r = sweeper.run_once().await.expect("sweep");
    assert_eq!(r.cancelled, 1);
    let reqs = stripe.received_requests().await.expect("recorded");
    assert_eq!(
        sent_forms(&reqs, &format!("/v1/payment_intents/{PI}/cancel")).len(),
        1
    );
    assert_eq!(t.intent_status().await, "canceled");
    assert_eq!(
        sweeper.run_once().await.expect("sweep").cancelled,
        0,
        "idempotent"
    );
}

/// Review B3: a capture that the order rejects (cancelled order) or ignores (already paid by another
/// intent) is money the shop must not keep: it is flagged on the order timeline and refunded via Stripe.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn capture_on_cancelled_or_paid_order_is_refunded(pool: PgPool) {
    let stripe = sweep_stub().await;
    let cfg = cfg_at(&stripe.uri());
    let t = setup_with(pool, cfg.clone()).await;
    cancel_order(&t).await;
    let (code, body) = t
        .hook(
            &event("evt_1", "payment_intent.succeeded", pi(&t, "succeeded")),
            WHSEC,
        )
        .await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(body["result"]["order_outcome"], "rejected", "{body}");
    let kinds: Vec<String> = sqlx::query_scalar(
        "SELECT kind FROM order_events WHERE order_id = $1 ORDER BY created_at, id",
    )
    .bind(t.order)
    .fetch_all(&t.pool)
    .await
    .expect("events");
    assert!(kinds.iter().any(|k| k == "refund_required"), "{kinds:?}");
    let sweeper =
        commercerack_payments::sweep::Sweeper::new(t.pool.clone(), &cfg).expect("sweeper");
    let r = sweeper.run_once().await.expect("sweep");
    assert_eq!(r.refunded, 1);
    let reqs = stripe.received_requests().await.expect("recorded");
    let refunds = sent_forms(&reqs, "/v1/refunds");
    assert_eq!(refunds.len(), 1);
    assert_eq!(refunds[0]["payment_intent"], PI);
    assert_eq!(refunds[0]["amount"], "1999");
    assert_eq!(
        sweeper.run_once().await.expect("again").refunded,
        0,
        "refund requested once"
    );

    // over-payment: a second intent succeeds after the order is already paid
    let t2 = T {
        order: new_id(),
        ..t
    };
    exec(
        &t2.pool,
        "INSERT INTO orders (id, shop_id, number, email, currency, subtotal_minor, total_minor) \
         VALUES ($1, $2, 1002, 'ada@x.test', 'USD', 1999, 1999)",
        t2.order,
        t2.shop,
    )
    .await;
    for (n, pi_id) in [(1, "pi_first"), (2, "pi_second")] {
        ledger::insert_intent(
            &t2.pool,
            &NewIntent {
                id: new_id(),
                shop_id: t2.shop,
                order_id: t2.order,
                provider: Provider::Stripe,
                stripe_intent_id: pi_id.into(),
                amount_minor: 1999,
                currency: "USD".into(),
                livemode: false,
            },
        )
        .await
        .expect("intent");
        let mut o = pi(&t2, "succeeded");
        o["id"] = json!(pi_id);
        let (_, body) = t2
            .hook(
                &event(&format!("evt_p{n}"), "payment_intent.succeeded", o),
                WHSEC,
            )
            .await;
        assert_eq!(body["result"]["applied"], "updated", "{body}");
    }
    assert_eq!(t2.order_fin().await, ("paid".into(), 1999, 0));
    assert_eq!(sweeper.run_once().await.expect("sweep").refunded, 1);
    let reqs = stripe.received_requests().await.expect("recorded");
    let refunds = sent_forms(&reqs, "/v1/refunds");
    assert_eq!(refunds.len(), 2);
    assert_eq!(refunds[1]["payment_intent"], "pi_second");

    // Review round 2 F1: Stripe reports our auto-refund back as `charge.refunded` on pi_second. That
    // money was never the order's, so the paid order stays paid (replays included) …
    let mut c = object("charge");
    c["id"] = json!("ch_second");
    c["payment_intent"] = json!("pi_second");
    c["metadata"] = json!({ "shop_id": t2.shop });
    c["amount_refunded"] = json!(1999);
    for evt in ["evt_r1", "evt_r1", "evt_r2"] {
        let (code, body) = t2
            .hook(&event(evt, "charge.refunded", c.clone()), WHSEC)
            .await;
        assert_eq!(code, StatusCode::OK, "{body}");
        assert_eq!(t2.order_fin().await, ("paid".into(), 1999, 0), "{evt}");
    }
    // … and a genuine refund of the intent that paid it is still applied.
    c["id"] = json!("ch_first");
    c["payment_intent"] = json!("pi_first");
    c["amount_refunded"] = json!(500);
    t2.hook(&event("evt_r3", "charge.refunded", c), WHSEC).await;
    assert_eq!(
        t2.order_fin().await,
        ("partially_refunded".into(), 1999, 500)
    );

    // Review round 3 R3-1: the shopper also disputes the double charge on pi_second and the shop loses.
    // None of pi_second was applied to the order, so the paid order is untouched; the loss is a ledger
    // anomaly (timeline + outbox) for an operator.
    let r = ledger::apply_event(
        &t2.pool,
        t2.shop,
        "evt_d1",
        "charge.dispute.closed",
        &dispute("pi_second", "dp_second", TxnStatus::Failure, 1499),
    )
    .await
    .expect("apply");
    assert_eq!(r.order_event, None);
    assert_eq!(
        t2.order_fin().await,
        ("partially_refunded".into(), 1999, 500),
        "lost dispute of an unapplied capture must not refund the order"
    );
    assert_eq!(anomalies(&t2).await, vec![1499]);
}

fn dispute(pi_id: &str, dp: &str, status: TxnStatus, amount_minor: i64) -> Transition {
    Transition {
        stripe_intent_id: pi_id.into(),
        shop_id: None,
        status: None,
        txn: Some(Txn {
            kind: TxnKind::Dispute,
            status,
            amount_minor,
            currency: "USD".into(),
            stripe_object_id: dp.into(),
            failure_code: None,
        }),
    }
}

/// Amounts of the order's `payment_anomaly` timeline entries, oldest first; each has an outbox event.
async fn anomalies(t: &T) -> Vec<i64> {
    let out: Vec<i64> = sqlx::query_scalar(
        "SELECT (data->>'amount_minor')::bigint FROM order_events \
         WHERE kind = 'payment_anomaly' AND order_id = $1 ORDER BY id",
    )
    .bind(t.order)
    .fetch_all(&t.pool)
    .await
    .expect("timeline");
    let events: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM outbox_events WHERE aggregate_id = $1 AND topic = 'payment.anomaly'",
    )
    .bind(t.order)
    .fetch_one(&t.pool)
    .await
    .expect("outbox");
    assert_eq!(events, i64::try_from(out.len()).expect("len"));
    out
}

/// R3-1: a dispute is charged to the order only up to what the intent put into the order (captured
/// minus refund_due, minus what earlier refunds/disputes already took back). A lost dispute of an
/// over-payment before the sweep refunds it also cancels that refund (the bank already returned it).
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn lost_dispute_only_reverses_what_the_order_took(pool: PgPool) {
    let stripe = sweep_stub().await;
    let cfg = cfg_at(&stripe.uri());
    let t = setup_with(pool, cfg.clone()).await;
    let second = |o: &T| {
        let mut p = pi(o, "succeeded");
        p["id"] = json!("pi_second");
        p
    };
    t.hook(
        &event("evt_1", "payment_intent.succeeded", pi(&t, "succeeded")),
        WHSEC,
    )
    .await;
    ledger::insert_intent(
        &t.pool,
        &NewIntent {
            id: new_id(),
            shop_id: t.shop,
            order_id: t.order,
            provider: Provider::Stripe,
            stripe_intent_id: "pi_second".into(),
            amount_minor: 1999,
            currency: "USD".into(),
            livemode: false,
        },
    )
    .await
    .expect("intent");
    t.hook(
        &event("evt_2", "payment_intent.succeeded", second(&t)),
        WHSEC,
    )
    .await;
    assert_eq!(t.order_fin().await, ("paid".into(), 1999, 0));

    // dispute of the over-payment, lost before the sweep ran: order untouched, no auto refund any more
    ledger::apply_event(
        &t.pool,
        t.shop,
        "evt_3",
        "charge.dispute.closed",
        &dispute("pi_second", "dp_2", TxnStatus::Failure, 1999),
    )
    .await
    .expect("apply");
    assert_eq!(t.order_fin().await, ("paid".into(), 1999, 0));
    assert_eq!(anomalies(&t).await, vec![1999]);
    let sweeper =
        commercerack_payments::sweep::Sweeper::new(t.pool.clone(), &cfg).expect("sweeper");
    assert_eq!(sweeper.run_once().await.expect("sweep").refunded, 0);

    // the paying intent: a legit 500 refund, then a lost dispute reported for the full 1999 — only the
    // 1499 the order still holds from it is reversed, the excess is an anomaly
    let mut c = object("charge");
    c["id"] = json!("ch_first");
    c["payment_intent"] = json!(PI);
    c["metadata"] = json!({ "shop_id": t.shop });
    c["amount_refunded"] = json!(500);
    t.hook(&event("evt_4", "charge.refunded", c), WHSEC).await;
    assert_eq!(
        t.order_fin().await,
        ("partially_refunded".into(), 1999, 500)
    );
    for evt in ["evt_5", "evt_5", "evt_6"] {
        ledger::apply_event(
            &t.pool,
            t.shop,
            evt,
            "charge.dispute.closed",
            &dispute(PI, "dp_1", TxnStatus::Failure, 1999),
        )
        .await
        .expect("apply");
        assert_eq!(
            t.order_fin().await,
            ("refunded".into(), 1999, 1999),
            "{evt}"
        );
    }
    assert_eq!(anomalies(&t).await, vec![1999, 500]);
}

// ------------------------------------------------------------------ payments gaps before live money

/// Re-price the setup order (and its intent `PI`) in `code`, total `minor` ISO minor units.
async fn set_order_money(t: &T, code: &str, minor: i64) {
    sqlx::query(
        "UPDATE orders SET currency = $2, subtotal_minor = $3, total_minor = $3 WHERE id = $1",
    )
    .bind(t.order)
    .bind(code)
    .bind(minor)
    .execute(&t.pool)
    .await
    .expect("order money");
    sqlx::query(
        "UPDATE payment_intents SET currency = $2, amount_minor = $3 WHERE stripe_intent_id = $1",
    )
    .bind(PI)
    .bind(code)
    .bind(minor)
    .execute(&t.pool)
    .await
    .expect("intent money");
}

/// Currencies whose Stripe unit differs from the ISO minor unit are refused before any Stripe call.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn unit_mismatch_currencies_are_refused_before_stripe(pool: PgPool) {
    let stripe = stripe_stub().await;
    let t = setup_with(pool, cfg_at(&stripe.uri())).await;
    for cur in ["ISK", "KWD"] {
        set_order_money(&t, cur, 5000).await;
        let (code, body) = send(&t.app, intent_req(&t, t.order)).await;
        assert_eq!(code, StatusCode::UNPROCESSABLE_ENTITY, "{cur} {body}");
    }
    assert!(
        stripe.received_requests().await.expect("rec").is_empty(),
        "refused before Stripe"
    );
}

/// A Connect event (`account` set) must never touch this platform's ledger, even with our metadata on it.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn connect_account_events_are_ignored(pool: PgPool) {
    let t = setup(pool).await;
    let mut ev: Value = serde_json::from_str(&event(
        "evt_acct",
        "payment_intent.succeeded",
        pi(&t, "succeeded"),
    ))
    .expect("json");
    ev["account"] = json!("acct_other");
    let (code, body) = t.hook(&ev.to_string(), WHSEC).await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(body["result"]["applied"], "ignored_account", "{body}");
    assert_eq!(t.order_fin().await, ("pending".into(), 0, 0));
}

fn refunded_charge(t: &T, total: i64) -> Value {
    let mut c = object("charge");
    c["payment_intent"] = json!(PI);
    c["metadata"] = json!({ "shop_id": t.shop });
    c["amount_refunded"] = json!(total);
    c
}

/// Gap 2: `charge.refunded` delivered before `payment_intent.succeeded` (Stripe does not order webhooks).
/// It used to hit a still-pending order, get rejected, and be consumed for good: the order later read
/// `paid` with the refund lost. Now it is kept on the ledger as deferred and replayed after the capture.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn refund_before_capture_is_replayed_after_capture(pool: PgPool) {
    let t = setup(pool).await;
    let (code, body) = t
        .hook(
            &event("evt_r1", "charge.refunded", refunded_charge(&t, 500)),
            WHSEC,
        )
        .await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(body["result"]["applied"], "deferred", "{body}");
    assert_eq!(body["result"]["order_event"], Value::Null, "{body}");
    assert_eq!(t.order_fin().await, ("pending".into(), 0, 0));
    // a larger running total while still uncaptured: still deferred, baseline kept
    let (_, body) = t
        .hook(
            &event("evt_r2", "charge.refunded", refunded_charge(&t, 700)),
            WHSEC,
        )
        .await;
    assert_eq!(body["result"]["applied"], "deferred", "{body}");
    let (_, body) = t
        .hook(
            &event("evt_c", "payment_intent.succeeded", pi(&t, "succeeded")),
            WHSEC,
        )
        .await;
    assert_eq!(body["result"]["order_event"]["type"], "captured", "{body}");
    assert_eq!(
        body["result"]["replayed"][0]["event"],
        json!({ "type": "refunded", "amount_minor": 700 }),
        "{body}"
    );
    assert_eq!(
        t.order_fin().await,
        ("partially_refunded".into(), 1999, 700)
    );
    // redelivery of the same total after the replay: no double refund
    let (_, body) = t
        .hook(
            &event("evt_r3", "charge.refunded", refunded_charge(&t, 700)),
            WHSEC,
        )
        .await;
    assert_eq!(body["result"]["order_event"], Value::Null, "{body}");
    // and the next increment applies normally
    t.hook(
        &event("evt_r4", "charge.refunded", refunded_charge(&t, 1999)),
        WHSEC,
    )
    .await;
    assert_eq!(t.order_fin().await, ("refunded".into(), 1999, 1999));
    let deferred: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM payment_transactions WHERE deferred_from_minor IS NOT NULL",
    )
    .fetch_one(&t.pool)
    .await
    .expect("n");
    assert_eq!(deferred, 0);
}

/// Gap 2, manual capture: authorization → refund (early) → capture.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn refund_before_manual_capture_is_replayed(pool: PgPool) {
    let t = setup(pool).await;
    let mut auth = pi(&t, "requires_capture");
    auth["capture_method"] = json!("manual");
    auth["amount_capturable"] = json!(1999);
    t.hook(
        &event("evt_a", "payment_intent.amount_capturable_updated", auth),
        WHSEC,
    )
    .await;
    assert_eq!(t.order_fin().await.0, "authorized");
    let (_, body) = t
        .hook(
            &event("evt_r", "charge.refunded", refunded_charge(&t, 1999)),
            WHSEC,
        )
        .await;
    assert_eq!(body["result"]["applied"], "deferred", "{body}");
    assert_eq!(t.order_fin().await.0, "authorized");
    let mut cap = pi(&t, "succeeded");
    cap["capture_method"] = json!("manual");
    t.hook(&event("evt_c", "payment_intent.succeeded", cap), WHSEC)
        .await;
    assert_eq!(t.order_fin().await, ("refunded".into(), 1999, 1999));
}

/// Gap 3: create_intent took any order id in the shop. Now: the signed-in customer who owns the
/// order, or (guests) whoever holds the order's cart id, the same capability as `GET /carts/{id}/order`.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn create_intent_requires_the_order_owner(pool: PgPool) {
    let stripe = stripe_stub().await;
    let t = setup_with(pool, cfg_at(&stripe.uri())).await;
    let ok = |c: StatusCode| assert_eq!(c, StatusCode::OK);
    // guest order: id alone, wrong cart, or another order's cart → 404 (existence not revealed)
    let (c, _) = send(&t.app, intent_req_as(json!({ "order_id": t.order }), None)).await;
    assert_eq!(c, StatusCode::NOT_FOUND, "order id alone");
    let (c, _) = send(
        &t.app,
        intent_req_as(
            json!({ "order_id": t.order, "cart_id": Uuid::new_v4() }),
            None,
        ),
    )
    .await;
    assert_eq!(c, StatusCode::NOT_FOUND, "wrong cart");
    // registered customer with their own cart + order
    let (alice, mallory) = (new_id(), new_id());
    for (id, email) in [(alice, "alice@x.test"), (mallory, "mallory@x.test")] {
        sqlx::query(
            "INSERT INTO customers (id, shop_id, email, password_hash) VALUES ($1, $2, $3, 'x')",
        )
        .bind(id)
        .bind(t.shop)
        .bind(email)
        .execute(&t.pool)
        .await
        .expect("customer");
    }
    let (a_cart, a_order) = (Uuid::new_v4(), new_id());
    sqlx::query("INSERT INTO carts (id, shop_id, customer_id, currency, status) VALUES ($1, $2, $3, 'USD', 'completed')")
        .bind(a_cart)
        .bind(t.shop)
        .bind(alice)
        .execute(&t.pool)
        .await
        .expect("cart");
    sqlx::query(
        "INSERT INTO orders (id, shop_id, number, cart_id, customer_id, email, currency, subtotal_minor, total_minor) \
         VALUES ($1, $2, 1002, $3, $4, 'alice@x.test', 'USD', 700, 700)",
    )
    .bind(a_order)
    .bind(t.shop)
    .bind(a_cart)
    .bind(alice)
    .execute(&t.pool)
    .await
    .expect("order");
    let tok = |who| {
        commercerack_auth::token::create_session(
            &t.pool,
            t.shop,
            commercerack_auth::token::Kind::Customer,
            who,
            1,
        )
    };
    let (a_tok, m_tok) = (tok(alice).await.expect("a"), tok(mallory).await.expect("m"));
    let body = json!({ "order_id": a_order });
    let (c, _) = send(&t.app, intent_req_as(body.clone(), None)).await;
    assert_eq!(c, StatusCode::NOT_FOUND, "anonymous");
    let (c, _) = send(&t.app, intent_req_as(body.clone(), Some(&m_tok))).await;
    assert_eq!(c, StatusCode::NOT_FOUND, "another customer");
    let with_cart = json!({ "order_id": a_order, "cart_id": a_cart });
    let (c, _) = send(&t.app, intent_req_as(with_cart.clone(), Some(&m_tok))).await;
    assert_eq!(
        c,
        StatusCode::NOT_FOUND,
        "a customer-bound cart id is no capability for others"
    );
    let (c, _) = send(&t.app, intent_req_as(with_cart, None)).await;
    assert_eq!(c, StatusCode::NOT_FOUND, "nor for anonymous callers");
    assert!(
        stripe.received_requests().await.expect("rec").is_empty(),
        "no Stripe call yet"
    );
    let (c, body) = send(&t.app, intent_req_as(body, Some(&a_tok))).await;
    ok(c);
    assert_eq!(body["amount_minor"], 700, "{body}");
    // guest with the cart capability
    let (c, body) = send(&t.app, intent_req(&t, t.order)).await;
    ok(c);
    assert_eq!(body["amount_minor"], 1999, "{body}");
}

/// Refund delivered before the capture of an intent whose order was cancelled meanwhile: the capture is not
/// the order's (refund_due), so the replayed refund settles as our auto-refund and never reaches the order.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn deferred_refund_on_cancelled_order_settles_as_auto_refund(pool: PgPool) {
    let t = setup(pool).await;
    cancel_order(&t).await;
    let (_, body) = t
        .hook(
            &event("evt_r", "charge.refunded", refunded_charge(&t, 1999)),
            WHSEC,
        )
        .await;
    assert_eq!(body["result"]["applied"], "deferred", "{body}");
    let (_, body) = t
        .hook(
            &event("evt_c", "payment_intent.succeeded", pi(&t, "succeeded")),
            WHSEC,
        )
        .await;
    assert_eq!(body["result"]["order_outcome"], "rejected", "{body}");
    assert!(
        body["result"].get("replayed").is_none(),
        "nothing reached the order: {body}"
    );
    assert_eq!(t.order_fin().await.2, 0, "order not refunded");
    let (due, auto): (i64, i64) = sqlx::query_as(
        "SELECT refund_due_minor, auto_refunded_minor FROM payment_intents WHERE stripe_intent_id = $1",
    )
    .bind(PI)
    .fetch_one(&t.pool)
    .await
    .expect("intent");
    assert_eq!((due, auto), (1999, 1999));
}

/// Wait until some session of this database waits for a lock.
async fn someone_waits(pool: &PgPool) {
    for _ in 0..200 {
        let n: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() AND wait_event_type = 'Lock'",
        )
        .fetch_one(pool)
        .await
        .expect("activity");
        if n > 0 {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("nothing waits for a lock");
}

/// A refund from the desk and the provider's webhook for the same order take the order's lock first, so one
/// waits for the other; taken the other way round, Postgres ends one of them as a deadlock.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn a_refund_and_a_webhook_of_one_order_do_not_deadlock(pool: PgPool) {
    use commercerack_payments::desk::{self, NewRefund, RefundMethod};
    let t = setup(pool).await;
    let paid = event("evt_1", "payment_intent.succeeded", pi(&t, "succeeded"));
    t.hook(&paid, WHSEC).await;

    let mut desk_tx = commercerack_db::tenant_tx(&t.pool, t.shop)
        .await
        .expect("tx");
    sqlx::query("SELECT 1 FROM orders WHERE id = $1 FOR UPDATE")
        .bind(t.order)
        .execute(&mut *desk_tx)
        .await
        .expect("the desk has the order");
    let mut c = object("charge");
    c["payment_intent"] = json!(PI);
    c["metadata"] = json!({ "shop_id": t.shop });
    c["amount_refunded"] = json!(500);
    let refunded = event("evt_2", "charge.refunded", c);
    let desk_side = async {
        someone_waits(&t.pool).await;
        let mut look = commercerack_db::tenant_tx(&t.pool, t.shop)
            .await
            .expect("tx");
        let m = desk::money_side(&mut look, t.order).await.expect("money");
        assert_eq!(
            m.refundable.original.amount_minor, 1999,
            "a look waits for nobody"
        );
        drop(look);
        let n = NewRefund {
            id: new_id(),
            method: RefundMethod::Original,
            amount_minor: 700,
            reason: String::new(),
            restock: vec![],
        };
        desk::begin(&mut desk_tx, t.shop, t.order, "ada", &n)
            .await
            .expect("the row points at the intent, which the webhook must not hold");
        desk_tx.commit().await.expect("commit");
    };
    let ((status, body), ()) = tokio::join!(t.hook(&refunded, WHSEC), desk_side);
    assert_eq!(
        (status, &body["result"]["applied"]),
        (StatusCode::OK, &json!("updated"))
    );
    assert_eq!(
        t.order_fin().await,
        ("partially_refunded".into(), 1999, 500)
    );
}

/// Two refunds that together are more than what was paid: the second one waits, then is refused.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn refunds_of_one_order_take_turns(pool: PgPool) {
    use commercerack_payments::desk::{self, NewRefund, RefundMethod};
    let t = setup(pool).await;
    let paid = event("evt_1", "payment_intent.succeeded", pi(&t, "succeeded"));
    t.hook(&paid, WHSEC).await;
    let refund = || NewRefund {
        id: new_id(),
        method: RefundMethod::Original,
        amount_minor: 1500,
        reason: String::new(),
        restock: vec![],
    };
    let mut first = commercerack_db::tenant_tx(&t.pool, t.shop)
        .await
        .expect("tx");
    desk::begin(&mut first, t.shop, t.order, "ada", &refund())
        .await
        .expect("first");
    let second = async {
        let mut tx = commercerack_db::tenant_tx(&t.pool, t.shop)
            .await
            .expect("tx");
        desk::begin(&mut tx, t.shop, t.order, "bob", &refund()).await
    };
    let (second, ()) = tokio::join!(second, async {
        someone_waits(&t.pool).await;
        first.commit().await.expect("commit");
    });
    assert!(
        matches!(second, Err(commercerack_core::Error::Conflict(_))),
        "{second:?}"
    );
}
