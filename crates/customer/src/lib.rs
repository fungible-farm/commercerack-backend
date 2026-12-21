//! commercerack-customer: customer accounts (guest or registered) and saved addresses.

use chrono::{DateTime, Utc};
use commercerack_auth::password;
use commercerack_core::{Address, Error, new_id};
use commercerack_db::{DbResultExt, Tx};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;
use validator::Validate;

#[derive(Debug, Clone, Serialize, sqlx::FromRow, ToSchema)]
pub struct CustomerProfile {
    pub id: Uuid,
    pub email: String,
    pub first_name: String,
    pub last_name: String,
    pub phone: Option<String>,
    pub accepts_marketing: bool,
    /// `false` for guest customers created at checkout.
    pub registered: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Deserialize, Validate, ToSchema)]
pub struct Register {
    #[validate(email)]
    pub email: String,
    pub password: String,
    #[serde(default)]
    pub first_name: String,
    #[serde(default)]
    pub last_name: String,
    #[serde(default)]
    pub accepts_marketing: bool,
}

#[derive(Debug, Clone, Default, Deserialize, Validate, ToSchema)]
pub struct ProfilePatch {
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub phone: Option<String>,
    pub accepts_marketing: Option<bool>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SavedAddress {
    pub id: Uuid,
    pub is_default: bool,
    #[serde(flatten)]
    pub address: Address,
}

const COLS: &str = "id, email::text AS email, first_name, last_name, phone, accepts_marketing, password_hash IS NOT NULL AS registered, created_at";

fn invalid(e: &validator::ValidationErrors) -> Error {
    Error::invalid(e.to_string().replace('\n', "; "))
}

/// Register, or claim a guest record with the same email. Existing registered email → Conflict.
pub async fn register(tx: &mut Tx, shop_id: Uuid, r: Register) -> Result<CustomerProfile, Error> {
    r.validate().map_err(|e| invalid(&e))?;
    let hash = password::hash(&r.password)?;
    // 🚩 email is unverified: a pre-existing guest row's history (orders/carts/addresses) must NOT pass to
    // whoever registers the address first. Detach it; the orders keep their own email copy.
    detach_guest_history(tx, shop_id, r.email.trim()).await?;
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "INSERT INTO customers (id, shop_id, email, password_hash, first_name, last_name, accepts_marketing) \
         VALUES ($1, $2, $3, $4, $5, $6, $7) \
         ON CONFLICT (shop_id, email) DO UPDATE SET password_hash = EXCLUDED.password_hash, \
           first_name = EXCLUDED.first_name, last_name = EXCLUDED.last_name, accepts_marketing = EXCLUDED.accepts_marketing \
           WHERE customers.password_hash IS NULL \
         RETURNING {COLS}"
    )))
    .bind(new_id())
    .bind(shop_id)
    .bind(r.email.trim())
    .bind(hash)
    .bind(r.first_name)
    .bind(r.last_name)
    .bind(r.accepts_marketing)
    .fetch_optional(&mut **tx)
    .await
    .db()?
    .ok_or_else(|| Error::conflict("email already registered"))
}

/// Unlink orders/carts and drop saved addresses of an unregistered (guest) row with this email.
async fn detach_guest_history(tx: &mut Tx, shop_id: Uuid, email: &str) -> Result<(), Error> {
    let guest: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM customers WHERE shop_id = $1 AND email = $2::citext AND password_hash IS NULL",
    )
    .bind(shop_id)
    .bind(email)
    .fetch_optional(&mut **tx)
    .await
    .db()?;
    if let Some(id) = guest {
        for q in [
            "UPDATE orders SET customer_id = NULL WHERE customer_id = $1",
            "UPDATE carts SET customer_id = NULL WHERE customer_id = $1",
            "DELETE FROM customer_addresses WHERE customer_id = $1",
        ] {
            sqlx::query(q).bind(id).execute(&mut **tx).await.db()?;
        }
    }
    Ok(())
}

/// Verify credentials; `None` on any mismatch (no user enumeration).
pub async fn authenticate(tx: &mut Tx, email: &str, pw: &str) -> Result<Option<Uuid>, Error> {
    let row: Option<(Uuid, Option<String>)> =
        sqlx::query_as("SELECT id, password_hash FROM customers WHERE email = $1::citext")
            .bind(email.trim())
            .fetch_optional(&mut **tx)
            .await
            .db()?;
    let (id, hash) = row.map_or((None, None), |(id, h)| (Some(id), h));
    Ok(if password::verify(pw, hash.as_deref()) {
        id
    } else {
        None
    })
}

/// Find-or-create a guest customer for checkout. `None` when the email belongs to a registered account:
/// an unverified checkout email must not attach the order to that account (the order keeps its email).
pub async fn ensure_guest(tx: &mut Tx, shop_id: Uuid, email: &str) -> Result<Option<Uuid>, Error> {
    sqlx::query_scalar(
        "INSERT INTO customers (id, shop_id, email) VALUES ($1, $2, $3) \
         ON CONFLICT (shop_id, email) DO UPDATE SET email = customers.email WHERE customers.password_hash IS NULL \
         RETURNING id",
    )
    .bind(new_id())
    .bind(shop_id)
    .bind(email.trim())
    .fetch_optional(&mut **tx)
    .await
    .db()
}

