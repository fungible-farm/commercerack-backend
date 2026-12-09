//! Route-level tests: signed webhooks → ZPAY status on an in-memory store.
//! Object fixtures in tests/fixtures/objects/ were captured from stripe/stripe-mock.
//! `#[ignore]` tests need services: `just payments-test-int` (stripe-mock :12111, postgres).

#![allow(clippy::needless_pass_by_value)] // test helpers take owned fixtures
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use commercerack_payments::config::Config;
use commercerack_payments::http::{AppState, router};
use commercerack_payments::store::{MemStore, OrderRef, PaymentStore};
use commercerack_payments::stripe_client;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use stripe_webhook::Webhook;
use tower::ServiceExt;

const WHSEC: &str = "whsec_test_secret";
const PI: &str = "pi_test_1";

fn order() -> OrderRef {
    OrderRef {
        mid: 7,
        orderid: "2026-12-1001".into(),
    }
}

fn cfg() -> Config {
    Config {
        stripe_secret_key: "sk_test_123".into(),
        stripe_publishable_key: "pk_test_123".into(),
        stripe_webhook_secret: WHSEC.into(),
        stripe_api_base: Some(
            std::env::var("STRIPE_MOCK_URL").unwrap_or_else(|_| "http://127.0.0.1:12111".into()),
        ),
        ..Config::default()
    }
}

async fn app() -> (axum::Router, Arc<AppState<MemStore>>) {
    let cfg = cfg();
    let store = MemStore::default();
    store.insert_order(order(), 1999);
    store
        .link_intent(&order(), PI, 1999, "usd")
        .await
        .expect("link");
    let st = Arc::new(AppState {
        stripe: stripe_client(&cfg).expect("client"),
        cfg,
        store,
    });
    (router(st.clone()), st)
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
    o
}

fn event(id: &str, kind: &str, obj: Value) -> String {
    json!({
        "id": id, "object": "event", "api_version": "2025-01-27.acacia", "created": 1_765_000_000,
        "data": { "object": obj }, "livemode": false, "pending_webhooks": 0, "request": null, "type": kind
    })
    .to_string()
}

