//! Staff side of a customer: search, tags, notes, what they spent. Nothing here reaches the storefront,
//! which serves [`CustomerProfile`] itself.

use chrono::{DateTime, Utc};
use commercerack_core::{Error, new_id, normalize_email, normalize_tags};
use commercerack_db::{DbResultExt, Tx};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;
use validator::Validate;

use crate::{COLS, CustomerProfile, SavedAddress, invalid};

/// A customer as staff see them.
#[derive(Debug, Clone, Serialize, ToSchema, sqlx::FromRow)]
pub struct StaffCustomer {
    #[serde(flatten)]
    #[sqlx(flatten)]
    pub profile: CustomerProfile,
    pub tags: Vec<String>,
    /// Orders placed, without cancelled ones.
    pub orders: i64,
    /// Paid minus refunded, in the shop's currency.
    pub spent_minor: i64,
    pub last_order_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, ToSchema, sqlx::FromRow)]
pub struct CustomerNote {
    pub id: Uuid,
    /// Name at the time of writing.
    pub author: String,
    pub body: String,
    pub created_at: DateTime<Utc>,
}

/// Everything the customer page shows; their orders come from `GET /orders?customer_id=`.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct CustomerPage {
    #[serde(flatten)]
    pub customer: StaffCustomer,
    pub addresses: Vec<SavedAddress>,
    pub notes: Vec<CustomerNote>,
}

#[derive(Debug, Clone, Default, Deserialize, utoipa::IntoParams)]
pub struct CustomerQuery {
    /// 1 to 250, default 50.
    pub limit: Option<i64>,
    /// Keyset cursor: last seen customer id (newest first).
    pub before: Option<Uuid>,
    /// Whole email address.
    pub email: Option<String>,
    /// Part of a name, email or phone number.
    pub q: Option<String>,
    pub tag: Option<String>,
    /// Agreed to marketing emails, or not.
    pub accepts_marketing: Option<bool>,
}

fn select() -> String {
    format!(
        "SELECT {COLS}, tags, o.orders, o.spent_minor, o.last_order_at FROM customers \
         CROSS JOIN LATERAL (SELECT count(*) FILTER (WHERE status <> 'cancelled') AS orders, \
           coalesce(sum(paid_minor - refunded_minor), 0)::bigint AS spent_minor, max(created_at) AS last_order_at \
           FROM orders WHERE customer_id = customers.id) o"
    )
}

/// Newest first.
pub async fn search(tx: &mut Tx, q: &CustomerQuery) -> Result<Vec<StaffCustomer>, Error> {
    let text = q.q.as_deref().map(str::trim).filter(|s| !s.is_empty());
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{} WHERE ($1::uuid IS NULL OR id < $1) AND ($2::text IS NULL OR email = $2::citext) \
         AND ($3::text IS NULL OR strpos(lower(first_name || ' ' || last_name), lower($3)) > 0 \
           OR strpos(lower(email::text), lower($3)) > 0 OR strpos(phone, $3) > 0) \
         AND ($4::text IS NULL OR tags @> ARRAY[$4]) AND ($5::boolean IS NULL OR accepts_marketing = $5) \
         ORDER BY id DESC LIMIT $6",
        select()
    )))
    .bind(q.before)
    .bind(q.email.as_deref())
    .bind(text)
    .bind(q.tag.as_deref())
    .bind(q.accepts_marketing)
    .bind(q.limit.unwrap_or(50).clamp(1, 250))
    .fetch_all(&mut **tx)
    .await
    .db()
}

pub async fn get(tx: &mut Tx, id: Uuid) -> Result<CustomerPage, Error> {
    let customer = sqlx::query_as(sqlx::AssertSqlSafe(format!("{} WHERE id = $1", select())))
        .bind(id)
        .fetch_optional(&mut **tx)
        .await
        .db()?
        .ok_or(Error::NotFound)?;
    let notes = sqlx::query_as(
        "SELECT id, author, body, created_at FROM customer_notes WHERE customer_id = $1 ORDER BY id",
    )
    .bind(id)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    Ok(CustomerPage {
        customer,
        addresses: crate::addresses(tx, id).await?,
        notes,
    })
}

#[derive(Debug, Clone, Default, Deserialize, Validate, ToSchema)]
pub struct NewCustomer {
    #[validate(email)]
    pub email: String,
    #[serde(default)]
    #[validate(length(max = 200))]
    pub first_name: String,
    #[serde(default)]
    #[validate(length(max = 200))]
    pub last_name: String,
    #[validate(length(max = 50))]
    pub phone: Option<String>,
    /// Only with their consent.
    #[serde(default)]
    pub accepts_marketing: bool,
}

