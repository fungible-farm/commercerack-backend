//! PayPal routes: the storefront's `createOrder` / `onApprove` calls and the webhook.
//! Money moves only in `capture_order`, on the server, after the order was checked again.

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use commercerack_auth::MaybeCustomer;
use commercerack_core::{Error, new_id};
use commercerack_db::{DbResultExt, tenant_tx};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::http::{CreateIntentReq, St, unparseable};
use crate::ledger::{self, EventResult, NewIntent, Provider};
use crate::paypal::{self, Amount, ApiError, Capture, NewOrder, Refund, Signature};
use crate::status::{IntentStatus, Transition};

#[derive(Serialize, ToSchema)]
pub struct PaypalOrderRes {
    /// PayPal order id: what the JS SDK's `createOrder` resolves to.
    pub paypal_order_id: String,
    pub amount_minor: i64,
    pub currency: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PaypalCaptureStatus {
    /// Money taken; the order is paid.
    Succeeded,
    /// PayPal is still deciding (e.g. a review); a webhook settles it.
    Processing,
    /// Nothing taken: the buyer can pick another way to pay.
    Declined,
}

#[derive(Serialize, ToSchema)]
pub struct PaypalCaptureRes {
    pub status: PaypalCaptureStatus,
    /// PayPal's reason for a decline, e.g. `INSTRUMENT_DECLINED`.
    pub code: Option<String>,
}

/// Create the PayPal order for an order. Amount comes from the order, never the client.
/// Caller: the order's signed-in customer (`Authorization: Bearer`), or a guest presenting `cart_id`.
#[utoipa::path(post, path = "/paypal/orders", tag = "payments", request_body = CreateIntentReq,
    params(("X-Shop-Domain" = Option<String>, Header, description = "shop domain; defaults to Host")),
    responses(
        (status = 200, body = PaypalOrderRes),
        (status = 401, description = "invalid customer session"),
        (status = 404, description = "PayPal not configured, order not found, or caller may not pay it"),
        (status = 409, description = "order not payable (paid, authorized, being paid, cancelled)"),
        (status = 422, description = "currency unsupported by PayPal"),
    ))]
pub(crate) async fn create_order(
    State(st): St,
    m: MaybeCustomer,
    Json(req): Json<CreateIntentReq>,
) -> Result<Json<PaypalOrderRes>, Error> {
    let s = st.inner();
    let pp = s.paypal.as_ref().ok_or(Error::NotFound)?;
    let shop = m.shop;
    let mut tx = tenant_tx(&s.pool, shop.id).await.db()?;
    commercerack_order::authorize_payer(&mut tx, req.order_id, m.customer_id, req.cart_id).await?;
    let due = commercerack_order::amount_due(&mut tx, req.order_id)
        .await?
        .ok_or_else(|| Error::conflict("order not payable"))?;
    ledger::check_unpaid(&mut tx, req.order_id, Provider::Paypal).await?;
    let shop_name: String = sqlx::query_scalar("SELECT name FROM shops WHERE id = $1")
        .bind(shop.id)
        .fetch_one(&mut *tx)
        .await
        .db()?;
    drop(tx); // read-only; never hold a tx across a PayPal call
    let code = due.currency.code().to_owned();
    let po = pp
        .create_order(&NewOrder {
            shop_id: shop.id,
            shop_name: &shop_name,
            order_id: req.order_id,
            amount: Amount {
                value: paypal::to_value(due.amount_minor, &code)?,
                currency_code: code.clone(),
            },
        })
        .await?;
    ledger::insert_intent(
        &s.pool,
        &NewIntent {
            id: new_id(),
            shop_id: shop.id,
            order_id: req.order_id,
            provider: Provider::Paypal,
            stripe_intent_id: po.id.clone(),
            amount_minor: due.amount_minor,
            currency: code.clone(),
            livemode: s.cfg.paypal_live(),
        },
    )
    .await?;
    Ok(Json(PaypalOrderRes {
        paypal_order_id: po.id,
        amount_minor: due.amount_minor,
        currency: code,
    }))
}

/// Take the money for a PayPal order the buyer approved. The order is checked again first: a paid,
/// cancelled or re-priced order is refused before any money moves. Safe to repeat.
#[utoipa::path(post, path = "/paypal/orders/{paypal_order_id}/capture", tag = "payments",
    request_body = CreateIntentReq,
    params(
        ("paypal_order_id" = String, Path, description = "id from `POST /paypal/orders`"),
        ("X-Shop-Domain" = Option<String>, Header, description = "shop domain; defaults to Host"),
    ),
    responses(
        (status = 200, body = PaypalCaptureRes),
        (status = 401, description = "invalid customer session"),
        (status = 404, description = "unknown PayPal order for this order, or caller may not pay it"),
        (status = 409, description = "order no longer payable, or its total changed"),
    ))]
