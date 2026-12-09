//! Route-level tests: signed webhooks → intent status + ledger on the in-memory store.
//! Object fixtures in tests/fixtures/objects/ were captured from stripe/stripe-mock.
//! `#[ignore]` tests need services: `just payments-test-int` (stripe-mock :12111, postgres).

#![allow(clippy::needless_pass_by_value)] // test helpers take owned fixtures

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use commercerack_payments::config::Config;
use commercerack_payments::status::{IntentStatus, TxnKind, TxnStatus};
use commercerack_payments::store::{AmountDue, MemStore, NewIntent, PaymentStore};
use commercerack_payments::{Payments, storefront_routes, stripe_client, webhook_routes};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use stripe_webhook::Webhook;
use tower::ServiceExt;
use uuid::Uuid;

const WHSEC: &str = "whsec_test_secret";
const PI: &str = "pi_test_1";

struct T {
    app: Router,
    store: Arc<MemStore>,
    shop: Uuid,
    order: Uuid,
}

fn cfg() -> Config {
    Config {
        stripe_secret_key: "sk_test_123".into(),
        stripe_publishable_key: "pk_test_123".into(),
        stripe_webhook_secret: WHSEC.into(),
        stripe_api_base: Some(
            std::env::var("STRIPE_MOCK_URL").unwrap_or_else(|_| "http://127.0.0.1:12111".into()),
        ),
        payments_capture: None,
    }
}

fn state(store: &Arc<MemStore>) -> Arc<Payments> {
    let cfg = cfg();
    Arc::new(Payments {
        stripe: stripe_client(&cfg).expect("client"),
        cfg,
        store: store.clone(),
        orders: store.clone(),
    })
}

async fn setup() -> T {
    let (shop, order) = (Uuid::now_v7(), Uuid::now_v7());
    let store = Arc::new(MemStore::default());
    store.set_due(
        shop,
        order,
        AmountDue {
            amount_minor: 1999,
            currency: "USD".into(),
        },
    );
    let intent = NewIntent {
        id: Uuid::now_v7(),
        shop_id: shop,
        order_id: order,
        stripe_intent_id: PI.into(),
        amount_minor: 1999,
        currency: "USD".into(),
        livemode: false,
    };
    store.insert_intent(intent).await.expect("insert");
    let st = state(&store);
    let (api, _spec) = storefront_routes(st.clone()).split_for_parts();
    let app = Router::new()
        .nest("/storefront/api/v1/payments", api)
        .merge(webhook_routes(st));
    T {
        app,
        store,
        shop,
        order,
    }
}

fn object(name: &str) -> Value {
    let p = format!(
        "{}/tests/fixtures/objects/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    serde_json::from_str(&std::fs::read_to_string(p).expect("fixture")).expect("json")
}

fn pi(status: &str) -> Value {
    let mut o = object("payment_intent");
    o["id"] = json!(PI);
    o["status"] = json!(status);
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

async fn hook(app: &Router, payload: &str, secret: &str) -> (StatusCode, Value) {
    let sig = Webhook::generate_test_header(payload, secret, None);
    let req = Request::post("/webhooks/stripe")
        .header("stripe-signature", sig)
        .body(Body::from(payload.to_owned()));
    send(app, req.expect("req")).await
}

fn intent_req(shop: Uuid, order: Uuid) -> Request<Body> {
    Request::post("/storefront/api/v1/payments/intents")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"shop_id": shop, "order_id": order}).to_string(),
        ))
        .expect("req")
}

#[tokio::test]
async fn bad_signature_is_rejected() {
    let t = setup().await;
    let (code, _) = hook(
        &t.app,
        &event("evt_1", "payment_intent.succeeded", pi("succeeded")),
        "whsec_wrong",
    )
    .await;
    assert_eq!(code, StatusCode::BAD_REQUEST);
    assert_eq!(
        t.store.intent_status(PI),
        Some(IntentStatus::RequiresPaymentMethod)
    );
}

#[tokio::test]
async fn succeeded_records_sale_and_replay_is_duplicate() {
    let t = setup().await;
    let p = event("evt_1", "payment_intent.succeeded", pi("succeeded"));
    let (code, body) = hook(&t.app, &p, WHSEC).await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(body["result"], "updated");
    assert_eq!(t.store.intent_status(PI), Some(IntentStatus::Succeeded));
    let txns = t.store.txns();
    assert_eq!(txns.len(), 1);
    assert_eq!(
        (txns[0].kind, txns[0].status, txns[0].amount_minor),
        (TxnKind::Sale, TxnStatus::Success, 1999)
    );
    assert_eq!(txns[0].currency, "USD");
    let (_, body) = hook(&t.app, &p, WHSEC).await;
    assert_eq!(body["result"], "duplicate");
}

