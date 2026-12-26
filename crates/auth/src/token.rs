//! Opaque bearer tokens `crk_<43 base64url chars>` (256-bit). Only sha256(token) is stored.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{Duration, Utc};
use commercerack_core::{Error, Id, new_id};
use commercerack_db::DbResultExt;
use rand::RngCore;
use sha2::{Digest, Sha256};
use sqlx::PgPool;

use crate::Role;

#[must_use]
pub fn generate() -> String {
    let mut b = [0u8; 32];
    rand::rng().fill_bytes(&mut b);
    format!("crk_{}", URL_SAFE_NO_PAD.encode(b))
}

#[must_use]
pub fn digest(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Staff,
    Customer,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Kind::Staff => "staff",
            Kind::Customer => "customer",
        }
    }
}

/// Issue a session token for `subject_id`; returns the plaintext token (shown once).
pub async fn create_session(
    pool: &PgPool,
    shop_id: Id,
    kind: Kind,
    subject_id: Id,
    ttl_hours: i64,
) -> Result<String, Error> {
    insert_session(pool, shop_id, kind, subject_id, ttl_hours, None, None).await
}

/// [`create_session`] for staff: it also ends after `idle_hours` without a request (0 = no such limit).
pub async fn create_staff_session(
    pool: &PgPool,
    shop_id: Id,
    staff_id: Id,
    ttl_hours: i64,
    idle_hours: i64,
) -> Result<String, Error> {
    let idle = Some(idle_hours).filter(|h| *h != 0);
    insert_session(pool, shop_id, Kind::Staff, staff_id, ttl_hours, idle, None).await
}

/// Like [`create_session`], remembering the IdP login `(issuer, subject)` it came from, so an IdP
/// revocation ends it (crate::revoke).
pub async fn create_idp_session(
    pool: &PgPool,
    shop_id: Id,
    kind: Kind,
    subject_id: Id,
    ttl_hours: i64,
    idp: (&str, &str),
) -> Result<String, Error> {
    insert_session(pool, shop_id, kind, subject_id, ttl_hours, None, Some(idp)).await
}

async fn insert_session(
    pool: &PgPool,
    shop_id: Id,
    kind: Kind,
    subject_id: Id,
    ttl_hours: i64,
    idle_hours: Option<i64>,
    idp: Option<(&str, &str)>,
) -> Result<String, Error> {
    let t = generate();
    // with an idle limit, `expires_at` moves with use (see lookup_session), up to `ends_at`
    let ends = Utc::now() + Duration::hours(ttl_hours);
    let expires = idle_hours.map_or(ends, |h| ends.min(Utc::now() + Duration::hours(h)));
    sqlx::query(
        "INSERT INTO sessions (token_hash, shop_id, kind, subject_id, expires_at, idp_issuer, idp_subject, ends_at, idle_ttl) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9 * interval '1 hour')",
    )
        .bind(digest(&t))
        .bind(shop_id)
        .bind(kind.as_str())
        .bind(subject_id)
        .bind(expires)
        .bind(idp.map(|i| i.0))
        .bind(idp.map(|i| i.1))
        .bind(ends)
        .bind(idle_hours)
        .execute(pool)
        .await
        .db()?;
    Ok(t)
}

/// End every session of one staff user (review round 4 F1: Entra stopped granting a role). Returns how
/// many were deleted.
pub async fn revoke_staff_sessions(pool: &PgPool, shop_id: Id, staff_id: Id) -> Result<u64, Error> {
    Ok(sqlx::query(
        "DELETE FROM sessions WHERE shop_id = $1 AND kind = 'staff' AND subject_id = $2",
    )
    .bind(shop_id)
    .bind(staff_id)
    .execute(pool)
    .await
    .db()?
    .rows_affected())
}

pub async fn revoke_session(pool: &PgPool, token: &str) -> Result<(), Error> {
    sqlx::query("DELETE FROM sessions WHERE token_hash = $1")
        .bind(digest(token))
        .execute(pool)
        .await
        .db()?;
    Ok(())
}

/// `(shop_id, subject_id)` for a live session of `kind`. Use keeps a session with an idle limit alive.
pub async fn lookup_session(
    pool: &PgPool,
    token: &str,
    kind: Kind,
) -> Result<Option<(Id, Id)>, Error> {
    // `stale`: a twentieth of the idle time has passed, so a busy session is not written on every request
    let row: Option<(Id, Id, bool)> = sqlx::query_as(
        "SELECT shop_id, subject_id, \
           idle_ttl IS NOT NULL AND expires_at < least(ends_at, now() + idle_ttl * 0.95) \
         FROM sessions WHERE token_hash = $1 AND kind = $2 AND expires_at > now()",
    )
    .bind(digest(token))
    .bind(kind.as_str())
    .fetch_optional(pool)
    .await
    .db()?;
    if let Some((_, _, true)) = row {
        sqlx::query(
            "UPDATE sessions SET expires_at = least(ends_at, now() + idle_ttl) WHERE token_hash = $1 AND expires_at > now()",
        )
        .bind(digest(token))
        .execute(pool)
        .await
        .db()?;
    }
    Ok(row.map(|(shop, subject, _)| (shop, subject)))
}

