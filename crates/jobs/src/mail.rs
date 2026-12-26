//! The customer email of one event. The order is read here, as it is now, inside the shop's own tenant tx; the
//! message on the bus only says which event to look at.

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
/// Database, template or SES failure; the event is then unmarked and the caller retries.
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
