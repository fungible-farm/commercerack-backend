//! commercerack-events: transactional outbox.
//!
//! `publish` inserts into `outbox_events` inside the caller's `tenant_tx`, so an event exists iff the
//! state change committed. A row holds ids only, never customer data: consumers load the order themselves in
//! a `tenant_tx` of the event's shop.
//!
//! The relay `claim`s undispatched rows across tenants with `FOR UPDATE SKIP LOCKED` as role `crk_relay`,
//! sends them on, and `mark_dispatched`s the accepted ones in the same tx: a crash before commit sends them
//! again (at-least-once).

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
    /// The confirmation email is due: the order was paid for or authorized, or staff asked for it again. Its
    /// own topic, so that webhooks and reports do not see a second order.
    #[serde(rename = "email.order_confirmation")]
    EmailConfirmation,
    /// Staff asked for the shipping email again.
    #[serde(rename = "email.shipped")]
    ResendShipped,
}

impl Topic {
    pub const ALL: [Topic; 7] = [
        Topic::OrderCreated,
        Topic::OrderPaid,
        Topic::OrderFulfilled,
        Topic::OrderCancelled,
        Topic::PaymentAnomaly,
        Topic::EmailConfirmation,
        Topic::ResendShipped,
    ];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Topic::OrderCreated => "order.created",
            Topic::OrderPaid => "order.paid",
            Topic::OrderFulfilled => "order.fulfilled",
            Topic::OrderCancelled => "order.cancelled",
            Topic::PaymentAnomaly => "payment.anomaly",
            Topic::EmailConfirmation => "email.order_confirmation",
            Topic::ResendShipped => "email.shipped",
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
    /// The order.
    pub aggregate_id: Uuid,
    pub created_at: DateTime<Utc>,
}

/// Append an event in the caller's tenant tx (RLS checks `shop_id`).
pub async fn publish(
    tx: &mut Tx,
    shop_id: Uuid,
    topic: Topic,
    aggregate_id: Uuid,
) -> Result<Uuid, Error> {
    let id = new_id();
    sqlx::query(
        "INSERT INTO outbox_events (id, shop_id, topic, aggregate_id) VALUES ($1, $2, $3, $4)",
    )
    .bind(id)
    .bind(shop_id)
    .bind(topic.as_str())
    .bind(aggregate_id)
    .execute(&mut **tx)
    .await
    .db()?;
    Ok(id)
}

/// Relay: lock up to `limit` undispatched events (all tenants, oldest first) until the tx ends.
/// Concurrent relays get disjoint batches (SKIP LOCKED). Run on a plain (non-tenant) tx; the login role must
/// be a member of crk_relay.
pub async fn claim(tx: &mut Tx, limit: i64) -> Result<Vec<OutboxEvent>, Error> {
    relay_role(tx).await?;
    let rows = sqlx::query_as(
        "SELECT id, shop_id, topic, aggregate_id, created_at FROM outbox_events \
         WHERE dispatched_at IS NULL ORDER BY id LIMIT $1 FOR UPDATE SKIP LOCKED",
    )
    .bind(limit)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    sqlx::query("RESET ROLE").execute(&mut **tx).await.db()?;
    Ok(rows)
}

/// Relay: record that `ids`, claimed in this tx, were sent on.
pub async fn mark_dispatched(tx: &mut Tx, ids: &[Uuid]) -> Result<(), Error> {
    relay_role(tx).await?;
    sqlx::query("UPDATE outbox_events SET dispatched_at = now() WHERE id = ANY($1)")
        .bind(ids)
        .execute(&mut **tx)
        .await
        .db()?;
    sqlx::query("RESET ROLE").execute(&mut **tx).await.db()?;
    Ok(())
}

async fn relay_role(tx: &mut Tx) -> Result<(), Error> {
    sqlx::query("SET LOCAL ROLE crk_relay")
        .execute(&mut **tx)
        .await
        .db()?;
    Ok(())
}

/// Events for one aggregate in the caller's tenant tx (admin timeline / tests).
pub async fn for_aggregate(tx: &mut Tx, aggregate_id: Uuid) -> Result<Vec<OutboxEvent>, Error> {
    sqlx::query_as(
        "SELECT id, shop_id, topic, aggregate_id, created_at FROM outbox_events \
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
