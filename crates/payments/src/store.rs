//! Order/payment persistence. `PgStore` targets the sqlx schema in `/migrations`;
//! `MemStore` is an in-memory double for tests and local dev.
//! 🤓 when commercerack-db lands, `PaymentStore` moves there and this crate keeps only the impl.

use std::collections::{HashMap, HashSet};
use std::future::{Future, ready};
use std::sync::Mutex;

use sqlx::PgPool;

use crate::status::{Zps, should_apply};

/// Legacy order key: `ORDERS (MID, ORDERID)` is unique.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Deserialize, serde::Serialize)]
pub struct OrderRef {
    pub mid: i64,
    pub orderid: String,
}

/// Server-side price of an order. The browser never supplies the amount.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quote {
    pub amount_minor: i64,
    pub email: Option<String>,
    pub payment_status: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Applied {
    Updated,
    Duplicate,
    Stale,
    UnknownIntent,
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

pub trait PaymentStore: Send + Sync + 'static {
    fn quote(
        &self,
        order: &OrderRef,
    ) -> impl Future<Output = Result<Option<Quote>, StoreError>> + Send;

    fn link_intent(
        &self,
        order: &OrderRef,
        intent_id: &str,
        amount_minor: i64,
        currency: &str,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Atomically: de-dup `event_id`, resolve order from `intent_id`, apply `new` if it moves forward.
    fn apply_event(
        &self,
        event_id: &str,
        event_type: &str,
        intent_id: &str,
        new: Zps,
    ) -> impl Future<Output = Result<Applied, StoreError>> + Send;
}

// ---------------------------------------------------------------- Postgres

#[derive(Clone)]
pub struct PgStore {
    pool: PgPool,
}

impl PgStore {
    #[must_use]
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Apply `/migrations` (legacy schema + payments schema).
    ///
    /// # Errors
    /// Migration failure.
    pub async fn migrate(&self) -> Result<(), sqlx::migrate::MigrateError> {
        sqlx::migrate!("../../migrations").run(&self.pool).await
    }
}

impl PaymentStore for PgStore {
    async fn quote(&self, order: &OrderRef) -> Result<Option<Quote>, StoreError> {
        // ⚠️ ×100 assumes a 2-decimal currency (USD/AUD/EUR…); zero-decimal (JPY) would need a factor of 1.
        let row: Option<(i64, String, String)> = sqlx::query_as(
            "SELECT (order_total * 100)::bigint, order_bill_email, order_payment_status::text \
             FROM orders WHERE mid = $1 AND orderid = $2",
        )
        .bind(order.mid)
        .bind(&order.orderid)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|(amount_minor, email, payment_status)| Quote {
            amount_minor,
            email: Some(email).filter(|e| !e.is_empty()),
            payment_status: payment_status.trim().to_owned(),
        }))
    }

    async fn link_intent(
        &self,
        order: &OrderRef,
        intent_id: &str,
        amount_minor: i64,
        currency: &str,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO payments.stripe_intents (intent_id, mid, orderid, amount, currency) \
             VALUES ($1, $2, $3, $4, $5) \
             ON CONFLICT (intent_id) DO UPDATE SET amount = EXCLUDED.amount, updated_at = now()",
        )
        .bind(intent_id)
        .bind(order.mid)
        .bind(&order.orderid)
        .bind(amount_minor)
        .bind(currency)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn apply_event(
        &self,
        event_id: &str,
        event_type: &str,
        intent_id: &str,
        new: Zps,
    ) -> Result<Applied, StoreError> {
        let mut tx = self.pool.begin().await?;
        let fresh = sqlx::query(
            "INSERT INTO payments.stripe_events (event_id, event_type) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        )
        .bind(event_id)
        .bind(event_type)
        .execute(&mut *tx)
        .await?
        .rows_affected()
            == 1;
        if !fresh {
            return Ok(Applied::Duplicate);
        }
        let row: Option<(i64, String, String)> = sqlx::query_as(
            "SELECT o.mid, o.orderid, o.order_payment_status::text \
             FROM payments.stripe_intents i JOIN orders o ON o.mid = i.mid AND o.orderid = i.orderid \
             WHERE i.intent_id = $1 FOR UPDATE OF o",
        )
        .bind(intent_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((mid, orderid, current)) = row else {
            tx.commit().await?; // keep the event row: unknown intents are not retried forever
            return Ok(Applied::UnknownIntent);
        };
        if !should_apply(current.trim(), new) {
            tx.commit().await?;
            return Ok(Applied::Stale);
        }
        // paid_gmt: epoch seconds, set once on first 0xx (legacy semantics).
        sqlx::query(
            "UPDATE orders SET order_payment_status = $3, \
               paid_gmt = CASE WHEN left($3, 1) = '0' AND paid_gmt = 0 THEN extract(epoch FROM now())::bigint ELSE paid_gmt END, \
               modified_gmt = extract(epoch FROM now())::bigint \
             WHERE mid = $1 AND orderid = $2",
        )
        .bind(mid)
        .bind(&orderid)
        .bind(new.code())
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE payments.stripe_intents SET status = $2, updated_at = now() WHERE intent_id = $1")
            .bind(intent_id)
            .bind(new.code())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(Applied::Updated)
    }
}

// ---------------------------------------------------------------- memory

#[derive(Default)]
struct Mem {
    orders: HashMap<OrderRef, Quote>,
    intents: HashMap<String, OrderRef>,
    events: HashSet<String>,
}

/// In-memory `PaymentStore` (tests, `PAYMENTS_STORE=memory` local dev).
#[derive(Default)]
pub struct MemStore(Mutex<Mem>);

impl MemStore {
    pub fn insert_order(&self, order: OrderRef, amount_minor: i64) {
        let q = Quote {
            amount_minor,
            email: None,
            payment_status: String::new(),
        };
        self.lock().orders.insert(order, q);
    }

    #[must_use]
    pub fn status(&self, order: &OrderRef) -> Option<String> {
        self.lock()
            .orders
            .get(order)
            .map(|q| q.payment_status.clone())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Mem> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

// Sync bodies wrapped in `ready()`: no awaits, so no `async fn` (clippy::unused_async_trait_impl).
impl PaymentStore for MemStore {
    fn quote(
        &self,
        order: &OrderRef,
    ) -> impl Future<Output = Result<Option<Quote>, StoreError>> + Send {
        ready(Ok(self.lock().orders.get(order).cloned()))
    }

    fn link_intent(
        &self,
        order: &OrderRef,
        intent_id: &str,
        _: i64,
        _: &str,
    ) -> impl Future<Output = Result<(), StoreError>> + Send {
        self.lock()
            .intents
            .insert(intent_id.to_owned(), order.clone());
        ready(Ok(()))
    }

    fn apply_event(
        &self,
        event_id: &str,
        _: &str,
        intent_id: &str,
        new: Zps,
    ) -> impl Future<Output = Result<Applied, StoreError>> + Send {
        ready(Ok(self.apply_sync(event_id, intent_id, new)))
    }
}

impl MemStore {
    fn apply_sync(&self, event_id: &str, intent_id: &str, new: Zps) -> Applied {
        let mut m = self.lock();
        if !m.events.insert(event_id.to_owned()) {
            return Applied::Duplicate;
        }
        let Some(order) = m.intents.get(intent_id).cloned() else {
            return Applied::UnknownIntent;
        };
        let Some(q) = m.orders.get_mut(&order) else {
            return Applied::UnknownIntent;
        };
        if !should_apply(&q.payment_status, new) {
            return Applied::Stale;
        }
        new.code().clone_into(&mut q.payment_status);
        Applied::Updated
    }
}
