//! commercerack-cart: carts and lines, priced live from the catalog (server-side; the client never sends prices).
//! 🤓 pricing order (legacy CART2 checklist): subtotal → discounts → shipping → tax. Discounts are not yet
//! implemented (always 0). Shipping = the selected rate if it still quotes for the address (commercerack-shipping);
//! tax = destination rates on subtotal (+ shipping where taxable) (commercerack-tax). No address → both 0.

use chrono::{DateTime, Utc};
use commercerack_core::{Address, Currency, Error, Money, money::parse_currency};
use commercerack_db::{DbResultExt, Tx};
use commercerack_inventory as inventory;
use commercerack_shipping as shipping;
use commercerack_tax as tax;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;
use validator::Validate;

pub const MAX_QTY: i32 = 1000;

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct CartLine {
    pub variant_id: Uuid,
    pub product_id: Uuid,
    pub product_title: String,
    pub product_handle: String,
    pub variant_title: String,
    pub sku: Option<String>,
    pub quantity: i32,
    pub unit_price: Money,
    pub line_total: Money,
    /// Sellable stock; `null` = unlimited.
    pub available: Option<i64>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Totals {
    pub subtotal: Money,
    pub discount: Money,
    pub shipping: Money,
    pub tax: Money,
    pub total: Money,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Cart {
    pub id: Uuid,
    pub customer_id: Option<Uuid>,
    pub email: Option<String>,
    pub currency: String,
    pub shipping_address: Option<Address>,
    pub status: String,
    pub lines: Vec<CartLine>,
    pub item_count: i64,
    /// Sum of variant weight × quantity, grams.
    pub weight_g: i64,
    /// Selected rate (`PATCH {shipping_rate_id}`), re-quoted live; `null` if none or no longer available.
    pub shipping_rate: Option<shipping::RateQuote>,
    /// Breakdown of `totals.tax`.
    pub tax_lines: Vec<tax::TaxLine>,
    pub totals: Totals,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Deserialize, Validate, ToSchema)]
pub struct AddLine {
    pub variant_id: Uuid,
    #[validate(range(min = 1, max = 1000))]
    pub quantity: i32,
}

#[derive(Debug, Clone, Deserialize, Validate, ToSchema)]
pub struct SetQuantity {
    /// `0` removes the line.
    #[validate(range(min = 0, max = 1000))]
    pub quantity: i32,
}

#[derive(Debug, Clone, Default, Deserialize, Validate, ToSchema)]
pub struct CartPatch {
    #[validate(email)]
    pub email: Option<String>,
    #[validate(nested)]
    pub shipping_address: Option<Address>,
    /// A `rate_id` from `GET /carts/{id}/shipping_rates`; must quote for the cart's address.
    pub shipping_rate_id: Option<Uuid>,
}

/// Sum of line totals with overflow checks. Empty → zero.
pub fn subtotal(currency: Currency, lines: &[CartLine]) -> Result<Money, Error> {
    lines.iter().try_fold(Money::zero(currency), |acc, l| {
        acc.checked_add(l.line_total)
    })
}

/// total = subtotal + shipping + tax (discount not yet implemented → 0).
pub fn totals(subtotal: Money, shipping: Money, tax: Money) -> Result<Totals, Error> {
    Ok(Totals {
        total: subtotal.checked_add(shipping)?.checked_add(tax)?,
        subtotal,
        discount: Money::zero(subtotal.currency),
        shipping,
        tax,
    })
}

#[derive(sqlx::FromRow)]
struct CartRow {
    id: Uuid,
    customer_id: Option<Uuid>,
    email: Option<String>,
    currency: String,
    shipping_address: Option<sqlx::types::Json<Address>>,
    shipping_rate_id: Option<Uuid>,
    status: String,
    updated_at: DateTime<Utc>,
}

pub async fn create(
    tx: &mut Tx,
    shop_id: Uuid,
    currency: Currency,
    customer_id: Option<Uuid>,
) -> Result<Cart, Error> {
    let id = Uuid::new_v4(); // unguessable: the id is the guest's bearer capability
    let email: Option<String> = match customer_id {
        Some(c) => sqlx::query_scalar("SELECT email::text FROM customers WHERE id = $1")
            .bind(c)
            .fetch_optional(&mut **tx)
            .await
            .db()?,
        None => None,
    };
    sqlx::query(
        "INSERT INTO carts (id, shop_id, customer_id, email, currency) VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(id)
    .bind(shop_id)
    .bind(customer_id)
    .bind(email)
    .bind(currency.code())
    .execute(&mut **tx)
    .await
    .db()?;
    get(tx, id, customer_id).await
}

/// Load a cart. A cart bound to a customer is only visible to that customer.
async fn row(tx: &mut Tx, id: Uuid, who: Option<Uuid>, lock: bool) -> Result<CartRow, Error> {
    let sql = if lock {
        "SELECT id, customer_id, email::text AS email, currency, shipping_address, shipping_rate_id, status, updated_at FROM carts WHERE id = $1 FOR UPDATE"
    } else {
        "SELECT id, customer_id, email::text AS email, currency, shipping_address, shipping_rate_id, status, updated_at FROM carts WHERE id = $1"
    };
    let r: CartRow = sqlx::query_as(sql)
        .bind(id)
        .fetch_optional(&mut **tx)
        .await
        .db()?
        .ok_or(Error::NotFound)?;
    match r.customer_id {
        Some(owner) if Some(owner) != who => Err(Error::NotFound), // don't reveal existence
        _ => Ok(r),
    }
}

async fn open_row(tx: &mut Tx, id: Uuid, who: Option<Uuid>) -> Result<CartRow, Error> {
    let r = row(tx, id, who, true).await?;
    if r.status == "open" {
        Ok(r)
    } else {
        Err(Error::conflict("cart is already checked out"))
    }
}

pub async fn get(tx: &mut Tx, id: Uuid, who: Option<Uuid>) -> Result<Cart, Error> {
    let r = row(tx, id, who, false).await?;
    build(tx, r).await
}

/// Locked, open cart for checkout (caller's tx holds the row lock until commit).
pub async fn get_for_checkout(tx: &mut Tx, id: Uuid, who: Option<Uuid>) -> Result<Cart, Error> {
    let r = row(tx, id, who, true).await?;
    build(tx, r).await
}

async fn build(tx: &mut Tx, r: CartRow) -> Result<Cart, Error> {
    let currency = parse_currency(&r.currency)?;
    #[allow(clippy::type_complexity)]
    let rows: Vec<(Uuid, Uuid, String, String, String, Option<String>, i32, i64, i32)> = sqlx::query_as(
        "SELECT l.variant_id, p.id, p.title, p.handle::text, v.title, v.sku, l.quantity, v.price_minor, v.weight_g \
         FROM cart_lines l JOIN variants v ON v.id = l.variant_id JOIN products p ON p.id = v.product_id \
         WHERE l.cart_id = $1 ORDER BY l.created_at, l.variant_id",
    )
    .bind(r.id)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    let stock = inventory::sellable(tx, &rows.iter().map(|l| l.0).collect::<Vec<_>>()).await?;
    let weight_g = rows
        .iter()
        .map(|l| i64::from(l.8) * i64::from(l.6))
        .sum::<i64>();
    let lines = rows
        .into_iter()
        .map(
            |(
                variant_id,
                product_id,
                product_title,
                product_handle,
                variant_title,
                sku,
                quantity,
                price,
                _weight,
            )| {
                let unit_price = Money::new(price, currency);
                Ok(CartLine {
                    available: stock.get(&variant_id).copied().flatten(),
                    line_total: unit_price.checked_mul(i64::from(quantity))?,
                    variant_id,
                    product_id,
                    product_title,
                    product_handle,
                    variant_title,
                    sku,
                    quantity,
                    unit_price,
                })
            },
        )
        .collect::<Result<Vec<_>, Error>>()?;
    let subtotal = subtotal(currency, &lines)?;
    let address = r.shipping_address.map(|j| j.0);
    let (shipping_rate, tax) = match &address {
        Some(a) => {
            let rate = match r.shipping_rate_id {
                Some(sel) => quotes(tx, a, subtotal, weight_g)
                    .await?
                    .into_iter()
                    .find(|q| q.rate_id == sel),
                None => None,
            };
            let ship = rate.as_ref().map_or(Money::zero(currency), |q| q.price);
            let rates = tax::repo::for_country(tx, &a.country).await?;
            (
                rate,
                tax::compute(subtotal, ship, &a.country, &a.region, &rates)?,
            )
        }
        None => (
            None,
            tax::Tax {
                lines: vec![],
                total: Money::zero(currency),
            },
        ),
    };
    let ship = shipping_rate
        .as_ref()
        .map_or(Money::zero(currency), |q| q.price);
    Ok(Cart {
        item_count: lines.iter().map(|l| i64::from(l.quantity)).sum(),
        totals: totals(subtotal, ship, tax.total)?,
        weight_g,
        shipping_rate,
        tax_lines: tax.lines,
        id: r.id,
        customer_id: r.customer_id,
        email: r.email,
        currency: r.currency,
        shipping_address: address,
        status: r.status,
        lines,
        updated_at: r.updated_at,
    })
}

/// Add (or increase) a line. Only variants of `active` products are purchasable.
pub async fn add_line(
    tx: &mut Tx,
    shop_id: Uuid,
    id: Uuid,
    who: Option<Uuid>,
    a: AddLine,
) -> Result<Cart, Error> {
    a.validate().map_err(|e| Error::invalid(e.to_string()))?;
    open_row(tx, id, who).await?;
    let ok: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM variants v JOIN products p ON p.id = v.product_id WHERE v.id = $1 AND p.status = 'active')",
    )
    .bind(a.variant_id)
    .fetch_one(&mut **tx)
    .await
    .db()?;
    if !ok {
        return Err(Error::invalid("variant is not available"));
    }
    sqlx::query(
        "INSERT INTO cart_lines (shop_id, cart_id, variant_id, quantity) VALUES ($1, $2, $3, $4) \
         ON CONFLICT (cart_id, variant_id) DO UPDATE SET quantity = least(cart_lines.quantity + EXCLUDED.quantity, $5)",
    )
    .bind(shop_id)
    .bind(id)
    .bind(a.variant_id)
    .bind(a.quantity)
    .bind(MAX_QTY)
    .execute(&mut **tx)
    .await
    .db()?;
    touch(tx, id).await?;
    get(tx, id, who).await
}

