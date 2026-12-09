//! Persistence ports + impls. `PgStore` targets `migrations/`; `MemStore` is the test double.
//! 🤓 when commercerack-db lands: queries run inside `commercerack_db::tenant_tx` (RLS on shop_id).

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use async_trait::async_trait;
use serde::Serialize;
use sqlx::PgPool;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::status::{IntentStatus, Transition, Txn};

/// What an order still owes. Implemented by commercerack-order; the browser never supplies amounts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AmountDue {
    pub amount_minor: i64,
    /// ISO 4217, uppercase.
    pub currency: String,
}

#[async_trait]
pub trait OrderAmounts: Send + Sync {
    async fn amount_due(
        &self,
        shop_id: Uuid,
        order_id: Uuid,
    ) -> Result<Option<AmountDue>, StoreError>;
}

#[derive(Debug, Clone)]
pub struct NewIntent {
    pub id: Uuid,
    pub shop_id: Uuid,
    pub order_id: Uuid,
    pub stripe_intent_id: String,
    pub amount_minor: i64,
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

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

#[async_trait]
pub trait PaymentStore: Send + Sync {
    /// Statuses of every intent already created for the order.
    async fn order_intents(
        &self,
        shop_id: Uuid,
        order_id: Uuid,
    ) -> Result<Vec<IntentStatus>, StoreError>;

    /// Insert, or no-op if `stripe_intent_id` exists (Stripe idempotent replay).
    async fn insert_intent(&self, i: NewIntent) -> Result<(), StoreError>;

    /// Atomically: de-dup `event_id`, move intent status forward, upsert the ledger row.
    async fn apply(
        &self,
        event_id: &str,
        event_type: &str,
        t: &Transition,
    ) -> Result<Applied, StoreError>;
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

    /// # Errors
    /// Migration failure.
    pub async fn migrate(&self) -> Result<(), sqlx::migrate::MigrateError> {
        sqlx::migrate!("./migrations").run(&self.pool).await
    }
}

#[async_trait]
impl PaymentStore for PgStore {
    async fn order_intents(
        &self,
        shop_id: Uuid,
        order_id: Uuid,
    ) -> Result<Vec<IntentStatus>, StoreError> {
        Ok(sqlx::query_scalar(
            "SELECT status FROM payment_intents WHERE shop_id = $1 AND order_id = $2",
        )
        .bind(shop_id)
        .bind(order_id)
        .fetch_all(&self.pool)
        .await?)
    }

