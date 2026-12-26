//! Gift cards in the tenant tx.

use chrono::{DateTime, Utc};
use commercerack_core::{Currency, Error, Money, money::parse_currency, new_id};
use commercerack_db::{DbResultExt, Tx};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{generate_code, hash, last4};

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct GiftCard {
    pub id: Uuid,
    pub last4: String,
    pub initial: Money,
    pub balance: Money,
    pub expires_at: Option<DateTime<Utc>>,
    pub active: bool,
    pub note: String,
    pub created_at: DateTime<Utc>,
}

/// Returned once by `POST /gift_cards`: the only time the full code is visible.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Issued {
    pub code: String,
    #[serde(flatten)]
    pub card: GiftCard,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Txn {
    pub id: Uuid,
    /// redeem | refund | adjust
    pub kind: String,
    /// Negative = debit.
    pub amount: Money,
    pub order_id: Option<Uuid>,
    pub note: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct IssueInput {
    pub initial_minor: i64,
    pub expires_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct AdjustInput {
    /// Positive credits, negative debits; the balance cannot go below zero.
    pub amount_minor: i64,
    #[serde(default)]
    pub note: String,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    last4: String,
    currency: String,
    initial_minor: i64,
    balance_minor: i64,
    expires_at: Option<DateTime<Utc>>,
    active: bool,
    note: String,
    created_at: DateTime<Utc>,
}

const COLS: &str =
    "id, last4, currency, initial_minor, balance_minor, expires_at, active, note, created_at";

fn card(r: Row) -> Result<GiftCard, Error> {
    let c = parse_currency(&r.currency)?;
    Ok(GiftCard {
        id: r.id,
        last4: r.last4,
        initial: Money::new(r.initial_minor, c),
        balance: Money::new(r.balance_minor, c),
        expires_at: r.expires_at,
        active: r.active,
        note: r.note,
        created_at: r.created_at,
    })
}

impl GiftCard {
    /// Usable as tender now: active, unexpired, positive balance.
    pub fn usable(&self, now: DateTime<Utc>) -> Result<(), &'static str> {
        if !self.active {
            return Err("gift card is disabled");
        }
        if self.expires_at.is_some_and(|e| now >= e) {
            return Err("gift card has expired");
        }
        if self.balance.amount_minor <= 0 {
            return Err("gift card has no balance");
        }
        Ok(())
    }
}

pub async fn issue(
    tx: &mut Tx,
    shop_id: Uuid,
    currency: Currency,
    i: IssueInput,
) -> Result<Issued, Error> {
    if i.initial_minor <= 0 {
        return Err(Error::invalid("initial_minor must be positive"));
    }
    if i.note.chars().count() > 500 {
        return Err(Error::invalid("note: at most 500 characters"));
    }
    let code = generate_code();
    let r: Row = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "INSERT INTO gift_cards (id, shop_id, code_hash, last4, currency, initial_minor, balance_minor, expires_at, note) \
         VALUES ($1, $2, $3, $4, $5, $6, $6, $7, $8) RETURNING {COLS}"
    )))
    .bind(new_id())
    .bind(shop_id)
    .bind(hash(&code))
    .bind(last4(&code))
    .bind(currency.code())
    .bind(i.initial_minor)
    .bind(i.expires_at)
    .bind(&i.note)
    .fetch_one(&mut **tx)
    .await
    .db()?;
    Ok(Issued {
        code,
        card: card(r)?,
    })
}

pub async fn list(tx: &mut Tx) -> Result<Vec<GiftCard>, Error> {
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLS} FROM gift_cards ORDER BY id DESC"
    )))
    .fetch_all(&mut **tx)
    .await
    .db()?;
    rows.into_iter().map(card).collect()
}

async fn row(tx: &mut Tx, id: Uuid, lock: bool) -> Result<GiftCard, Error> {
    let lock = if lock { " FOR UPDATE" } else { "" };
    let r: Row = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLS} FROM gift_cards WHERE id = $1{lock}"
    )))
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .db()?
    .ok_or(Error::NotFound)?;
    card(r)
}

pub async fn get(tx: &mut Tx, id: Uuid) -> Result<(GiftCard, Vec<Txn>), Error> {
    let c = row(tx, id, false).await?;
    #[allow(clippy::type_complexity)]
    let rows: Vec<(Uuid, String, i64, Option<Uuid>, String, DateTime<Utc>)> = sqlx::query_as(
        "SELECT id, kind, amount_minor, order_id, note, created_at FROM gift_card_transactions \
         WHERE gift_card_id = $1 ORDER BY id",
    )
    .bind(id)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    let cur = c.balance.currency;
    let txns = rows
        .into_iter()
        .map(|(id, kind, a, order_id, note, created_at)| Txn {
            id,
            kind,
            amount: Money::new(a, cur),
            order_id,
            note,
            created_at,
        })
        .collect();
    Ok((c, txns))
}

/// Lookup by the code as typed (any case, dashes/spaces ignored).
pub async fn find_by_code(tx: &mut Tx, code: &str) -> Result<Option<GiftCard>, Error> {
    let r: Option<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLS} FROM gift_cards WHERE code_hash = $1"
    )))
    .bind(hash(code))
    .fetch_optional(&mut **tx)
    .await
    .db()?;
    r.map(card).transpose()
}

