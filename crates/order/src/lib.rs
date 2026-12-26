//! commercerack-order: checkout (cart → order snapshot + inventory commit), order queries,
//! cancellation, fulfillment and payment recording via the financial state machine.

/// Financial state machine and status rules: shared with the browser, see `commercerack-rules`.
pub mod desk;
pub use commercerack_rules::order as state;

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use commercerack_cart as cart;
use commercerack_core::{Address, Currency, Error, Money, money::parse_currency, new_id};
use commercerack_customer as customer;
use commercerack_db::{DbResultExt, Tx};
use commercerack_discount as discount;
use commercerack_events::{self as events, Topic};
use commercerack_giftcard as giftcard;
use commercerack_inventory as inventory;
use commercerack_shipping as shipping;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

pub use state::{FinancialStatus, Outcome, PaymentEvent};

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct OrderLine {
    pub id: Uuid,
    pub variant_id: Option<Uuid>,
    pub product_id: Option<Uuid>,
    pub sku: Option<String>,
    pub title: String,
    pub variant_title: String,
    pub unit_price: Money,
    pub quantity: i32,
    pub total: Money,
    pub fulfilled_quantity: i32,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct OrderEvent {
    pub kind: String,
    pub data: serde_json::Value,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Order {
    pub id: Uuid,
    /// Human order number, per shop, starting at 1001.
    pub number: i64,
    pub customer_id: Option<Uuid>,
    pub email: String,
    pub currency: String,
    pub subtotal: Money,
    pub shipping: Money,
    pub tax: Money,
    pub discount: Money,
    pub total: Money,
    pub paid: Money,
    pub refunded: Money,
    /// open | closed | cancelled
    pub status: String,
    pub financial_status: FinancialStatus,
    /// unfulfilled | partially_fulfilled | fulfilled
    pub fulfillment_status: String,
    pub shipping_address: Option<Address>,
    pub lines: Vec<OrderLine>,
    pub events: Vec<OrderEvent>,
    pub cancelled_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

/// Event kinds a shopper may see (owner decision 2026-12-26, allow-list): anything else on the timeline
/// (`payment_anomaly`, `refund_required`, `auto_refund*`, `restocked`, staff edits, …) is for operators.
pub const SHOPPER_EVENTS: &[&str] = &["placed", "payment", "fulfilled", "cancelled"];

impl Order {
    /// The storefront view: only `SHOPPER_EVENTS` on the timeline.
    #[must_use]
    pub fn for_shopper(mut self) -> Self {
        self.events
            .retain(|e| SHOPPER_EVENTS.contains(&e.kind.as_str()));
        self
    }
}

#[derive(Debug, Clone, Default, Deserialize, utoipa::IntoParams)]
pub struct OrderQuery {
    pub limit: Option<i64>,
    /// Keyset cursor: last seen order id (newest first).
    pub before: Option<Uuid>,
    pub financial_status: Option<FinancialStatus>,
    pub status: Option<String>,
}

#[derive(sqlx::FromRow)]
struct OrderRow {
    id: Uuid,
    number: i64,
    customer_id: Option<Uuid>,
    email: String,
    currency: String,
    subtotal_minor: i64,
    shipping_minor: i64,
    tax_minor: i64,
    discount_minor: i64,
    total_minor: i64,
    paid_minor: i64,
    refunded_minor: i64,
    status: String,
    financial_status: String,
    fulfillment_status: String,
    cancelled_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
}

const ORDER_COLS: &str = "id, number, customer_id, email::text AS email, currency, subtotal_minor, shipping_minor, tax_minor, \
    discount_minor, total_minor, paid_minor, refunded_minor, status, financial_status, fulfillment_status, cancelled_at, created_at";

/// Place an order from a cart. Idempotent per cart: a completed cart returns its existing order.
/// One tx: lock cart → reprice from catalog → commit inventory → insert order snapshot → redeem discount +
/// debit gift cards → complete cart → order number (last lock) → events; zero total → paid.
pub async fn checkout(
    tx: &mut Tx,
    shop_id: Uuid,
    cart_id: Uuid,
    who: Option<Uuid>,
) -> Result<Order, Error> {
    let c = cart::get_for_checkout(tx, cart_id, who).await?;
    if c.status != "open" {
        let id: Option<Uuid> = sqlx::query_scalar("SELECT id FROM orders WHERE cart_id = $1")
            .bind(cart_id)
            .fetch_optional(&mut **tx)
            .await
            .db()?;
        return get(
            tx,
            id.ok_or_else(|| Error::conflict("cart closed without order"))?,
        )
        .await;
    }
    if c.lines.is_empty() {
        return Err(Error::invalid("cart is empty"));
    }
    let email = c
        .email
        .clone()
        .ok_or_else(|| Error::invalid("email is required"))?;
    let ship = c
        .shipping_address
        .clone()
        .ok_or_else(|| Error::invalid("shipping_address is required"))?;
    preflight(tx, &c, cart_id, who).await?;
    let signed_in = c.customer_id.or(who); // a guest row from ensure_guest is not a sign-in
    let customer_id = match signed_in {
        Some(id) => id,
        None => customer::ensure_guest(tx, shop_id, &email).await?,
    };
    let id = new_id();
    // Order numbers are per shop and gapless, so taking one locks the `shops` row until commit. Insert
    // with a unique placeholder and take the real number last, after every lock that can wait
    // (stock, discount, gift cards): concurrent checkouts in a shop overlap instead of queueing.
    let placeholder: i64 = sqlx::query_scalar("SELECT -nextval('order_number_placeholder_seq')")
        .fetch_one(&mut **tx)
        .await
        .db()?;
    let reference = format!("order:{id}");
    let qty: Vec<(Uuid, i32)> = c.lines.iter().map(|l| (l.variant_id, l.quantity)).collect();
    inventory::commit(tx, shop_id, &qty, &reference).await?;
    let t = &c.totals;
    insert_order(tx, shop_id, id, placeholder, &c, customer_id, &email).await?;
    insert_lines(tx, shop_id, id, &c.lines).await?;
    insert_address(tx, shop_id, id, "shipping", &ship).await?;
    event(
        tx,
        shop_id,
        id,
        "placed",
        serde_json::json!({ "cart_id": cart_id, "shipping_rate": c.shipping_rate, "tax_lines": c.tax_lines, "discount_codes": c.discount_codes }),
    )
    .await?;
    for d in &c.discount_codes {
        // atomic: usage limit + once-per-customer under concurrency (409 → whole checkout rolls back)
        discount::repo::redeem(
            tx,
            shop_id,
            d.discount_id,
            id,
            signed_in,
            &ship,
            d.amount.amount_minor,
        )
        .await?;
    }
    let (taken, refs) = debit_gift_cards(tx, shop_id, id, &c.gift_cards).await?;
    cart::mark_completed(tx, cart_id).await?;
    assign_number(tx, shop_id, id).await?;
    let placed = emit(tx, shop_id, Topic::OrderCreated, id).await?;
    if taken > 0 {
        record_payment(
            tx,
            shop_id,
            id,
            PaymentEvent::Captured {
                amount_minor: taken,
            },
            &refs,
        )
        .await?;
    }
    let free = t.total.amount_minor == 0;
    if free {
        settle_zero_total(tx, shop_id, id).await?;
    }
    if taken == 0 && !free {
        Ok(placed)
    } else {
        get(tx, id).await
    }
}

/// Refuse `order` when its customer placed more than `max` orders within the hour that nobody paid: each holds
/// stock. Call it in the checkout's tx. 0 = no limit.
///
/// # Errors
/// `RateLimited`; the caller rolls the checkout back.
pub async fn check_unpaid(tx: &mut Tx, order: &Order, max: u32) -> Result<(), Error> {
    if max == 0 || order.financial_status != FinancialStatus::Pending {
        return Ok(());
    }
    // checkouts of one customer take turns here, so none of them misses the others' orders
    sqlx::query("SELECT 1 FROM customers WHERE id = $1 FOR NO KEY UPDATE")
        .bind(order.customer_id)
        .execute(&mut **tx)
        .await
        .db()?;
    let unpaid: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM orders WHERE customer_id = $1 AND status = 'open' \
           AND financial_status = 'pending' AND created_at > now() - interval '1 hour'",
    )
    .bind(order.customer_id)
    .fetch_one(&mut **tx)
    .await
    .db()?;
    if unpaid > i64::from(max) {
        return Err(Error::RateLimited);
    }
    Ok(())
}

/// Take the shop's next order number (row lock on `shops` until commit) and set it on the order.
async fn assign_number(tx: &mut Tx, shop_id: Uuid, id: Uuid) -> Result<(), Error> {
    let number: i64 = sqlx::query_scalar(
        "UPDATE shops SET order_seq = order_seq + 1 WHERE id = $1 RETURNING order_seq",
    )
    .bind(shop_id)
    .fetch_one(&mut **tx)
    .await
    .db()?;
    sqlx::query("UPDATE orders SET number = $2 WHERE id = $1")
        .bind(id)
        .bind(number)
        .execute(&mut **tx)
        .await
        .db()?;
    Ok(())
}

/// Debit the cart's gift cards (row-locked, so concurrent orders never overspend a card). Returns the
/// sum taken and the tender reference (`gift_card:<last4>,…`), recorded as one capture by the caller.
/// A card spent concurrently covers less; the rest stays `amount_due` for the card/wallet payment. A card
/// emptied (or disabled) concurrently fails `redeem` with 409: the shopper retries on a re-priced cart.
async fn debit_gift_cards(
    tx: &mut Tx,
    shop_id: Uuid,
    order_id: Uuid,
    cards: &[cart::AppliedGiftCard],
) -> Result<(i64, String), Error> {
    let mut taken = 0i64;
    let mut refs = Vec::new();
    // Redeem in id order so concurrent checkouts lock in the same order.
    let mut ordered: Vec<_> = cards.iter().filter(|g| g.amount.amount_minor > 0).collect();
    ordered.sort_unstable_by_key(|g| g.id);
    for g in ordered {
        // > 0: `redeem` takes min(want, balance) from a usable card, whose balance is positive
        let t = giftcard::repo::redeem(tx, shop_id, g.id, order_id, g.amount.amount_minor).await?;
        taken = taken.saturating_add(t);
        refs.push(format!("gift_card:{}", g.last4));
    }
    Ok((taken, refs.join(",")))
}

/// Nothing to collect (100 % discount, free shipping): the order is paid at checkout and `order.paid`
/// fires. The state machine rejects `Captured{0}`, so this is its own timeline entry.
async fn settle_zero_total(tx: &mut Tx, shop_id: Uuid, id: Uuid) -> Result<(), Error> {
    sqlx::query(
        "UPDATE orders SET financial_status = 'paid' WHERE id = $1 AND financial_status = 'pending' AND total_minor = 0",
    )
    .bind(id)
    .execute(&mut **tx)
    .await
    .db()?;
    event(
        tx,
        shop_id,
        id,
        "payment",
        serde_json::json!({ "event": { "type": "zero_total" }, "reference": "zero_total", "outcome": "paid" }),
    )
    .await?;
    confirm(tx, shop_id, id).await?;
    emit(tx, shop_id, Topic::OrderPaid, id).await?;
    Ok(())
}

/// Queue the confirmation email, once per order. Only when the order is paid for (or authorized): anyone can
/// place an unpaid order with somebody else's address. The caller holds the order's lock.
async fn confirm(tx: &mut Tx, shop_id: Uuid, id: Uuid) -> Result<(), Error> {
    let queued = events::for_aggregate(tx, id)
        .await?
        .iter()
        .any(|e| e.topic == Topic::EmailConfirmation.as_str());
    if !queued {
        events::publish(tx, shop_id, Topic::EmailConfirmation, id).await?;
    }
    Ok(())
}

/// Cart-level checks before any write: shipping rate, product availability, discount still applies.
async fn preflight(
    tx: &mut Tx,
    c: &cart::Cart,
    cart_id: Uuid,
    who: Option<Uuid>,
) -> Result<(), Error> {
    // Shops with no rates configured ship free; otherwise a rate valid for the address is required.
    if c.shipping_rate.is_none() && shipping::repo::any_rates(tx).await? {
        let available = cart::shipping_rates(tx, cart_id, who).await?;
        return Err(Error::invalid(if available.is_empty() {
            "no shipping rates for this address"
        } else {
            "shipping_rate_id is required (see GET /carts/{id}/shipping_rates)"
        }));
    }
    let inactive: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM cart_lines l JOIN variants v ON v.id = l.variant_id JOIN products p ON p.id = v.product_id \
         WHERE l.cart_id = $1 AND p.status <> 'active'",
    )
    .bind(cart_id)
    .fetch_one(&mut **tx)
    .await
    .db()?;
    if inactive > 0 {
        return Err(Error::invalid("cart contains unavailable products"));
    }
    if let Some(m) = c.discount_codes.iter().find_map(|d| d.message.clone()) {
        return Err(Error::conflict(m)); // 409 like a lost usage race: shopper removes the code or fixes the cart
    }
    Ok(())
}

/// Load the order and append it to the outbox under `topic` (same tx as the change).
async fn emit(tx: &mut Tx, shop_id: Uuid, topic: Topic, id: Uuid) -> Result<Order, Error> {
    let o = get(tx, id).await?;
    events::publish(tx, shop_id, topic, id).await?;
    Ok(o)
}

async fn insert_order(
    tx: &mut Tx,
    shop_id: Uuid,
    id: Uuid,
    number: i64,
    c: &cart::Cart,
    customer_id: Uuid,
    email: &str,
) -> Result<(), Error> {
    let t = &c.totals;
    sqlx::query(
        "INSERT INTO orders (id, shop_id, number, cart_id, customer_id, email, currency, subtotal_minor, shipping_minor, tax_minor, discount_minor, total_minor) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
    )
    .bind(id)
    .bind(shop_id)
    .bind(number)
    .bind(c.id)
    .bind(customer_id)
    .bind(email)
    .bind(&c.currency)
    .bind(t.subtotal.amount_minor)
    .bind(t.shipping.amount_minor)
    .bind(t.tax.amount_minor)
    .bind(t.discount.amount_minor)
    .bind(t.total.amount_minor)
    .execute(&mut **tx)
    .await
    .db()?;
    Ok(())
}

async fn insert_lines(
    tx: &mut Tx,
    shop_id: Uuid,
    id: Uuid,
    lines: &[cart::CartLine],
) -> Result<(), Error> {
    for l in lines {
        sqlx::query(
            "INSERT INTO order_lines (id, shop_id, order_id, variant_id, product_id, sku, title, variant_title, unit_price_minor, quantity, total_minor) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
        )
        .bind(new_id())
        .bind(shop_id)
        .bind(id)
        .bind(l.variant_id)
        .bind(l.product_id)
        .bind(&l.sku)
        .bind(&l.product_title)
        .bind(&l.variant_title)
        .bind(l.unit_price.amount_minor)
        .bind(l.quantity)
        .bind(l.line_total.amount_minor)
        .execute(&mut **tx)
        .await
        .db()?;
    }
    Ok(())
}

async fn insert_address(
    tx: &mut Tx,
    shop_id: Uuid,
    id: Uuid,
    kind: &str,
    ship: &Address,
) -> Result<(), Error> {
    sqlx::query(
        "INSERT INTO order_addresses (shop_id, order_id, kind, first_name, last_name, company, line1, line2, city, region, postal_code, country, phone) \
         VALUES ($1, $2, $13, $3, $4, $5, $6, $7, $8, $9, $10, upper($11), $12)",
    )
    .bind(shop_id)
    .bind(id)
    .bind(&ship.first_name)
    .bind(&ship.last_name)
    .bind(&ship.company)
    .bind(&ship.line1)
    .bind(&ship.line2)
    .bind(&ship.city)
    .bind(&ship.region)
    .bind(&ship.postal_code)
    .bind(&ship.country)
    .bind(&ship.phone)
    .bind(kind)
    .execute(&mut **tx)
    .await
    .db()?;
    Ok(())
}

/// Append an entry to the order timeline (`Order.events`), e.g. a payments anomaly for operators.
pub async fn annotate(
    tx: &mut Tx,
    shop_id: Uuid,
    order_id: Uuid,
    kind: &str,
    data: serde_json::Value,
) -> Result<(), Error> {
    event(tx, shop_id, order_id, kind, data).await
}

async fn event(
    tx: &mut Tx,
    shop_id: Uuid,
    order_id: Uuid,
    kind: &str,
    data: serde_json::Value,
) -> Result<(), Error> {
    sqlx::query(
        "INSERT INTO order_events (id, shop_id, order_id, kind, data) VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(new_id())
    .bind(shop_id)
    .bind(order_id)
    .bind(kind)
    .bind(data)
    .execute(&mut **tx)
    .await
    .db()?;
    Ok(())
}

pub async fn get(tx: &mut Tx, id: Uuid) -> Result<Order, Error> {
    let r: OrderRow = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {ORDER_COLS} FROM orders WHERE id = $1"
    )))
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .db()?
    .ok_or(Error::NotFound)?;
    hydrate(tx, r).await
}

