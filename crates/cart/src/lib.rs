//! commercerack-cart: carts and lines, priced live from the catalog (server-side; the client never sends prices).
//! 🤓 pricing order: subtotal → discount → shipping → tax (`pricing`).
//! Discount = the applied code if still eligible (commercerack-discount). Shipping = the selected rate if it
//! still quotes for the address and discounted subtotal (commercerack-shipping); tax = destination rates on the
//! discounted subtotal (+ shipping where taxable) (commercerack-tax). No address → both 0.
//! Gift cards are tender: `totals.gift_cards` / `totals.due` preview what checkout will debit.

use chrono::{DateTime, Utc};
use commercerack_core::{Address, Currency, Error, Money, money::parse_currency};
use commercerack_db::{DbResultExt, Tx};
use commercerack_discount as discount;
use commercerack_giftcard as giftcard;
use commercerack_inventory as inventory;
use commercerack_shipping as shipping;
use commercerack_tax as tax;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;
use validator::Validate;

mod pricing;
pub use pricing::{discounted, subtotal, totals};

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
    /// Gift card tender that checkout will debit (≤ total).
    pub gift_cards: Money,
    /// Left to pay by card/wallet: total − gift_cards.
    pub due: Money,
}

/// Discount code on the cart (`POST /carts/{id}/discount_codes`).
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AppliedDiscount {
    #[serde(skip)]
    pub discount_id: Uuid,
    pub code: String,
    pub kind: discount::Kind,
    /// 0 when not applicable.
    pub amount: Money,
    pub applicable: bool,
    /// Why it does not apply (e.g. subtotal below minimum); `null` when applicable.
    pub message: Option<String>,
}

