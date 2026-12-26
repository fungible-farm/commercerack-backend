//! `stripe_*` names hold the provider's ids: Stripe's, or a PayPal order / capture / refund id.
//! Postgres persistence for intents, the transaction ledger and webhook idempotency.
//! Tenant tables are read/written inside `commercerack_db::tenant_tx` (RLS on shop_id).

use commercerack_core::{Error, Id};
use commercerack_db::{DbResultExt, Tx, tenant_tx};
use commercerack_events::Topic;
use commercerack_order::{Outcome, PaymentEvent};
use serde::Serialize;
use sqlx::PgPool;
use utoipa::ToSchema;

use crate::status::{IntentStatus, Transition, Txn, TxnKind, TxnStatus, order_event};

/// Who holds the money; `payment_intents.provider`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(type_name = "text", rename_all = "lowercase")]
pub enum Provider {
    Stripe,
    Paypal,
}

impl Provider {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stripe => "stripe",
            Self::Paypal => "paypal",
        }
    }
}

#[derive(Debug, Clone)]
pub struct NewIntent {
    pub id: Id,
    pub shop_id: Id,
    pub order_id: Id,
    pub provider: Provider,
    pub stripe_intent_id: String,
    pub amount_minor: i64,
    /// ISO 4217, uppercase.
    pub currency: String,
    pub livemode: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Applied {
    Updated,
    Duplicate,
    Stale,
    UnknownIntent,
    /// Refund / lost dispute seen before the intent's capture: kept on the ledger, replayed by the capture.
    Deferred,
}

/// Result of one webhook event: what changed here, and what the order state machine did.
#[derive(Debug, Clone, Serialize)]
pub struct EventResult {
    pub applied: Applied,
    pub order_event: Option<PaymentEvent>,
    pub order_outcome: Option<Outcome>,
    /// Deferred refunds / lost disputes this capture passed on to the order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub replayed: Vec<Replayed>,
}

/// One deferred ledger row passed to the order after the capture arrived.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Replayed {
    pub event: PaymentEvent,
    pub outcome: Outcome,
}

impl EventResult {
    fn only(applied: Applied) -> Self {
        Self {
            applied,
            order_event: None,
            order_outcome: None,
            replayed: Vec::new(),
        }
    }
}

/// Refuse a new payment through `with` when an earlier one already holds the money, or is about to.
/// A Stripe intent still `processing` is replayed by Stripe itself (idempotency key), so it only blocks PayPal.
///
/// # Errors
/// `Conflict` when the order is paid, authorized or being paid.
pub async fn check_unpaid(tx: &mut Tx, order_id: Id, with: Provider) -> Result<(), Error> {
    let intents: Vec<(Provider, IntentStatus)> =
        sqlx::query_as("SELECT provider, status FROM payment_intents WHERE order_id = $1")
            .bind(order_id)
            .fetch_all(&mut **tx)
            .await
            .db()?;
    for (provider, status) in intents {
        match status {
            IntentStatus::Succeeded | IntentStatus::RequiresCapture => {
                return Err(Error::conflict("order already paid or authorized"));
            }
            IntentStatus::Processing
                if (provider, with) != (Provider::Stripe, Provider::Stripe) =>
            {
                return Err(Error::conflict(
                    "a payment for this order is being processed",
                ));
            }
            _ => {}
        }
    }
    Ok(())
}

/// Insert the intent; no-op on Stripe idempotent replay.
pub async fn insert_intent(pool: &PgPool, i: &NewIntent) -> Result<(), Error> {
    let mut tx = tenant_tx(pool, i.shop_id).await.db()?;
    sqlx::query(
        "INSERT INTO payment_intents (id, shop_id, order_id, stripe_intent_id, amount_minor, currency, livemode, provider) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8) ON CONFLICT (stripe_intent_id) DO NOTHING",
    )
    .bind(i.id)
    .bind(i.shop_id)
    .bind(i.order_id)
    .bind(&i.stripe_intent_id)
    .bind(i.amount_minor)
    .bind(&i.currency)
    .bind(i.livemode)
    .bind(i.provider)
    .execute(&mut *tx)
    .await
    .db()?;
    tx.commit().await.db()
}

