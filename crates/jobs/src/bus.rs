//! Where the relay sends events: an EventBridge bus, whose rules fan out to the email sender, merchant webhooks
//! and the reporting feed.

use aws_sdk_eventbridge::Client;
use aws_sdk_eventbridge::error::DisplayErrorContext;
use aws_sdk_eventbridge::primitives::DateTime;
use aws_sdk_eventbridge::types::PutEventsRequestEntry;
use commercerack_events::OutboxEvent;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::JobsError;

/// `source` of every event; the rules match on it.
pub const SOURCE: &str = "commercerack";
/// `PutEvents` limit.
const PER_CALL: usize = 10;

/// `detail` of an event (`detail-type` is the topic). Ids only: a consumer that needs more asks for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Detail {
    /// Delivery is at-least-once: the same id is the same event.
    pub event_id: Uuid,
    pub shop_id: Uuid,
    pub topic: String,
    pub order_id: Uuid,
    pub occurred_at: chrono::DateTime<chrono::Utc>,
}

impl From<&OutboxEvent> for Detail {
    fn from(e: &OutboxEvent) -> Self {
        Self {
            event_id: e.id,
            shop_id: e.shop_id,
            topic: e.topic.clone(),
            order_id: e.aggregate_id,
            occurred_at: e.created_at,
        }
    }
}

#[derive(Clone)]
pub enum Bus {
    EventBridge {
        client: Client,
        name: String,
    },
    /// Development, and stores without a bus: events are logged and count as sent.
    Log,
}

impl Bus {
    /// Send `events`; returns the ids the bus accepted. The rest is logged and stays in the outbox.
    pub(crate) async fn send(&self, events: &[OutboxEvent]) -> Result<Vec<Uuid>, JobsError> {
        let mut accepted = Vec::with_capacity(events.len());
        for batch in events.chunks(PER_CALL) {
            match self {
                Bus::Log => {
                    for e in batch {
                        tracing::info!(event = %e.id, topic = e.topic, order = %e.aggregate_id, "event (no bus)");
                        accepted.push(e.id);
                    }
                }
                Bus::EventBridge { client, name } => {
                    accepted.extend(put(client, name, batch).await?);
                }
            }
        }
        Ok(accepted)
    }
}

async fn put(client: &Client, bus: &str, batch: &[OutboxEvent]) -> Result<Vec<Uuid>, JobsError> {
    let mut entries = Vec::with_capacity(batch.len());
    for e in batch {
        entries.push(
            PutEventsRequestEntry::builder()
                .event_bus_name(bus)
                .source(SOURCE)
                .detail_type(&e.topic)
                .detail(serde_json::to_string(&Detail::from(e))?)
                .time(DateTime::from_millis(e.created_at.timestamp_millis()))
                .build(),
        );
    }
    let results = match client.put_events().set_entries(Some(entries)).send().await {
        Ok(out) => out.entries.unwrap_or_default(),
        Err(e) => {
            // batches accepted before this one must still be marked: report, do not fail
            tracing::error!(error = %DisplayErrorContext(e), "events:PutEvents");
            return Ok(vec![]);
        }
    };
    // results come in the order of the entries; one entry can fail alone
    let mut accepted = vec![];
    for (e, r) in batch.iter().zip(&results) {
        if r.event_id.is_some() {
            accepted.push(e.id);
        } else {
            tracing::error!(event = %e.id, code = r.error_code, message = r.error_message, "event refused");
        }
    }
    Ok(accepted)
}
