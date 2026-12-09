//! axum routes. Apple Pay / Google Pay need each storefront domain registered with Stripe
//! (`just payments-register-domain <domain>`); Stripe performs Apple merchant validation itself.
//!
//! | route | purpose |
//! |---|---|
//! | `GET  /healthz` | liveness |
//! | `GET  /v1/payments/config` | publishable key + currency for Stripe.js |
//! | `POST /v1/payments/intents` | `{mid, orderid}` → PaymentIntent `client_secret` |
//! | `POST /v1/payments/stripe/webhook` | signed Stripe events → `ORDERS.ORDER_PAYMENT_STATUS` |

use std::collections::HashMap;
use std::str::FromStr;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::json;
use stripe::{Client, IdempotencyKey, RequestStrategy, StripeRequest};
use stripe_core::payment_intent::{
    CreatePaymentIntent, CreatePaymentIntentAutomaticPaymentMethods,
};
use stripe_shared::{DisputeStatus, PaymentIntent, PaymentIntentCaptureMethod};
use stripe_webhook::{EventObject, Webhook};

use crate::config::Config;
use crate::status::{self, Zps};
use crate::store::{OrderRef, PaymentStore};

pub struct AppState<S> {
    pub cfg: Config,
    pub stripe: Client,
    pub store: S,
}

pub fn router<S: PaymentStore>(state: Arc<AppState<S>>) -> Router {
    Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .route("/v1/payments/config", get(config::<S>))
        .route("/v1/payments/intents", post(create_intent::<S>))
        .route("/v1/payments/stripe/webhook", post(webhook::<S>))
        .with_state(state)
}

fn err(code: StatusCode, msg: &str) -> Response {
    (code, Json(json!({ "error": msg }))).into_response()
}

async fn config<S: PaymentStore>(State(st): State<Arc<AppState<S>>>) -> Response {
    Json(json!({
        "publishable_key": st.cfg.stripe_publishable_key,
        "currency": st.cfg.payments_currency,
        "capture": st.cfg.payments_capture,
    }))
    .into_response()
}

async fn create_intent<S: PaymentStore>(
    State(st): State<Arc<AppState<S>>>,
    Json(order): Json<OrderRef>,
) -> Response {
    let quote = match st.store.quote(&order).await {
        Ok(Some(q)) => q,
        Ok(None) => return err(StatusCode::NOT_FOUND, "order not found"),
        Err(e) => {
            tracing::error!(error = %e, "quote");
            return err(StatusCode::INTERNAL_SERVER_ERROR, "store error");
        }
    };
    if quote.amount_minor <= 0 {
        return err(StatusCode::UNPROCESSABLE_ENTITY, "order total must be > 0");
    }
    // 0xx paid / 3xx returned / 4xx review / 6xx void: never charge again.
    if !status::should_apply(&quote.payment_status, Zps::WAITING_PAYMENT) {
        return err(StatusCode::CONFLICT, "order is not awaiting payment");
    }
    let Ok(currency) = stripe_types::Currency::from_str(&st.cfg.payments_currency);
    if matches!(currency, stripe_types::Currency::Unknown(_)) {
        return err(StatusCode::INTERNAL_SERVER_ERROR, "bad PAYMENTS_CURRENCY");
    }
    let capture = if st.cfg.payments_capture == "manual" {
        PaymentIntentCaptureMethod::Manual
    } else {
        PaymentIntentCaptureMethod::Automatic
    };
    let meta = HashMap::from([
        ("mid".to_owned(), order.mid.to_string()),
        ("orderid".to_owned(), order.orderid.clone()),
    ]);
    // automatic_payment_methods: dashboard-enabled methods; cards + Apple Pay + Google Pay wallets.
    let mut req = CreatePaymentIntent::new(quote.amount_minor, currency)
        .automatic_payment_methods(CreatePaymentIntentAutomaticPaymentMethods::new(true))
        .capture_method(capture)
        .metadata(meta)
        .description(format!("order {}", order.orderid));
    if let Some(email) = &quote.email {
        req = req.receipt_email(email.clone());
    }
    // Same order + amount → same key → Stripe replays the original intent instead of creating a duplicate.
    let Ok(key) = IdempotencyKey::new(format!(
        "crk-{}-{}-{}",
        order.mid, order.orderid, quote.amount_minor
    )) else {
        return err(StatusCode::BAD_REQUEST, "bad orderid");
    };
    let pi: PaymentIntent = match req
        .customize()
        .request_strategy(RequestStrategy::Idempotent(key))
        .send(&st.stripe)
        .await
    {
        Ok(pi) => pi,
        Err(e) => {
            tracing::error!(error = %e, "stripe create intent");
            return err(StatusCode::BAD_GATEWAY, "stripe error");
        }
    };
    if let Err(e) = st
        .store
        .link_intent(
            &order,
            pi.id.as_str(),
            quote.amount_minor,
            &st.cfg.payments_currency,
        )
        .await
    {
        tracing::error!(error = %e, "link intent");
        return err(StatusCode::INTERNAL_SERVER_ERROR, "store error");
    }
    Json(json!({
        "intent_id": pi.id.as_str(),
        "client_secret": pi.client_secret,
        "amount": quote.amount_minor,
        "currency": st.cfg.payments_currency,
    }))
    .into_response()
}