/// Atomically: de-dup the event, move the intent forward, upsert the ledger row and report the
/// implied `PaymentEvent` to commercerack-order (`record_payment`).
/// `shop_id` comes from Stripe metadata (signed event or API lookup); the intent must still exist
/// under that tenant's RLS, otherwise the event is not ours.
pub async fn apply_event(
    pool: &PgPool,
    shop_id: Id,
    event_id: &str,
    event_type: &str,
    t: &Transition,
) -> Result<EventResult, Error> {
    let mut tx = tenant_tx(pool, shop_id).await.db()?;
    let fresh = sqlx::query(
        "INSERT INTO stripe_events (id, event_type) VALUES ($1, $2) ON CONFLICT DO NOTHING",
    )
    .bind(event_id)
    .bind(event_type)
    .execute(&mut *tx)
    .await
    .db()?
    .rows_affected()
        == 1;
    if !fresh {
        return Ok(EventResult::only(Applied::Duplicate));
    }
    // the order before its intent, like every other writer (refunds from the desk, cancel, expiry): with the
    // locks the other way round, a webhook and a refund of one order could each wait for the other
    sqlx::query(
        "SELECT 1 FROM orders WHERE id = (SELECT order_id FROM payment_intents WHERE stripe_intent_id = $1) FOR UPDATE",
    )
    .bind(&t.stripe_intent_id)
    .execute(&mut *tx)
    .await
    .db()?;
    let row: Option<(Id, Id, IntentStatus)> = sqlx::query_as(
        "SELECT id, order_id, status FROM payment_intents WHERE stripe_intent_id = $1 FOR UPDATE",
    )
    .bind(&t.stripe_intent_id)
    .fetch_optional(&mut *tx)
    .await
    .db()?;
    let Some((intent_id, order_id, current)) = row else {
        return Ok(EventResult::only(Applied::UnknownIntent)); // rollback: event not recorded
    };
    let mut changed = false;
    if let Some(new) = t.status.filter(|n| current.can_transition(*n)) {
        sqlx::query("UPDATE payment_intents SET status = $2 WHERE id = $1")
            .bind(intent_id)
            .bind(new)
            .execute(&mut *tx)
            .await
            .db()?;
        changed = true;
    }
    let mut res = EventResult::only(Applied::Stale);
    let mut deferred = false;
    // Cumulative objects (refund/dispute running totals) can arrive out of order: an older, smaller total must
    // not roll the ledger back, or the next delta double-counts money the order already took (review: payments #1).
    let regressed = is_regression(&mut tx, t.txn.as_ref()).await?;
    if let Some(x) = t.txn.as_ref().filter(|_| !regressed) {
        let prev = upsert_txn(&mut tx, shop_id, intent_id, x).await?;
        changed |= prev != Some((x.status, x.amount_minor));
        // delta baseline for cumulative kinds: the stored total, if it had the same status
        let baseline = prev.filter(|(s, _)| *s == x.status).map_or(0, |(_, a)| a);
        // same status re-delivered under a new event id: only cumulative kinds can carry new money
        let ev = match prev {
            Some((s, _)) if s == x.status && !x.kind.is_cumulative() => None,
            _ => order_event(x, baseline),
        };
        match ev {
            // payments gap 2: refund / lost dispute before the capture → keep it, the capture replays it
            Some(_) if x.kind.is_cumulative() && !is_captured(&mut tx, intent_id).await? => {
                defer(&mut tx, x, baseline).await?;
                deferred = true;
            }
            Some(ev) => {
                if let Some((ev, out)) =
                    pass_to_order(&mut tx, shop_id, intent_id, order_id, x.kind, ev, t).await?
                {
                    res.order_event = Some(ev);
                    res.order_outcome = Some(out);
                }
            }
            None => {}
        }
        if matches!(x.kind, TxnKind::Sale | TxnKind::Capture) && x.status == TxnStatus::Success {
            res.replayed = replay_deferred(&mut tx, shop_id, intent_id, order_id, t).await?;
        }
    }
    tx.commit().await.db()?;
    res.applied = if deferred {
        Applied::Deferred
    } else if changed {
        Applied::Updated
    } else {
        Applied::Stale
    };
    Ok(res)
}