pub async fn set_quantity(
    tx: &mut Tx,
    id: Uuid,
    who: Option<Uuid>,
    variant_id: Uuid,
    s: SetQuantity,
) -> Result<Cart, Error> {
    s.validate().map_err(|e| Error::invalid(e.to_string()))?;
    open_row(tx, id, who).await?;
    let n = if s.quantity == 0 {
        sqlx::query("DELETE FROM cart_lines WHERE cart_id = $1 AND variant_id = $2")
            .bind(id)
            .bind(variant_id)
            .execute(&mut **tx)
            .await
    } else {
        sqlx::query("UPDATE cart_lines SET quantity = $3 WHERE cart_id = $1 AND variant_id = $2")
            .bind(id)
            .bind(variant_id)
            .bind(s.quantity)
            .execute(&mut **tx)
            .await
    }
    .db()?
    .rows_affected();
    if n == 0 {
        return Err(Error::NotFound);
    }
    touch(tx, id).await?;
    get(tx, id, who).await
}

async fn quotes(
    tx: &mut Tx,
    a: &Address,
    subtotal: Money,
    weight_g: i64,
) -> Result<Vec<shipping::RateQuote>, Error> {
    shipping::repo::quote_for(
        tx,
        &shipping::CartSummary {
            subtotal,
            weight_g,
            country: a.country.clone(),
            province: a.region.clone(),
        },
    )
    .await
}

