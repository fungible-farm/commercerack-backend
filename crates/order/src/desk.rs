//! Staff side of an order: search, tags, notes and shipments. Nothing here reaches the storefront, which
//! serves [`Order`] itself.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use commercerack_core::{Address, Error, new_id, normalize_tags};
use commercerack_db::{DbResultExt, Tx};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use commercerack_events::Topic;
use commercerack_inventory as inventory;

use crate::{FinancialStatus, ORDER_COLS, Order, OrderRow, by_order, hydrate_all, state};

/// An order as staff see it.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct StaffOrder {
    #[serde(flatten)]
    pub order: Order,
    pub tags: Vec<String>,
    pub notes: Vec<Note>,
    /// Shipments, oldest first. Empty for orders shipped before shipments were recorded.
    pub fulfillments: Vec<Fulfillment>,
}

#[derive(Debug, Clone, Serialize, ToSchema, sqlx::FromRow)]
pub struct Note {
    pub id: Uuid,
    /// Name at the time of writing.
    pub author: String,
    pub body: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Fulfillment {
    pub id: Uuid,
    pub tracking: Option<String>,
    pub carrier: Option<String>,
    pub lines: Vec<ShippedLine>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ShippedLine {
    /// Order line id.
    pub line_id: Uuid,
    pub quantity: i32,
}

#[derive(Debug, Clone, Default, Deserialize, utoipa::IntoParams)]
pub struct StaffOrderQuery {
    /// 1 to 250, default 50.
    pub limit: Option<i64>,
    /// Keyset cursor: last seen order id (newest first).
    pub before: Option<Uuid>,
    pub financial_status: Option<FinancialStatus>,
    /// open | closed | cancelled
    pub status: Option<String>,
    /// unfulfilled | partially_fulfilled | fulfilled
    pub fulfillment_status: Option<String>,
    pub tag: Option<String>,
    pub customer_id: Option<Uuid>,
    /// Placed at or after this moment (RFC 3339).
    pub from: Option<DateTime<Utc>>,
    /// Placed before this moment (RFC 3339).
    pub to: Option<DateTime<Utc>>,
    /// Order number (`1001` or `#1001`), or part of an email, recipient name or SKU.
    pub q: Option<String>,
}

/// Newest first.
pub async fn search(tx: &mut Tx, q: &StaffOrderQuery) -> Result<Vec<StaffOrder>, Error> {
    let text = q.q.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let number: Option<i64> = text.and_then(|s| s.strip_prefix('#').unwrap_or(s).parse().ok());
    let rows: Vec<OrderRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {ORDER_COLS} FROM orders o WHERE ($1::uuid IS NULL OR id < $1) \
         AND ($2::text IS NULL OR financial_status = $2) AND ($3::text IS NULL OR status = $3) \
         AND ($4::text IS NULL OR fulfillment_status = $4) AND ($5::text IS NULL OR tags @> ARRAY[$5]) \
         AND ($6::text IS NULL OR number = $7 OR strpos(lower(email::text), lower($6)) > 0 \
           OR EXISTS (SELECT 1 FROM order_lines l WHERE l.order_id = o.id AND strpos(lower(l.sku), lower($6)) > 0) \
           OR EXISTS (SELECT 1 FROM order_addresses a WHERE a.order_id = o.id \
                      AND strpos(lower(a.first_name || ' ' || a.last_name), lower($6)) > 0)) \
         AND ($9::uuid IS NULL OR customer_id = $9) AND ($10::timestamptz IS NULL OR created_at >= $10) \
         AND ($11::timestamptz IS NULL OR created_at < $11) \
         ORDER BY id DESC LIMIT $8"
    )))
    .bind(q.before)
    .bind(q.financial_status.map(FinancialStatus::as_str))
    .bind(q.status.as_deref())
    .bind(q.fulfillment_status.as_deref())
    .bind(q.tag.as_deref())
    .bind(text)
    .bind(number)
    .bind(q.limit.unwrap_or(50).clamp(1, 250))
    .bind(q.customer_id)
    .bind(q.from)
    .bind(q.to)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    let orders = hydrate_all(tx, rows).await?;
    with_staff_side(tx, orders).await
}

pub async fn get(tx: &mut Tx, id: Uuid) -> Result<StaffOrder, Error> {
    let o = crate::get(tx, id).await?;
    let mut one = with_staff_side(tx, vec![o]).await?;
    one.pop().ok_or(Error::NotFound)
}

