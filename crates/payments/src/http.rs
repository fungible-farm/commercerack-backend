//! axum routes + OpenAPI (utoipa-axum). Apple Pay / Google Pay need each storefront domain
//! registered with Stripe (`just payments-register-domain <domain>`).

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{FromRef, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router};
use commercerack_auth::MaybeCustomer;
use commercerack_core::{Error, new_id};
use commercerack_db::{DbResultExt, tenant_tx};
use secrecy::ExposeSecret;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use stripe::{Client, IdempotencyKey, RequestStrategy, StripeRequest};
use stripe_core::payment_intent::{
    CreatePaymentIntent, CreatePaymentIntentAutomaticPaymentMethods, RetrievePaymentIntent,
};
use stripe_shared::{PaymentIntent, PaymentIntentCaptureMethod};
use stripe_webhook::Webhook;
use utoipa::{OpenApi, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid; // concrete type: utoipa derives see through `Uuid`, not the `Id` alias

use crate::amount;
use crate::config::Config;
use crate::ledger::{self, NewIntent, Provider};
use crate::status;
use crate::{paypal, paypal_http};

pub(crate) struct Inner {
    pub(crate) pool: PgPool,
    pub(crate) cfg: Config,
    stripe: Option<Client>,
    pub(crate) paypal: Option<Arc<paypal::Client>>,
    oidc: Option<commercerack_auth::OidcBearer>,
}

/// Payments state; cheap to clone. Routers are returned with this state applied.
#[derive(Clone)]
pub struct PaymentsState(Arc<Inner>);

impl PaymentsState {
    /// # Errors
    /// Invalid client configuration.
    pub fn new(pool: PgPool, cfg: Config) -> Result<Self, Error> {
        let stripe = crate::stripe_client(&cfg)?;
        let paypal = crate::paypal_client(&cfg)?.map(Arc::new);
        Ok(Self(Arc::new(Inner {
            pool,
            cfg,
            stripe,
            paypal,
            oidc: None,
        })))
    }

    /// Accept IdP (Zitadel) access tokens as the payer's bearer, like the storefront does.
    #[must_use]
    pub fn with_oidc(self, oidc: Option<commercerack_auth::OidcBearer>) -> Self {
        let i = Arc::try_unwrap(self.0).unwrap_or_else(|a| Inner {
            pool: a.pool.clone(),
            cfg: a.cfg.clone(),
            stripe: a.stripe.clone(),
            paypal: a.paypal.clone(),
            oidc: a.oidc.clone(),
        });
        Self(Arc::new(Inner { oidc, ..i }))
    }

    /// Refunds and captures from the admin, with the same provider clients.
    #[must_use]
    pub fn status(&self) -> Vec<crate::config::ProviderStatus> {
        self.0.cfg.status()
    }

    #[must_use]
    pub fn desk(&self) -> crate::desk::Desk {
        let i = &self.0;
        crate::desk::Desk::new(i.pool.clone(), i.stripe.clone(), i.paypal.clone())
    }

    pub(crate) fn inner(&self) -> &Inner {
        &self.0
    }
}

impl FromRef<PaymentsState> for Option<commercerack_auth::OidcBearer> {
    fn from_ref(s: &PaymentsState) -> Self {
        s.0.oidc.clone()
    }
}

// `MaybeCustomer` (shop + session) extractor needs the pool.
impl FromRef<PaymentsState> for PgPool {
    fn from_ref(s: &PaymentsState) -> PgPool {
        s.0.pool.clone()
    }
}

pub(crate) type St = State<PaymentsState>;

/// Spec for the storefront routes (paths relative to the nest point). Usable without state,
/// e.g. `spec.nest("/storefront/api/v1/payments", PaymentsApi::openapi())`.
#[derive(OpenApi)]
#[openapi(
    paths(get_config, create_intent, paypal_http::create_order, paypal_http::capture_order),
    tags((name = "payments", description = "Stripe (card, Apple Pay, Google Pay) and PayPal"))
)]
pub struct PaymentsApi;

