//! Postgres persistence for intents, the transaction ledger and webhook idempotency.
//! Tenant tables are read/written inside `commercerack_db::tenant_tx` (RLS on shop_id).

use commercerack_core::{Error, Id};
use commercerack_db::{DbResultExt, Tx, tenant_tx};
use commercerack_order::{Outcome, PaymentEvent};
use serde::Serialize;
use sqlx::PgPool;
use utoipa::ToSchema;

use crate::status::{IntentStatus, Transition, Txn, order_event};

#[derive(Debug, Clone)]
pub struct NewIntent {
    pub id: Id,
    pub shop_id: Id,
    pub order_id: Id,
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
}

/// Result of one webhook event: what changed here, and what the order state machine did.
#[derive(Debug, Clone, Serialize)]
pub struct EventResult {
    pub applied: Applied,
    pub order_event: Option<PaymentEvent>,
    pub order_outcome: Option<Outcome>,
}

impl EventResult {
    fn only(applied: Applied) -> Self {
        Self {
            applied,
            order_event: None,
            order_outcome: None,
        }
    }
}

/// Statuses of the intents already created for `order_id` (tenant tx).
pub async fn order_intents(tx: &mut Tx, order_id: Id) -> Result<Vec<IntentStatus>, Error> {
    sqlx::query_scalar("SELECT status FROM payment_intents WHERE order_id = $1")
        .bind(order_id)
        .fetch_all(&mut **tx)
        .await
        .db()
}

/// Insert the intent + its webhook route; no-op on Stripe idempotent replay.
pub async fn insert_intent(pool: &PgPool, i: &NewIntent) -> Result<(), Error> {
    let mut tx = tenant_tx(pool, i.shop_id).await.db()?;
    sqlx::query(
        "INSERT INTO payment_intents (id, shop_id, order_id, stripe_intent_id, amount_minor, currency, livemode) \
         VALUES ($1, $2, $3, $4, $5, $6, $7) ON CONFLICT (stripe_intent_id) DO NOTHING",
    )
    .bind(i.id)
    .bind(i.shop_id)
    .bind(i.order_id)
    .bind(&i.stripe_intent_id)
    .bind(i.amount_minor)
    .bind(&i.currency)
    .bind(i.livemode)
    .execute(&mut *tx)
    .await
    .db()?;
    sqlx::query("INSERT INTO stripe_intent_routes (stripe_intent_id, shop_id) VALUES ($1, $2) ON CONFLICT DO NOTHING")
        .bind(&i.stripe_intent_id)
        .bind(i.shop_id)
        .execute(&mut *tx)
        .await
        .db()?;
    tx.commit().await.db()
}

/// Atomically: de-dup the event, move the intent forward, upsert the ledger row and report the
/// implied `PaymentEvent` to commercerack-order (`record_payment`).
pub async fn apply_event(
    pool: &PgPool,
    event_id: &str,
    event_type: &str,
    t: &Transition,
) -> Result<EventResult, Error> {
    let shop: Option<Id> =
        sqlx::query_scalar("SELECT shop_id FROM stripe_intent_routes WHERE stripe_intent_id = $1")
            .bind(&t.stripe_intent_id)
            .fetch_optional(pool)
            .await
            .db()?;
    let Some(shop_id) = shop else {
        // not ours (other platform/app on the same account, or created outside this API)
        return Ok(EventResult::only(Applied::UnknownIntent));
    };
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
    let (intent_id, order_id, current): (Id, Id, IntentStatus) = sqlx::query_as(
        "SELECT id, order_id, status FROM payment_intents WHERE stripe_intent_id = $1 FOR UPDATE",
    )
    .bind(&t.stripe_intent_id)
    .fetch_one(&mut *tx)
    .await
    .db()?;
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
    if let Some(x) = &t.txn {
        let prev = upsert_txn(&mut tx, shop_id, intent_id, x).await?;
        changed |= prev != Some((x.status, x.amount_minor));
        // same status re-delivered under a new event id: only cumulative kinds can carry new money
        let ev = match prev {
            Some((s, _)) if s == x.status && !x.kind.is_cumulative() => None,
            _ => order_event(
                x,
                prev.filter(|(s, _)| *s == x.status).map_or(0, |(_, a)| a),
            ),
        };
        if let Some(ev) = ev {
            let out = commercerack_order::record_payment(
                &mut tx,
                shop_id,
                order_id,
                ev,
                &t.stripe_intent_id,
            )
            .await?;
            res.order_event = Some(ev);
            res.order_outcome = Some(out);
        }
    }
    tx.commit().await.db()?;
    res.applied = if changed {
        Applied::Updated
    } else {
        Applied::Stale
    };
    Ok(res)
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
