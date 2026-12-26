//! Discount codes in the tenant tx: admin CRUD, lookup, and the checkout-time `redeem`.

use chrono::{DateTime, Utc};
use commercerack_core::{Error, new_id};
use commercerack_db::{DbResultExt, Tx};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;
use validator::Validate;

use crate::{Ineligible, Kind, Rule, normalize};

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct DiscountCode {
    pub id: Uuid,
    pub code: String,
    pub kind: Kind,
    /// Percentage: basis points (1500 = 15%). Fixed: minor units.
    pub value: i64,
    pub min_subtotal_minor: i64,
    /// `null` = unlimited.
    pub usage_limit: Option<i32>,
    pub usage_count: i32,
    pub once_per_customer: bool,
    /// One redemption per shipping address (`address_key`): giveaways.
    pub once_per_address: bool,
    pub starts_at: Option<DateTime<Utc>>,
    pub ends_at: Option<DateTime<Utc>>,
    pub active: bool,
    /// Products the code applies to; empty = whole cart. A fixed code worth one item's price,
    /// scoped to that product, makes one unit free (giveaway: shopper pays shipping only).
    pub product_ids: Vec<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl DiscountCode {
    #[must_use]
    pub fn rule(&self) -> Rule {
        Rule {
            kind: self.kind,
            value: self.value,
            min_subtotal_minor: self.min_subtotal_minor,
            usage_limit: self.usage_limit,
            usage_count: self.usage_count,
            starts_at: self.starts_at,
            ends_at: self.ends_at,
            active: self.active,
            product_scoped: !self.product_ids.is_empty(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Validate, ToSchema)]
pub struct DiscountInput {
    /// Letters, digits, `-`, `_`; matched case-insensitively.
    #[validate(length(min = 1, max = 64))]
    pub code: String,
    pub kind: Kind,
    #[validate(range(min = 1))]
    pub value: i64,
    #[serde(default)]
    #[validate(range(min = 0))]
    pub min_subtotal_minor: i64,
    #[validate(range(min = 1))]
    pub usage_limit: Option<i32>,
    #[serde(default)]
    pub once_per_customer: bool,
    /// One redemption per shipping address (country + postcode + street line), any email.
    #[serde(default)]
    pub once_per_address: bool,
    pub starts_at: Option<DateTime<Utc>>,
    pub ends_at: Option<DateTime<Utc>>,
    #[serde(default = "yes")]
    pub active: bool,
    /// Limit the code to these products (their lines' subtotal); empty/omitted = whole cart.
    #[serde(default)]
    #[validate(length(max = 250))]
    pub product_ids: Vec<Uuid>,
}

fn yes() -> bool {
    true
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    code: String,
    kind: String,
    value: i64,
    min_subtotal_minor: i64,
    usage_limit: Option<i32>,
    usage_count: i32,
    once_per_customer: bool,
    once_per_address: bool,
    starts_at: Option<DateTime<Utc>>,
    ends_at: Option<DateTime<Utc>>,
    active: bool,
    product_ids: Vec<Uuid>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl From<Row> for DiscountCode {
    fn from(r: Row) -> Self {
        DiscountCode {
            id: r.id,
            code: r.code,
            kind: Kind::parse(&r.kind).unwrap_or(Kind::Fixed),
            value: r.value,
            min_subtotal_minor: r.min_subtotal_minor,
            usage_limit: r.usage_limit,
            usage_count: r.usage_count,
            once_per_customer: r.once_per_customer,
            once_per_address: r.once_per_address,
            starts_at: r.starts_at,
            ends_at: r.ends_at,
            active: r.active,
            product_ids: r.product_ids,
            created_at: r.created_at,
            updated_at: r.updated_at,
        }
    }
}

const COLS: &str = "id, code::text AS code, kind, value, min_subtotal_minor, usage_limit, usage_count, \
    once_per_customer, once_per_address, starts_at, ends_at, active, product_ids, created_at, updated_at";

fn check(d: &DiscountInput) -> Result<(), Error> {
    d.validate()
        .map_err(|e| Error::invalid(e.to_string().replace('\n', "; ")))?;
    if d.kind == Kind::Percentage && d.value > 10_000 {
        return Err(Error::invalid(
            "percentage value is basis points, at most 10000",
        ));
    }
    if let (Some(s), Some(e)) = (d.starts_at, d.ends_at)
        && e <= s
    {
        return Err(Error::invalid("ends_at must be after starts_at"));
    }
    Ok(())
}

pub async fn list(tx: &mut Tx) -> Result<Vec<DiscountCode>, Error> {
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLS} FROM discount_codes ORDER BY id"
    )))
    .fetch_all(&mut **tx)
    .await
    .db()?;
    Ok(rows.into_iter().map(Into::into).collect())
}

