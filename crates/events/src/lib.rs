//! commercerack-events: transactional outbox.
//!
//! `publish` inserts into `outbox_events` inside the caller's `tenant_tx`, so an event exists iff the
//! state change committed. `drain` (relay only) claims undispatched rows across tenants with
//! `FOR UPDATE SKIP LOCKED` as role `crk_relay` and marks them dispatched in the caller's tx: the caller
//! enqueues the work in the same tx, so a crash before commit re-delivers (at-least-once).

use chrono::{DateTime, Utc};
use commercerack_core::{Error, new_id};
use commercerack_db::{DbResultExt, Tx};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Event topics (`<aggregate>.<verb>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Topic {
    #[serde(rename = "order.created")]
    OrderCreated,
    #[serde(rename = "order.paid")]
    OrderPaid,
    #[serde(rename = "order.fulfilled")]
    OrderFulfilled,
    #[serde(rename = "order.cancelled")]
    OrderCancelled,
    /// Money moved that the ledger cannot attribute to the order (e.g. a lost dispute of an
    /// over-payment): operator attention, no customer email.
    #[serde(rename = "payment.anomaly")]
    PaymentAnomaly,
}

impl Topic {
    pub const ALL: [Topic; 5] = [
        Topic::OrderCreated,
        Topic::OrderPaid,
        Topic::OrderFulfilled,
        Topic::OrderCancelled,
        Topic::PaymentAnomaly,
    ];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Topic::OrderCreated => "order.created",
            Topic::OrderPaid => "order.paid",
            Topic::OrderFulfilled => "order.fulfilled",
            Topic::OrderCancelled => "order.cancelled",
            Topic::PaymentAnomaly => "payment.anomaly",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Topic> {
        Topic::ALL.into_iter().find(|t| t.as_str() == s)
    }
}

/// One outbox row as handed to consumers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct OutboxEvent {
    pub id: Uuid,
    pub shop_id: Uuid,
    pub topic: String,
    pub aggregate_id: Uuid,
    pub payload: serde_json::Value,
    pub created_at: DateTime<Utc>,
}

/// Append an event in the caller's tenant tx (RLS checks `shop_id`).
pub async fn publish<P: Serialize + ?Sized>(
    tx: &mut Tx,
    shop_id: Uuid,
    topic: Topic,
    aggregate_id: Uuid,
    payload: &P,
) -> Result<Uuid, Error> {
    let id = new_id();
    let payload = serde_json::to_value(payload).map_err(|e| Error::Internal(e.to_string()))?;
    sqlx::query(
        "INSERT INTO outbox_events (id, shop_id, topic, aggregate_id, payload) VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(id)
    .bind(shop_id)
    .bind(topic.as_str())
    .bind(aggregate_id)
    .bind(payload)
    .execute(&mut **tx)
    .await
    .db()?;
    Ok(id)
}

/// Relay: claim up to `limit` undispatched events (all tenants, oldest first), mark them dispatched.
/// Concurrent relays get disjoint batches (SKIP LOCKED). Role is reset afterwards so the caller can
/// enqueue in the same tx. Run on a plain (non-tenant) tx; the login role must be a member of crk_relay.
pub async fn drain(tx: &mut Tx, limit: i64) -> Result<Vec<OutboxEvent>, Error> {
    sqlx::query("SET LOCAL ROLE crk_relay")
        .execute(&mut **tx)
        .await
        .db()?;
    let rows: Vec<OutboxEvent> = sqlx::query_as(
        "UPDATE outbox_events o SET dispatched_at = now() FROM ( \
           SELECT id FROM outbox_events WHERE dispatched_at IS NULL ORDER BY id LIMIT $1 FOR UPDATE SKIP LOCKED \
         ) c WHERE o.id = c.id \
         RETURNING o.id, o.shop_id, o.topic, o.aggregate_id, o.payload, o.created_at",
    )
    .bind(limit)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    sqlx::query("RESET ROLE").execute(&mut **tx).await.db()?;
    let mut rows = rows;
    rows.sort_by_key(|e| e.id); // RETURNING order is unspecified
    Ok(rows)
}

/// Events for one aggregate in the caller's tenant tx (admin timeline / tests).
pub async fn for_aggregate(tx: &mut Tx, aggregate_id: Uuid) -> Result<Vec<OutboxEvent>, Error> {
    sqlx::query_as(
        "SELECT id, shop_id, topic, aggregate_id, payload, created_at FROM outbox_events \
         WHERE aggregate_id = $1 ORDER BY id",
    )
    .bind(aggregate_id)
    .fetch_all(&mut **tx)
    .await
    .db()
}

#[cfg(test)]
mod tests {
    use super::Topic;

    #[test]
    fn topic_round_trips_and_matches_serde() {
        for t in Topic::ALL {
            assert_eq!(Topic::parse(t.as_str()), Some(t));
            assert_eq!(
                serde_json::to_value(t).expect("ser"),
                serde_json::json!(t.as_str())
            );
        }
        assert_eq!(Topic::parse("order.shipped"), None);
    }
}
