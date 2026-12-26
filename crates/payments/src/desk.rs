//! Money staff move from an order's page: refunds and captures.
//!
//! A refund is three steps, so that pressing the button twice, a lost answer or a crash never pays twice:
//! 1. [`begin`]: in the caller's tx, with the order locked, check what is left to refund and insert a
//!    `pending` row under the id the caller chose; a known id changes nothing;
//! 2. ask the provider with an idempotency key made from that id, outside any tx;
//! 3. pass the money to the order with `ledger::apply_event` (the provider's webhook for the same refund
//!    then finds nothing new), mark the row, and put returned items back into stock.
//!
//! No usable answer in step 2 leaves the row `pending`; the worker's sweep repeats steps 2 and 3.

use std::sync::Arc;

use chrono::{DateTime, Utc};
use commercerack_core::money::parse_currency;
use commercerack_core::{Error, Money};
use commercerack_db::{DbResultExt, Tx, tenant_tx};
use commercerack_giftcard as giftcard;
use commercerack_inventory as inventory;
use commercerack_order::desk::ShippedLine;
use commercerack_order::{self as order, Outcome, PaymentEvent};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use stripe::{Client, IdempotencyKey, RequestStrategy, StripeError, StripeRequest};
use stripe_core::payment_intent::CapturePaymentIntent;
use stripe_core::refund::CreateRefund;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::ledger::{self, Provider};
use crate::paypal::{self, Amount, ApiError};
use crate::status::{self, Transition, Txn, TxnKind, TxnStatus};

/// Where the money goes back to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum RefundMethod {
    /// The card or PayPal account that paid.
    Original,
    /// The gift cards that paid.
    GiftCard,
    /// Returned outside this system (cash, bank transfer): recorded only.
    Manual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum RefundStatus {
    /// No answer from the provider yet; retried automatically.
    Pending,
    Succeeded,
    Failed,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct NewRefund {
    /// Chosen by the caller, so that a repeated request refunds once.
    pub id: Uuid,
    pub method: RefundMethod,
    pub amount_minor: i64,
    /// For staff only.
    #[serde(default)]
    pub reason: String,
    /// Shipped items that came back and go into stock again.
    #[serde(default)]
    pub restock: Vec<ShippedLine>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Refund {
    pub id: Uuid,
    pub method: RefundMethod,
    pub amount: Money,
    pub reason: String,
    pub status: RefundStatus,
    /// Why it failed or is still pending.
    pub error: Option<String>,
    /// Who refunded.
    pub actor: String,
    pub restocked: Vec<ShippedLine>,
    pub created_at: DateTime<Utc>,
}

/// The most one refund can return, per method.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Refundable {
    /// Paid, less refunded and pending refunds; the limit for `manual`.
    pub total: Money,
    pub original: Money,
    /// Who holds the `original` money.
    pub provider: Option<Provider>,
    pub gift_card: Money,
}

/// What an order's page shows about its money.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct MoneySide {
    /// Oldest first. Refunds made in the provider's own dashboard appear only on the timeline.
    pub refunds: Vec<Refund>,
    pub refundable: Refundable,
    /// A card is authorized and waits to be captured.
    pub capturable: bool,
}

struct Room {
    total: i64,
    /// Intent with the most money left.
    intent: Option<(Uuid, Provider, i64)>,
    gift_card: i64,
    currency: String,
}

