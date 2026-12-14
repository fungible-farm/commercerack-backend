//! Create a shop with its primary domain, owner account and default location (CLI `bootstrap`, tests).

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
    let hash = password::hash(s.owner_password)?;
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