/// Longest life of an API key, and what it gets when nobody asks for another.
pub const API_KEY_MAX_DAYS: u32 = 730;
pub const API_KEY_DEFAULT_DAYS: u32 = 365;

/// A key just made; `token` is not stored and cannot be shown again.
pub struct NewKey {
    pub id: Id,
    pub token: String,
    pub expires_at: chrono::DateTime<Utc>,
}

/// Create an admin API key that works for `days`.
///
/// # Errors
/// `Invalid`: an owner key, or `days` outside 1 to [`API_KEY_MAX_DAYS`].
pub async fn create_api_key(
    pool: &PgPool,
    shop_id: Id,
    name: &str,
    role: Role,
    days: u32,
) -> Result<NewKey, Error> {
    if role == Role::Owner {
        return Err(Error::invalid("api keys cannot have owner role"));
    }
    if !(1..=API_KEY_MAX_DAYS).contains(&days) {
        return Err(Error::invalid(format!(
            "expires_in_days must be 1 to {API_KEY_MAX_DAYS}"
        )));
    }
    let (id, token) = (new_id(), generate());
    let expires_at = sqlx::query_scalar(
        "INSERT INTO api_keys (token_hash, id, shop_id, name, role, expires_at) \
         VALUES ($1, $2, $3, $4, $5, now() + $6 * interval '1 day') RETURNING expires_at",
    )
    .bind(digest(&token))
    .bind(id)
    .bind(shop_id)
    .bind(name)
    .bind(role.as_str())
    .bind(i64::from(days))
    .fetch_one(pool)
    .await
    .db()?;
    Ok(NewKey {
        id,
        token,
        expires_at,
    })
}

/// An admin API key without its secret.
#[derive(Debug, serde::Serialize, utoipa::ToSchema, sqlx::FromRow)]
pub struct ApiKey {
    pub id: uuid::Uuid,
    pub name: String,
    /// `admin` or `staff`.
    pub role: String,
    pub created_at: chrono::DateTime<Utc>,
    pub last_used_at: Option<chrono::DateTime<Utc>>,
    /// The key stops working then. Null: made before keys expired; replace it.
    pub expires_at: Option<chrono::DateTime<Utc>>,
    /// Set when the key was revoked; it no longer works.
    pub revoked_at: Option<chrono::DateTime<Utc>>,
}

/// The shop's keys: working ones first, then newest first.
pub async fn list_api_keys(pool: &PgPool, shop_id: Id) -> Result<Vec<ApiKey>, Error> {
    sqlx::query_as(
        "SELECT id, name, role, created_at, last_used_at, expires_at, revoked_at FROM api_keys WHERE shop_id = $1 \
         ORDER BY revoked_at IS NOT NULL OR coalesce(expires_at <= now(), false), id DESC",
    )
    .bind(shop_id)
    .fetch_all(pool)
    .await
    .db()
}

/// Stop a key from working, from its next request on. Revoking twice keeps the first time.
///
/// # Errors
/// `NotFound`: not a key of this shop.
pub async fn revoke_api_key(pool: &PgPool, shop_id: Id, id: Id) -> Result<(), Error> {
    let n = sqlx::query(
        "UPDATE api_keys SET revoked_at = coalesce(revoked_at, now()) WHERE shop_id = $1 AND id = $2",
    )
    .bind(shop_id)
    .bind(id)
    .execute(pool)
    .await
    .db()?
    .rows_affected();
    if n == 0 { Err(Error::NotFound) } else { Ok(()) }
}

/// `(staff id, live sessions)` of the shop's signed-in staff.
pub async fn staff_sessions(pool: &PgPool, shop_id: Id) -> Result<Vec<(Id, i64)>, Error> {
    sqlx::query_as(
        "SELECT subject_id, count(*) FROM sessions \
         WHERE shop_id = $1 AND kind = 'staff' AND expires_at > now() GROUP BY subject_id",
    )
    .bind(shop_id)
    .fetch_all(pool)
    .await
    .db()
}

/// `(shop_id, key_id, role, key name)` for a key neither revoked nor expired; bumps last_used_at.
pub async fn lookup_api_key(
    pool: &PgPool,
    token: &str,
) -> Result<Option<(Id, Id, Role, String)>, Error> {
    let row: Option<(Id, Id, String, String)> = sqlx::query_as(
        "UPDATE api_keys SET last_used_at = now() WHERE token_hash = $1 AND revoked_at IS NULL \
         AND coalesce(expires_at > now(), true) RETURNING shop_id, id, role, name",
    )
    .bind(digest(token))
    .fetch_optional(pool)
    .await
    .db()?;
    Ok(row.and_then(|(s, id, r, n)| Role::parse(&r).map(|r| (s, id, r, n))))
}

#[cfg(test)]
mod tests {
    #[test]
    fn token_shape() {
        let t = super::generate();
        assert!(t.starts_with("crk_"));
        assert_eq!(t.len(), 4 + 43);
        assert_ne!(t, super::generate());
        assert_eq!(super::digest(&t).len(), 32);
    }
}