pub async fn list(
    tx: &mut Tx,
    customer_id: Option<Uuid>,
    q: &OrderQuery,
) -> Result<Vec<Order>, Error> {
    let rows: Vec<OrderRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {ORDER_COLS} FROM orders WHERE ($1::uuid IS NULL OR customer_id = $1) AND ($2::uuid IS NULL OR id < $2) \
         AND ($3::text IS NULL OR financial_status = $3) AND ($4::text IS NULL OR status = $4) ORDER BY id DESC LIMIT $5"
    )))
    .bind(customer_id)
    .bind(q.before)
    .bind(q.financial_status.map(FinancialStatus::as_str))
    .bind(q.status.as_deref())
    .bind(q.limit.unwrap_or(50).clamp(1, 250))
    .fetch_all(&mut **tx)
    .await
    .db()?;
    hydrate_all(tx, rows).await
}

async fn hydrate(tx: &mut Tx, r: OrderRow) -> Result<Order, Error> {
    let mut one = hydrate_all(tx, vec![r]).await?;
    one.pop().ok_or(Error::NotFound)
}

#[derive(sqlx::FromRow)]
struct LineRow {
    order_id: Uuid,
    id: Uuid,
    variant_id: Option<Uuid>,
    product_id: Option<Uuid>,
    sku: Option<String>,
    title: String,
    variant_title: String,
    unit_price_minor: i64,
    quantity: i32,
    total_minor: i64,
    fulfilled_qty: i32,
}