/// What can still go back. To act on the answer, lock the order first ([`begin`]).
async fn room(tx: &mut Tx, order_id: Uuid) -> Result<Room, Error> {
    let (left, currency): (i64, String) = sqlx::query_as(
        "SELECT paid_minor - refunded_minor, currency::text FROM orders WHERE id = $1",
    )
    .bind(order_id)
    .fetch_optional(&mut **tx)
    .await
    .db()?
    .ok_or(Error::NotFound)?;
    let pending: i64 = sqlx::query_scalar(
        "SELECT COALESCE(sum(amount_minor), 0)::bigint FROM refunds WHERE order_id = $1 AND status = 'pending'",
    )
    .bind(order_id)
    .fetch_one(&mut **tx)
    .await
    .db()?;
    let total = (left - pending).max(0);
    // captured, less money the order never took and money that already went back
    let intent: Option<(Uuid, Provider, i64)> = sqlx::query_as(
        "SELECT * FROM (SELECT p.id, p.provider, \
           COALESCE((SELECT sum(x.amount_minor) FROM payment_transactions x WHERE x.payment_intent_id = p.id \
             AND x.kind IN ('sale', 'capture') AND x.status = 'success'), 0)::bigint \
           - p.refund_due_minor - p.order_reversed_minor \
           - COALESCE((SELECT sum(r.amount_minor) FROM refunds r WHERE r.payment_intent_id = p.id \
             AND r.status = 'pending'), 0)::bigint AS room \
         FROM payment_intents p WHERE p.order_id = $1) i WHERE room > 0 ORDER BY room DESC, id LIMIT 1",
    )
    .bind(order_id)
    .fetch_optional(&mut **tx)
    .await
    .db()?;
    Ok(Room {
        total,
        intent: intent.map(|(id, p, r)| (id, p, r.min(total))),
        gift_card: giftcard::repo::refundable(tx, order_id).await?.min(total),
        currency,
    })
}

/// Refunds of an order and what is left, to look at: takes no lock, so a page view never waits for a webhook.
///
/// # Errors
/// Unknown order, database failure.
pub async fn money_side(tx: &mut Tx, order_id: Uuid) -> Result<MoneySide, Error> {
    let r = room(tx, order_id).await?;
    let cur = parse_currency(&r.currency)?;
    #[allow(clippy::type_complexity)]
    let rows: Vec<(
        Uuid,
        RefundMethod,
        i64,
        String,
        RefundStatus,
        Option<String>,
        String,
        DateTime<Utc>,
        sqlx::types::Json<Vec<ShippedLine>>,
    )> = sqlx::query_as(
        "SELECT r.id, r.method, r.amount_minor, r.reason, r.status, r.error, r.actor, r.created_at, \
           (SELECT COALESCE(jsonb_agg(jsonb_build_object('line_id', l.order_line_id, 'quantity', l.quantity) \
             ORDER BY l.order_line_id), '[]') FROM refund_lines l WHERE l.refund_id = r.id) \
         FROM refunds r WHERE r.order_id = $1 ORDER BY r.created_at, r.id",
    )
    .bind(order_id)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    let capturable = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM payment_intents p JOIN orders o ON o.id = p.order_id \
           WHERE p.order_id = $1 AND p.status = 'requires_capture' AND o.status = 'open')",
    )
    .bind(order_id)
    .fetch_one(&mut **tx)
    .await
    .db()?;
    Ok(MoneySide {
        refunds: rows
            .into_iter()
            .map(
                |(id, method, amount, reason, status, error, actor, created_at, lines)| Refund {
                    id,
                    method,
                    amount: Money::new(amount, cur),
                    reason,
                    status,
                    error,
                    actor,
                    restocked: lines.0,
                    created_at,
                },
            )
            .collect(),
        refundable: Refundable {
            total: Money::new(r.total, cur),
            original: Money::new(r.intent.map_or(0, |i| i.2), cur),
            provider: r.intent.map(|i| i.1),
            gift_card: Money::new(r.gift_card, cur),
        },
        capturable,
    })
}

/// Returned items must have been shipped, and come back once.
async fn check_restock(tx: &mut Tx, order_id: Uuid, lines: &[ShippedLine]) -> Result<(), Error> {
    for (i, l) in lines.iter().enumerate() {
        if l.quantity < 1 || lines[..i].iter().any(|o| o.line_id == l.line_id) {
            return Err(Error::invalid(
                "restock lists each line once, with a quantity of at least 1",
            ));
        }
        let left: Option<i64> = sqlx::query_scalar(
            "SELECT l.fulfilled_qty - COALESCE((SELECT sum(r.quantity) FROM refund_lines r \
               JOIN refunds f ON f.id = r.refund_id AND f.status <> 'failed' WHERE r.order_line_id = l.id), 0)::bigint \
             FROM order_lines l WHERE l.id = $1 AND l.order_id = $2",
        )
        .bind(l.line_id)
        .bind(order_id)
        .fetch_optional(&mut **tx)
        .await
        .db()?;
        let left = left.ok_or_else(|| Error::invalid("a line does not belong to this order"))?;
        if i64::from(l.quantity) > left {
            return Err(Error::conflict(format!(
                "only {left} shipped items can go back into stock"
            )));
        }
    }
    Ok(())
}