async fn ledger(
    tx: &mut Tx,
    shop_id: Uuid,
    id: Uuid,
    kind: &str,
    amount: i64,
    order_id: Option<Uuid>,
    note: &str,
) -> Result<(), Error> {
    sqlx::query("UPDATE gift_cards SET balance_minor = balance_minor + $2 WHERE id = $1")
        .bind(id)
        .bind(amount)
        .execute(&mut **tx)
        .await
        .db()?;
    sqlx::query(
        "INSERT INTO gift_card_transactions (id, shop_id, gift_card_id, order_id, kind, amount_minor, note) \
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(new_id())
    .bind(shop_id)
    .bind(id)
    .bind(order_id)
    .bind(kind)
    .bind(amount)
    .bind(note)
    .execute(&mut **tx)
    .await
    .db()?;
    Ok(())
}

/// Manual credit/debit (admin). Debits beyond the balance are rejected.
pub async fn adjust(
    tx: &mut Tx,
    shop_id: Uuid,
    id: Uuid,
    a: AdjustInput,
) -> Result<GiftCard, Error> {
    let c = row(tx, id, true).await?;
    if a.amount_minor == 0 {
        return Err(Error::invalid("amount_minor must be non-zero"));
    }
    if c.balance
        .amount_minor
        .checked_add(a.amount_minor)
        .is_none_or(|b| b < 0)
    {
        return Err(Error::invalid("adjustment would make the balance negative"));
    }
    ledger(tx, shop_id, id, "adjust", a.amount_minor, None, &a.note).await?;
    row(tx, id, false).await
}

pub async fn set_active(tx: &mut Tx, id: Uuid, active: bool) -> Result<GiftCard, Error> {
    let n = sqlx::query("UPDATE gift_cards SET active = $2 WHERE id = $1")
        .bind(id)
        .bind(active)
        .execute(&mut **tx)
        .await
        .db()?
        .rows_affected();
    if n == 0 {
        return Err(Error::NotFound);
    }
    row(tx, id, false).await
}

/// Debit up to `want_minor` from a card for an order (row-locked). Returns the amount taken.
/// Errors (`Conflict`) if the card is no longer usable.
pub async fn redeem(
    tx: &mut Tx,
    shop_id: Uuid,
    id: Uuid,
    order_id: Uuid,
    want_minor: i64,
) -> Result<i64, Error> {
    let c = row(tx, id, true).await?;
    c.usable(Utc::now()).map_err(Error::conflict)?;
    let take = crate::allocate(want_minor, &[c.balance.amount_minor])[0];
    if take > 0 {
        ledger(tx, shop_id, id, "redeem", -take, Some(order_id), "").await?;
    }
    Ok(take)
}

/// Order cancelled: credit back its gift card debits not yet refunded, at most `held` (what the order still
/// holds: other refunds may have returned part of this money already); returns the total credited.
pub async fn refund_order(
    tx: &mut Tx,
    shop_id: Uuid,
    order_id: Uuid,
    held: i64,
) -> Result<i64, Error> {
    refund_up_to(tx, shop_id, order_id, held, "order cancelled").await
}

/// Gift card money of an order that has not gone back to a card.
pub async fn refundable(tx: &mut Tx, order_id: Uuid) -> Result<i64, Error> {
    sqlx::query_scalar(
        "SELECT GREATEST(0, COALESCE(-sum(amount_minor), 0))::bigint FROM gift_card_transactions \
         WHERE order_id = $1 AND kind IN ('redeem', 'refund')",
    )
    .bind(order_id)
    .fetch_one(&mut **tx)
    .await
    .db()
}

/// Credit back at most `limit` of the order's gift card debits; returns the total credited.
pub async fn refund_up_to(
    tx: &mut Tx,
    shop_id: Uuid,
    order_id: Uuid,
    limit: i64,
    note: &str,
) -> Result<i64, Error> {
    let net: Vec<(Uuid, i64)> = sqlx::query_as(
        "SELECT gift_card_id, -sum(amount_minor)::bigint FROM gift_card_transactions \
         WHERE order_id = $1 AND kind IN ('redeem', 'refund') GROUP BY gift_card_id HAVING sum(amount_minor) < 0 \
         ORDER BY gift_card_id",
    )
    .bind(order_id)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    let mut total = 0i64;
    for (card_id, owed) in net {
        let owed = owed.min(limit - total);
        if owed == 0 {
            break;
        }
        row(tx, card_id, true).await?;
        ledger(tx, shop_id, card_id, "refund", owed, Some(order_id), note).await?;
        total = total.saturating_add(owed);
    }
    Ok(total)
}

// ------------------------------------------------------------------ cart attachment

pub async fn attach(tx: &mut Tx, shop_id: Uuid, cart: Uuid, gift_card: Uuid) -> Result<(), Error> {
    sqlx::query(
        "INSERT INTO cart_gift_cards (shop_id, cart_id, gift_card_id) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
    )
    .bind(shop_id)
    .bind(cart)
    .bind(gift_card)
    .execute(&mut **tx)
    .await
    .db()?;
    Ok(())
}

pub async fn detach(tx: &mut Tx, cart: Uuid, gift_card: Uuid) -> Result<(), Error> {
    let n = sqlx::query("DELETE FROM cart_gift_cards WHERE cart_id = $1 AND gift_card_id = $2")
        .bind(cart)
        .bind(gift_card)
        .execute(&mut **tx)
        .await
        .db()?
        .rows_affected();
    if n == 0 { Err(Error::NotFound) } else { Ok(()) }
}

/// Cards on a cart, in the order they were added.
pub async fn for_cart(tx: &mut Tx, cart_id: Uuid) -> Result<Vec<GiftCard>, Error> {
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM cart_gift_cards cg JOIN gift_cards g ON g.id = cg.gift_card_id \
         WHERE cg.cart_id = $1 ORDER BY cg.created_at, g.id",
        COLS.split(", ")
            .map(|c| format!("g.{c}"))
            .collect::<Vec<_>>()
            .join(", ")
    )))
    .bind(cart_id)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    rows.into_iter().map(card).collect()
}