pub async fn get(tx: &mut Tx, id: Uuid) -> Result<DiscountCode, Error> {
    let r: Row = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLS} FROM discount_codes WHERE id = $1"
    )))
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .db()?
    .ok_or(Error::NotFound)?;
    Ok(r.into())
}

/// Case-insensitive lookup.
pub async fn find(tx: &mut Tx, code: &str) -> Result<Option<DiscountCode>, Error> {
    let r: Option<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLS} FROM discount_codes WHERE code = $1::citext"
    )))
    .bind(code.trim())
    .fetch_optional(&mut **tx)
    .await
    .db()?;
    Ok(r.map(Into::into))
}

/// Scoped products must be this shop's (RLS hides others); ids sorted + deduplicated.
async fn check_products(tx: &mut Tx, d: &mut DiscountInput) -> Result<(), Error> {
    d.product_ids.sort_unstable();
    d.product_ids.dedup();
    if d.product_ids.is_empty() {
        return Ok(());
    }
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM products WHERE id = ANY($1)")
        .bind(&d.product_ids)
        .fetch_one(&mut **tx)
        .await
        .db()?;
    if usize::try_from(n).ok() != Some(d.product_ids.len()) {
        return Err(Error::invalid("product_ids: unknown product"));
    }
    Ok(())
}

pub async fn create(
    tx: &mut Tx,
    shop_id: Uuid,
    mut d: DiscountInput,
) -> Result<DiscountCode, Error> {
    check(&d)?;
    check_products(tx, &mut d).await?;
    let r: Row = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "INSERT INTO discount_codes (id, shop_id, code, kind, value, min_subtotal_minor, usage_limit, once_per_customer, starts_at, ends_at, active, product_ids, once_per_address) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13) RETURNING {COLS}"
    )))
    .bind(new_id())
    .bind(shop_id)
    .bind(normalize(&d.code))
    .bind(d.kind.as_str())
    .bind(d.value)
    .bind(d.min_subtotal_minor)
    .bind(d.usage_limit)
    .bind(d.once_per_customer)
    .bind(d.starts_at)
    .bind(d.ends_at)
    .bind(d.active)
    .bind(&d.product_ids)
    .bind(d.once_per_address)
    .fetch_one(&mut **tx)
    .await
    .db()?;
    Ok(r.into())
}

/// Replace the definition; `usage_count` is kept (a limit below it is rejected).
pub async fn update(tx: &mut Tx, id: Uuid, mut d: DiscountInput) -> Result<DiscountCode, Error> {
    check(&d)?;
    check_products(tx, &mut d).await?;
    let r: Row = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "UPDATE discount_codes SET code = $2, kind = $3, value = $4, min_subtotal_minor = $5, usage_limit = $6, \
         once_per_customer = $7, starts_at = $8, ends_at = $9, active = $10, product_ids = $11, once_per_address = $12 WHERE id = $1 RETURNING {COLS}"
    )))
    .bind(id)
    .bind(normalize(&d.code))
    .bind(d.kind.as_str())
    .bind(d.value)
    .bind(d.min_subtotal_minor)
    .bind(d.usage_limit)
    .bind(d.once_per_customer)
    .bind(d.starts_at)
    .bind(d.ends_at)
    .bind(d.active)
    .bind(&d.product_ids)
    .bind(d.once_per_address)
    .fetch_optional(&mut **tx)
    .await
    .db()?
    .ok_or(Error::NotFound)?;
    Ok(r.into())
}