/// Hand one ledger-implied event to the order: refunds / lost disputes go through the auto-refund and
/// dispute caps first; a capture the order does not take is flagged for refund. `None` when nothing
/// reaches the order (all of it was our own auto-refund).
async fn pass_to_order(
    tx: &mut Tx,
    shop_id: Id,
    intent_id: Id,
    order_id: Id,
    kind: TxnKind,
    ev: PaymentEvent,
    t: &Transition,
) -> Result<Option<(PaymentEvent, Outcome)>, Error> {
    let ev = match ev {
        PaymentEvent::Refunded { amount_minor } => {
            let rest = if kind == TxnKind::Dispute {
                settle_dispute(tx, shop_id, intent_id, order_id, amount_minor, t).await?
            } else {
                settle_auto_refund(tx, shop_id, intent_id, order_id, amount_minor, t).await?
            };
            let Some(rest) = rest else {
                return Ok(None);
            };
            add_order_reversed(tx, intent_id, rest).await?;
            PaymentEvent::Refunded { amount_minor: rest }
        }
        ev => ev,
    };
    let out =
        commercerack_order::record_payment(tx, shop_id, order_id, ev, &t.stripe_intent_id).await?;
    if let PaymentEvent::Captured { amount_minor } = ev
        && !matches!(out, Outcome::Applied(_))
    {
        flag_refund(tx, shop_id, intent_id, order_id, amount_minor, t).await?;
    }
    Ok(Some((ev, out)))
}

/// Has Stripe reported money captured on this intent (a successful sale / capture row)?
async fn is_captured(tx: &mut Tx, intent_id: Id) -> Result<bool, Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM payment_transactions WHERE payment_intent_id = $1 \
           AND kind IN ('sale', 'capture') AND status = 'success')",
    )
    .bind(intent_id)
    .fetch_one(&mut **tx)
    .await
    .db()
}

/// Mark the ledger row deferred; the first deferral's baseline is kept (later totals are still unapplied).
async fn defer(tx: &mut Tx, x: &Txn, baseline: i64) -> Result<(), Error> {
    sqlx::query(
        "UPDATE payment_transactions SET deferred_from_minor = COALESCE(deferred_from_minor, $3) \
         WHERE stripe_object_id = $1 AND kind = $2",
    )
    .bind(&x.stripe_object_id)
    .bind(x.kind)
    .bind(baseline)
    .execute(&mut **tx)
    .await
    .db()?;
    tracing::info!(object = x.stripe_object_id, kind = ?x.kind, "deferred until capture");
    Ok(())
}

/// After a capture: pass every deferred refund / lost dispute of the intent to the order, oldest first.
async fn replay_deferred(
    tx: &mut Tx,
    shop_id: Id,
    intent_id: Id,
    order_id: Id,
    t: &Transition,
) -> Result<Vec<Replayed>, Error> {
    let rows: Vec<(TxnKind, TxnStatus, i64, String, String, i64)> = sqlx::query_as(
        "WITH d AS (SELECT id, deferred_from_minor FROM payment_transactions \
           WHERE payment_intent_id = $1 AND deferred_from_minor IS NOT NULL) \
         UPDATE payment_transactions p SET deferred_from_minor = NULL FROM d WHERE p.id = d.id \
         RETURNING p.kind, p.status, p.amount_minor, p.currency::text, p.stripe_object_id, d.deferred_from_minor",
    )
    .bind(intent_id)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    let mut out = Vec::new();
    for (kind, status, amount_minor, currency, stripe_object_id, from) in rows {
        let x = Txn {
            kind,
            status,
            amount_minor,
            currency,
            stripe_object_id,
            failure_code: None,
        };
        let Some(ev) = order_event(&x, from) else {
            continue;
        };
        if let Some((event, outcome)) =
            pass_to_order(tx, shop_id, intent_id, order_id, kind, ev, t).await?
        {
            out.push(Replayed { event, outcome });
        }
    }
    Ok(out)
}

/// Splits `amount_minor` at `cap`: `(head, tail)` with `head = min(amount, cap)` and
/// `tail = amount - head`, each `None` unless positive (so a zero part triggers no write).
fn split_at_cap(amount_minor: i64, cap: i64) -> (Option<i64>, Option<i64>) {
    let head = amount_minor.min(cap);
    let tail = amount_minor - head;
    ((head > 0).then_some(head), (tail > 0).then_some(tail))
}