/// `GET /config`, `POST /intents`, `POST /paypal/orders`, `POST /paypal/orders/{id}/capture`. Nest at `/storefront/api/v1/payments`.
pub fn storefront_routes<S: Clone + Send + Sync + 'static>(
    state: PaymentsState,
) -> OpenApiRouter<S> {
    OpenApiRouter::with_openapi(PaymentsApi::openapi())
        .routes(routes!(get_config))
        .routes(routes!(create_intent))
        .routes(routes!(paypal_http::create_order))
        .routes(routes!(paypal_http::capture_order))
        .with_state(state)
}

/// `POST /webhooks/stripe`, `POST /webhooks/paypal`; merge at the root. Not in OpenAPI (only the
/// providers call them).
pub fn webhook_routes<S: Clone + Send + Sync + 'static>(state: PaymentsState) -> Router<S> {
    Router::new()
        .route("/webhooks/stripe", axum::routing::post(webhook))
        .route(
            "/webhooks/paypal",
            axum::routing::post(paypal_http::webhook),
        )
        .with_state(state)
}

#[derive(Serialize, ToSchema)]
pub struct ConfigBody {
    pub publishable_key: String,
    pub manual_capture: bool,
    /// Absent when the shop does not take PayPal.
    pub paypal: Option<PaypalConfigBody>,
}

#[derive(Serialize, ToSchema)]
pub struct PaypalConfigBody {
    pub client_id: String,
    /// `sandbox` or `live`: which SDK script to load.
    pub environment: &'static str,
}

/// Stripe.js / PayPal JS SDK bootstrap: public ids only. `publishable_key` is empty without Stripe.
#[utoipa::path(get, path = "/config", tag = "payments", responses((status = 200, body = ConfigBody)))]
async fn get_config(State(st): St) -> Json<ConfigBody> {
    let cfg = &st.0.cfg;
    Json(ConfigBody {
        publishable_key: cfg.stripe_publishable_key.clone(),
        manual_capture: cfg.manual_capture(),
        paypal: cfg.paypal_enabled().then(|| PaypalConfigBody {
            client_id: cfg.paypal_client_id.clone(),
            environment: if cfg.paypal_live() { "live" } else { "sandbox" },
        }),
    })
}

#[derive(Deserialize, Serialize, ToSchema)]
pub struct CreateIntentReq {
    pub order_id: Uuid,
    /// Guests: the cart the order was placed from (the cart id is the guest's capability).
    /// Signed-in customers may omit it and authenticate with `Authorization: Bearer`.
    #[serde(default)]
    pub cart_id: Option<Uuid>,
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
/// Caller: the order's signed-in customer (`Authorization: Bearer`), or a guest presenting `cart_id`.
#[utoipa::path(post, path = "/intents", tag = "payments", request_body = CreateIntentReq,
    params(("X-Shop-Domain" = Option<String>, Header, description = "shop domain; defaults to Host")),
    responses(
        (status = 200, body = CreateIntentRes),
        (status = 401, description = "invalid customer session"),
        (status = 404, description = "Stripe not configured, order not found, or caller is neither its signed-in owner nor holds its cart id"),
        (status = 409, description = "order not payable (paid, authorized, cancelled)"),
        (status = 422, description = "currency unsupported by Stripe, or amount not chargeable exactly (3-decimal currencies: multiples of 10)"),
    ))]
