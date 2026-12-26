//! The customer email of one event. The order is read here, as it is now, inside the shop's own tenant tx; the
//! message on the bus only says which event to look at.
//!
//! No mail loops: nothing here reads mail, so no answer can cause an email; an event is sent once; and the caps
//! below stop a bug that keeps creating events.

use commercerack_customer::erase::ERASED_EMAIL;
use commercerack_events::Topic;
use commercerack_notify::render::template_for;
use commercerack_notify::{Mailer, Sender, Wording, render, render_with};
use sqlx::PgPool;
use uuid::Uuid;

use crate::JobsError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Delivery {
    /// SES message id.
    Sent(String),
    /// Nothing to send, and a retry would not change that.
    Skipped(&'static str),
}

/// Most emails about one order in 24 hours, resends and parcels included.
pub const CAP_PER_ORDER_DAY: i64 = 20;
/// Most emails of one shop in an hour.
pub const CAP_PER_SHOP_HOUR: i64 = 500;

#[derive(sqlx::FromRow)]
struct Event {
    topic: String,
    aggregate_id: Uuid,
    created_at: chrono::DateTime<chrono::Utc>,
}

#[derive(sqlx::FromRow)]
struct Shop {
    name: String,
    mail_from: Option<String>,
    contact_email: Option<String>,
    subject: Option<String>,
    message: Option<String>,
}

/// Send the email of event `event_id`, once: the row stays locked while SES is called and is marked in the
/// same tx. Only a crash between SES accepting and the commit sends it again.
///
/// # Errors
/// Database, template or SES failure, or a cap reached; the event is then unmarked and the caller retries.
pub async fn deliver(
    pool: &PgPool,
    mailer: &Mailer,
    shop_id: Uuid,
    event_id: Uuid,
) -> Result<Delivery, JobsError> {
    let mut tx = commercerack_db::tenant_tx(pool, shop_id).await?;
    let event: Option<Event> = sqlx::query_as(
        "SELECT topic, aggregate_id, created_at FROM outbox_events \
         WHERE id = $1 AND emailed_at IS NULL FOR UPDATE",
    )
    .bind(event_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(event) = event else {
        return Ok(Delivery::Skipped("already sent, or no such event"));
    };
    let Some((topic, name)) = Topic::parse(&event.topic).and_then(|t| Some((t, template_for(t)?)))
    else {
        return Ok(Delivery::Skipped("topic has no email"));
    };
    let shop: Shop = sqlx::query_as(
        "SELECT s.name, s.mail_from::text, s.contact_email::text, t.subject, t.message FROM shops s \
         LEFT JOIN email_templates t ON t.shop_id = s.id AND t.name = $2 WHERE s.id = $1",
    )
    .bind(shop_id)
    .bind(name)
    .fetch_one(&mut *tx)
    .await?;
    let Some(from) = &shop.mail_from else {
        return Ok(Delivery::Skipped("shop has no sender address"));
    };
    let mut order = commercerack_order::get(&mut tx, event.aggregate_id).await?;
    if order.email.eq_ignore_ascii_case(ERASED_EMAIL) {
        return Ok(Delivery::Skipped("customer was erased"));
    }
    if order.email.eq_ignore_ascii_case(from) {
        return Ok(Delivery::Skipped(
            "customer is the shop's own sender address",
        ));
    }
    under_caps(&mut tx, shop_id, event.aggregate_id).await?;
    // one email per parcel: a later shipment must not put its tracking number in this one
    order.events.retain(|e| e.created_at <= event.created_at);
    let order = serde_json::to_value(&order)?;

    let own = shop
        .subject
        .zip(shop.message)
        .map(|(subject, message)| Wording { subject, message });
    let mail = match own {
        // if the shop's own wording fails, the customer gets the built-in one rather than nothing
        Some(own) => render_with(topic, &shop.name, &order, Some(&own)).or_else(|err| {
            tracing::warn!(%shop_id, template = name, error = %err, "own email wording failed");
            render(topic, &shop.name, &order)
        })?,
        None => render(topic, &shop.name, &order)?,
    };
    let Some(mut mail) = mail else {
        return Ok(Delivery::Skipped("topic has no email"));
    };
    mail.reply_to = shop.contact_email;
    let sender = Sender {
        shop_id,
        shop_name: &shop.name,
        from,
        event_id,
        topic,
    };
    // marked first: if the row could not be marked, nothing must be sent
    sqlx::query("UPDATE outbox_events SET emailed_at = now() WHERE id = $1")
        .bind(event_id)
        .execute(&mut *tx)
        .await?;
    let id = mailer.send(&mail, &sender).await?;
    tx.commit().await?;
    Ok(Delivery::Sent(id))
}

async fn under_caps(
    tx: &mut commercerack_db::Tx,
    shop_id: Uuid,
    order_id: Uuid,
) -> Result<(), JobsError> {
    let (order, shop): (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE aggregate_id = $2), \
                count(*) FILTER (WHERE emailed_at > now() - interval '1 hour') \
         FROM outbox_events WHERE shop_id = $1 AND emailed_at > now() - interval '1 day'",
    )
    .bind(shop_id)
    .bind(order_id)
    .fetch_one(&mut **tx)
    .await?;
    if order >= CAP_PER_ORDER_DAY {
        return Err(JobsError::MailCap("too many emails about one order today"));
    }
    if shop >= CAP_PER_SHOP_HOUR {
        return Err(JobsError::MailCap("too many emails of one shop this hour"));
    }
    Ok(())
}
