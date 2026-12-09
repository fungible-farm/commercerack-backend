//! axum routes + OpenAPI (utoipa-axum). Apple Pay / Google Pay need each storefront domain
//! registered with Stripe (`just payments-register-domain <domain>`).

use std::collections::HashMap;
use std::str::FromStr;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use stripe::{Client, IdempotencyKey, RequestStrategy, StripeRequest};
use stripe_core::payment_intent::{
    CreatePaymentIntent, CreatePaymentIntentAutomaticPaymentMethods,
};
use stripe_shared::{PaymentIntent, PaymentIntentCaptureMethod};
use stripe_webhook::Webhook;
use utoipa::{OpenApi, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use crate::config::Config;
use crate::status::{self, IntentStatus};
use crate::store::{Applied, NewIntent, OrderAmounts, PaymentStore};

/// Shared state. Ports are trait objects so handlers stay non-generic (utoipa `routes!`).
pub struct Payments {
    pub cfg: Config,
    pub stripe: Client,
    pub store: Arc<dyn PaymentStore>,
    pub orders: Arc<dyn OrderAmounts>,
}

type St = State<Arc<Payments>>;

#[derive(OpenApi)]
#[openapi(info(title = "commercerack payments"), tags((name = "payments")))]
pub struct PaymentsApi;

/// `GET /config`, `POST /intents`; mount at `/storefront/api/v1/payments`.
pub fn storefront_routes(state: Arc<Payments>) -> OpenApiRouter {
    OpenApiRouter::with_openapi(PaymentsApi::openapi())
        .routes(routes!(get_config))
        .routes(routes!(create_intent))
        .with_state(state)
}

/// `POST /webhooks/stripe`; mount at the root. Not in OpenAPI (Stripe-only caller).
pub fn webhook_routes(state: Arc<Payments>) -> Router {
    Router::new()
        .route("/webhooks/stripe", axum::routing::post(webhook))
        .with_state(state)
}

#[derive(Serialize, ToSchema)]
pub struct ErrorBody {
    pub error: String,
}

fn err(code: StatusCode, msg: &str) -> Response {
    (
        code,
        Json(ErrorBody {
            error: msg.to_owned(),
        }),
    )
        .into_response()
}

#[derive(Serialize, ToSchema)]
pub struct ConfigBody {
    pub publishable_key: String,
    pub manual_capture: bool,
}

/// Stripe.js bootstrap: publishable key only.
#[utoipa::path(get, path = "/config", tag = "payments", responses((status = 200, body = ConfigBody)))]
async fn get_config(State(st): St) -> Json<ConfigBody> {
    Json(ConfigBody {
        publishable_key: st.cfg.stripe_publishable_key.clone(),
        manual_capture: st.cfg.manual_capture(),
    })
}

#[derive(Deserialize, Serialize, ToSchema)]
pub struct CreateIntentReq {
    /// ⚠️ temporary: becomes the `commercerack_auth::Shop` extractor (host / X-Shop-Domain).
    pub shop_id: Uuid,
    pub order_id: Uuid,
}

#[derive(Serialize, ToSchema)]
pub struct CreateIntentRes {
    pub id: Uuid,
    pub stripe_intent_id: String,
    pub client_secret: Option<String>,
    pub amount_minor: i64,
    pub currency: String,
}

/// Create (or replay) the PaymentIntent for an order. Amount comes from the order, never the client.
#[utoipa::path(post, path = "/intents", tag = "payments", request_body = CreateIntentReq, responses(
    (status = 200, body = CreateIntentRes),
    (status = 404, body = ErrorBody, description = "order not found"),
    (status = 409, body = ErrorBody, description = "order already paid or authorized"),
    (status = 422, body = ErrorBody, description = "nothing due or unsupported currency"),
    (status = 502, body = ErrorBody, description = "Stripe error"),
))]
async fn create_intent(State(st): St, Json(req): Json<CreateIntentReq>) -> Response {
    let due = match st.orders.amount_due(req.shop_id, req.order_id).await {
        Ok(Some(d)) => d,
        Ok(None) => return err(StatusCode::NOT_FOUND, "order not found"),
        Err(e) => return internal(&e),
    };
    if due.amount_minor <= 0 {
        return err(StatusCode::UNPROCESSABLE_ENTITY, "nothing due");
    }
    match st.store.order_intents(req.shop_id, req.order_id).await {
        Ok(v)
            if v.iter()
                .any(|s| matches!(s, IntentStatus::Succeeded | IntentStatus::RequiresCapture)) =>
        {
            return err(StatusCode::CONFLICT, "order already paid or authorized");
        }
        Ok(_) => {}
        Err(e) => return internal(&e),
    }
    let Ok(currency) = stripe_types::Currency::from_str(&due.currency.to_ascii_lowercase());
    if matches!(currency, stripe_types::Currency::Unknown(_)) {
        return err(StatusCode::UNPROCESSABLE_ENTITY, "unsupported currency");
    }
    let capture = if st.cfg.manual_capture() {
        PaymentIntentCaptureMethod::Manual
    } else {
        PaymentIntentCaptureMethod::Automatic
    };
    let meta = HashMap::from([
        ("shop_id".to_owned(), req.shop_id.to_string()),
        ("order_id".to_owned(), req.order_id.to_string()),
    ]);
    // automatic_payment_methods: Dashboard-enabled methods → card + Apple Pay + Google Pay wallets.
    let create = CreatePaymentIntent::new(due.amount_minor, currency)
        .automatic_payment_methods(CreatePaymentIntentAutomaticPaymentMethods::new(true))
        .capture_method(capture)
        .metadata(meta);
    // Same order + amount + currency → same key → Stripe replays the original intent (24h).
    let key = format!("crk-{}-{}-{}", req.order_id, due.amount_minor, due.currency);
    let Ok(key) = IdempotencyKey::new(key) else {
        return err(StatusCode::INTERNAL_SERVER_ERROR, "idempotency key");
    };
    let pi: PaymentIntent = match create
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
    let id = Uuid::now_v7();
    let new = NewIntent {
        id,
        shop_id: req.shop_id,
        order_id: req.order_id,
        stripe_intent_id: pi.id.to_string(),
        amount_minor: due.amount_minor,
        currency: due.currency.clone(),
        livemode: pi.livemode,
    };
    if let Err(e) = st.store.insert_intent(new).await {
        return internal(&e);
    }
    Json(CreateIntentRes {
        id,
        stripe_intent_id: pi.id.to_string(),
        client_secret: pi.client_secret,
        amount_minor: due.amount_minor,
        currency: due.currency,
    })
    .into_response()
}

fn internal(e: &dyn std::error::Error) -> Response {
    tracing::error!(error = %e, "store");
    err(StatusCode::INTERNAL_SERVER_ERROR, "store error")
}

#[derive(Serialize)]
struct WebhookRes {
    result: Option<Applied>,
}

async fn webhook(State(st): St, headers: HeaderMap, body: Bytes) -> Response {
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
    let Some(t) = status::from_event(&event.data.object) else {
        return Json(WebhookRes { result: None }).into_response(); // ignored event type
    };
    match st
        .store
        .apply(event.id.as_str(), event.type_.as_str(), &t)
        .await
    {
        Ok(applied) => {
            tracing::info!(event = event.id.as_str(), intent = %t.stripe_intent_id, ?applied, "webhook");
            Json(WebhookRes {
                result: Some(applied),
            })
            .into_response()
        }
        Err(e) => internal(&e), // 5xx → Stripe retries with backoff for up to 3 days
    }
}