/// `(payment_intent id, new ZPAY code)` for events that change order payment state.
#[must_use]
pub fn event_transition(obj: &EventObject) -> Option<(String, Zps)> {
    fn pi(p: &PaymentIntent) -> (String, Zps) {
        let e = p.last_payment_error.as_deref();
        let decline = e.and_then(|e| e.decline_code.as_deref());
        (
            p.id.to_string(),
            status::from_intent(&p.status, &p.capture_method, decline, e.is_some()),
        )
    }
    use EventObject as E;
    match obj {
        E::PaymentIntentSucceeded(p)
        | E::PaymentIntentPaymentFailed(p)
        | E::PaymentIntentProcessing(p)
        | E::PaymentIntentCanceled(p)
        | E::PaymentIntentRequiresAction(p)
        | E::PaymentIntentAmountCapturableUpdated(p) => Some(pi(p)),
        E::ChargeRefunded(c) => c
            .payment_intent
            .as_ref()
            .map(|x| (x.id().to_string(), Zps::REFUNDED)),
        E::ChargeDisputeCreated(d) => d
            .payment_intent
            .as_ref()
            .map(|x| (x.id().to_string(), Zps::REVIEW)),
        E::ChargeDisputeClosed(d) if d.status == DisputeStatus::Lost => d
            .payment_intent
            .as_ref()
            .map(|x| (x.id().to_string(), Zps::RETURNED_BY_CUSTOMER)),
        _ => None,
    }
}

async fn webhook<S: PaymentStore>(
    State(st): State<Arc<AppState<S>>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Some(sig) = headers
        .get("stripe-signature")
        .and_then(|v| v.to_str().ok())
    else {
        return err(StatusCode::BAD_REQUEST, "missing Stripe-Signature");
    };
    let Ok(payload) = std::str::from_utf8(&body) else {
        return err(StatusCode::BAD_REQUEST, "payload not utf-8");
    };
    let event = match Webhook::construct_event(payload, sig, &st.cfg.stripe_webhook_secret) {
        Ok(e) => e,
        Err(e) => {
            tracing::warn!(error = %e, "webhook rejected");
            return err(StatusCode::BAD_REQUEST, "invalid signature or payload");
        }
    };
    let Some((intent_id, new)) = event_transition(&event.data.object) else {
        return Json(json!({ "result": "ignored" })).into_response();
    };
    match st
        .store
        .apply_event(event.id.as_str(), event.type_.as_str(), &intent_id, new)
        .await
    {
        Ok(applied) => {
            tracing::info!(event = %event.id.as_str(), intent = %intent_id, zps = new.code(), ?applied, "webhook");
            Json(json!({ "result": applied, "zps": new })).into_response()
        }
        // 5xx → Stripe retries with backoff for up to 3 days.
        Err(e) => {
            tracing::error!(error = %e, "apply event");
            err(StatusCode::INTERNAL_SERVER_ERROR, "store error")
        }
    }
}
