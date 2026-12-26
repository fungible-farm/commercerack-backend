//! Create a shop with its primary domain, owner account and default location (CLI `bootstrap`, tests);
//! `ensure_shop` is the idempotent variant (`bootstrap --if-missing`).

use commercerack_auth::password;
use commercerack_core::{Currency, Error, new_id};
use commercerack_db::DbResultExt;
use sqlx::PgPool;
use uuid::Uuid;

pub struct NewShop<'a> {
    pub handle: &'a str,
    pub name: &'a str,
    pub currency: Currency,
    pub domain: &'a str,
    pub owner_email: &'a str,
    pub owner_password: &'a str,
}

pub async fn create_shop(pool: &PgPool, s: &NewShop<'_>) -> Result<Uuid, Error> {
    let id = new_id();
    let hash = password::hash_async(s.owner_password).await?;
    let mut tx = pool.begin().await.db()?;
    sqlx::query("INSERT INTO shops (id, handle, name, currency) VALUES ($1, $2, $3, $4)")
        .bind(id)
        .bind(s.handle)
        .bind(s.name)
        .bind(s.currency.code())
        .execute(&mut *tx)
        .await
        .db()?;
    sqlx::query(
        "INSERT INTO shop_domains (domain, shop_id, is_primary) VALUES (lower($1), $2, true)",
    )
    .bind(s.domain)
    .bind(id)
    .execute(&mut *tx)
    .await
    .db()?;
    tx.commit().await.db()?;
    let mut tx = commercerack_db::tenant_tx(pool, id).await.db()?;
    sqlx::query("INSERT INTO staff_users (id, shop_id, email, password_hash, role) VALUES ($1, $2, $3, $4, 'owner')")
        .bind(new_id())
        .bind(id)
        .bind(s.owner_email)
        .bind(hash)
        .execute(&mut *tx)
        .await
        .db()?;
    commercerack_inventory::create_location(&mut tx, id, "Default", true).await?;
    tx.commit().await.db()?;
    Ok(id)
}

/// `mail-from`: the sender of the shop's customer emails; empty = no emails. Returns the shop's id.
///
/// # Errors
/// Not an address, or no such shop.
pub async fn set_mail_from(pool: &PgPool, handle: &str, from: &str) -> Result<Uuid, Error> {
    if !from.is_empty() && !validator::ValidateEmail::validate_email(&from) {
        return Err(Error::invalid("--from is not an email address"));
    }
    sqlx::query_scalar(
        "UPDATE shops SET mail_from = nullif($2, '')::citext WHERE handle = $1 RETURNING id",
    )
    .bind(handle)
    .bind(from)
    .fetch_one(pool)
    .await
    .db()
}

/// `bootstrap --if-missing`: the shop with `s.handle` if it exists (nothing is changed, not even the
/// owner password), else `create_shop`. Returns `(id, created)`. Safe to run on every start.
pub async fn ensure_shop(pool: &PgPool, s: &NewShop<'_>) -> Result<(Uuid, bool), Error> {
    if let Some(id) = shop_id(pool, s.handle).await? {
        return Ok((id, false));
    }
    match create_shop(pool, s).await {
        Ok(id) => Ok((id, true)),
        // a concurrent bootstrap won the race
        Err(Error::Conflict(_)) => shop_id(pool, s.handle)
            .await?
            .map(|id| (id, false))
            .ok_or_else(|| Error::conflict("shop domain already in use")),
        Err(e) => Err(e),
    }
}

async fn shop_id(pool: &PgPool, handle: &str) -> Result<Option<Uuid>, Error> {
    sqlx::query_scalar("SELECT id FROM shops WHERE handle = $1::citext")
        .bind(handle)
        .fetch_optional(pool)
        .await
        .db()
}