pub async fn get(tx: &mut Tx, id: Uuid) -> Result<CustomerProfile, Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLS} FROM customers WHERE id = $1"
    )))
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .db()?
    .ok_or(Error::NotFound)
}

pub async fn update(tx: &mut Tx, id: Uuid, p: ProfilePatch) -> Result<CustomerProfile, Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "UPDATE customers SET first_name = coalesce($2, first_name), last_name = coalesce($3, last_name), \
           phone = coalesce($4, phone), accepts_marketing = coalesce($5, accepts_marketing) WHERE id = $1 RETURNING {COLS}"
    )))
    .bind(id)
    .bind(p.first_name)
    .bind(p.last_name)
    .bind(p.phone)
    .bind(p.accepts_marketing)
    .fetch_optional(&mut **tx)
    .await
    .db()?
    .ok_or(Error::NotFound)
}

/// Admin list, newest first, keyset on id.
pub async fn list(
    tx: &mut Tx,
    after: Option<Uuid>,
    limit: i64,
    email: Option<&str>,
) -> Result<Vec<CustomerProfile>, Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLS} FROM customers WHERE ($1::uuid IS NULL OR id < $1) AND ($2::text IS NULL OR email = $2::citext) ORDER BY id DESC LIMIT $3"
    )))
    .bind(after)
    .bind(email)
    .bind(limit.clamp(1, 250))
    .fetch_all(&mut **tx)
    .await
    .db()
}

#[derive(sqlx::FromRow)]
struct AddrRow {
    id: Uuid,
    is_default: bool,
    first_name: String,
    last_name: String,
    company: String,
    line1: String,
    line2: String,
    city: String,
    region: String,
    postal_code: String,
    country: String,
    phone: String,
}

impl From<AddrRow> for SavedAddress {
    fn from(r: AddrRow) -> Self {
        SavedAddress {
            id: r.id,
            is_default: r.is_default,
            address: Address {
                first_name: r.first_name,
                last_name: r.last_name,
                company: r.company,
                line1: r.line1,
                line2: r.line2,
                city: r.city,
                region: r.region,
                postal_code: r.postal_code,
                country: r.country,
                phone: r.phone,
            },
        }
    }
}

pub async fn addresses(tx: &mut Tx, customer_id: Uuid) -> Result<Vec<SavedAddress>, Error> {
    let rows: Vec<AddrRow> = sqlx::query_as(
        "SELECT id, is_default, first_name, last_name, company, line1, line2, city, region, postal_code, country, phone \
         FROM customer_addresses WHERE customer_id = $1 ORDER BY is_default DESC, id",
    )
    .bind(customer_id)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    Ok(rows.into_iter().map(Into::into).collect())
}

/// Add an address; `make_default` (or first address) demotes the previous default.
pub async fn add_address(
    tx: &mut Tx,
    shop_id: Uuid,
    customer_id: Uuid,
    a: Address,
    make_default: bool,
) -> Result<SavedAddress, Error> {
    a.validate().map_err(|e| invalid(&e))?;
    let has_any: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM customer_addresses WHERE customer_id = $1)",
    )
    .bind(customer_id)
    .fetch_one(&mut **tx)
    .await
    .db()?;
    let is_default = make_default || !has_any;
    if is_default {
        sqlx::query("UPDATE customer_addresses SET is_default = false WHERE customer_id = $1 AND is_default")
            .bind(customer_id)
            .execute(&mut **tx)
            .await
            .db()?;
    }
    let row: AddrRow = sqlx::query_as(
        "INSERT INTO customer_addresses (id, shop_id, customer_id, is_default, first_name, last_name, company, line1, line2, city, region, postal_code, country, phone) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, upper($13), $14) \
         RETURNING id, is_default, first_name, last_name, company, line1, line2, city, region, postal_code, country, phone",
    )
    .bind(new_id())
    .bind(shop_id)
    .bind(customer_id)
    .bind(is_default)
    .bind(a.first_name)
    .bind(a.last_name)
    .bind(a.company)
    .bind(a.line1)
    .bind(a.line2)
    .bind(a.city)
    .bind(a.region)
    .bind(a.postal_code)
    .bind(a.country)
    .bind(a.phone)
    .fetch_one(&mut **tx)
    .await
    .db()?;
    Ok(row.into())
}

pub async fn delete_address(tx: &mut Tx, customer_id: Uuid, id: Uuid) -> Result<(), Error> {
    let n = sqlx::query("DELETE FROM customer_addresses WHERE id = $1 AND customer_id = $2")
        .bind(id)
        .bind(customer_id)
        .execute(&mut **tx)
        .await
        .db()?
        .rows_affected();
    if n == 0 { Err(Error::NotFound) } else { Ok(()) }
}