/// Tags, notes and shipments of all `orders`: three statements, however many orders.
async fn with_staff_side(tx: &mut Tx, orders: Vec<Order>) -> Result<Vec<StaffOrder>, Error> {
    let ids: Vec<Uuid> = orders.iter().map(|o| o.id).collect();
    let tags: Vec<(Uuid, Vec<String>)> =
        sqlx::query_as("SELECT id, tags FROM orders WHERE id = ANY($1)")
            .bind(&ids)
            .fetch_all(&mut **tx)
            .await
            .db()?;
    let mut tags: HashMap<Uuid, Vec<String>> = tags.into_iter().collect();
    let notes: Vec<(Uuid, Uuid, String, String, DateTime<Utc>)> = sqlx::query_as(
        "SELECT order_id, id, author, body, created_at FROM order_notes WHERE order_id = ANY($1) ORDER BY id",
    )
    .bind(&ids)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    let mut notes = by_order(
        notes
            .into_iter()
            .map(|(order, id, author, body, created_at)| {
                (
                    order,
                    Note {
                        id,
                        author,
                        body,
                        created_at,
                    },
                )
            }),
    );
    #[allow(clippy::type_complexity)]
    let shipped: Vec<(
        Uuid,
        Uuid,
        Option<String>,
        Option<String>,
        DateTime<Utc>,
        sqlx::types::Json<Vec<ShippedLine>>,
    )> = sqlx::query_as(
        "SELECT f.order_id, f.id, f.tracking, f.carrier, f.created_at, \
           jsonb_agg(jsonb_build_object('line_id', l.order_line_id, 'quantity', l.quantity) ORDER BY l.order_line_id) \
         FROM fulfillments f JOIN fulfillment_lines l ON l.fulfillment_id = f.id \
         WHERE f.order_id = ANY($1) GROUP BY f.id ORDER BY f.created_at, f.id",
    )
    .bind(&ids)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    let mut shipped = by_order(shipped.into_iter().map(
        |(order, id, tracking, carrier, created_at, lines)| {
            (
                order,
                Fulfillment {
                    id,
                    tracking,
                    carrier,
                    lines: lines.0,
                    created_at,
                },
            )
        },
    ));
    Ok(orders
        .into_iter()
        .map(|order| StaffOrder {
            tags: tags.remove(&order.id).unwrap_or_default(),
            notes: notes.remove(&order.id).unwrap_or_default(),
            fulfillments: shipped.remove(&order.id).unwrap_or_default(),
            order,
        })
        .collect())
}