/// Rows with the id of their order, as lists per order; each list keeps the order of the rows.
fn by_order<T>(rows: impl IntoIterator<Item = (Uuid, T)>) -> HashMap<Uuid, Vec<T>> {
    let mut m: HashMap<Uuid, Vec<T>> = HashMap::new();
    for (id, t) in rows {
        m.entry(id).or_default().push(t);
    }
    m
}

/// Lines, address and timeline of all `rows`: three statements, however many orders. Keeps their order.
async fn hydrate_all(tx: &mut Tx, rows: Vec<OrderRow>) -> Result<Vec<Order>, Error> {
    let ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
    let lines: Vec<LineRow> = sqlx::query_as(
        "SELECT order_id, id, variant_id, product_id, sku, title, variant_title, unit_price_minor, quantity, \
           total_minor, fulfilled_qty FROM order_lines WHERE order_id = ANY($1) ORDER BY id",
    )
    .bind(&ids)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    let mut lines = by_order(lines.into_iter().map(|l| (l.order_id, l)));
    let addresses: Vec<(Uuid, sqlx::types::Json<Address>)> = sqlx::query_as(
        "SELECT order_id, to_jsonb(a) - 'shop_id' - 'order_id' - 'kind' - 'created_at' - 'updated_at' \
         FROM order_addresses a WHERE order_id = ANY($1) AND kind = 'shipping'",
    )
    .bind(&ids)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    let mut addresses: HashMap<Uuid, Address> =
        addresses.into_iter().map(|(id, a)| (id, a.0)).collect();
    let events: Vec<(Uuid, String, serde_json::Value, DateTime<Utc>)> = sqlx::query_as(
        "SELECT order_id, kind, data, created_at FROM order_events WHERE order_id = ANY($1) ORDER BY created_at, id",
    )
    .bind(&ids)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    let mut events = by_order(events.into_iter().map(|(id, kind, data, created_at)| {
        (
            id,
            OrderEvent {
                kind,
                data,
                created_at,
            },
        )
    }));
    rows.into_iter()
        .map(|r| {
            let lines = lines.remove(&r.id).unwrap_or_default();
            let events = events.remove(&r.id).unwrap_or_default();
            let address = addresses.remove(&r.id);
            assemble(r, lines, address, events)
        })
        .collect()
}

