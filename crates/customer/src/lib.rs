//! commercerack-customer: customer accounts (guest or registered) and saved addresses.

pub mod desk;
pub mod erase;

use chrono::{DateTime, Utc};
use commercerack_auth::oidc::Identity;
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
    /// `false` for guest customers created at checkout; `true` with a password or a linked SSO login.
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

const COLS: &str = "id, email::text AS email, first_name, last_name, phone, accepts_marketing, (password_hash IS NOT NULL OR EXISTS (SELECT 1 FROM customer_identities i WHERE i.customer_id = customers.id)) AS registered, created_at";

fn invalid(e: &validator::ValidationErrors) -> Error {
    Error::invalid(e.to_string().replace('\n', "; "))
}

/// Register a new account. Existing registered email → Conflict.
/// A guest record with the same email is left alone (separate row): owning an email is not proven here,
/// so its guest orders are never adopted (review B1; linking needs a verified-email flow).
/// `hash` comes from [`password_hash`].
pub async fn register(
    tx: &mut Tx,
    shop_id: Uuid,
    r: Register,
    hash: &str,
) -> Result<CustomerProfile, Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "INSERT INTO customers (id, shop_id, email, password_hash, first_name, last_name, accepts_marketing) \
         VALUES ($1, $2, $3, $4, $5, $6, $7) \
         ON CONFLICT (shop_id, email) WHERE password_hash IS NOT NULL DO NOTHING \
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

/// Check a registration and hash its password. Slow on purpose (Argon2, and a queue for it), so call it
/// before opening a tx: a login burst must not hold the connections of the whole shop.
pub async fn password_hash(r: &Register) -> Result<String, Error> {
    r.validate().map_err(|e| invalid(&e))?;
    password::hash_async(&r.password).await
}

/// Account of `email` and its password hash.
pub type Credentials = Option<(Uuid, String)>;

pub async fn credentials(tx: &mut Tx, email: &str) -> Result<Credentials, Error> {
    sqlx::query_as("SELECT id, password_hash FROM customers WHERE email = $1::citext AND password_hash IS NOT NULL")
            .bind(commercerack_core::normalize_email(email))
            .fetch_optional(&mut **tx)
            .await
            .db()
}

/// Verify a password; `None` on any mismatch, after the same work (no user enumeration). Slow: call it
/// outside a tx, as [`password_hash`].
pub async fn authenticate(found: Credentials, pw: &str) -> Option<Uuid> {
    let (id, hash) = found.unzip();
    password::verify_async(pw, hash.as_deref())
        .await
        .then_some(id)
        .flatten()
}

/// Find-or-create the guest customer for an anonymous checkout. Never a registered account: a guest
/// order reaches an account only when the shopper is logged in.
pub async fn ensure_guest(tx: &mut Tx, shop_id: Uuid, email: &str) -> Result<Uuid, Error> {
    sqlx::query_scalar(
        "INSERT INTO customers (id, shop_id, email) VALUES ($1, $2, $3) \
         ON CONFLICT (shop_id, email) WHERE password_hash IS NULL DO UPDATE SET email = customers.email RETURNING id",
    )
    .bind(new_id())
    .bind(shop_id)
    .bind(email.trim())
    .fetch_one(&mut **tx)
    .await
    .db()
}