async fn create_intent(
    State(st): St,
    m: MaybeCustomer,
    Json(req): Json<CreateIntentReq>,
) -> Result<Json<CreateIntentRes>, Error> {
    let s = &st.0;
    let stripe = s.stripe.as_ref().ok_or(Error::NotFound)?;
    let shop = m.shop;
    let mut tx = tenant_tx(&s.pool, shop.id).await.db()?;
    // payments gap 3: only the order's owner (session) or the guest holding its cart id may pay it
    commercerack_order::authorize_payer(&mut tx, req.order_id, m.customer_id, req.cart_id).await?;
    let due = commercerack_order::amount_due(&mut tx, req.order_id)
        .await?
        .ok_or_else(|| Error::conflict("order not payable"))?;
    ledger::check_unpaid(&mut tx, req.order_id, Provider::Stripe).await?;
    drop(tx); // read-only; never hold a tx across the Stripe call
    let code = due.currency.code().to_owned(); // "USD"
    let currency = amount::stripe_currency(&code)?;
    let capture = if s.cfg.manual_capture() {
        PaymentIntentCaptureMethod::Manual
    } else {
        PaymentIntentCaptureMethod::Automatic
    };
    let meta = HashMap::from([
        ("shop_id".to_owned(), shop.id.to_string()),
        ("order_id".to_owned(), req.order_id.to_string()),
    ]);
    // automatic_payment_methods: Dashboard-enabled methods → card + Apple Pay + Google Pay wallets.
    let create = CreatePaymentIntent::new(due.amount_minor, currency)
        .automatic_payment_methods(CreatePaymentIntentAutomaticPaymentMethods::new(true))
        .capture_method(capture)
        .metadata(meta);
    // Same order + amount + currency → same key → Stripe replays the original intent (24h).
    let key = IdempotencyKey::new(format!("crk-{}-{}-{code}", req.order_id, due.amount_minor))
        .map_err(|e| Error::Internal(e.to_string()))?;
    let pi: PaymentIntent = create
        .customize()
        .request_strategy(RequestStrategy::Idempotent(key))
        .send(stripe)
        .await
        .map_err(|e| Error::Internal(format!("stripe: {e}")))?;
    let new = NewIntent {
        id: new_id(),
        shop_id: shop.id,
        order_id: req.order_id,
        provider: Provider::Stripe,
        stripe_intent_id: pi.id.to_string(),
        amount_minor: due.amount_minor,
        currency: code.clone(),
        livemode: pi.livemode,
    };
    ledger::insert_intent(&s.pool, &new).await?;
    Ok(Json(CreateIntentRes {
        id: new.id,
        stripe_intent_id: new.stripe_intent_id,
        client_secret: pi.client_secret,
        amount_minor: due.amount_minor,
        currency: code,
    }))
}

/// Event types `status::from_event` turns into ledger changes.
fn is_ledger_event(event_type: &str) -> bool {
    event_type.starts_with("payment_intent.")
        || event_type == "charge.refunded"
        || event_type.starts_with("charge.dispute.")
}

/// An authentic event the SDK cannot parse (review round 4 F2): kept verbatim in `stripe_unparsed_events`
/// (attempts counted). A type the ledger consumes → 5xx, so the provider retries for up to 3 days and the
/// payments sweep reconciles the intent meanwhile; any other type is acked (we would ignore it anyway).
pub(crate) async fn unparseable(
    pool: &sqlx::PgPool,
    payload: &str,
    error: &str,
    is_ledger_event: fn(&str) -> bool,
) -> Response {
    let raw: serde_json::Value = serde_json::from_str(payload)
        .unwrap_or_else(|_| serde_json::Value::String(payload.to_owned()));
    let field = |k: &str| raw.get(k).and_then(serde_json::Value::as_str).unwrap_or("");
    // Stripe: `type`, PayPal: `event_type`
    let (id, event_type) = (field("id"), [field("type"), field("event_type")].concat());
    let event_type = event_type.as_str();
    let id = if id.is_empty() {
        let d = commercerack_auth::token::digest(payload);
        format!(
            "sha256:{}",
            d.iter().fold(String::new(), |mut h, b| {
                let _ = std::fmt::Write::write_fmt(&mut h, format_args!("{b:02x}"));
                h
            })
        )
    } else {
        id.to_owned()
    };
    let kept = sqlx::query(
        "INSERT INTO stripe_unparsed_events (id, event_type, payload, error) VALUES ($1, $2, $3, $4) \
         ON CONFLICT (id) DO UPDATE SET attempts = stripe_unparsed_events.attempts + 1, \
         last_seen_at = now(), error = excluded.error",
    )
    .bind(&id)
    .bind(event_type)
    .bind(&raw)
    .bind(error)
    .execute(pool)
    .await;
    if let Err(e) = kept {
        tracing::error!(event = id, error = %e, "keep unparseable webhook");
        return Error::Internal("webhook store".into()).into_response();
    }
    // an unreadable type may be a ledger event: retry rather than drop
    if event_type.is_empty() || is_ledger_event(event_type) {
        tracing::error!(
            event = id,
            event_type,
            error,
            "webhook authentic but unparseable; kept, the provider retries"
        );
        return Error::Internal("unparseable ledger event".into()).into_response();
    }
    tracing::warn!(
        event = id,
        event_type,
        error,
        "webhook authentic but unparseable; kept and acked"
    );
    Json(serde_json::json!({ "result": { "applied": "unparseable" } })).into_response()
}