fn assemble(
    r: OrderRow,
    lines: Vec<LineRow>,
    shipping_address: Option<Address>,
    events: Vec<OrderEvent>,
) -> Result<Order, Error> {
    let cur: Currency = parse_currency(&r.currency)?;
    let m = |a| Money::new(a, cur);
    Ok(Order {
        id: r.id,
        number: r.number,
        customer_id: r.customer_id,
        email: r.email,
        subtotal: m(r.subtotal_minor),
        shipping: m(r.shipping_minor),
        tax: m(r.tax_minor),
        discount: m(r.discount_minor),
        total: m(r.total_minor),
        paid: m(r.paid_minor),
        refunded: m(r.refunded_minor),
        currency: r.currency,
        status: r.status,
        financial_status: FinancialStatus::parse(&r.financial_status)
            .ok_or_else(|| Error::Internal("bad financial_status".into()))?,
        fulfillment_status: r.fulfillment_status,
        shipping_address,
        lines: lines
            .into_iter()
            .map(|l| OrderLine {
                id: l.id,
                variant_id: l.variant_id,
                product_id: l.product_id,
                sku: l.sku,
                title: l.title,
                variant_title: l.variant_title,
                unit_price: m(l.unit_price_minor),
                quantity: l.quantity,
                total: m(l.total_minor),
                fulfilled_quantity: l.fulfilled_qty,
            })
            .collect(),
        events,
        cancelled_at: r.cancelled_at,
        created_at: r.created_at,
    })
}