/// Check and record a refund. `manual` and `gift_card` finish here; `original` waits for [`Desk::finish`].
///
/// # Errors
/// More than the order has left, a restock of items that never shipped, or an id used for another refund.
pub async fn begin(
    tx: &mut Tx,
    shop_id: Uuid,
    order_id: Uuid,
    actor: &str,
    n: &NewRefund,
) -> Result<(), Error> {
    if n.amount_minor < 1 {
        return Err(Error::invalid("amount_minor must be at least 1"));
    }
    if n.reason.chars().count() > 500 {
        return Err(Error::invalid("reason has at most 500 characters"));
    }
    // repeats of one id queue up here
    sqlx::query("SELECT 1 FROM orders WHERE id = $1 FOR UPDATE")
        .bind(order_id)
        .execute(&mut **tx)
        .await
        .db()?;
    let room = room(tx, order_id).await?;
    let known: Option<(Uuid, RefundMethod, i64)> =
        sqlx::query_as("SELECT order_id, method, amount_minor FROM refunds WHERE id = $1")
            .bind(n.id)
            .fetch_optional(&mut **tx)
            .await
            .db()?;
    if let Some(k) = known {
        return if k == (order_id, n.method, n.amount_minor) {
            Ok(())
        } else {
            Err(Error::conflict("refund id was used for another refund"))
        };
    }
    let (limit, intent) = match n.method {
        RefundMethod::Original => (room.intent.map_or(0, |i| i.2), room.intent.map(|i| i.0)),
        RefundMethod::GiftCard => (room.gift_card, None),
        RefundMethod::Manual => (room.total, None),
    };
    if n.amount_minor > limit {
        return Err(Error::conflict("more than can be refunded this way"));
    }
    check_restock(tx, order_id, &n.restock).await?;
    sqlx::query(
        "INSERT INTO refunds (id, shop_id, order_id, method, payment_intent_id, amount_minor, reason, actor) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(n.id)
    .bind(shop_id)
    .bind(order_id)
    .bind(n.method)
    .bind(intent)
    .bind(n.amount_minor)
    .bind(n.reason.trim())
    .bind(actor)
    .execute(&mut **tx)
    .await
    .db()?;
    for l in &n.restock {
        sqlx::query(
            "INSERT INTO refund_lines (shop_id, refund_id, order_line_id, quantity) VALUES ($1, $2, $3, $4)",
        )
        .bind(shop_id)
        .bind(n.id)
        .bind(l.line_id)
        .bind(l.quantity)
        .execute(&mut **tx)
        .await
        .db()?;
    }
    let reference = match n.method {
        RefundMethod::Original => return Ok(()),
        RefundMethod::Manual => "manual",
        RefundMethod::GiftCard => {
            let back =
                giftcard::repo::refund_up_to(tx, shop_id, order_id, n.amount_minor, "refund")
                    .await?;
            if back != n.amount_minor {
                return Err(Error::Internal("gift card refund fell short".into()));
            }
            "gift_card"
        }
    };
    let ev = PaymentEvent::Refunded {
        amount_minor: n.amount_minor,
    };
    let out = order::record_payment(tx, shop_id, order_id, ev, reference).await?;
    if !matches!(out, Outcome::Applied(_)) {
        return Err(Error::conflict("the order cannot be refunded in its state"));
    }
    succeed(tx, shop_id, n.id, None).await
}

/// `pending` → `succeeded`, once, together with the restock.
async fn succeed(
    tx: &mut Tx,
    shop_id: Uuid,
    id: Uuid,
    provider_ref: Option<&str>,
) -> Result<(), Error> {
    let order_id: Option<Uuid> = sqlx::query_scalar(
        "UPDATE refunds SET status = 'succeeded', provider_ref = $2, error = NULL \
         WHERE id = $1 AND status = 'pending' RETURNING order_id",
    )
    .bind(id)
    .bind(provider_ref)
    .fetch_optional(&mut **tx)
    .await
    .db()?;
    let Some(order_id) = order_id else {
        return Ok(()); // a parallel request was faster
    };
    let back: Vec<(Uuid, i32)> = sqlx::query_as(
        "SELECT o.variant_id, r.quantity FROM refund_lines r JOIN order_lines o ON o.id = r.order_line_id \
         WHERE r.refund_id = $1 AND o.variant_id IS NOT NULL",
    )
    .bind(id)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    if back.is_empty() {
        return Ok(());
    }
    inventory::restock(tx, shop_id, &back, &format!("refund:{id}")).await?;
    let quantity: i32 = back.iter().map(|b| b.1).sum();
    order::annotate(
        tx,
        shop_id,
        order_id,
        "restocked",
        serde_json::json!({ "quantity": quantity }),
    )
    .await
}

/// What the provider made of a call.
#[derive(Debug)]
enum Answer {
    Done {
        reference: String,
        /// Running total for Stripe, this refund for PayPal.
        txn: Txn,
    },
    /// Unknown or not final: ask again later with the same key.
    Wait(String),
    Refused(String),
}

/// A Stripe error that says no money moved, as opposed to "ask again".
fn is_refusal(http_status: u16) -> bool {
    matches!(http_status, 400 | 402 | 404)
}

fn stripe_failure(e: &StripeError) -> Answer {
    match e {
        StripeError::Stripe(api, code) if is_refusal(*code) => Answer::Refused(
            api.message
                .clone()
                .unwrap_or_else(|| "Stripe refused the request".into()),
        ),
        e => {
            tracing::error!(error = %e, "stripe call for the order desk");
            Answer::Wait("Stripe did not confirm it".into())
        }
    }
}

/// Provider clients for the order desk; without them only `manual` and `gift_card` refunds work.
#[derive(Clone)]
pub struct Desk {
    pool: PgPool,
    stripe: Option<Client>,
    paypal: Option<Arc<paypal::Client>>,
}

struct Pending {
    order_id: Uuid,
    intent_id: Uuid,
    /// Stripe `pi_…` or PayPal order id.
    reference: String,
    provider: Provider,
    amount: i64,
    currency: String,
    /// Stripe forgets idempotency keys after 24 hours, so a later repeat could pay twice.
    expired: bool,
}

impl Desk {
    #[must_use]
    pub fn new(pool: PgPool, stripe: Option<Client>, paypal: Option<Arc<paypal::Client>>) -> Self {
        Self {
            pool,
            stripe,
            paypal,
        }
    }

    /// Carry out a pending refund. A refusal or an unclear answer is stored on the refund, not returned.
    ///
    /// # Errors
    /// Database failure.
    pub async fn finish(&self, shop_id: Uuid, id: Uuid) -> Result<(), Error> {
        let Some(p) = self.pending(shop_id, id).await? else {
            return Ok(());
        };
        let answer = if p.expired {
            Answer::Refused(
                "no answer from the provider for 23 hours: check there before refunding again"
                    .into(),
            )
        } else {
            match p.provider {
                Provider::Stripe => self.refund_stripe(shop_id, id, &p).await?,
                Provider::Paypal => self.refund_paypal(shop_id, id, &p).await?,
            }
        };
        let (status, error) = match answer {
            Answer::Done { reference, txn } => {
                let t = Transition {
                    stripe_intent_id: p.reference,
                    shop_id: Some(shop_id),
                    status: None,
                    txn: Some(txn),
                };
                ledger::apply_event(
                    &self.pool,
                    shop_id,
                    &format!("refund:{reference}"),
                    "desk.refund",
                    &t,
                )
                .await?;
                let mut tx = tenant_tx(&self.pool, shop_id).await.db()?;
                succeed(&mut tx, shop_id, id, Some(&reference)).await?;
                return tx.commit().await.db();
            }
            Answer::Wait(e) => (RefundStatus::Pending, e),
            Answer::Refused(e) => (RefundStatus::Failed, e),
        };
        let mut tx = tenant_tx(&self.pool, shop_id).await.db()?;
        sqlx::query(
            "UPDATE refunds SET status = $2, error = $3 WHERE id = $1 AND status = 'pending'",
        )
        .bind(id)
        .bind(status)
        .bind(error)
        .execute(&mut *tx)
        .await
        .db()?;
        tx.commit().await.db()
    }

    async fn pending(&self, shop_id: Uuid, id: Uuid) -> Result<Option<Pending>, Error> {
        let mut tx = tenant_tx(&self.pool, shop_id).await.db()?;
        #[allow(clippy::type_complexity)]
        let row: Option<(Uuid, Uuid, String, Provider, i64, String, bool)> = sqlx::query_as(
            "SELECT r.order_id, p.id, p.stripe_intent_id, p.provider, r.amount_minor, p.currency::text, \
               r.created_at < now() - interval '23 hours' \
             FROM refunds r JOIN payment_intents p ON p.id = r.payment_intent_id \
             WHERE r.id = $1 AND r.status = 'pending'",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await
        .db()?;
        Ok(row.map(
            |(order_id, intent_id, reference, provider, amount, currency, expired)| Pending {
                order_id,
                intent_id,
                reference,
                provider,
                amount,
                currency,
                expired,
            },
        ))
    }

    async fn refund_stripe(&self, shop: Uuid, id: Uuid, p: &Pending) -> Result<Answer, Error> {
        let Some(stripe) = &self.stripe else {
            return Ok(Answer::Refused("Stripe is not set up".into()));
        };
        let key = IdempotencyKey::new(format!("crk-staff-refund-{id}"))
            .map_err(|e| Error::Internal(e.to_string()))?;
        let meta = std::collections::HashMap::from([
            ("shop_id".to_owned(), shop.to_string()),
            ("order_id".to_owned(), p.order_id.to_string()),
            ("refund_id".to_owned(), id.to_string()),
        ]);
        let res = CreateRefund::new()
            .payment_intent(p.reference.clone())
            .amount(p.amount)
            .metadata(meta)
            .expand(vec!["charge".to_owned()])
            .customize()
            .request_strategy(RequestStrategy::Idempotent(key))
            .send(stripe)
            .await;
        let r = match res {
            Ok(r) => r,
            Err(e) => return Ok(stripe_failure(&e)),
        };
        if matches!(r.status.as_deref(), Some("failed" | "canceled")) {
            return Ok(Answer::Refused("the bank refused the refund".into()));
        }
        let Some(charge) = r.charge.as_ref().and_then(|c| c.as_object()) else {
            return Ok(Answer::Wait("Stripe did not name the charge".into()));
        };
        Ok(Answer::Done {
            reference: r.id.to_string(),
            // the same row as the `charge.refunded` webhook: a running total per charge
            txn: Txn {
                kind: TxnKind::Refund,
                status: TxnStatus::Success,
                amount_minor: charge.amount_refunded,
                currency: p.currency.clone(),
                stripe_object_id: charge.id.to_string(),
                failure_code: None,
            },
        })
    }

    async fn refund_paypal(&self, shop: Uuid, id: Uuid, p: &Pending) -> Result<Answer, Error> {
        let Some(pp) = &self.paypal else {
            return Ok(Answer::Refused("PayPal is not set up".into()));
        };
        let mut tx = tenant_tx(&self.pool, shop).await.db()?;
        let capture: String = sqlx::query_scalar(
            "SELECT stripe_object_id FROM payment_transactions \
             WHERE payment_intent_id = $1 AND kind = 'sale' AND status = 'success'",
        )
        .bind(p.intent_id)
        .fetch_one(&mut *tx) // only captured money is refundable
        .await
        .db()?;
        drop(tx);
        let amount = Amount {
            value: paypal::to_value(p.amount, &p.currency)?,
            currency_code: p.currency.clone(),
        };
        let r = match pp
            .refund(&capture, &amount, &format!("crk-staff-refund-{id}"))
            .await
        {
            Ok(r) => r,
            Err(ApiError::Status {
                status: 400 | 404 | 422,
                issue,
            }) => {
                return Ok(Answer::Refused(format!("PayPal refused: {issue}")));
            }
            Err(e) => {
                tracing::error!(error = %e, "paypal refund for the order desk");
                return Ok(Answer::Wait("PayPal did not confirm it".into()));
            }
        };
        Ok(match r.status.as_deref() {
            Some("PENDING") => Answer::Wait("PayPal is still processing it".into()),
            Some("FAILED" | "CANCELLED") => Answer::Refused("PayPal could not refund it".into()),
            _ => Answer::Done {
                txn: Txn {
                    kind: TxnKind::Refund,
                    status: TxnStatus::Success,
                    amount_minor: p.amount,
                    currency: p.currency.clone(),
                    stripe_object_id: r.id.clone(),
                    failure_code: None,
                },
                reference: r.id,
            },
        })
    }

    /// Finish this shop's refunds that got no answer; returns how many were tried.
    ///
    /// # Errors
    /// Database failure.
    pub async fn finish_pending(&self, shop_id: Uuid) -> Result<usize, Error> {
        // a provider that is not set up in this process is left alone
        let providers: Vec<Provider> = [
            self.stripe.is_some().then_some(Provider::Stripe),
            self.paypal.is_some().then_some(Provider::Paypal),
        ]
        .into_iter()
        .flatten()
        .collect();
        let mut tx = tenant_tx(&self.pool, shop_id).await.db()?;
        // a minute: leave refunds alone that a request is carrying out right now
        let ids: Vec<Uuid> = sqlx::query_scalar(
            "SELECT r.id FROM refunds r JOIN payment_intents p ON p.id = r.payment_intent_id \
             WHERE r.status = 'pending' AND r.created_at < now() - interval '1 minute' AND p.provider = ANY($1) \
             ORDER BY r.updated_at LIMIT 100",
        )
        .bind(providers.iter().map(|p| p.as_str()).collect::<Vec<_>>())
        .fetch_all(&mut *tx)
        .await
        .db()?;
        drop(tx);
        for id in &ids {
            self.finish(shop_id, *id).await?;
        }
        Ok(ids.len())
    }

    /// Take the money of the order's authorized card payment, in full.
    ///
    /// # Errors
    /// `Conflict`: nothing is authorized, or Stripe refused or did not answer (trying again is safe).
    pub async fn capture(&self, shop_id: Uuid, order_id: Uuid) -> Result<(), Error> {
        let mut tx = tenant_tx(&self.pool, shop_id).await.db()?;
        let pi: Option<String> = sqlx::query_scalar(
            "SELECT p.stripe_intent_id FROM payment_intents p JOIN orders o ON o.id = p.order_id \
             WHERE p.order_id = $1 AND p.status = 'requires_capture' AND p.provider = 'stripe' AND o.status = 'open' \
             ORDER BY p.id LIMIT 1",
        )
        .bind(order_id)
        .fetch_optional(&mut *tx)
        .await
        .db()?;
        drop(tx);
        let pi = pi.ok_or_else(|| Error::conflict("no authorized payment to capture"))?;
        let stripe = self
            .stripe
            .as_ref()
            .ok_or_else(|| Error::conflict("Stripe is not set up"))?;
        let key = IdempotencyKey::new(format!("crk-capture-{pi}"))
            .map_err(|e| Error::Internal(e.to_string()))?;
        let got = CapturePaymentIntent::new(pi.clone())
            .customize()
            .request_strategy(RequestStrategy::Idempotent(key))
            .send(stripe)
            .await
            .map_err(|e| match stripe_failure(&e) {
                Answer::Refused(m) => Error::conflict(m),
                _ => Error::conflict("Stripe did not answer; try again"),
            })?;
        if let Some(t) = status::from_intent(&got) {
            ledger::apply_event(
                &self.pool,
                shop_id,
                &format!("capture:{pi}"),
                "desk.capture",
                &t,
            )
            .await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::is_refusal;

    #[test]
    fn only_clear_answers_are_refusals() {
        for (code, want) in [
            (400, true),
            (402, true),
            (404, true),
            (401, false), // our key is wrong: nothing happened, but fixing it finishes the refund
            (409, false), // the same key is in flight
            (429, false),
            (500, false),
        ] {
            assert_eq!(is_refusal(code), want, "{code}");
        }
    }
}