async fn webhook(State(st): St, headers: HeaderMap, body: Bytes) -> Response {
    let Some(stripe) = &st.0.stripe else {
        return Error::NotFound.into_response();
    };
    let bad = |m: &str| {
        (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": m })),
        )
            .into_response()
    };
    let Some(sig) = headers
        .get("stripe-signature")
        .and_then(|v| v.to_str().ok())
    else {
        return bad("missing Stripe-Signature");
    };
    let Ok(payload) = std::str::from_utf8(&body) else {
        return bad("payload not utf-8");
    };
    let event = match Webhook::construct_event(
        payload,
        sig,
        st.0.cfg.stripe_webhook_secret.expose_secret(),
    ) {
        Ok(e) => e,
        // authentic (signature + timestamp verified) but the SDK can't parse it (API-version drift)
        Err(stripe_webhook::WebhookError::BadParse(m)) => {
            return unparseable(&st.0.pool, payload, &m, is_ledger_event).await;
        }
        Err(e) => {
            tracing::warn!(error = %e, "webhook rejected");
            return bad("invalid signature or payload");
        }
    };
    // Connect events (another account's objects) carry `account`; this endpoint serves the platform account only.
    if event.account.is_some() {
        tracing::warn!(event = %event.id, "ignoring Connect event");
        return Json(serde_json::json!({ "result": { "applied": "ignored_account" } }))
            .into_response();
    }
    let Some(t) = status::from_event(&event.data.object) else {
        return Json(serde_json::json!({ "result": null })).into_response(); // ignored event type
    };
    let shop_id = match t.shop_id {
        Some(s) => Some(s),
        None => match RetrievePaymentIntent::new(t.stripe_intent_id.as_str())
            .send(stripe)
            .await
        {
            Ok(pi) => pi.metadata.get("shop_id").and_then(|s| s.parse().ok()),
            Err(e) => {
                tracing::error!(error = %e, "stripe retrieve intent");
                return Error::Internal("stripe".into()).into_response(); // 5xx → Stripe retries
            }
        },
    };
    let Some(shop_id) = shop_id else {
        return Json(serde_json::json!({ "result": { "applied": "unknown_intent" } }))
            .into_response();
    };
    match ledger::apply_event(
        &st.0.pool,
        shop_id,
        event.id.as_str(),
        event.type_.as_str(),
        &t,
    )
    .await
    {
        Ok(r) => {
            tracing::info!(event = event.id.as_str(), intent = %t.stripe_intent_id, ?r, "webhook");
            Json(serde_json::json!({ "result": r })).into_response()
        }
        Err(e) => e.into_response(), // 5xx → Stripe retries with backoff for up to 3 days
    }
}

#[cfg(test)]
mod tests {
    use super::is_ledger_event;

    /// Review round 4 F2: exactly the types `status::from_event` consumes are retried when unparseable.
    #[test]
    fn ledger_event_types() {
        for t in [
            "payment_intent.succeeded",
            "payment_intent.amount_capturable_updated",
            "charge.refunded",
            "charge.dispute.created",
            "charge.dispute.closed",
        ] {
            assert!(is_ledger_event(t), "{t}");
        }
        for t in [
            "customer.created",
            "charge.succeeded",
            "charge.refund.updated",
            "payment_method.attached",
            "",
        ] {
            assert!(!is_ledger_event(t), "{t}");
        }
    }
}