async fn lock(tx: &mut Tx, id: Uuid) -> Result<(String, String, state::Fin), Error> {
    let r: (String, String, String, i64, i64, i64) = sqlx::query_as(
        "SELECT status, fulfillment_status, financial_status, total_minor, paid_minor, refunded_minor FROM orders WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .db()?
    .ok_or(Error::NotFound)?;
    let status = FinancialStatus::parse(&r.2)
        .ok_or_else(|| Error::Internal("bad financial_status".into()))?;
    Ok((
        r.0,
        r.1,
        state::Fin {
            status,
            total_minor: r.3,
            paid_minor: r.4,
            refunded_minor: r.5,
        },
    ))
}

/// Unfulfilled quantities per variant.
async fn open_qty(tx: &mut Tx, id: Uuid) -> Result<Vec<(Uuid, i32)>, Error> {
    sqlx::query_as("SELECT variant_id, quantity - fulfilled_qty FROM order_lines WHERE order_id = $1 AND variant_id IS NOT NULL AND quantity > fulfilled_qty")
        .bind(id)
        .fetch_all(&mut **tx)
        .await
        .db()
}

/// Paid money that has not gone back and is not promised to a refund still waiting for its provider.
async fn held(tx: &mut Tx, id: Uuid, fin: state::Fin) -> Result<i64, Error> {
    let pending: i64 = sqlx::query_scalar(
        "SELECT COALESCE(sum(amount_minor), 0)::bigint FROM refunds WHERE order_id = $1 AND status = 'pending'",
    )
    .bind(id)
    .fetch_one(&mut **tx)
    .await
    .db()?;
    Ok((fin.paid_minor - fin.refunded_minor - pending).max(0))
}

/// Cancel an open order: release committed stock, give the discount use back, credit gift card tender;
/// void the payment if no money moved. Paid orders stay paid (refund separately). Stripe is reconciled
/// by the worker's payments sweep (`commercerack_payments::sweep`): it cancels the order's open intents,
/// and a capture that still arrives is flagged by the webhook and refunded.
pub async fn cancel(tx: &mut Tx, shop_id: Uuid, id: Uuid, reason: &str) -> Result<Order, Error> {
    let (status, fstatus, fin) = lock(tx, id).await?;
    if status == "cancelled" {
        return get(tx, id).await;
    }
    state::check_cancel(&status, &fstatus).map_err(Error::conflict)?;
    let qty = open_qty(tx, id).await?;
    inventory::release(tx, shop_id, &qty, &format!("order:{id}")).await?;
    discount::repo::release_order(tx, id).await?;
    // gift card tender goes back to the cards; card/wallet money is refunded via the provider
    let held = held(tx, id, fin).await?;
    let credited = giftcard::repo::refund_order(tx, shop_id, id, held).await?;
    let fin = if credited > 0 {
        let out = record_payment(
            tx,
            shop_id,
            id,
            PaymentEvent::Refunded {
                amount_minor: credited,
            },
            "gift_card",
        )
        .await?;
        // the card was credited in this tx: an order that does not take the refund must undo it
        if !matches!(out, Outcome::Applied(_)) {
            return Err(Error::Internal(
                "gift card refund not taken by the order".into(),
            ));
        }
        lock(tx, id).await?.2
    } else {
        fin
    };
    let fin_status = match state::apply(fin, PaymentEvent::Voided) {
        Outcome::Applied(f) => f.status,
        _ => fin.status,
    };
    sqlx::query("UPDATE orders SET status = 'cancelled', cancelled_at = now(), financial_status = $2 WHERE id = $1")
        .bind(id)
        .bind(fin_status.as_str())
        .execute(&mut **tx)
        .await
        .db()?;
    event(
        tx,
        shop_id,
        id,
        "cancelled",
        serde_json::json!({ "reason": reason }),
    )
    .await?;
    emit(tx, shop_id, Topic::OrderCancelled, id).await
}

/// Storefront payer check (payments gap 3): may this caller pay order `id`?
/// Yes for the signed-in customer the order belongs to, or for whoever presents the order's cart id
/// (the guest's capability, as in `GET /carts/{id}/order`) unless that cart is bound to another customer.
/// Anything else is `NotFound`, so order ids are not an existence oracle.
pub async fn authorize_payer(
    tx: &mut Tx,
    id: Uuid,
    who: Option<Uuid>,
    cart_capability: Option<Uuid>,
) -> Result<(), Error> {
    let row: Option<(Option<Uuid>, Option<Uuid>, Option<Uuid>)> = sqlx::query_as(
        // `c.id`: a deleted cart opens nothing; its owner is not known any more
        "SELECT o.customer_id, c.id, c.customer_id FROM orders o \
         LEFT JOIN carts c ON c.id = o.cart_id WHERE o.id = $1",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .db()?;
    let (owner, cart, cart_owner) = row.ok_or(Error::NotFound)?;
    if may_pay(owner, cart, cart_owner, who, cart_capability) {
        Ok(())
    } else {
        Err(Error::NotFound)
    }
}

/// Pure rule behind [`authorize_payer`].
#[must_use]
pub fn may_pay(
    owner: Option<Uuid>,
    cart: Option<Uuid>,
    cart_owner: Option<Uuid>,
    who: Option<Uuid>,
    cart_capability: Option<Uuid>,
) -> bool {
    let signed_in_owner = who.is_some() && who == owner;
    let holds_cart = cart_capability.is_some()
        && cart_capability == cart
        && cart_owner.is_none_or(|o| Some(o) == who);
    signed_in_owner || holds_cart
}

/// Amount still to collect, for payment providers (`OrderAmounts` in commercerack-payments).
/// `None` when the order cannot take payment (cancelled / voided / already paid).
pub async fn amount_due(tx: &mut Tx, id: Uuid) -> Result<Option<Money>, Error> {
    let r: Option<(String, String, String, i64, i64)> =
        sqlx::query_as("SELECT status, financial_status, currency, total_minor, paid_minor FROM orders WHERE id = $1")
            .bind(id)
            .fetch_optional(&mut **tx)
            .await
            .db()?;
    let (status, fin, cur, total, paid) = r.ok_or(Error::NotFound)?;
    let payable =
        status == "open" && matches!(fin.as_str(), "pending" | "authorized" | "partially_paid");
    let currency = parse_currency(&cur)?;
    Ok(payable
        .then(|| Money::new(total - paid, currency))
        .filter(|m| m.amount_minor > 0))
}

/// Apply a provider-reported payment event. `reference` = provider id (e.g. Stripe `pi_…`), kept in the timeline.
/// Returns the outcome; `Rejected` is also recorded so operators can see anomalies.
pub async fn record_payment(
    tx: &mut Tx,
    shop_id: Uuid,
    id: Uuid,
    ev: PaymentEvent,
    reference: &str,
) -> Result<Outcome, Error> {
    let (status, _, fin) = lock(tx, id).await?;
    // A cancelled order never takes more money: a late capture/authorization is rejected (the
    // payments sweep flags it for refund). Refunded/Voided/Failed still go through the state
    // machine — cancel() records a gift-card Refunded before it sets status.
    let out = if status == "cancelled"
        && matches!(
            ev,
            PaymentEvent::Captured { .. } | PaymentEvent::Authorized { .. }
        ) {
        Outcome::Rejected
    } else {
        state::apply(fin, ev)
    };
    if let Outcome::Applied(f) = out {
        sqlx::query("UPDATE orders SET financial_status = $2, paid_minor = $3, refunded_minor = $4 WHERE id = $1")
            .bind(id)
            .bind(f.status.as_str())
            .bind(f.paid_minor)
            .bind(f.refunded_minor)
            .execute(&mut **tx)
            .await
            .db()?;
    }
    event(
        tx,
        shop_id,
        id,
        "payment",
        serde_json::json!({ "event": ev, "reference": reference, "outcome": out }),
    )
    .await?;
    if matches!(
        (ev, out),
        (
            PaymentEvent::Authorized { .. } | PaymentEvent::Captured { .. },
            Outcome::Applied(_)
        )
    ) {
        confirm(tx, shop_id, id).await?;
    }
    if becomes_paid(fin.status, out) {
        emit(tx, shop_id, Topic::OrderPaid, id).await?;
    }
    Ok(out)
}

/// `order.paid` fires once: on the transition into `paid`, not on later events while paid.
#[must_use]
pub fn becomes_paid(before: FinancialStatus, out: Outcome) -> bool {
    matches!(out, Outcome::Applied(f) if f.status == FinancialStatus::Paid && before != FinancialStatus::Paid)
}

#[cfg(test)]
mod tests {
    use super::{FinancialStatus as S, Outcome, becomes_paid, state::Fin};

    fn applied(status: S) -> Outcome {
        Outcome::Applied(Fin {
            status,
            total_minor: 10,
            paid_minor: 10,
            refunded_minor: 0,
        })
    }

    #[test]
    fn paid_event_only_on_transition_into_paid() {
        assert!(becomes_paid(S::Pending, applied(S::Paid)));
        assert!(becomes_paid(S::PartiallyPaid, applied(S::Paid)));
        assert!(!becomes_paid(S::Paid, applied(S::Paid)));
        assert!(!becomes_paid(S::Pending, applied(S::PartiallyPaid)));
        assert!(!becomes_paid(S::Pending, Outcome::Rejected));
        assert!(!becomes_paid(S::Pending, Outcome::Ignored));
    }

    #[test]
    fn may_pay_rules() {
        use super::may_pay;
        let (alice, bob, cart) = (
            Some(uuid::Uuid::from_u128(1)),
            Some(uuid::Uuid::from_u128(2)),
            Some(uuid::Uuid::from_u128(3)),
        );
        let other_cart = Some(uuid::Uuid::from_u128(4));
        // signed-in owner, with or without the cart id
        assert!(may_pay(alice, cart, alice, alice, None));
        assert!(may_pay(alice, cart, alice, alice, cart));
        // guest cart (unbound): the cart id is the capability, signed in or not
        assert!(may_pay(bob, cart, None, None, cart));
        assert!(may_pay(bob, cart, None, alice, cart));
        // refused: id alone, wrong cart, another customer, bound cart presented by others
        assert!(!may_pay(alice, cart, alice, None, None));
        assert!(!may_pay(bob, cart, None, None, other_cart));
        assert!(!may_pay(alice, cart, alice, bob, None));
        assert!(!may_pay(alice, cart, alice, bob, cart));
        assert!(!may_pay(alice, cart, alice, None, cart));
        // orders without an owner / cart (admin-created) are not storefront-payable
        assert!(!may_pay(None, None, None, None, None));
        assert!(!may_pay(None, None, None, alice, None));
    }
}