/// Gift card on the cart (`POST /carts/{id}/gift_cards`).
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AppliedGiftCard {
    pub id: Uuid,
    pub last4: String,
    pub balance: Money,
    /// What checkout will debit from this card.
    pub amount: Money,
    pub message: Option<String>,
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
    /// At most one code (v1).
    pub discount_codes: Vec<AppliedDiscount>,
    pub gift_cards: Vec<AppliedGiftCard>,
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

#[derive(sqlx::FromRow)]
struct CartRow {
    id: Uuid,
    customer_id: Option<Uuid>,
    email: Option<String>,
    currency: String,
    shipping_address: Option<sqlx::types::Json<Address>>,
    shipping_rate_id: Option<Uuid>,
    discount_code_id: Option<Uuid>,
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
        "SELECT id, customer_id, email::text AS email, currency, shipping_address, shipping_rate_id, discount_code_id, status, updated_at FROM carts WHERE id = $1 FOR UPDATE"
    } else {
        "SELECT id, customer_id, email::text AS email, currency, shipping_address, shipping_rate_id, discount_code_id, status, updated_at FROM carts WHERE id = $1"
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
    let (discount_codes, discount) = applied_discount(
        tx,
        r.discount_code_id,
        &lines,
        subtotal,
        r.customer_id,
        address.as_ref(),
    )
    .await?;
    let base = discounted(subtotal, discount)?;
    let (shipping_rate, tax) =
        ship_and_tax(tx, address.as_ref(), r.shipping_rate_id, base, weight_g).await?;
    let ship = shipping_rate
        .as_ref()
        .map_or(Money::zero(currency), |q| q.price);
    let before_cards = totals(subtotal, discount, ship, tax.total, Money::zero(currency))?;
    let gift_cards = applied_gift_cards(tx, r.id, before_cards.total).await?;
    let tender = gift_cards
        .iter()
        .try_fold(Money::zero(currency), |acc, g| acc.checked_add(g.amount))?;
    Ok(Cart {
        item_count: lines.iter().map(|l| i64::from(l.quantity)).sum(),
        totals: totals(subtotal, discount, ship, tax.total, tender)?,
        weight_g,
        shipping_rate,
        tax_lines: tax.lines,
        discount_codes,
        gift_cards,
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

/// Selected rate re-quoted on the discounted subtotal, and destination tax. No address → none, 0.
async fn ship_and_tax(
    tx: &mut Tx,
    address: Option<&Address>,
    selected: Option<Uuid>,
    base: Money,
    weight_g: i64,
) -> Result<(Option<shipping::RateQuote>, tax::Tax), Error> {
    let currency = base.currency;
    let Some(a) = address else {
        return Ok((
            None,
            tax::Tax {
                lines: vec![],
                total: Money::zero(currency),
            },
        ));
    };
    let rate = match selected {
        Some(sel) => quotes(tx, a, base, weight_g)
            .await?
            .into_iter()
            .find(|q| q.rate_id == sel),
        None => None,
    };
    let ship = rate.as_ref().map_or(Money::zero(currency), |q| q.price);
    let rates = tax::repo::for_country(tx, &a.country).await?;
    Ok((
        rate,
        tax::compute(base, ship, &a.country, &a.region, &rates)?,
    ))
}

/// The cart's code with its live amount (0 + message when it no longer applies).
async fn applied_discount(
    tx: &mut Tx,
    id: Option<Uuid>,
    lines: &[CartLine],
    subtotal: Money,
    customer_id: Option<Uuid>,
    address: Option<&Address>,
) -> Result<(Vec<AppliedDiscount>, Money), Error> {
    let zero = Money::zero(subtotal.currency);
    let Some(id) = id else {
        return Ok((vec![], zero));
    };
    let d = discount::repo::get(tx, id).await?;
    // product-scoped code: only its products' lines count (min subtotal included)
    let base = if d.product_ids.is_empty() {
        subtotal.amount_minor
    } else {
        let l: Vec<_> = lines
            .iter()
            .map(|l| (l.product_id, l.line_total.amount_minor))
            .collect();
        discount::eligible_subtotal(&d.product_ids, &l)
    };
    let mut res = discount::amount(&d.rule(), base, Utc::now());
    if res.is_ok() && d.once_per_customer {
        // owner decision 2026-12-26: keyed on the account, so a guest (changeable email) cannot use it
        res = match customer_id {
            None => Err(discount::Ineligible::SignInRequired),
            Some(c) if discount::repo::used_by_customer(tx, d.id, c).await? => {
                Err(discount::Ineligible::AlreadyUsed)
            }
            Some(_) => res,
        };
    }
    if res.is_ok()
        && d.once_per_address
        && let Some(a) = address
        && let Some(why) = discount::repo::used_at(tx, d.id, a).await?
    {
        res = Err(why);
    }
    let amount = Money::new(*res.as_ref().unwrap_or(&0), subtotal.currency);
    Ok((
        vec![AppliedDiscount {
            discount_id: d.id,
            code: d.code,
            kind: d.kind,
            amount,
            applicable: res.is_ok(),
            message: res.err().map(|e| e.to_string()),
        }],
        amount,
    ))
}

/// Gift cards on the cart with the amount each would cover (in order added).
async fn applied_gift_cards(
    tx: &mut Tx,
    cart_id: Uuid,
    total: Money,
) -> Result<Vec<AppliedGiftCard>, Error> {
    let cards = giftcard::repo::for_cart(tx, cart_id).await?;
    let now = Utc::now();
    let usable: Vec<i64> = cards
        .iter()
        .map(|c| {
            if c.usable(now).is_ok() && c.balance.currency == total.currency {
                c.balance.amount_minor
            } else {
                0
            }
        })
        .collect();
    let take = giftcard::allocate(total.amount_minor, &usable);
    Ok(cards
        .into_iter()
        .zip(take)
        .map(|(c, t)| AppliedGiftCard {
            message: c.usable(now).err().map(str::to_owned),
            amount: Money::new(t, total.currency),
            id: c.id,
            last4: c.last4,
            balance: c.balance,
        })
        .collect())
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
    let base = discounted(c.totals.subtotal, c.totals.discount)?;
    quotes(tx, a, base, c.weight_g).await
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

/// Apply a discount code (replaces any previous one). Unknown code → 422; a known code that does
/// not apply yet is rejected with its reason (422) so the shopper sees why.
pub async fn apply_discount(
    tx: &mut Tx,
    id: Uuid,
    who: Option<Uuid>,
    code: &str,
) -> Result<Cart, Error> {
    open_row(tx, id, who).await?;
    let d = discount::repo::find(tx, code)
        .await?
        .ok_or_else(|| Error::invalid("unknown discount code"))?;
    sqlx::query("UPDATE carts SET discount_code_id = $2 WHERE id = $1")
        .bind(id)
        .bind(d.id)
        .execute(&mut **tx)
        .await
        .db()?;
    let c = get(tx, id, who).await?;
    if let Some(msg) = c.discount_codes.first().and_then(|a| a.message.clone()) {
        return Err(Error::invalid(msg));
    }
    Ok(c)
}

/// Remove the cart's discount code (404 if `code` is not the applied one).
pub async fn remove_discount(
    tx: &mut Tx,
    id: Uuid,
    who: Option<Uuid>,
    code: &str,
) -> Result<Cart, Error> {
    open_row(tx, id, who).await?;
    let n = sqlx::query(
        "UPDATE carts c SET discount_code_id = NULL FROM discount_codes d \
         WHERE c.id = $1 AND d.id = c.discount_code_id AND d.code = $2::citext",
    )
    .bind(id)
    .bind(code.trim())
    .execute(&mut **tx)
    .await
    .db()?
    .rows_affected();
    if n == 0 {
        return Err(Error::NotFound);
    }
    get(tx, id, who).await
}

/// Add a gift card by code. Unknown, disabled, expired or empty cards → 422.
pub async fn add_gift_card(
    tx: &mut Tx,
    shop_id: Uuid,
    id: Uuid,
    who: Option<Uuid>,
    code: &str,
) -> Result<Cart, Error> {
    let r = open_row(tx, id, who).await?;
    let g = giftcard::repo::find_by_code(tx, code)
        .await?
        .ok_or_else(|| Error::invalid("unknown gift card"))?;
    g.usable(Utc::now()).map_err(Error::invalid)?;
    if g.balance.currency.code() != r.currency {
        return Err(Error::invalid("gift card currency does not match the cart"));
    }
    giftcard::repo::attach(tx, shop_id, id, g.id).await?;
    get(tx, id, who).await
}

pub async fn remove_gift_card(
    tx: &mut Tx,
    id: Uuid,
    who: Option<Uuid>,
    gift_card_id: Uuid,
) -> Result<Cart, Error> {
    open_row(tx, id, who).await?;
    giftcard::repo::detach(tx, id, gift_card_id).await?;
    get(tx, id, who).await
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

/// Delete up to `limit` carts that nobody changed for `days`, open or ordered (the order keeps its own copy of
/// everything). Returns how many.
pub async fn purge(tx: &mut Tx, days: u32, limit: i64) -> Result<u64, Error> {
    Ok(sqlx::query(
        "DELETE FROM carts WHERE id IN (SELECT id FROM carts WHERE updated_at < now() - $1 * interval '1 day' \
         ORDER BY updated_at LIMIT $2 FOR UPDATE SKIP LOCKED)",
    )
    .bind(i64::from(days))
    .bind(limit)
    .execute(&mut **tx)
    .await
    .db()?
    .rows_affected())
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
        let t = totals(sub, usd(0), usd(500), usd(999), usd(0)).expect("totals");
        assert_eq!(
            (
                t.shipping.amount_minor,
                t.tax.amount_minor,
                t.total.amount_minor
            ),
            (500, 999, 5997)
        );
        assert_eq!(subtotal(Currency::USD, &[]).expect("empty").amount_minor, 0);
        assert!(totals(sub, usd(0), usd(i64::MAX), usd(0), usd(0)).is_err());
    }
}