pub(crate) async fn capture_order(
    State(st): St,
    Path(paypal_order_id): Path<String>,
    m: MaybeCustomer,
    Json(req): Json<CreateIntentReq>,
) -> Result<Json<PaypalCaptureRes>, Error> {
    let done = |status, code| Ok(Json(PaypalCaptureRes { status, code }));
    let s = st.inner();
    let pp = s.paypal.as_ref().ok_or(Error::NotFound)?;
    let shop = m.shop;
    let mut tx = tenant_tx(&s.pool, shop.id).await.db()?;
    commercerack_order::authorize_payer(&mut tx, req.order_id, m.customer_id, req.cart_id).await?;
    let intent: Option<(i64, String, IntentStatus)> = sqlx::query_as(
        "SELECT amount_minor, currency::text, status FROM payment_intents \
         WHERE stripe_intent_id = $1 AND order_id = $2 AND provider = 'paypal'",
    )
    .bind(&paypal_order_id)
    .bind(req.order_id)
    .fetch_optional(&mut *tx)
    .await
    .db()?;
    let (amount, currency, status) = intent.ok_or(Error::NotFound)?;
    match status {
        IntentStatus::Succeeded => return done(PaypalCaptureStatus::Succeeded, None),
        IntentStatus::Processing => return done(PaypalCaptureStatus::Processing, None),
        _ => {}
    }
    let due = commercerack_order::amount_due(&mut tx, req.order_id)
        .await?
        .ok_or_else(|| Error::conflict("order not payable"))?;
    ledger::check_unpaid(&mut tx, req.order_id, Provider::Paypal).await?;
    drop(tx);
    if (due.amount_minor, due.currency.code()) != (amount, currency.as_str()) {
        return Err(Error::conflict(
            "order total changed; start the payment again",
        ));
    }
    let po = match pp.capture_order(&paypal_order_id).await {
        Ok(o) => o,
        // 422: PayPal understood and refused (declined funding source, not approved, expired)
        Err(ApiError::Status { status: 422, issue }) => {
            tracing::info!(
                paypal_order = paypal_order_id,
                issue,
                "paypal capture refused"
            );
            return done(PaypalCaptureStatus::Declined, Some(issue));
        }
        Err(e) => return Err(e.into()), // may have gone through: the webhook / sweep settles it
    };
    let cap = po
        .capture()
        .ok_or_else(|| Error::Internal(format!("paypal order {}: no capture", po.status)))?;
    let t = paypal::from_capture(&po.id, &cap)?
        .ok_or_else(|| Error::Internal(format!("paypal capture status {}", cap.status)))?;
    apply_capture(&s.pool, shop.id, &cap, &t).await?;
    match t.status {
        Some(IntentStatus::Succeeded) => done(PaypalCaptureStatus::Succeeded, None),
        Some(IntentStatus::Processing) => done(PaypalCaptureStatus::Processing, None),
        _ => done(
            PaypalCaptureStatus::Declined,
            t.txn.and_then(|x| x.failure_code),
        ),
    }
}

/// Ledger a capture learned by asking PayPal (not by webhook). De-duplicated per capture and status; the
/// webhook for the same capture then finds the row unchanged.
pub(crate) async fn apply_capture(
    pool: &sqlx::PgPool,
    shop: Uuid,
    cap: &Capture,
    t: &Transition,
) -> Result<EventResult, Error> {
    let id = format!("paypal:{}:{}", cap.id, cap.status);
    ledger::apply_event(pool, shop, &id, "paypal.capture", t).await
}

#[derive(Deserialize)]
struct Event<'a> {
    id: String,
    #[serde(rename = "event_type")]
    kind: String,
    #[serde(borrow)]
    resource: &'a RawValue,
}

/// Event types that move money.
fn is_ledger_event(event_type: &str) -> bool {
    matches!(
        event_type,
        "PAYMENT.CAPTURE.COMPLETED"
            | "PAYMENT.CAPTURE.PENDING"
            | "PAYMENT.CAPTURE.DECLINED"
            | "PAYMENT.CAPTURE.DENIED"
            | "PAYMENT.CAPTURE.REFUNDED"
            | "PAYMENT.CAPTURE.REVERSED"
    )
}

