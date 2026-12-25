//! axum extractors. State must provide `PgPool` via `FromRef`.
//!
//! - `Shop`: tenant from `X-Shop-Domain` header, else `Host` (port stripped), via `shop_domains`.
//! - `Staff`: admin principal from `Authorization: Bearer` (staff session or API key).
//! - `Customer` / `MaybeCustomer`: storefront principal; a `crk_` session token (its shop must equal the
//!   request's `Shop`) or, with OIDC on, the IdP (Zitadel) access token itself (docs/zitadel-sso.md).

use axum::extract::{FromRef, FromRequestParts};
use axum::http::request::Parts;
use commercerack_core::{Currency, Error, Id, money::parse_currency};
use commercerack_db::DbResultExt;
use sqlx::PgPool;

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use crate::Role;
use crate::oidc::{Identity, Registry, Verifier};
use crate::token::{self, Kind};

/// Links a first-seen IdP identity to this shop's customer. Implemented by the API with
/// `commercerack_customer::sign_in_oidc` (auth cannot depend on the customer crate).
pub trait IdentityLinker: Send + Sync {
    fn link<'a>(
        &'a self,
        pool: &'a PgPool,
        shop_id: Id,
        id: &'a Identity,
    ) -> Pin<Box<dyn Future<Output = Result<Id, Error>> + Send + 'a>>;
}

/// OIDC bearer support for the storefront extractors; state provides `Option<OidcBearer>` (`None` = off).
#[derive(Clone)]
pub struct OidcBearer {
    pub registry: Arc<Registry>,
    pub linker: Arc<dyn IdentityLinker>,
}

#[derive(serde::Deserialize)]
struct Sub {
    sub: String,
    #[serde(default)]
    iat: Option<i64>,
}

/// Customer for an IdP access token used directly as the storefront bearer. Hot path: signature +
/// claims (cached JWKS) and one indexed lookup; the IdP (userinfo) is only asked on first sight.
async fn customer_from_idp_token(
    pool: &PgPool,
    o: &OidcBearer,
    shop_id: Id,
    t: &str,
) -> Result<Id, Error> {
    // the shop's own issuer (or the default): a token from another shop's IdP is refused
    let v: Arc<Verifier> = o
        .registry
        .for_shop(pool, shop_id)
        .await?
        .ok_or(Error::Unauthorized)?;
    let Sub { sub, iat } = v.verify_claims(t).await?;
    let issuer = &v.config().issuer;
    crate::revoke::ensure_not_revoked(pool, issuer, &sub, iat).await?;
    let mut tx = commercerack_db::tenant_tx(pool, shop_id).await.db()?;
    let linked: Option<Id> = sqlx::query_scalar(
        "SELECT customer_id FROM customer_identities WHERE issuer = $1 AND subject = $2",
    )
    .bind(issuer)
    .bind(&sub)
    .fetch_optional(&mut *tx)
    .await
    .db()?;
    tx.commit().await.db()?;
    match linked {
        Some(c) => Ok(c),
        None => o.linker.link(pool, shop_id, &v.verify(t).await?).await,
    }
}

#[derive(Debug, Clone)]
pub struct Shop {
    pub id: Id,
    pub handle: String,
    pub currency: Currency,
}

#[derive(Debug, Clone)]
pub struct Staff {
    pub shop_id: Id,
    /// staff user id, or API key id
    pub actor_id: Id,
    pub role: Role,
    pub via_api_key: bool,
    /// Sign-in name (email / Entra name) or API key name.
    pub name: String,
    /// Set when the request changes something; [`crate::audit::record`] stores it with the change.
    pub change: Option<crate::audit::Change>,
}

impl Staff {
    /// RBAC gate: `staff.require(Role::Admin)?`.
    pub fn require(&self, min: Role) -> Result<(), Error> {
        if self.role >= min {
            Ok(())
        } else {
            Err(Error::Forbidden)
        }
    }
}

#[derive(Debug, Clone)]
pub struct Customer {
    pub shop: Shop,
    pub customer_id: Id,
}

/// Storefront request with optional login; carries the resolved `Shop` either way.
#[derive(Debug, Clone)]
pub struct MaybeCustomer {
    pub shop: Shop,
    pub customer_id: Option<Id>,
}

#[must_use]
pub fn bearer(parts: &Parts) -> Option<&str> {
    parts
        .headers
        .get(axum::http::header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .map(str::trim)
}

fn host(parts: &Parts) -> Option<String> {
    let h = parts
        .headers
        .get("x-shop-domain")
        .or_else(|| parts.headers.get(axum::http::header::HOST))?
        .to_str()
        .ok()?;
    let h = h.rsplit_once(':').map_or(h, |(d, port)| {
        if port.chars().all(|c| c.is_ascii_digit()) {
            d
        } else {
            h
        }
    });
    Some(h.trim().to_ascii_lowercase())
}

pub async fn shop_by_domain(pool: &PgPool, domain: &str) -> Result<Option<Shop>, Error> {
    let row: Option<(Id, String, String)> = sqlx::query_as(
        "SELECT s.id, s.handle::text, s.currency FROM shop_domains d JOIN shops s ON s.id = d.shop_id WHERE d.domain = $1::citext",
    )
    .bind(domain)
    .fetch_optional(pool)
    .await
    .db()?;
    row.map(|(id, handle, c)| {
        Ok(Shop {
            id,
            handle,
            currency: parse_currency(&c)?,
        })
    })
    .transpose()
}

impl<S> FromRequestParts<S> for Shop
where
    S: Send + Sync,
    PgPool: FromRef<S>,
{
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let pool = PgPool::from_ref(state);
        let d = host(parts).ok_or_else(|| Error::invalid("missing Host or X-Shop-Domain"))?;
        shop_by_domain(&pool, &d).await?.ok_or(Error::NotFound)
    }
}