/// Rates available for the cart's current lines + shipping address, cheapest first.
pub async fn shipping_rates(
    tx: &mut Tx,
    id: Uuid,
    who: Option<Uuid>,
) -> Result<Vec<shipping::RateQuote>, Error> {
    let c = get(tx, id, who).await?;
    let a = c
        .shipping_address
        .as_ref()
        .ok_or_else(|| Error::invalid("shipping_address is required"))?;
    quotes(tx, a, c.totals.subtotal, c.weight_g).await
}

pub async fn update(tx: &mut Tx, id: Uuid, who: Option<Uuid>, p: CartPatch) -> Result<Cart, Error> {
    p.validate()
        .map_err(|e| Error::invalid(e.to_string().replace('\n', "; ")))?;
    open_row(tx, id, who).await?;
    sqlx::query(
        "UPDATE carts SET email = coalesce($2, email), shipping_address = coalesce($3, shipping_address), \
         shipping_rate_id = coalesce($4, shipping_rate_id) WHERE id = $1",
    )
    .bind(id)
    .bind(p.email.map(|e| e.trim().to_owned()))
    .bind(p.shipping_address.map(sqlx::types::Json))
    .bind(p.shipping_rate_id)
    .execute(&mut **tx)
    .await
    .db()?;
    let c = get(tx, id, who).await?;
    if let Some(sel) = p.shipping_rate_id
        && c.shipping_rate.as_ref().map(|q| q.rate_id) != Some(sel)
    {
        return Err(Error::invalid(
            "shipping_rate_id is not available for this cart (needs shipping_address; see shipping_rates)",
        ));
    }
    Ok(c)
}

pub async fn mark_completed(tx: &mut Tx, id: Uuid) -> Result<(), Error> {
    sqlx::query("UPDATE carts SET status = 'completed' WHERE id = $1")
        .bind(id)
        .execute(&mut **tx)
        .await
        .db()?;
    Ok(())
}

async fn touch(tx: &mut Tx, id: Uuid) -> Result<(), Error> {
    sqlx::query("UPDATE carts SET updated_at = now() WHERE id = $1")
        .bind(id)
        .execute(&mut **tx)
        .await
        .db()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(price: i64, qty: i32) -> CartLine {
        let unit_price = Money::new(price, Currency::USD);
        CartLine {
            variant_id: Uuid::nil(),
            product_id: Uuid::nil(),
            product_title: String::new(),
            product_handle: String::new(),
            variant_title: String::new(),
            sku: None,
            quantity: qty,
            unit_price,
            line_total: unit_price.checked_mul(i64::from(qty)).expect("mul"),
            available: None,
        }
    }

    #[test]
    fn totals_sum_lines_shipping_tax() {
        let sub = subtotal(Currency::USD, &[line(1999, 2), line(500, 1)]).expect("subtotal");
        assert_eq!(sub.amount_minor, 4498);
        let usd = |m| Money::new(m, Currency::USD);
        let t = totals(sub, usd(500), usd(999)).expect("totals");
        assert_eq!(
            (
                t.shipping.amount_minor,
                t.tax.amount_minor,
                t.total.amount_minor
            ),
            (500, 999, 5997)
        );
        assert_eq!(subtotal(Currency::USD, &[]).expect("empty").amount_minor, 0);
        assert!(totals(sub, usd(i64::MAX), usd(0)).is_err());
    }
}