pub async fn add_note(
    tx: &mut Tx,
    shop_id: Uuid,
    id: Uuid,
    author: &str,
    body: &str,
) -> Result<StaffOrder, Error> {
    let body = body.trim();
    if body.is_empty() || body.chars().count() > 5000 {
        return Err(Error::invalid("a note has 1 to 5000 characters"));
    }
    crate::lock(tx, id).await?; // 404 for an unknown order
    sqlx::query(
        "INSERT INTO order_notes (id, shop_id, order_id, author, body) VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(new_id())
    .bind(shop_id)
    .bind(id)
    .bind(author)
    .bind(body)
    .execute(&mut **tx)
    .await
    .db()?;
    get(tx, id).await
}

/// Fields staff may change on a placed order; absent = unchanged.
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
pub struct OrderPatch {
    /// Replaces all tags: up to 20, 1 to 40 characters each, stored in lower case.
    pub tags: Option<Vec<String>>,
    /// Where the order's emails go.
    pub email: Option<String>,
    /// Only while nothing has shipped. Shipping and tax are not recalculated.
    pub shipping_address: Option<Address>,
}

pub async fn patch(
    tx: &mut Tx,
    shop_id: Uuid,
    id: Uuid,
    p: &OrderPatch,
) -> Result<StaffOrder, Error> {
    let (_, fulfillment, _) = crate::lock(tx, id).await?;
    if let Some(tags) = &p.tags {
        sqlx::query("UPDATE orders SET tags = $2 WHERE id = $1")
            .bind(id)
            .bind(normalize_tags(tags)?)
            .execute(&mut **tx)
            .await
            .db()?;
    }
    if let Some(email) = &p.email {
        let email = commercerack_core::email::normalize_email(email);
        if !validator::ValidateEmail::validate_email(&&*email) {
            return Err(Error::invalid("email is not valid"));
        }
        sqlx::query("UPDATE orders SET email = $2 WHERE id = $1")
            .bind(id)
            .bind(&email)
            .execute(&mut **tx)
            .await
            .db()?;
        crate::event(tx, shop_id, id, "email_changed", serde_json::json!({})).await?;
    }
    if let Some(a) = &p.shipping_address {
        if fulfillment != "unfulfilled" {
            return Err(Error::conflict(
                "the address cannot change after something has shipped",
            ));
        }
        validator::Validate::validate(a).map_err(|e| Error::invalid(e.to_string()))?;
        sqlx::query("DELETE FROM order_addresses WHERE order_id = $1 AND kind = 'shipping'")
            .bind(id)
            .execute(&mut **tx)
            .await
            .db()?;
        crate::insert_address(tx, shop_id, id, "shipping", a).await?;
        crate::event(tx, shop_id, id, "address_changed", serde_json::json!({})).await?;
    }
    get(tx, id).await
}

/// One parcel leaving the building.
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
pub struct Shipment {
    /// Chosen by the caller, so that a repeated request ships once.
    pub id: Option<Uuid>,
    /// Absent: everything not shipped yet.
    pub lines: Option<Vec<ShippedLine>>,
    pub tracking: Option<String>,
    pub carrier: Option<String>,
}

fn label(v: Option<&str>) -> Result<Option<&str>, Error> {
    let v = v.map(str::trim).filter(|s| !s.is_empty());
    if v.is_some_and(|s| s.chars().count() > 200) {
        return Err(Error::invalid(
            "tracking and carrier have at most 200 characters",
        ));
    }
    Ok(v)
}

/// Order lines with `(line, variant, still to ship)`, checked against the wanted quantities.
fn pick(
    open: &[(Uuid, Option<Uuid>, i32)],
    want: Option<&[ShippedLine]>,
) -> Result<Vec<(Uuid, Option<Uuid>, i32)>, Error> {
    let Some(want) = want else {
        return Ok(open.iter().copied().filter(|l| l.2 > 0).collect());
    };
    let mut out: Vec<(Uuid, Option<Uuid>, i32)> = Vec::with_capacity(want.len());
    for w in want {
        let Some(&(line, variant, left)) = open.iter().find(|l| l.0 == w.line_id) else {
            return Err(Error::invalid("a line does not belong to this order"));
        };
        if out.iter().any(|l| l.0 == line) {
            return Err(Error::invalid("a line is listed twice"));
        }
        if w.quantity < 1 {
            return Err(Error::invalid("quantity must be at least 1"));
        }
        if w.quantity > left {
            return Err(Error::conflict(format!("only {left} left to ship")));
        }
        out.push((line, variant, w.quantity));
    }
    if out.is_empty() {
        return Err(Error::invalid("nothing to ship"));
    }
    Ok(out)
}

/// Ship some or all of what is left. Repeating a shipment `id` changes nothing.
pub async fn ship(tx: &mut Tx, shop_id: Uuid, id: Uuid, s: &Shipment) -> Result<Order, Error> {
    let (tracking, carrier) = (label(s.tracking.as_deref())?, label(s.carrier.as_deref())?);
    let (status, fstatus, _) = crate::lock(tx, id).await?;
    if let Some(sid) = s.id {
        let known: Option<Uuid> =
            sqlx::query_scalar("SELECT order_id FROM fulfillments WHERE id = $1")
                .bind(sid)
                .fetch_optional(&mut **tx)
                .await
                .db()?;
        match known {
            Some(o) if o == id => return crate::get(tx, id).await, // repeated request
            Some(_) => return Err(Error::conflict("shipment id belongs to another order")),
            None => {}
        }
    }
    if s.id.is_none() && s.lines.is_none() && status == "open" && fstatus == "fulfilled" {
        return crate::get(tx, id).await; // repeated "ship everything"
    }
    state::check_fulfill(&status, &fstatus).map_err(Error::conflict)?;
    let open: Vec<(Uuid, Option<Uuid>, i32)> = sqlx::query_as(
        "SELECT id, variant_id, quantity - fulfilled_qty FROM order_lines WHERE order_id = $1 ORDER BY id",
    )
    .bind(id)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    let lines = pick(&open, s.lines.as_deref())?;
    let stock: Vec<(Uuid, i32)> = lines
        .iter()
        .filter_map(|(_, variant, n)| variant.map(|v| (v, *n)))
        .collect();
    inventory::fulfill(tx, shop_id, &stock, &format!("order:{id}")).await?;
    let sid = s.id.unwrap_or_else(new_id);
    sqlx::query(
        "INSERT INTO fulfillments (id, shop_id, order_id, tracking, carrier) VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(sid)
    .bind(shop_id)
    .bind(id)
    .bind(tracking)
    .bind(carrier)
    .execute(&mut **tx)
    .await
    .db()?;
    let (ids, qty): (Vec<Uuid>, Vec<i32>) = lines.iter().map(|l| (l.0, l.2)).unzip();
    sqlx::query(
        "INSERT INTO fulfillment_lines (shop_id, fulfillment_id, order_line_id, quantity) \
         SELECT $1, $2, * FROM unnest($3::uuid[], $4::int[])",
    )
    .bind(shop_id)
    .bind(sid)
    .bind(&ids)
    .bind(&qty)
    .execute(&mut **tx)
    .await
    .db()?;
    sqlx::query(
        "UPDATE order_lines l SET fulfilled_qty = l.fulfilled_qty + n.qty \
         FROM unnest($1::uuid[], $2::int[]) AS n(id, qty) WHERE l.id = n.id",
    )
    .bind(&ids)
    .bind(&qty)
    .execute(&mut **tx)
    .await
    .db()?;
    sqlx::query(
        "UPDATE orders SET fulfillment_status = CASE WHEN EXISTS (SELECT 1 FROM order_lines \
           WHERE order_id = $1 AND quantity > fulfilled_qty) THEN 'partially_fulfilled' ELSE 'fulfilled' END WHERE id = $1",
    )
    .bind(id)
    .execute(&mut **tx)
    .await
    .db()?;
    let shipped: i32 = qty.iter().sum();
    crate::event(
        tx,
        shop_id,
        id,
        "fulfilled",
        serde_json::json!({ "tracking": tracking, "carrier": carrier, "quantity": shipped }),
    )
    .await?;
    crate::emit(tx, shop_id, Topic::OrderFulfilled, id).await
}

/// Emails staff can send again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum OrderEmail {
    Confirmation,
    /// With the tracking number of the latest shipment.
    Shipped,
}

/// Queue an email for the customer again, to the order's current address.
pub async fn resend(
    tx: &mut Tx,
    shop_id: Uuid,
    id: Uuid,
    email: OrderEmail,
) -> Result<StaffOrder, Error> {
    let (status, fulfillment, _) = crate::lock(tx, id).await?;
    if status == "cancelled" {
        return Err(Error::conflict("the order is cancelled"));
    }
    let erased: bool = sqlx::query_scalar("SELECT email = $2::citext FROM orders WHERE id = $1")
        .bind(id)
        .bind(commercerack_customer::erase::ERASED_EMAIL)
        .fetch_one(&mut **tx)
        .await
        .db()?;
    if erased {
        return Err(Error::conflict("this customer's data was erased"));
    }
    let topic = match email {
        OrderEmail::Confirmation => Topic::EmailConfirmation,
        OrderEmail::Shipped if fulfillment == "unfulfilled" => {
            return Err(Error::conflict("nothing has shipped yet"));
        }
        OrderEmail::Shipped => Topic::ResendShipped,
    };
    crate::event(
        tx,
        shop_id,
        id,
        "email_resent",
        serde_json::json!({ "email": email }),
    )
    .await?;
    crate::emit(tx, shop_id, topic, id).await?;
    get(tx, id).await
}

#[cfg(test)]
mod tests {
    use super::{ShippedLine, label, pick};
    use uuid::Uuid;

    #[test]
    fn picks_only_what_is_left() {
        let id = Uuid::from_u128;
        let open = [(id(1), Some(id(9)), 2), (id(2), None, 0), (id(3), None, 1)];
        let line = |n, quantity| ShippedLine {
            line_id: id(n),
            quantity,
        };
        assert_eq!(pick(&open, None).expect("all"), [open[0], open[2]]);
        assert_eq!(
            pick(&open, Some(&[line(1, 1)])).expect("one"),
            [(id(1), Some(id(9)), 1)]
        );
        assert_eq!(pick(&open, Some(&[line(1, 2)])).expect("two")[0].2, 2);
        for bad in [
            vec![],
            vec![line(1, 3)],
            vec![line(1, 0)],
            vec![line(2, 1)],
            vec![line(4, 1)],
            vec![line(1, 1), line(1, 1)],
        ] {
            assert!(pick(&open, Some(&bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn labels_are_trimmed_and_bounded() {
        assert_eq!(label(Some(" 1Z ")).expect("ok"), Some("1Z"));
        assert_eq!(label(Some(" ")).expect("ok"), None);
        assert!(label(Some(&"x".repeat(200))).is_ok());
        assert!(label(Some(&"x".repeat(201))).is_err());
    }
}