async fn post_webhook(app: &axum::Router, payload: &str, secret: &str) -> (StatusCode, Value) {
    let sig = Webhook::generate_test_header(payload, secret, None);
    let req = Request::post("/v1/payments/stripe/webhook")
        .header("stripe-signature", sig)
        .body(Body::from(payload.to_owned()))
        .expect("req");
    let res = app.clone().oneshot(req).await.expect("resp");
    let code = res.status();
    let body = res.into_body().collect().await.expect("body").to_bytes();
    (code, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

#[tokio::test]
async fn bad_signature_is_rejected() {
    let (app, st) = app().await;
    let p = event("evt_1", "payment_intent.succeeded", pi("succeeded"));
    let (code, _) = post_webhook(&app, &p, "whsec_wrong").await;
    assert_eq!(code, StatusCode::BAD_REQUEST);
    assert_eq!(st.store.status(&order()).as_deref(), Some(""));
}

#[tokio::test]
async fn succeeded_marks_paid_and_replay_is_duplicate() {
    let (app, st) = app().await;
    let p = event("evt_1", "payment_intent.succeeded", pi("succeeded"));
    let (code, body) = post_webhook(&app, &p, WHSEC).await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(body["result"], "updated");
    assert_eq!(st.store.status(&order()).as_deref(), Some("001"));
    let (_, body) = post_webhook(&app, &p, WHSEC).await;
    assert_eq!(body["result"], "duplicate");
}

#[tokio::test]
async fn late_processing_does_not_downgrade_paid() {
    let (app, st) = app().await;
    post_webhook(
        &app,
        &event("evt_1", "payment_intent.succeeded", pi("succeeded")),
        WHSEC,
    )
    .await;
    let (_, body) = post_webhook(
        &app,
        &event("evt_2", "payment_intent.processing", pi("processing")),
        WHSEC,
    )
    .await;
    assert_eq!(body["result"], "stale");
    assert_eq!(st.store.status(&order()).as_deref(), Some("001"));
}

#[tokio::test]
async fn decline_maps_to_2xx() {
    let (app, st) = app().await;
    let mut o = pi("requires_payment_method");
    o["last_payment_error"] = json!({"type": "card_error", "code": "card_declined", "decline_code": "insufficient_funds"});
    post_webhook(
        &app,
        &event("evt_1", "payment_intent.payment_failed", o),
        WHSEC,
    )
    .await;
    assert_eq!(st.store.status(&order()).as_deref(), Some("204"));
}

#[tokio::test]
async fn refund_and_dispute_follow_paid() {
    let (app, st) = app().await;
    post_webhook(
        &app,
        &event("evt_1", "payment_intent.succeeded", pi("succeeded")),
        WHSEC,
    )
    .await;
    let mut d = object("dispute");
    d["payment_intent"] = json!(PI);
    post_webhook(
        &app,
        &event("evt_2", "charge.dispute.created", d.clone()),
        WHSEC,
    )
    .await;
    assert_eq!(st.store.status(&order()).as_deref(), Some("400"));
    d["status"] = json!("lost");
    post_webhook(&app, &event("evt_3", "charge.dispute.closed", d), WHSEC).await;
    assert_eq!(st.store.status(&order()).as_deref(), Some("301"));
    let mut c = object("charge");
    c["payment_intent"] = json!(PI);
    let (_, body) = post_webhook(&app, &event("evt_4", "charge.refunded", c), WHSEC).await;
    assert_eq!(body["result"], "stale", "3xx is terminal");
}

#[tokio::test]
async fn unrelated_events_are_ignored() {
    let (app, _) = app().await;
    let (code, body) = post_webhook(
        &app,
        &event("evt_1", "charge.succeeded", object("charge")),
        WHSEC,
    )
    .await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(body["result"], "ignored");
}

#[tokio::test]
async fn config_exposes_only_publishable_key() {
    let (app, _) = app().await;
    let res = app
        .oneshot(
            Request::get("/v1/payments/config")
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("r");
    let body = res.into_body().collect().await.expect("b").to_bytes();
    let s = String::from_utf8_lossy(&body);
    assert!(s.contains("pk_test_123"));
    assert!(
        !s.contains("sk_test") && !s.contains("whsec"),
        "secret leaked: {s}"
    ); // 🚩
}

#[tokio::test]
async fn intent_for_unknown_order_is_404() {
    let (app, _) = app().await;
    let req = Request::post("/v1/payments/intents")
        .header("content-type", "application/json")
        .body(Body::from(r#"{"mid":7,"orderid":"nope"}"#))
        .expect("req");
    assert_eq!(
        app.oneshot(req).await.expect("r").status(),
        StatusCode::NOT_FOUND
    );
}

/// Needs stripe-mock on STRIPE_MOCK_URL (default http://127.0.0.1:12111).
#[tokio::test]
#[ignore = "needs stripe-mock"]
async fn create_intent_against_stripe_mock() {
    let (app, st) = app().await;
    let req = Request::post("/v1/payments/intents")
        .header("content-type", "application/json")
        .body(Body::from(serde_json::to_vec(&order()).expect("ser")))
        .expect("req");
    let res = app.clone().oneshot(req).await.expect("r");
    let code = res.status();
    let body: Value =
        serde_json::from_slice(&res.into_body().collect().await.expect("b").to_bytes())
            .expect("json");
    assert_eq!(code, StatusCode::OK, "{body}");
    assert!(
        body["client_secret"]
            .as_str()
            .is_some_and(|s| s.contains("_secret_"))
    );
    assert_eq!(body["amount"], 1999);
    // paid orders refuse a second charge
    post_webhook(
        &app,
        &event("evt_9", "payment_intent.succeeded", pi("succeeded")),
        WHSEC,
    )
    .await;
    assert_eq!(st.store.status(&order()).as_deref(), Some("001"));
    let req = Request::post("/v1/payments/intents")
        .header("content-type", "application/json")
        .body(Body::from(serde_json::to_vec(&order()).expect("ser")))
        .expect("req");
    assert_eq!(
        app.oneshot(req).await.expect("r").status(),
        StatusCode::CONFLICT
    );
}