/// A refund of `amount_minor` (increment) reported for an intent: the part still covered by the
/// intent's `refund_due_minor` is our own auto-refund of money the order never took (review round 2
/// F1). It is counted in `auto_refunded_minor` and noted on the timeline; only the rest (if any) is the
/// order's. Returns that rest, `None` when nothing is left for the order.
async fn settle_auto_refund(
    tx: &mut Tx,
    shop_id: Id,
    intent_id: Id,
    order_id: Id,
    amount_minor: i64,
    t: &Transition,
) -> Result<Option<i64>, Error> {
    // the intent row is locked (FOR UPDATE) by `apply_event`
    let open: i64 = sqlx::query_scalar(
        "SELECT refund_due_minor - auto_refunded_minor FROM payment_intents WHERE id = $1",
    )
    .bind(intent_id)
    .fetch_one(&mut **tx)
    .await
    .db()?;
    let (ours, rest) = split_at_cap(amount_minor, open);
    if let Some(ours) = ours {
        sqlx::query(
            "UPDATE payment_intents SET auto_refunded_minor = auto_refunded_minor + $2 WHERE id = $1",
        )
        .bind(intent_id)
        .bind(ours)
        .execute(&mut **tx)
        .await
        .db()?;
        commercerack_order::annotate(
            tx,
            shop_id,
            order_id,
            "auto_refund_settled",
            serde_json::json!({ "reference": t.stripe_intent_id, "amount_minor": ours }),
        )
        .await?;
    }
    Ok(rest)
}

/// A lost dispute of `amount_minor` (increment) on an intent (review round 3 R3-1). The order loses at
/// most what this intent put into it and has not already given back: captured − `refund_due_minor`
/// (money the order never took) − `order_reversed_minor`. The excess is a ledger anomaly: counted in
/// `dispute_unapplied_minor` (which also stops the sweep refunding money the bank already returned),
/// noted on the timeline and published as `payment.anomaly`. Returns the order's part, `None` if none.
async fn settle_dispute(
    tx: &mut Tx,
    shop_id: Id,
    intent_id: Id,
    order_id: Id,
    amount_minor: i64,
    t: &Transition,
) -> Result<Option<i64>, Error> {
    // the intent row is locked (FOR UPDATE) by `apply_event`
    let room: i64 = sqlx::query_scalar(
        "SELECT GREATEST(0, COALESCE((SELECT sum(x.amount_minor) FROM payment_transactions x \
           WHERE x.payment_intent_id = p.id AND x.kind IN ('sale', 'capture') AND x.status = 'success'), 0)::bigint \
           - p.refund_due_minor - p.order_reversed_minor) \
         FROM payment_intents p WHERE p.id = $1",
    )
    .bind(intent_id)
    .fetch_one(&mut **tx)
    .await
    .db()?;
    let (to_order, excess) = split_at_cap(amount_minor, room);
    if let Some(excess) = excess {
        sqlx::query(
            "UPDATE payment_intents SET dispute_unapplied_minor = dispute_unapplied_minor + $2 WHERE id = $1",
        )
        .bind(intent_id)
        .bind(excess)
        .execute(&mut **tx)
        .await
        .db()?;
        let data = serde_json::json!({
            "kind": "dispute_exceeds_applied",
            "order_id": order_id,
            "reference": t.stripe_intent_id,
            "amount_minor": excess,
        });
        commercerack_order::annotate(tx, shop_id, order_id, "payment_anomaly", data).await?;
        commercerack_events::publish(tx, shop_id, Topic::PaymentAnomaly, order_id).await?;
        tracing::error!(
            intent = t.stripe_intent_id,
            amount_minor = excess,
            "lost dispute exceeds what the order took: ledger anomaly"
        );
    }
    Ok(to_order)
}

/// Refunds and lost disputes of this intent passed on to the order.
async fn add_order_reversed(tx: &mut Tx, intent_id: Id, amount_minor: i64) -> Result<(), Error> {
    sqlx::query(
        "UPDATE payment_intents SET order_reversed_minor = order_reversed_minor + $2 WHERE id = $1",
    )
    .bind(intent_id)
    .bind(amount_minor)
    .execute(&mut **tx)
    .await
    .db()?;
    Ok(())
}