/// Every authenticated admin request is an `audit` event (who, which shop, what); joins `admin.login`
/// (Entra oid / agent client id) on `staff_id`.
fn audited(parts: &Parts, mut s: Staff) -> Staff {
    s.change = crate::audit::Change::of(parts);
    tracing::info!(target: "audit", event = "admin.request", method = %parts.method, path = parts.uri.path(),
        shop_id = %s.shop_id, staff_id = %s.actor_id, role = s.role.as_str(), api_key = s.via_api_key);
    s
}

impl<S> FromRequestParts<S> for Staff
where
    S: Send + Sync,
    PgPool: FromRef<S>,
{
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let pool = PgPool::from_ref(state);
        let t = bearer(parts).ok_or(Error::Unauthorized)?;
        if let Some((shop_id, uid)) = token::lookup_session(&pool, t, Kind::Staff).await? {
            // role read live so demotions take effect immediately. staff_users has forced RLS: read it in
            // the session's tenant tx, or a non-superuser login sees no rows (review B2).
            let mut tx = commercerack_db::tenant_tx(&pool, shop_id).await.db()?;
            let row: Option<(String, String)> =
                sqlx::query_as("SELECT role, email::text FROM staff_users WHERE id = $1")
                    .bind(uid)
                    .fetch_optional(&mut *tx)
                    .await
                    .db()?;
            tx.commit().await.db()?;
            let (role, name) = row.ok_or(Error::Unauthorized)?;
            let role = Role::parse(&role).ok_or(Error::Unauthorized)?;
            return Ok(audited(
                parts,
                Staff {
                    shop_id,
                    actor_id: uid,
                    role,
                    via_api_key: false,
                    name,
                    change: None,
                },
            ));
        }
        let (shop_id, key_id, role, name) = token::lookup_api_key(&pool, t)
            .await?
            .ok_or(Error::Unauthorized)?;
        Ok(audited(
            parts,
            Staff {
                shop_id,
                actor_id: key_id,
                role,
                via_api_key: true,
                name,
                change: None,
            },
        ))
    }
}

impl<S> FromRequestParts<S> for MaybeCustomer
where
    S: Send + Sync,
    PgPool: FromRef<S>,
    Option<OidcBearer>: FromRef<S>,
{
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let shop = Shop::from_request_parts(parts, state).await?;
        let Some(t) = bearer(parts) else {
            return Ok(MaybeCustomer {
                shop,
                customer_id: None,
            });
        };
        let pool = PgPool::from_ref(state);
        if !t.starts_with("crk_") {
            // not one of our tokens: an IdP access token, if OIDC is on
            let o = Option::<OidcBearer>::from_ref(state).ok_or(Error::Unauthorized)?;
            let cid = customer_from_idp_token(&pool, &o, shop.id, t).await?;
            return Ok(MaybeCustomer {
                shop,
                customer_id: Some(cid),
            });
        }
        match token::lookup_session(&pool, t, Kind::Customer).await? {
            Some((shop_id, cid)) if shop_id == shop.id => Ok(MaybeCustomer {
                shop,
                customer_id: Some(cid),
            }),
            _ => Err(Error::Unauthorized), // a bad token is an error, not silently anonymous
        }
    }
}

impl<S> FromRequestParts<S> for Customer
where
    S: Send + Sync,
    PgPool: FromRef<S>,
    Option<OidcBearer>: FromRef<S>,
{
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let m = MaybeCustomer::from_request_parts(parts, state).await?;
        let customer_id = m.customer_id.ok_or(Error::Unauthorized)?;
        Ok(Customer {
            shop: m.shop,
            customer_id,
        })
    }
}

#[cfg(test)]
mod tests {
    use axum::http::Request;

    fn parts(h: &[(&str, &str)]) -> axum::http::request::Parts {
        let mut b = Request::builder();
        for (k, v) in h {
            b = b.header(*k, *v);
        }
        b.body(()).expect("req").into_parts().0
    }

    #[test]
    fn host_resolution() {
        assert_eq!(
            super::host(&parts(&[("host", "Shop.Example.com:8080")])).as_deref(),
            Some("shop.example.com")
        );
        assert_eq!(
            super::host(&parts(&[("host", "a.com"), ("x-shop-domain", "b.com")])).as_deref(),
            Some("b.com")
        );
        assert_eq!(super::host(&parts(&[])), None);
    }

    #[test]
    fn bearer_parse() {
        assert_eq!(
            super::bearer(&parts(&[("authorization", "Bearer crk_x")])),
            Some("crk_x")
        );
        assert_eq!(super::bearer(&parts(&[("authorization", "Basic x")])), None);
    }
}