/// Deletes the code and its redemption rows; orders keep their snapshotted discount.
pub async fn delete(tx: &mut Tx, id: Uuid) -> Result<(), Error> {
    let n = sqlx::query("DELETE FROM discount_codes WHERE id = $1")
        .bind(id)
        .execute(&mut **tx)
        .await
        .db()?
        .rows_affected();
    if n == 0 { Err(Error::NotFound) } else { Ok(()) }
}

/// Has `email` already redeemed this once-per-customer code?
/// Guest-era once keys (canonical email); kept for `backfill_once_keys`. Checkout uses `used_by_customer`.
pub async fn used_by(tx: &mut Tx, id: Uuid, email: &str) -> Result<bool, Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM discount_redemptions WHERE discount_id = $1 AND once_key = $2::citext)",
    )
    .bind(id)
    .bind(crate::email_key(email))
    .fetch_one(&mut **tx)
    .await
    .db()
}

/// Once-per-customer: has this signed-in customer already redeemed the code?
pub async fn used_by_customer(tx: &mut Tx, id: Uuid, customer_id: Uuid) -> Result<bool, Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM discount_redemptions WHERE discount_id = $1 AND once_key = $2::citext)",
    )
    .bind(id)
    .bind(crate::customer_key(customer_id))
    .fetch_one(&mut **tx)
    .await
    .db()
}

/// Checkout: consume one use atomically and record the redemption.
/// The conditional UPDATE row-locks the code, so concurrent checkouts serialize and never exceed
/// `usage_limit`; the `(discount_id, once_key)` unique index enforces once-per-customer.
/// Errors are `Conflict` with the shopper-facing reason (the checkout tx rolls back).
/// Why this shipping address cannot take a once-per-address code: already redeemed for its
/// `address_key`, or no key at all (no street line left after normalisation).
pub async fn used_at(
    tx: &mut Tx,
    id: Uuid,
    address: &commercerack_core::Address,
) -> Result<Option<Ineligible>, Error> {
    let Some(key) = crate::address_key(address) else {
        return Ok(Some(Ineligible::AddressRequired));
    };
    let used: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM discount_redemptions WHERE discount_id = $1 AND address_key = $2)",
    )
    .bind(id)
    .bind(key)
    .fetch_one(&mut **tx)
    .await
    .db()?;
    Ok(used.then_some(Ineligible::AddressAlreadyUsed))
}