/// Resolve an SSO (OIDC) login to this shop's customer; RLS scopes everything to the tx's shop.
///
/// 1. `(issuer, subject)` already linked → that customer (`link_to` must match or be `None`).
/// 2. `link_to = Some(id)`: the caller is logged in as `id` (password session) AND holds the IdP token,
///    so both are proven → link. This is the only way an SSO login reaches a password account.
/// 3. Else the IdP must vouch for the email (`email_verified`): the shop's guest row for that email
///    becomes the account (its guest orders follow: ownership is now proven, cf. review B1), or a new
///    row is created. A password account with the same email is NEVER auto-linked: its email was never
///    verified, so whoever registered it first could otherwise read the SSO user's orders.
pub async fn sign_in_oidc(
    tx: &mut Tx,
    shop_id: Uuid,
    id: &Identity,
    link_to: Option<Uuid>,
) -> Result<Uuid, Error> {
    let linked: Option<Uuid> = sqlx::query_scalar(
        "SELECT customer_id FROM customer_identities WHERE issuer = $1 AND subject = $2",
    )
    .bind(&id.issuer)
    .bind(&id.subject)
    .fetch_optional(&mut **tx)
    .await
    .db()?;
    if let Some(c) = linked {
        return match link_to {
            Some(l) if l != c => Err(Error::conflict(
                "this sign-in is already linked to another account",
            )),
            _ => Ok(c),
        };
    }
    let cid = match (link_to, id.email.as_deref()) {
        (Some(c), _) => c,
        (None, Some(email)) if id.email_verified => {
            let c = ensure_guest(tx, shop_id, email).await?;
            sqlx::query(
                "UPDATE customers SET first_name = CASE WHEN first_name = '' THEN $2 ELSE first_name END, \
                   last_name = CASE WHEN last_name = '' THEN $3 ELSE last_name END WHERE id = $1",
            )
            .bind(c)
            .bind(&id.given_name)
            .bind(&id.family_name)
            .execute(&mut **tx)
            .await
            .db()?;
            c
        }
        _ => {
            return Err(Error::invalid(
                "identity provider did not supply a verified email",
            ));
        }
    };
    // concurrent first sign-ins race on the PK: the loser's insert is a no-op and the follow-up read
    // (a new statement, so a new READ COMMITTED snapshot) returns the winner's link
    sqlx::query(
        "INSERT INTO customer_identities (shop_id, issuer, subject, customer_id) VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING",
    )
    .bind(shop_id)
    .bind(&id.issuer)
    .bind(&id.subject)
    .bind(cid)
    .execute(&mut **tx)
    .await
    .db()?;
    let c: Uuid = sqlx::query_scalar(
        "SELECT customer_id FROM customer_identities WHERE issuer = $1 AND subject = $2",
    )
    .bind(&id.issuer)
    .bind(&id.subject)
    .fetch_one(&mut **tx)
    .await
    .db()?;
    if link_to.is_some_and(|l| l != c) {
        return Err(Error::conflict(
            "this sign-in is already linked to another account",
        ));
    }
    Ok(c)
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
        clear_default(tx, customer_id).await?;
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

async fn clear_default(tx: &mut Tx, customer_id: Uuid) -> Result<(), Error> {
    sqlx::query(
        "UPDATE customer_addresses SET is_default = false WHERE customer_id = $1 AND is_default",
    )
    .bind(customer_id)
    .execute(&mut **tx)
    .await
    .db()?;
    Ok(())
}

/// Replace an address. `make_default` demotes the previous default; `false` leaves the default as it is.
pub async fn update_address(
    tx: &mut Tx,
    customer_id: Uuid,
    id: Uuid,
    a: Address,
    make_default: bool,
) -> Result<SavedAddress, Error> {
    a.validate().map_err(|e| invalid(&e))?;
    if make_default {
        clear_default(tx, customer_id).await?;
    }
    let row: Option<AddrRow> = sqlx::query_as(
        "UPDATE customer_addresses SET is_default = is_default OR $3, first_name = $4, last_name = $5, company = $6, \
           line1 = $7, line2 = $8, city = $9, region = $10, postal_code = $11, country = upper($12), phone = $13 \
         WHERE id = $1 AND customer_id = $2 \
         RETURNING id, is_default, first_name, last_name, company, line1, line2, city, region, postal_code, country, phone",
    )
    .bind(id)
    .bind(customer_id)
    .bind(make_default)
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
    .fetch_optional(&mut **tx)
    .await
    .db()?;
    row.map(Into::into).ok_or(Error::NotFound)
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