/// Add a customer without a login, like a guest: later guest orders with this email are theirs.
///
/// # Errors
/// Conflict when a customer with this email exists, registered or not.
pub async fn create(tx: &mut Tx, shop_id: Uuid, mut n: NewCustomer) -> Result<CustomerPage, Error> {
    n.email = normalize_email(&n.email);
    n.validate().map_err(|e| invalid(&e))?;
    let id: Option<Uuid> = sqlx::query_scalar(
        "INSERT INTO customers (id, shop_id, email, first_name, last_name, phone, accepts_marketing) \
         SELECT $1, $2, $3, $4, $5, $6, $7 \
         WHERE NOT EXISTS (SELECT 1 FROM customers WHERE email = $3::citext) \
         ON CONFLICT (shop_id, email) WHERE password_hash IS NULL DO NOTHING RETURNING id",
    )
    .bind(new_id())
    .bind(shop_id)
    .bind(&n.email)
    .bind(n.first_name.trim())
    .bind(n.last_name.trim())
    .bind(phone(n.phone.as_deref()))
    .bind(n.accepts_marketing)
    .fetch_optional(&mut **tx)
    .await
    .db()?;
    let id = id.ok_or_else(|| Error::conflict("a customer with this email exists"))?;
    get(tx, id).await
}

/// Empty = none.
fn phone(p: Option<&str>) -> Option<&str> {
    p.map(str::trim).filter(|p| !p.is_empty())
}

/// Fields staff may change; absent = unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Validate, ToSchema)]
pub struct CustomerPatch {
    /// Not for customers with a login: they sign in with it. Placed orders keep their own email.
    #[validate(email)]
    pub email: Option<String>,
    #[validate(length(max = 200))]
    pub first_name: Option<String>,
    #[validate(length(max = 200))]
    pub last_name: Option<String>,
    /// Empty = none.
    #[validate(length(max = 50))]
    pub phone: Option<String>,
    /// Only with their consent.
    pub accepts_marketing: Option<bool>,
    /// Replaces all tags: up to 20, 1 to 40 characters each, stored in lower case.
    pub tags: Option<Vec<String>>,
}

pub async fn patch(tx: &mut Tx, id: Uuid, mut p: CustomerPatch) -> Result<CustomerPage, Error> {
    p.email = p.email.as_deref().map(normalize_email);
    p.validate().map_err(|e| invalid(&e))?;
    let now = lock(tx, id).await?;
    if let Some(email) = p.email.filter(|e| *e != now.email) {
        if now.registered {
            return Err(Error::conflict(
                "this customer signs in with their email, so only they can change it",
            ));
        }
        let taken: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM customers WHERE email = $1::citext AND id <> $2)",
        )
        .bind(&email)
        .bind(id)
        .fetch_one(&mut **tx)
        .await
        .db()?;
        if taken {
            return Err(Error::conflict("a customer with this email exists"));
        }
        sqlx::query("UPDATE customers SET email = $2 WHERE id = $1")
            .bind(id)
            .bind(email)
            .execute(&mut **tx)
            .await
            .db()?;
    }
    sqlx::query(
        "UPDATE customers SET first_name = coalesce($2, first_name), last_name = coalesce($3, last_name), \
           phone = CASE WHEN $4 THEN $5 ELSE phone END, accepts_marketing = coalesce($6, accepts_marketing), \
           tags = coalesce($7, tags) WHERE id = $1",
    )
    .bind(id)
    .bind(p.first_name.as_deref().map(str::trim))
    .bind(p.last_name.as_deref().map(str::trim))
    .bind(p.phone.is_some())
    .bind(phone(p.phone.as_deref()))
    .bind(p.accepts_marketing)
    .bind(p.tags.as_deref().map(normalize_tags).transpose()?)
    .execute(&mut **tx)
    .await
    .db()?;
    get(tx, id).await
}

/// The profile, held until the tx ends. 404 for an unknown customer.
pub(crate) async fn lock(tx: &mut Tx, id: Uuid) -> Result<CustomerProfile, Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLS} FROM customers WHERE id = $1 FOR UPDATE"
    )))
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .db()?
    .ok_or(Error::NotFound)
}

pub async fn add_note(
    tx: &mut Tx,
    shop_id: Uuid,
    id: Uuid,
    author: &str,
    body: &str,
) -> Result<CustomerPage, Error> {
    let body = body.trim();
    if body.is_empty() || body.chars().count() > 5000 {
        return Err(Error::invalid("a note has 1 to 5000 characters"));
    }
    lock(tx, id).await?;
    sqlx::query("INSERT INTO customer_notes (id, shop_id, customer_id, author, body) VALUES ($1, $2, $3, $4, $5)")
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