/// Why an authentic event could not be turned into a ledger change.
enum Unusable {
    Parse(String),
    Upstream(ApiError),
}

/// `None`: the capture belongs to no PayPal order (not made by this checkout).
async fn transition(pp: &paypal::Client, ev: &Event<'_>) -> Result<Option<Transition>, Unusable> {
    let parse = |e: &dyn std::fmt::Display| Unusable::Parse(e.to_string());
    let raw = ev.resource.get();
    if !matches!(
        ev.kind.as_str(),
        "PAYMENT.CAPTURE.REFUNDED" | "PAYMENT.CAPTURE.REVERSED"
    ) {
        let c: Capture = serde_json::from_str(raw).map_err(|e| parse(&e))?;
        let Some(order) = c.order_id() else {
            return Ok(None);
        };
        return paypal::from_capture(order, &c).map_err(|e| parse(&e));
    }
    let r: Refund = serde_json::from_str(raw).map_err(|e| parse(&e))?;
    let id = r
        .capture_id()
        .ok_or_else(|| parse(&"refund without its capture"))?;
    // the refund names only its capture; the capture knows the shop and the PayPal order
    let c = pp.capture(id).await.map_err(Unusable::Upstream)?;
    let reversed = ev.kind == "PAYMENT.CAPTURE.REVERSED";
    paypal::from_refund(&c, &r, reversed).map_err(|e| parse(&e))
}

/// `POST /webhooks/paypal`. PayPal retries any non-2xx up to 25 times over 3 days.
pub(crate) async fn webhook(State(st): St, headers: HeaderMap, body: Bytes) -> Response {
    let s = st.inner();
    let Some(pp) = &s.paypal else {
        return Error::NotFound.into_response();
    };
    let bad = |m: &str| {
        (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": m })),
        )
            .into_response()
    };
    let h = |k: &str| headers.get(k).and_then(|v| v.to_str().ok());
    let (Some(id), Some(time), Some(sig), Some(cert), Some(algo)) = (
        h("paypal-transmission-id"),
        h("paypal-transmission-time"),
        h("paypal-transmission-sig"),
        h("paypal-cert-url"),
        h("paypal-auth-algo"),
    ) else {
        return bad("missing PayPal signature headers");
    };
    let Ok(payload) = std::str::from_utf8(&body) else {
        return bad("payload not utf-8");
    };
    let Ok(raw) = serde_json::from_str::<&RawValue>(payload) else {
        return bad("payload not JSON");
    };
    let sig = Signature {
        transmission_id: id,
        transmission_time: time,
        transmission_sig: sig,
        cert_url: cert,
        auth_algo: algo,
    };
    match pp.verify(&s.cfg.paypal_webhook_id, &sig, raw).await {
        Ok(true) => {}
        // a malformed signature is PayPal's 400, not an outage: refuse it like a wrong one
        Ok(false)
        | Err(ApiError::Status {
            status: 400 | 422, ..
        }) => {
            tracing::warn!("paypal webhook rejected");
            return bad("invalid signature or payload");
        }
        Err(e) => {
            tracing::error!(error = %e, "paypal verify webhook");
            return Error::Internal("paypal".into()).into_response(); // 5xx → PayPal retries
        }
    }
    let ev: Event<'_> = match serde_json::from_str(payload) {
        Ok(e) => e,
        Err(e) => return unparseable(&s.pool, payload, &e.to_string(), is_ledger_event).await,
    };
    if !is_ledger_event(&ev.kind) {
        return Json(serde_json::json!({ "result": null })).into_response();
    }
    let t = match transition(pp, &ev).await {
        Ok(t) => t,
        Err(Unusable::Parse(e)) => {
            return unparseable(&s.pool, payload, &e, is_ledger_event).await;
        }
        Err(Unusable::Upstream(e)) => {
            tracing::error!(event = ev.id, error = %e, "paypal look up capture");
            return Error::Internal("paypal".into()).into_response();
        }
    };
    let Some((t, shop_id)) = t.and_then(|t| t.shop_id.map(|s| (t, s))) else {
        return Json(serde_json::json!({ "result": { "applied": "unknown_intent" } }))
            .into_response();
    };
    match ledger::apply_event(&s.pool, shop_id, &ev.id, &ev.kind, &t).await {
        Ok(r) => {
            tracing::info!(event = ev.id, paypal_order = %t.stripe_intent_id, ?r, "paypal webhook");
            Json(serde_json::json!({ "result": r })).into_response()
        }
        Err(e) => e.into_response(),
    }
}
