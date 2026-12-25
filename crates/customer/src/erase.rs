//! Erase a customer's personal data (GDPR article 17, Australian Privacy Principle 11.2).
//!
//! Orders stay, because books and tax returns need them: number, lines, amounts, dates, and the country and
//! region that decided the tax. Everything that names the person goes, in one transaction:
//! account, login links and sessions, addresses, tags, notes; on their orders the email, name, street, staff
//! notes and refund reasons; their carts; the keys that remember who used a once-per-customer discount;
//! copies of their orders in the outbox and the mail queue.
//!
//! Not reached from here: database backups, sent emails, log files, and records held by the payment provider.

use commercerack_core::Error;
use commercerack_db::{DbResultExt, Tx};
use uuid::Uuid;

use crate::desk;

/// Email of an erased customer's orders. `.invalid` never receives mail (RFC 2606).
pub const ERASED_EMAIL: &str = "erased@erased.invalid";

/// Erase customer `id`. Leaves the tx without its `crk_app` role: commit it, run nothing else in it.
///
/// # Errors
/// Conflict while an order of theirs is open and not fully shipped: it still needs the address.
pub async fn erase(tx: &mut Tx, shop_id: Uuid, id: Uuid) -> Result<(), Error> {
    desk::lock(tx, id).await?;
    let orders: Vec<(Uuid, Option<Uuid>, bool)> = sqlx::query_as(
        "SELECT id, cart_id, status = 'open' AND fulfillment_status <> 'fulfilled' \
         FROM orders WHERE customer_id = $1 ORDER BY id FOR UPDATE",
    )
    .bind(id)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    let open = orders.iter().filter(|o| o.2).count();
    if open > 0 {
        return Err(Error::conflict(format!(
            "ship or cancel their open orders first: {open}"
        )));
    }
    let carts: Vec<Uuid> = orders.iter().filter_map(|o| o.1).collect();
    let orders: Vec<Uuid> = orders.iter().map(|o| o.0).collect();

    sqlx::query("UPDATE orders SET email = $2 WHERE id = ANY($1)")
        .bind(&orders)
        .bind(ERASED_EMAIL)
        .execute(&mut **tx)
        .await
        .db()?;
    for sql in [
        "UPDATE order_addresses SET first_name = '', last_name = '', company = '', line1 = '', line2 = '', \
           city = '', postal_code = '', phone = '' WHERE order_id = ANY($1)",
        "DELETE FROM order_notes WHERE order_id = ANY($1)",
        "UPDATE refunds SET reason = '' WHERE order_id = ANY($1)",
        "UPDATE discount_redemptions SET once_key = NULL, address_key = NULL WHERE order_id = ANY($1)",
    ] {
        sqlx::query(sql)
            .bind(&orders)
            .execute(&mut **tx)
            .await
            .db()?;
    }
    sqlx::query(
        "UPDATE carts SET email = NULL, shipping_address = NULL WHERE id = ANY($1) OR customer_id = $2 \
           OR (customer_id IS NULL AND email = (SELECT email FROM customers WHERE id = $2))",
    )
    .bind(&carts)
    .bind(id)
    .execute(&mut **tx)
    .await
    .db()?;
    // files uploaded but not applied yet would bring them back
    sqlx::query(
        "DELETE FROM import_rows WHERE data->>'kind' = 'customer' \
           AND (data->>'email')::citext = (SELECT email FROM customers WHERE id = $1)",
    )
    .bind(id)
    .execute(&mut **tx)
    .await
    .db()?;
    // addresses, login links and notes cascade; orders and carts keep no customer
    sqlx::query("DELETE FROM customers WHERE id = $1")
        .bind(id)
        .execute(&mut **tx)
        .await
        .db()?;

    // sessions, the outbox and the mail queue are out of reach for request code
    sqlx::query("RESET ROLE").execute(&mut **tx).await.db()?;
    sqlx::query(
        "DELETE FROM sessions WHERE shop_id = $1 AND kind = 'customer' AND subject_id = $2",
    )
    .bind(shop_id)
    .bind(id)
    .execute(&mut **tx)
    .await
    .db()?;
    let events: Vec<String> = sqlx::query_scalar(
        "DELETE FROM outbox_events WHERE shop_id = $1 AND aggregate_id = ANY($2) RETURNING id::text",
    )
    .bind(shop_id)
    .bind(&orders)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    // the worker makes this table on its first start
    let queue: bool = sqlx::query_scalar("SELECT to_regclass('apalis.jobs') IS NOT NULL")
        .fetch_one(&mut **tx)
        .await
        .db()?;
    if queue {
        sqlx::query("DELETE FROM apalis.jobs WHERE idempotency_key = ANY($1)")
            .bind(&events)
            .execute(&mut **tx)
            .await
            .db()?;
    }
    Ok(())
}