    async fn insert_intent(&self, i: NewIntent) -> Result<(), StoreError> {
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
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn apply(
        &self,
        event_id: &str,
        event_type: &str,
        t: &Transition,
    ) -> Result<Applied, StoreError> {
        let mut tx = self.pool.begin().await?;
        let fresh = sqlx::query(
            "INSERT INTO stripe_events (id, event_type) VALUES ($1, $2) ON CONFLICT DO NOTHING",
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
        let row: Option<(Uuid, Uuid, IntentStatus)> = sqlx::query_as(
            "SELECT id, shop_id, status FROM payment_intents WHERE stripe_intent_id = $1 FOR UPDATE",
        )
        .bind(&t.stripe_intent_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((intent_id, shop_id, current)) = row else {
            tx.commit().await?; // keep the event row: an intent we never created is not ours
            return Ok(Applied::UnknownIntent);
        };
        let mut changed = false;
        if let Some(new) = t.status.filter(|n| current.can_transition(*n)) {
            sqlx::query("UPDATE payment_intents SET status = $2, updated_at = now() WHERE id = $1")
                .bind(intent_id)
                .bind(new)
                .execute(&mut *tx)
                .await?;
            changed = true;
        }
        if let Some(x) = &t.txn {
            upsert_txn(&mut tx, shop_id, intent_id, x).await?;
            changed = true;
        }
        tx.commit().await?;
        Ok(if changed {
            Applied::Updated
        } else {
            Applied::Stale
        })
    }
}

async fn upsert_txn(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    shop_id: Uuid,
    intent_id: Uuid,
    x: &Txn,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO payment_transactions \
           (id, shop_id, payment_intent_id, kind, status, amount_minor, currency, stripe_object_id, failure_code) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) \
         ON CONFLICT (stripe_object_id, kind) DO UPDATE SET \
           status = EXCLUDED.status, amount_minor = EXCLUDED.amount_minor, \
           failure_code = EXCLUDED.failure_code, updated_at = now()",
    )
    .bind(Uuid::now_v7())
    .bind(shop_id)
    .bind(intent_id)
    .bind(x.kind)
    .bind(x.status)
    .bind(x.amount_minor)
    .bind(&x.currency)
    .bind(&x.stripe_object_id)
    .bind(&x.failure_code)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

// ---------------------------------------------------------------- memory

#[derive(Default)]
struct Mem {
    due: HashMap<(Uuid, Uuid), AmountDue>,
    intents: HashMap<String, (NewIntent, IntentStatus)>,
    txns: HashMap<(String, String), Txn>,
    events: HashSet<String>,
}

/// In-memory `PaymentStore` + `OrderAmounts` for tests.
#[derive(Default)]
pub struct MemStore(Mutex<Mem>);

impl MemStore {
    pub fn set_due(&self, shop_id: Uuid, order_id: Uuid, due: AmountDue) {
        self.lock().due.insert((shop_id, order_id), due);
    }

    #[must_use]
    pub fn intent_status(&self, stripe_intent_id: &str) -> Option<IntentStatus> {
        self.lock().intents.get(stripe_intent_id).map(|(_, s)| *s)
    }

    #[must_use]
    pub fn txns(&self) -> Vec<Txn> {
        let mut v: Vec<Txn> = self.lock().txns.values().cloned().collect();
        v.sort_by(|a, b| a.stripe_object_id.cmp(&b.stripe_object_id));
        v
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Mem> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn apply_sync(&self, event_id: &str, t: &Transition) -> Applied {
        let mut m = self.lock();
        if !m.events.insert(event_id.to_owned()) {
            return Applied::Duplicate;
        }
        let Some((_, cur)) = m.intents.get_mut(&t.stripe_intent_id) else {
            return Applied::UnknownIntent;
        };
        let mut changed = false;
        if let Some(new) = t.status.filter(|n| cur.can_transition(*n)) {
            *cur = new;
            changed = true;
        }
        if let Some(x) = &t.txn {
            m.txns.insert(
                (x.stripe_object_id.clone(), format!("{:?}", x.kind)),
                x.clone(),
            );
            changed = true;
        }
        if changed {
            Applied::Updated
        } else {
            Applied::Stale
        }
    }
}

#[async_trait]
impl OrderAmounts for MemStore {
    async fn amount_due(
        &self,
        shop_id: Uuid,
        order_id: Uuid,
    ) -> Result<Option<AmountDue>, StoreError> {
        Ok(self.lock().due.get(&(shop_id, order_id)).cloned())
    }
}

#[async_trait]
impl PaymentStore for MemStore {
    async fn order_intents(
        &self,
        shop_id: Uuid,
        order_id: Uuid,
    ) -> Result<Vec<IntentStatus>, StoreError> {
        Ok(self
            .lock()
            .intents
            .values()
            .filter(|(i, _)| i.shop_id == shop_id && i.order_id == order_id)
            .map(|(_, s)| *s)
            .collect())
    }

    async fn insert_intent(&self, i: NewIntent) -> Result<(), StoreError> {
        self.lock()
            .intents
            .entry(i.stripe_intent_id.clone())
            .or_insert((i, IntentStatus::RequiresPaymentMethod));
        Ok(())
    }

    async fn apply(&self, event_id: &str, _: &str, t: &Transition) -> Result<Applied, StoreError> {
        Ok(self.apply_sync(event_id, t))
    }
}