pub async fn redeem(
    tx: &mut Tx,
    shop_id: Uuid,
    id: Uuid,
    order_id: Uuid,
    customer_id: Option<Uuid>,
    address: &commercerack_core::Address,
    amount_minor: i64,
) -> Result<(), Error> {
    let once: Option<(bool, bool)> = sqlx::query_as(
        "UPDATE discount_codes SET usage_count = usage_count + 1 \
         WHERE id = $1 AND active AND (usage_limit IS NULL OR usage_count < usage_limit) \
           AND (starts_at IS NULL OR starts_at <= now()) AND (ends_at IS NULL OR ends_at > now()) \
         RETURNING once_per_customer, once_per_address",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .db()?;
    let Some((once, per_address)) = once else {
        let d = get(tx, id).await?;
        let why = crate::amount(&d.rule(), i64::MAX, Utc::now())
            .err()
            .unwrap_or(Ineligible::UsageLimitReached);
        return Err(Error::conflict(why.to_string()));
    };
    let once_key = match (once, customer_id) {
        (false, _) => None,
        (true, Some(c)) => Some(crate::customer_key(c)),
        (true, None) => return Err(Error::conflict(Ineligible::SignInRequired.to_string())),
    };
    let address_key = match per_address.then(|| crate::address_key(address)) {
        Some(None) => return Err(Error::conflict(Ineligible::AddressRequired.to_string())),
        k => k.flatten(),
    };
    let res = sqlx::query(
        "INSERT INTO discount_redemptions (id, shop_id, discount_id, order_id, once_key, address_key, amount_minor) \
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(new_id())
    .bind(shop_id)
    .bind(id)
    .bind(order_id)
    .bind(once_key)
    .bind(address_key)
    .bind(amount_minor)
    .execute(&mut **tx)
    .await;
    match res {
        Ok(_) => Ok(()),
        Err(sqlx::Error::Database(d)) if d.code().as_deref() == Some("23505") => {
            let why = if d.constraint() == Some("discount_redemptions_address_key") {
                Ineligible::AddressAlreadyUsed
            } else {
                Ineligible::AlreadyUsed
            };
            Err(Error::conflict(why.to_string()))
        }
        Err(e) => Err(commercerack_db::map_err(e)),
    }
}

/// Cancel: give the order's uses back (usage count and the once-per-customer slot). Returns how many
/// redemptions were released. Idempotent (a second call finds none).
pub async fn release_order(tx: &mut Tx, order_id: Uuid) -> Result<u64, Error> {
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "DELETE FROM discount_redemptions WHERE order_id = $1 RETURNING discount_id",
    )
    .bind(order_id)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    for id in &ids {
        sqlx::query(
            "UPDATE discount_codes SET usage_count = usage_count - 1 WHERE id = $1 AND usage_count > 0",
        )
        .bind(id)
        .execute(&mut **tx)
        .await
        .db()?;
    }
    Ok(ids.len() as u64)
}

/// Review round 4 F6: once-per-customer redemptions recorded before `email_key` hold the typed email, so
/// an alias of an inbox that already redeemed (`a.b+x@gmail.com` → `ab@gmail.com`) passed `used_by`.
/// Rewrites every `once_key` to `email_key(once_key)` once (marker `data_migrations`), per shop under its
/// RLS and an advisory lock (replicas starting together). A rewrite that would collide with a canonical
/// key already present for that code is skipped: that inbox is covered by the existing row. Returns rows
/// rewritten (0 when already done).
pub async fn backfill_once_keys(pool: &sqlx::PgPool) -> Result<u64, Error> {
    const NAME: &str = "discount_once_key_canonical";
    let done: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM data_migrations WHERE name = $1)")
            .bind(NAME)
            .fetch_one(pool)
            .await
            .db()?;
    if done {
        return Ok(0);
    }
    let shops: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM shops ORDER BY id")
        .fetch_all(pool)
        .await
        .db()?;
    let mut rewritten = 0;
    for shop in shops {
        let mut tx = commercerack_db::tenant_tx(pool, shop).await.db()?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtext('crk.discount_once_key_canonical'))")
            .execute(&mut *tx)
            .await
            .db()?;
        let rows: Vec<(Uuid, Uuid, String)> = sqlx::query_as(
            "SELECT id, discount_id, once_key::text FROM discount_redemptions \
             WHERE once_key IS NOT NULL ORDER BY created_at, id",
        )
        .fetch_all(&mut *tx)
        .await
        .db()?;
        for (id, discount_id, raw) in rows {
            let key = crate::email_key(&raw);
            if key == raw || !raw.contains('@') {
                continue;
            }
            rewritten += sqlx::query(
                "UPDATE discount_redemptions SET once_key = $2 WHERE id = $1 AND NOT EXISTS \
                 (SELECT 1 FROM discount_redemptions WHERE discount_id = $3 AND once_key = $2::citext AND id <> $1)",
            )
            .bind(id)
            .bind(&key)
            .bind(discount_id)
            .execute(&mut *tx)
            .await
            .db()?
            .rows_affected();
        }
        tx.commit().await.db()?;
    }
    sqlx::query("INSERT INTO data_migrations (name) VALUES ($1) ON CONFLICT DO NOTHING")
        .bind(NAME)
        .execute(pool)
        .await
        .db()?;
    Ok(rewritten)
}