/// True when a cumulative (refund/dispute) report is smaller than the stored running total.
async fn is_regression(tx: &mut Tx, x: Option<&Txn>) -> Result<bool, Error> {
    let Some(x) = x.filter(|x| x.kind.is_cumulative()) else {
        return Ok(false);
    };
    let stored: Option<i64> = sqlx::query_scalar(
        "SELECT amount_minor FROM payment_transactions WHERE stripe_object_id = $1 AND kind = $2",
    )
    .bind(&x.stripe_object_id)
    .bind(x.kind)
    .fetch_optional(&mut **tx)
    .await
    .db()?;
    Ok(stored.is_some_and(|a| a > x.amount_minor))
}

/// Upsert on `(stripe_object_id, kind)`; returns the previous `(status, amount)` if the row existed.
async fn upsert_txn(
    tx: &mut Tx,
    shop_id: Id,
    intent_id: Id,
    x: &Txn,
) -> Result<Option<(crate::status::TxnStatus, i64)>, Error> {
    let prev = sqlx::query_as("SELECT status, amount_minor FROM payment_transactions WHERE stripe_object_id = $1 AND kind = $2")
        .bind(&x.stripe_object_id)
        .bind(x.kind)
        .fetch_optional(&mut **tx)
        .await
        .db()?;
    sqlx::query(
        "INSERT INTO payment_transactions \
           (id, shop_id, payment_intent_id, kind, status, amount_minor, currency, stripe_object_id, failure_code) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) \
         ON CONFLICT (stripe_object_id, kind) DO UPDATE SET \
           status = EXCLUDED.status, amount_minor = EXCLUDED.amount_minor, failure_code = EXCLUDED.failure_code",
    )
    .bind(commercerack_core::new_id())
    .bind(shop_id)
    .bind(intent_id)
    .bind(x.kind)
    .bind(x.status)
    .bind(x.amount_minor)
    .bind(&x.currency)
    .bind(&x.stripe_object_id)
    .bind(&x.failure_code)
    .execute(&mut **tx)
    .await
    .db()?;
    Ok(prev)
}

/// Stripe captured money the order did not take (cancelled / voided, or already paid by another intent):
/// owe it back. The worker's payments sweep creates the refund; the timeline shows operators why.
async fn flag_refund(
    tx: &mut Tx,
    shop_id: Id,
    intent_id: Id,
    order_id: Id,
    amount_minor: i64,
    t: &Transition,
) -> Result<(), Error> {
    sqlx::query(
        "UPDATE payment_intents SET refund_due_minor = refund_due_minor + $2 WHERE id = $1",
    )
    .bind(intent_id)
    .bind(amount_minor)
    .execute(&mut **tx)
    .await
    .db()?;
    commercerack_order::annotate(
        tx,
        shop_id,
        order_id,
        "refund_required",
        serde_json::json!({ "reference": t.stripe_intent_id, "amount_minor": amount_minor }),
    )
    .await?;
    tracing::warn!(
        intent = t.stripe_intent_id,
        amount_minor,
        "capture not taken by order: refund queued"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::split_at_cap;
    use proptest::prelude::*;

    #[test]
    fn split_at_cap_boundaries() {
        assert_eq!(split_at_cap(500, 0), (None, Some(500)));
        assert_eq!(split_at_cap(500, 200), (Some(200), Some(300)));
        assert_eq!(split_at_cap(500, 500), (Some(500), None));
        assert_eq!(split_at_cap(500, 900), (Some(500), None));
        assert_eq!(split_at_cap(0, 0), (None, None));
        assert_eq!(split_at_cap(1, 1), (Some(1), None));
        assert_eq!(split_at_cap(1, 0), (None, Some(1)));
    }

    proptest! {
        #[test]
        fn split_at_cap_partitions(amount in 0i64..1_000_000_000, cap in 0i64..1_000_000_000) {
            let (head, tail) = split_at_cap(amount, cap);
            let (h, t) = (head.unwrap_or(0), tail.unwrap_or(0));
            prop_assert_eq!(h + t, amount);
            prop_assert!(h <= cap);
            prop_assert!(head.is_none_or(|x| x > 0));
            prop_assert!(tail.is_none_or(|x| x > 0));
            prop_assert_eq!(tail.is_some(), amount > cap);
        }
    }
}