#[tokio::test]
async fn late_processing_does_not_leave_succeeded() {
    let t = setup().await;
    hook(
        &t.app,
        &event("evt_1", "payment_intent.succeeded", pi("succeeded")),
        WHSEC,
    )
    .await;
    let (_, body) = hook(
        &t.app,
        &event("evt_2", "payment_intent.processing", pi("processing")),
        WHSEC,
    )
    .await;
    assert_eq!(body["result"], "stale");
    assert_eq!(t.store.intent_status(PI), Some(IntentStatus::Succeeded));
}

#[tokio::test]
async fn decline_records_failure_with_code() {
    let t = setup().await;
    let mut o = pi("requires_payment_method");
    o["last_payment_error"] = json!({"type": "card_error", "code": "card_declined", "decline_code": "insufficient_funds"});
    hook(
        &t.app,
        &event("evt_1", "payment_intent.payment_failed", o),
        WHSEC,
    )
    .await;
    let txns = t.store.txns();
    assert_eq!(txns.len(), 1);
    assert_eq!(txns[0].status, TxnStatus::Failure);
    assert_eq!(txns[0].failure_code.as_deref(), Some("insufficient_funds"));
}

#[tokio::test]
async fn refund_and_dispute_are_ledgered_after_success() {
    let t = setup().await;
    hook(
        &t.app,
        &event("evt_1", "payment_intent.succeeded", pi("succeeded")),
        WHSEC,
    )
    .await;
    let mut c = object("charge");
    c["payment_intent"] = json!(PI);
    c["amount_refunded"] = json!(500);
    hook(&t.app, &event("evt_2", "charge.refunded", c.clone()), WHSEC).await;
    c["amount_refunded"] = json!(1999); // cumulative: same row updated
    hook(&t.app, &event("evt_3", "charge.refunded", c), WHSEC).await;
    let mut d = object("dispute");
    d["payment_intent"] = json!(PI);
    hook(
        &t.app,
        &event("evt_4", "charge.dispute.created", d.clone()),
        WHSEC,
    )
    .await;
    d["status"] = json!("lost");
    hook(&t.app, &event("evt_5", "charge.dispute.closed", d), WHSEC).await;
    let txns = t.store.txns();
    let refund = txns
        .iter()
        .find(|x| x.kind == TxnKind::Refund)
        .expect("refund");
    assert_eq!(refund.amount_minor, 1999);
    let dispute = txns
        .iter()
        .find(|x| x.kind == TxnKind::Dispute)
        .expect("dispute");
    assert_eq!(dispute.status, TxnStatus::Failure);
    assert_eq!(txns.len(), 3, "sale + refund + dispute");
}

#[tokio::test]
async fn unrelated_events_are_ignored() {
    let t = setup().await;
    let (code, body) = hook(
        &t.app,
        &event("evt_1", "charge.succeeded", object("charge")),
        WHSEC,
    )
    .await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(body["result"], Value::Null);
}

#[tokio::test]
async fn config_exposes_only_publishable_key() {
    let t = setup().await;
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

#[tokio::test]
async fn intent_for_unknown_order_is_404() {
    let t = setup().await;
    let (code, _) = send(&t.app, intent_req(t.shop, Uuid::now_v7())).await;
    assert_eq!(code, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn openapi_lists_storefront_paths() {
    let t = setup().await;
    let (_, spec) = storefront_routes(state(&t.store)).split_for_parts();
    let paths: Vec<&String> = spec.paths.paths.keys().collect();
    assert!(
        paths.iter().any(|p| *p == "/intents") && paths.iter().any(|p| *p == "/config"),
        "{paths:?}"
    );
}

/// Needs stripe-mock on STRIPE_MOCK_URL (default http://127.0.0.1:12111).
#[tokio::test]
#[ignore = "needs stripe-mock"]
async fn create_intent_against_stripe_mock() {
    let t = setup().await;
    let (code, body) = send(&t.app, intent_req(t.shop, t.order)).await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert!(
        body["client_secret"]
            .as_str()
            .is_some_and(|s| s.contains("_secret_"))
    );
    assert_eq!(body["amount_minor"], 1999);
    assert_eq!(body["currency"], "USD");
    // paid orders refuse a second charge
    hook(
        &t.app,
        &event("evt_9", "payment_intent.succeeded", pi("succeeded")),
        WHSEC,
    )
    .await;
    let (code, _) = send(&t.app, intent_req(t.shop, t.order)).await;
    assert_eq!(code, StatusCode::CONFLICT);
}
