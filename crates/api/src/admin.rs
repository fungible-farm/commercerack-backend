//! `/admin/api/v1`: staff/API-key authenticated. RBAC: reads = staff, writes = admin, keys = owner/admin.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use commercerack_auth::{Role, Staff, audit, token};
use commercerack_catalog::desk as catalog_desk;
use commercerack_catalog::{self as catalog, NewMedia, repo};
use commercerack_core::{Currency, Error, money::parse_currency, new_id};
use commercerack_customer as customer;
use commercerack_db::{DbResultExt, Tx};
use commercerack_inventory as inventory;
use commercerack_order as order;
use commercerack_order::desk::{OrderEmail, OrderPatch, Shipment, StaffOrder, StaffOrderQuery};
use commercerack_payments::desk::{self as payments, MoneySide, NewRefund};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::{router::OpenApiRouter, routes};
use uuid::Uuid;
use validator::ValidateEmail;

use crate::AppState;
use crate::extract::{Body, commit, staff_tx, tx};

type R<T> = Result<Json<T>, Error>;

pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(login))
        .routes(routes!(entra_login))
        .routes(routes!(entra_link))
        .routes(routes!(logout))
        .routes(routes!(shop, update_shop))
        .routes(routes!(me))
        .routes(routes!(audit_log))
        .routes(routes!(
            get_identity_provider,
            put_identity_provider,
            delete_identity_provider
        ))
        .routes(routes!(create_api_key))
        .routes(routes!(list_products, create_product))
        .routes(routes!(product_facets))
        .routes(routes!(bulk_edit_products))
        .routes(routes!(get_product, update_product, delete_product))
        .routes(routes!(duplicate_product))
        .routes(routes!(set_product_options))
        .routes(routes!(add_variant))
        .routes(routes!(update_variant, delete_variant))
        .routes(routes!(list_collections, create_collection))
        .routes(routes!(
            get_collection,
            update_collection,
            delete_collection
        ))
        .routes(routes!(get_collection_products, set_collection_products))
        .routes(routes!(list_locations, create_location))
        .routes(routes!(update_location, delete_location))
        .routes(routes!(list_stock))
        .routes(routes!(get_inventory, set_inventory))
        .routes(routes!(adjust_inventory))
        .routes(routes!(list_customers))
        .routes(routes!(get_customer))
        .routes(routes!(list_orders))
        .routes(routes!(get_order, update_order))
        .routes(routes!(add_order_note))
        .routes(routes!(ship_order))
        .routes(routes!(refund_order))
        .routes(routes!(capture_order))
        .routes(routes!(resend_order_email))
        .routes(routes!(cancel_order))
        .routes(routes!(fulfill_order))
        .routes(routes!(record_transaction))
}

pub(crate) async fn currency(st: &AppState, shop_id: Uuid) -> Result<Currency, Error> {
    let c: String = sqlx::query_scalar("SELECT currency FROM shops WHERE id = $1")
        .bind(shop_id)
        .fetch_one(&st.pool)
        .await
        .db()?;
    parse_currency(&c)
}

// ------------------------------------------------------------------ customer SSO provider

#[derive(Serialize, Deserialize, ToSchema)]
pub struct IdentityProvider {
    /// OIDC issuer; must be the default (`CRK_OIDC_ISSUER`) or listed in `CRK_OIDC_ISSUERS`.
    pub issuer: String,
    /// Accepted `aud` values (Zitadel project id).
    pub audiences: Vec<String>,
}

/// This shop's customer SSO issuer; 404 = the deployment default applies.
#[utoipa::path(get, path = "/identity-provider", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = IdentityProvider), (status = 404)))]
async fn get_identity_provider(State(st): State<AppState>, s: Staff) -> R<IdentityProvider> {
    s.require(Role::Admin)?;
    let mut t = staff_tx(&st, &s).await?;
    let row: Option<(String, Vec<String>)> =
        sqlx::query_as("SELECT issuer, audiences FROM shop_identity_providers")
            .fetch_optional(&mut *t)
            .await
            .db()?;
    commit(t).await?;
    let (issuer, audiences) = row.ok_or(Error::NotFound)?;
    Ok(Json(IdentityProvider { issuer, audiences }))
}

/// Set this shop's customer SSO issuer (owner). Existing SSO customers of another issuer keep their
/// accounts but must sign in through the new issuer (identities are per issuer).
#[utoipa::path(put, path = "/identity-provider", tag = "admin", security(("bearer" = [])), request_body = IdentityProvider,
    responses((status = 200, body = IdentityProvider), (status = 403), (status = 422)))]
async fn put_identity_provider(
    State(st): State<AppState>,
    s: Staff,
    Body(b): Body<IdentityProvider>,
) -> R<IdentityProvider> {
    s.require(Role::Owner)?;
    let audiences: Vec<String> = b
        .audiences
        .iter()
        .map(|a| a.trim().to_owned())
        .filter(|a| !a.is_empty())
        .collect();
    // allowlist + audiences check (and warms the verifier)
    st.oidc.get(commercerack_auth::oidc::OidcConfig {
        issuer: b.issuer.clone(),
        audiences: audiences.clone(),
    })?;
    let mut t = staff_tx(&st, &s).await?;
    sqlx::query(
        "INSERT INTO shop_identity_providers (shop_id, issuer, audiences) VALUES ($1, $2, $3) \
         ON CONFLICT (shop_id) DO UPDATE SET issuer = excluded.issuer, audiences = excluded.audiences",
    )
    .bind(s.shop_id)
    .bind(&b.issuer)
    .bind(&audiences)
    .execute(&mut *t)
    .await
    .db()?;
    commit(t).await?;
    tracing::info!(target: "audit", event = "admin.identity_provider.set", shop_id = %s.shop_id,
        staff_id = %s.actor_id, issuer = %b.issuer);
    Ok(Json(IdentityProvider {
        issuer: b.issuer,
        audiences,
    }))
}

/// Back to the deployment default issuer (owner).
#[utoipa::path(delete, path = "/identity-provider", tag = "admin", security(("bearer" = [])),
    responses((status = 204), (status = 403)))]
async fn delete_identity_provider(
    State(st): State<AppState>,
    s: Staff,
) -> Result<StatusCode, Error> {
    s.require(Role::Owner)?;
    let mut t = staff_tx(&st, &s).await?;
    sqlx::query("DELETE FROM shop_identity_providers")
        .execute(&mut *t)
        .await
        .db()?;
    commit(t).await?;
    tracing::info!(target: "audit", event = "admin.identity_provider.cleared", shop_id = %s.shop_id,
        staff_id = %s.actor_id);
    Ok(StatusCode::NO_CONTENT)
}

// ------------------------------------------------------------------ auth

#[derive(Deserialize, ToSchema)]
pub struct StaffLogin {
    /// Shop handle.
    pub shop: String,
    pub email: String,
    pub password: String,
}

#[derive(Serialize, ToSchema)]
pub struct TokenResponse {
    pub token: String,
}

#[utoipa::path(post, path = "/auth/login", tag = "admin", request_body = StaffLogin,
    responses((status = 200, body = TokenResponse), (status = 401), (status = 429)))]
async fn login(
    State(st): State<AppState>,
    ip: crate::limit::ClientIp,
    Body(b): Body<StaffLogin>,
) -> R<TokenResponse> {
    let scope = format!("staff:{}", b.shop.trim().to_lowercase());
    st.limits.login(&ip, &scope, &b.email)?;
    let shop_id: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM shops WHERE handle = $1::citext")
            .bind(&b.shop)
            .fetch_optional(&st.pool)
            .await
            .db()?;
    let Some(shop_id) = shop_id else {
        let _ = commercerack_auth::password::verify_async(&b.password, None).await; // timing parity
        return Err(Error::Unauthorized);
    };
    let mut t = tx(&st, shop_id).await?;
    let row: Option<(Uuid, String)> =
        sqlx::query_as("SELECT id, password_hash FROM staff_users WHERE email = $1::citext AND password_hash IS NOT NULL")
            .bind(commercerack_core::normalize_email(&b.email))
            .fetch_optional(&mut *t)
            .await
            .db()?;
    commit(t).await?;
    let Some(uid) =
        staff_password_check(row, &b.password, commercerack_auth::password::verify_async).await
    else {
        tracing::info!(target: "audit", event = "admin.login", method = "password", outcome = "failure",
            shop_id = %shop_id, ip = %ip.0);
        return Err(Error::Unauthorized);
    };
    let mut t = tx(&st, shop_id).await?;
    audit::record_sign_in(&mut t, shop_id, uid, "password").await?;
    commit(t).await?;
    let token = token::create_session(
        &st.pool,
        shop_id,
        token::Kind::Staff,
        uid,
        st.cfg.session_ttl_hours,
    )
    .await?;
    st.limits.login_succeeded(&ip, &scope, &b.email);
    tracing::info!(target: "audit", event = "admin.login", method = "password", outcome = "success",
        shop_id = %shop_id, staff_id = %uid, ip = %ip.0);
    Ok(Json(TokenResponse { token }))
}

#[derive(Deserialize, ToSchema)]
pub struct EntraLogin {
    /// Shop handle.
    pub shop: String,
    /// Microsoft Entra ID v2 access token for this API (user via auth code + PKCE, or an agent /
    /// daemon via client credentials).
    pub access_token: String,
}

/// Staff sign-in with Microsoft Entra ID. The role comes only from Entra: app roles `Commerce.Owner|Admin|Staff`
/// (assign them to the managed security group), else `CRK_ENTRA_GROUP_ROLES`. No role → 403. The session
/// lasts `CRK_ENTRA_SESSION_TTL_HOURS`. 404 when `CRK_ENTRA_ISSUER` is unset. Every outcome is audited.
#[utoipa::path(post, path = "/auth/entra", tag = "admin", request_body = EntraLogin,
    responses((status = 200, body = TokenResponse), (status = 401), (status = 403), (status = 404), (status = 429)))]
async fn entra_login(
    State(st): State<AppState>,
    ip: crate::limit::ClientIp,
    Body(b): Body<EntraLogin>,
) -> R<TokenResponse> {
    use commercerack_auth::entra::EntraClaims;
    let entra = st.entra.as_ref().ok_or(Error::NotFound)?;
    st.limits.sso(&ip)?;
    let c: EntraClaims = match entra.verifier.verify_claims(&b.access_token).await {
        Ok(c) => c,
        Err(e) => {
            tracing::info!(target: "audit", event = "admin.login", method = "entra", outcome = "failure",
                reason = "invalid_token", shop = %b.shop, ip = %ip.0);
            return Err(e);
        }
    };
    let audit_denied = |reason: &str| {
        tracing::warn!(target: "audit", event = "admin.login", method = "entra", outcome = "denied", reason,
            shop = %b.shop, entra_oid = %c.oid, entra_tid = %c.tid, azp = c.azp.as_deref().unwrap_or(""),
            app_only = c.is_app(), ip = %ip.0);
    };
    let shop_id: Uuid = sqlx::query_scalar("SELECT id FROM shops WHERE handle = $1::citext")
        .bind(&b.shop)
        .fetch_optional(&st.pool)
        .await
        .db()?
        .ok_or_else(|| {
            audit_denied("unknown_shop");
            Error::Forbidden
        })?;
    let issuer = &entra.verifier.config().issuer;
    let mut db = tx(&st, shop_id).await?;
    let role = match entra.policy.decide(&c) {
        Ok(r) => r,
        Err(d) => {
            // review round 4 F1: role loss in Entra demotes a linked row and ends its sessions now
            let demoted = commercerack_auth::entra::on_denied(&mut db, issuer, &c.oid).await?;
            commit(db).await?;
            if let Some(uid) = demoted {
                let n = token::revoke_staff_sessions(&st.pool, shop_id, uid).await?;
                tracing::warn!(target: "audit", event = "admin.entra.demoted", shop_id = %shop_id,
                    staff_id = %uid, entra_oid = %c.oid, sessions_revoked = n);
            }
            audit_denied(d.as_str());
            return Err(Error::Forbidden);
        }
    };
    let Some(uid) =
        commercerack_auth::entra::sign_in_staff(&mut db, shop_id, issuer, &c, role).await?
    else {
        audit_denied("link_required");
        return Err(Error::Forbidden);
    };
    audit::record_sign_in(&mut db, shop_id, uid, "entra").await?;
    commit(db).await?;
    let token = token::create_session(
        &st.pool,
        shop_id,
        token::Kind::Staff,
        uid,
        st.cfg.entra_session_ttl_hours,
    )
    .await?;
    tracing::info!(target: "audit", event = "admin.login", method = "entra", outcome = "success",
        shop_id = %shop_id, staff_id = %uid, role = role.as_str(), entra_oid = %c.oid, entra_tid = %c.tid,
        azp = c.azp.as_deref().unwrap_or(""), app_only = c.is_app(), ip = %ip.0);
    Ok(Json(TokenResponse { token }))
}

#[derive(Deserialize, ToSchema)]
pub struct EntraLink {
    /// Microsoft Entra ID v2 access token for this API, of the person signed in with this session.
    pub access_token: String,
}

/// Link the signed-in staff user (password session) to their Entra principal (`oid`). Entra sign-in
/// never adopts an existing staff row by name (review round 4 F1); this explicit link is the only way.
/// After it, the row is found by `oid`, its password is cleared and its role comes from Entra, except
/// for the shop owner's row, which keeps its password and owner role. 403 when Entra grants no role
/// (non-owner), 409 when the principal or the row is already linked, 404 when Entra is off.
#[utoipa::path(post, path = "/auth/entra/link", tag = "admin", request_body = EntraLink, security(("bearer" = [])),
    responses((status = 204), (status = 401), (status = 403), (status = 404), (status = 409), (status = 429)))]
async fn entra_link(
    State(st): State<AppState>,
    ip: crate::limit::ClientIp,
    s: Staff,
    Body(b): Body<EntraLink>,
) -> Result<StatusCode, Error> {
    use commercerack_auth::entra::{EntraClaims, LinkError};
    let entra = st.entra.as_ref().ok_or(Error::NotFound)?;
    if s.via_api_key {
        return Err(Error::Forbidden);
    }
    st.limits.sso(&ip)?;
    let c: EntraClaims = entra.verifier.verify_claims(&b.access_token).await?;
    let issuer = &entra.verifier.config().issuer;
    let mut db = staff_tx(&st, &s).await?;
    let linked = commercerack_auth::entra::link_staff(
        &mut db,
        s.shop_id,
        s.actor_id,
        issuer,
        &c.oid,
        entra.policy.decide(&c).ok(),
    )
    .await?;
    let outcome = match linked {
        Ok(()) => "success",
        Err(LinkError::AlreadyLinked) => "already_linked",
        Err(LinkError::NoRole) => "no_role",
    };
    tracing::info!(target: "audit", event = "admin.entra.link", outcome, shop_id = %s.shop_id,
        staff_id = %s.actor_id, entra_oid = %c.oid, entra_tid = %c.tid, ip = %ip.0);
    match linked {
        Ok(()) => {
            commit(db).await?;
            Ok(StatusCode::NO_CONTENT)
        }
        Err(LinkError::AlreadyLinked) => Err(Error::conflict("already linked to Entra")),
        Err(LinkError::NoRole) => Err(Error::Forbidden),
    }
}

/// Staff id when `password` matches the row's hash. Exactly one `verify` on every path (unknown email
/// verifies against the dummy hash), so response time does not reveal which emails exist (review B4).
async fn staff_password_check(
    row: Option<(Uuid, String)>,
    password: &str,
    verify: impl AsyncFnOnce(&str, Option<&str>) -> bool,
) -> Option<Uuid> {
    let (uid, hash) = row.map_or((None, None), |(i, h)| (Some(i), Some(h)));
    let ok = verify(password, hash.as_deref()).await;
    uid.filter(|_| ok)
}

#[cfg(test)]
mod tests {
    use super::staff_password_check;
    use uuid::Uuid;

    /// Review B4: unknown email, wrong password and right password each cost exactly one verify.
    #[tokio::test]
    async fn staff_login_verifies_exactly_once() {
        let id = Uuid::now_v7();
        let row = || Some((id, "hash".to_owned()));
        for (row, pw, want) in [
            (None, "x", None),
            (row(), "wrong", None),
            (row(), "right", Some(id)),
        ] {
            let mut calls = 0;
            let got = staff_password_check(row, pw, async |p: &str, h: Option<&str>| {
                calls += 1;
                h == Some("hash") && p == "right"
            })
            .await;
            assert_eq!(got, want, "{pw}");
            assert_eq!(calls, 1, "{pw}: verify calls");
        }
    }
}

#[utoipa::path(post, path = "/auth/logout", tag = "admin", security(("bearer" = [])), responses((status = 204)))]
async fn logout(
    State(st): State<AppState>,
    _s: Staff,
    headers: axum::http::HeaderMap,
) -> Result<StatusCode, Error> {
    if let Some(t) = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
    {
        token::revoke_session(&st.pool, t.trim()).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct ShopInfo {
    pub id: Uuid,
    pub handle: String,
    pub name: String,
    pub currency: String,
    /// IANA time zone of the shop, e.g. `Australia/Sydney`.
    pub timezone: String,
    /// Customers' answers to emails go here; `null` = to the sender address.
    pub contact_email: Option<String>,
}

#[utoipa::path(get, path = "/shop", tag = "admin", security(("bearer" = [])), responses((status = 200, body = ShopInfo)))]
async fn shop(State(st): State<AppState>, s: Staff) -> R<ShopInfo> {
    shop_info(&st, s.shop_id).await.map(Json)
}

pub(crate) async fn shop_info(st: &AppState, id: Uuid) -> Result<ShopInfo, Error> {
    sqlx::query_as("SELECT id, handle::text AS handle, name, currency, timezone, contact_email::text AS contact_email \
         FROM shops WHERE id = $1")
        .bind(id)
        .fetch_one(&st.pool)
        .await
        .db()
}

#[derive(Deserialize, ToSchema)]
pub struct ShopPatch {
    pub name: Option<String>,
    /// IANA name, e.g. `Australia/Sydney`.
    pub timezone: Option<String>,
    /// Empty = none.
    pub contact_email: Option<String>,
}

/// Change the shop's details; fields left out stay. The currency is fixed: prices and orders use it.
#[utoipa::path(patch, path = "/shop", tag = "admin", security(("bearer" = [])), request_body = ShopPatch,
    responses((status = 200, body = ShopInfo), (status = 403), (status = 422)))]
async fn update_shop(
    State(st): State<AppState>,
    s: Staff,
    Body(b): Body<ShopPatch>,
) -> R<ShopInfo> {
    s.require(Role::Admin)?;
    let name = b.name.as_deref().map(str::trim);
    if name.is_some_and(|n| n.is_empty() || n.chars().count() > 200) {
        return Err(Error::invalid(
            "the shop needs a name of 1 to 200 characters",
        ));
    }
    let email = b.contact_email.as_deref().map(str::trim);
    if email.is_some_and(|e| !e.is_empty() && !e.validate_email()) {
        return Err(Error::invalid(
            "the contact address is not an email address",
        ));
    }
    let mut t = staff_tx(&st, &s).await?;
    if let Some(tz) = &b.timezone {
        let known: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_timezone_names WHERE name = $1)")
                .bind(tz)
                .fetch_one(&mut *t)
                .await
                .db()?;
        if !known {
            return Err(Error::invalid("unknown time zone"));
        }
    }
    sqlx::query(
        "UPDATE shops SET name = coalesce($2, name), timezone = coalesce($3, timezone), \
         contact_email = CASE WHEN $4::text IS NULL THEN contact_email ELSE nullif($4, '')::citext END \
         WHERE id = $1",
    )
    .bind(s.shop_id)
    .bind(name)
    .bind(&b.timezone)
    .bind(email)
    .execute(&mut *t)
    .await
    .db()?;
    commit(t).await?;
    shop_info(&st, s.shop_id).await.map(Json)
}

#[derive(Serialize, ToSchema)]
pub struct Me {
    /// Staff user id, or API key id.
    pub id: Uuid,
    /// Sign-in name, or API key name.
    pub name: String,
    pub role: Role,
    pub via_api_key: bool,
    pub shop: ShopInfo,
}

/// Who this token belongs to and what it may do; the admin UI builds its menu from `role`.
#[utoipa::path(get, path = "/me", tag = "admin", security(("bearer" = [])), responses((status = 200, body = Me), (status = 401)))]
async fn me(State(st): State<AppState>, s: Staff) -> R<Me> {
    let shop = shop_info(&st, s.shop_id).await?;
    Ok(Json(Me {
        id: s.actor_id,
        name: s.name,
        role: s.role,
        via_api_key: s.via_api_key,
        shop,
    }))
}

#[derive(Deserialize, IntoParams)]
pub struct AuditQuery {
    /// 1 to 250, default 50.
    pub limit: Option<i64>,
    /// Last id of the previous page.
    pub before: Option<Uuid>,
}

/// Sign-ins and changes made through the admin, newest first. Admin only.
#[utoipa::path(get, path = "/audit-log", tag = "admin", security(("bearer" = [])), params(AuditQuery),
    responses((status = 200, body = Vec<audit::AuditEntry>), (status = 403)))]
async fn audit_log(
    State(st): State<AppState>,
    s: Staff,
    Query(q): Query<AuditQuery>,
) -> R<Vec<audit::AuditEntry>> {
    s.require(Role::Admin)?;
    let mut t = staff_tx(&st, &s).await?;
    let l = audit::list(&mut t, q.before, q.limit.unwrap_or(50)).await?;
    commit(t).await?;
    Ok(Json(l))
}

#[derive(Deserialize, ToSchema)]
pub struct NewApiKey {
    pub name: String,
    pub role: Role,
}

#[derive(Serialize, ToSchema)]
pub struct ApiKeyCreated {
    pub id: Uuid,
    /// Shown once; store it securely.
    pub token: String,
}

#[utoipa::path(post, path = "/api-keys", tag = "admin", security(("bearer" = [])), request_body = NewApiKey,
    responses((status = 201, body = ApiKeyCreated), (status = 403)))]
async fn create_api_key(
    State(st): State<AppState>,
    s: Staff,
    Body(b): Body<NewApiKey>,
) -> Result<(StatusCode, Json<ApiKeyCreated>), Error> {
    s.require(Role::Admin)?;
    if s.via_api_key || b.role > s.role {
        return Err(Error::Forbidden); // keys cannot mint keys; no privilege escalation
    }
    // `api_keys` is out of reach of the tenant tx, so the entry is committed first: a key never exists
    // unrecorded. One connection at a time (Lambda pools hold 1-2).
    commit(staff_tx(&st, &s).await?).await?;
    let (id, token) = token::create_api_key(&st.pool, s.shop_id, &b.name, b.role).await?;
    Ok((StatusCode::CREATED, Json(ApiKeyCreated { id, token })))
}

// ------------------------------------------------------------------ catalog

#[utoipa::path(get, path = "/products", tag = "admin", security(("bearer" = [])), params(catalog_desk::StaffProductQuery),
    responses((status = 200, body = catalog_desk::ProductList)))]
async fn list_products(
    State(st): State<AppState>,
    s: Staff,
    Query(q): Query<catalog_desk::StaffProductQuery>,
) -> R<catalog_desk::ProductList> {
    let cur = currency(&st, s.shop_id).await?;
    let mut t = staff_tx(&st, &s).await?;
    let p = catalog_desk::list(&mut t, cur, &q).await?;
    commit(t).await?;
    Ok(Json(p))
}

#[utoipa::path(post, path = "/products", tag = "admin", security(("bearer" = [])), request_body = catalog::ProductInput,
    responses((status = 201, body = catalog::Product), (status = 409), (status = 422)))]
async fn create_product(
    State(st): State<AppState>,
    s: Staff,
    Body(b): Body<catalog::ProductInput>,
) -> Result<(StatusCode, Json<catalog::Product>), Error> {
    s.require(Role::Admin)?;
    let cur = currency(&st, s.shop_id).await?;
    let mut t = staff_tx(&st, &s).await?;
    let p = repo::create_product(&mut t, s.shop_id, cur, b).await?;
    commit(t).await?;
    Ok((StatusCode::CREATED, Json(p)))
}

#[utoipa::path(get, path = "/products/{id}", tag = "admin", security(("bearer" = [])), responses((status = 200, body = catalog::Product), (status = 404)))]
async fn get_product(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
) -> R<catalog::Product> {
    let cur = currency(&st, s.shop_id).await?;
    let mut t = staff_tx(&st, &s).await?;
    let p = repo::get_product(&mut t, cur, id).await?;
    commit(t).await?;
    Ok(Json(p))
}

#[utoipa::path(patch, path = "/products/{id}", tag = "admin", security(("bearer" = [])), request_body = catalog::ProductPatch,
    responses((status = 200, body = catalog::Product)))]
async fn update_product(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
    Body(b): Body<catalog::ProductPatch>,
) -> R<catalog::Product> {
    s.require(Role::Admin)?;
    let cur = currency(&st, s.shop_id).await?;
    let mut t = staff_tx(&st, &s).await?;
    let p = repo::update_product(&mut t, cur, id, b).await?;
    commit(t).await?;
    Ok(Json(p))
}

#[utoipa::path(delete, path = "/products/{id}", tag = "admin", security(("bearer" = [])), responses((status = 204)))]
async fn delete_product(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, Error> {
    s.require(Role::Admin)?;
    let mut t = staff_tx(&st, &s).await?;
    let keys = repo::media_keys(&mut t, id).await?;
    repo::delete_product(&mut t, id).await?;
    commit(t).await?;
    crate::admin_media::discard(&st, keys).await;
    Ok(StatusCode::NO_CONTENT)
}

/// Vendors, product types and tags in use, for filters and suggestions.
#[utoipa::path(get, path = "/products/facets", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = catalog_desk::ProductFacets)))]
async fn product_facets(State(st): State<AppState>, s: Staff) -> R<catalog_desk::ProductFacets> {
    let mut t = staff_tx(&st, &s).await?;
    let f = catalog_desk::facets(&mut t).await?;
    commit(t).await?;
    Ok(Json(f))
}

/// Change status, tags and prices of up to 250 products, all or nothing. Each price names the one it
/// replaces: 409 when any differs, so nobody overwrites a price they have not seen.
#[utoipa::path(post, path = "/products/bulk", tag = "admin", security(("bearer" = [])), request_body = catalog_desk::BulkEdit,
    responses((status = 204), (status = 409), (status = 422)))]
async fn bulk_edit_products(
    State(st): State<AppState>,
    s: Staff,
    Body(b): Body<catalog_desk::BulkEdit>,
) -> Result<StatusCode, Error> {
    s.require(Role::Admin)?;
    let mut t = staff_tx(&st, &s).await?;
    catalog_desk::bulk_edit(&mut t, b).await?;
    commit(t).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Copy a product with its variants and images, as a draft without SKUs, barcodes or stock.
#[utoipa::path(post, path = "/products/{id}/duplicate", tag = "admin", security(("bearer" = [])),
    responses((status = 201, body = catalog::Product), (status = 404)))]
async fn duplicate_product(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
) -> Result<(StatusCode, Json<catalog::Product>), Error> {
    s.require(Role::Admin)?;
    let cur = currency(&st, s.shop_id).await?;
    let mut t = tx(&st, s.shop_id).await?;
    let input = catalog_desk::copy_of(&mut t, cur, id).await?;
    let images = repo::media_files(&mut t, id).await?;
    commit(t).await?;
    // every product owns its objects (deleting one removes them), so the files are copied too
    let mut copies: Vec<NewMedia> = Vec::with_capacity(images.len());
    let made = async {
        for m in images {
            let copy = m.renamed(new_id());
            let (key, thumb_key) = (copy.key.clone(), copy.thumb_key.clone());
            copies.push(copy);
            for (from, to) in [(&m.key, &key), (&m.thumb_key, &thumb_key)] {
                st.media
                    .copy(from, to)
                    .await
                    .map_err(|e| Error::Internal(e.to_string()))?;
            }
        }
        let mut t = staff_tx(&st, &s).await?;
        let p = repo::create_product(&mut t, s.shop_id, cur, input).await?;
        for m in &copies {
            repo::add_media(&mut t, s.shop_id, p.id, m).await?;
        }
        let p = repo::get_product(&mut t, cur, p.id).await?;
        commit(t).await?;
        Ok::<_, Error>(p)
    }
    .await;
    match made {
        Ok(p) => Ok((StatusCode::CREATED, Json(p))),
        Err(e) => {
            let keys = copies.into_iter().flat_map(|m| [m.key, m.thumb_key]);
            crate::admin_media::discard(&st, keys).await;
            Err(e)
        }
    }
}

/// Replace a product's options and variants in one step: rows with an `id` keep their stock and
/// history, rows without are created, variants not named are deleted. 409 when a named one is gone.
#[utoipa::path(put, path = "/products/{id}/options", tag = "admin", security(("bearer" = [])), request_body = catalog_desk::Grid,
    responses((status = 200, body = catalog::Product), (status = 404), (status = 409), (status = 422)))]
async fn set_product_options(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
    Body(b): Body<catalog_desk::Grid>,
) -> R<catalog::Product> {
    s.require(Role::Admin)?;
    let cur = currency(&st, s.shop_id).await?;
    let mut t = staff_tx(&st, &s).await?;
    let p = catalog_desk::set_grid(&mut t, s.shop_id, cur, id, b).await?;
    commit(t).await?;
    Ok(Json(p))
}

#[utoipa::path(post, path = "/products/{id}/variants", tag = "admin", security(("bearer" = [])), request_body = catalog::VariantInput,
    responses((status = 201, body = catalog::Product)))]
async fn add_variant(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
    Body(b): Body<catalog::VariantInput>,
) -> Result<(StatusCode, Json<catalog::Product>), Error> {
    s.require(Role::Admin)?;
    let cur = currency(&st, s.shop_id).await?;
    let mut t = staff_tx(&st, &s).await?;
    let p = repo::add_variant(&mut t, s.shop_id, cur, id, b).await?;
    commit(t).await?;
    Ok((StatusCode::CREATED, Json(p)))
}

#[utoipa::path(patch, path = "/variants/{id}", tag = "admin", security(("bearer" = [])), request_body = catalog::VariantPatch,
    responses((status = 200, body = catalog::Product)))]
async fn update_variant(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
    Body(b): Body<catalog::VariantPatch>,
) -> R<catalog::Product> {
    s.require(Role::Admin)?;
    let cur = currency(&st, s.shop_id).await?;
    let mut t = staff_tx(&st, &s).await?;
    let p = repo::update_variant(&mut t, cur, id, b).await?;
    commit(t).await?;
    Ok(Json(p))
}

#[utoipa::path(delete, path = "/variants/{id}", tag = "admin", security(("bearer" = [])), responses((status = 204)))]
async fn delete_variant(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, Error> {
    s.require(Role::Admin)?;
    let mut t = staff_tx(&st, &s).await?;
    repo::delete_variant(&mut t, id).await?;
    commit(t).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(get, path = "/collections", tag = "admin", security(("bearer" = [])), responses((status = 200, body = Vec<catalog_desk::StaffCollection>)))]
async fn list_collections(
    State(st): State<AppState>,
    s: Staff,
) -> R<Vec<catalog_desk::StaffCollection>> {
    let mut t = staff_tx(&st, &s).await?;
    let c = catalog_desk::collections(&mut t).await?;
    commit(t).await?;
    Ok(Json(c))
}

#[utoipa::path(post, path = "/collections", tag = "admin", security(("bearer" = [])), request_body = catalog::CollectionInput,
    responses((status = 201, body = catalog::Collection)))]
async fn create_collection(
    State(st): State<AppState>,
    s: Staff,
    Body(b): Body<catalog::CollectionInput>,
) -> Result<(StatusCode, Json<catalog::Collection>), Error> {
    s.require(Role::Admin)?;
    let mut t = staff_tx(&st, &s).await?;
    let c = repo::create_collection(&mut t, s.shop_id, b).await?;
    commit(t).await?;
    Ok((StatusCode::CREATED, Json(c)))
}

#[utoipa::path(get, path = "/collections/{id}", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = catalog_desk::StaffCollection), (status = 404)))]
async fn get_collection(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
) -> R<catalog_desk::StaffCollection> {
    let mut t = staff_tx(&st, &s).await?;
    let c = catalog_desk::collection(&mut t, id).await?;
    commit(t).await?;
    Ok(Json(c))
}

#[utoipa::path(patch, path = "/collections/{id}", tag = "admin", security(("bearer" = [])), request_body = catalog_desk::CollectionPatch,
    responses((status = 200, body = catalog_desk::StaffCollection), (status = 404), (status = 409), (status = 422)))]
async fn update_collection(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
    Body(b): Body<catalog_desk::CollectionPatch>,
) -> R<catalog_desk::StaffCollection> {
    s.require(Role::Admin)?;
    let mut t = staff_tx(&st, &s).await?;
    let c = catalog_desk::update_collection(&mut t, id, b).await?;
    commit(t).await?;
    Ok(Json(c))
}

/// Delete a collection; its products stay.
#[utoipa::path(delete, path = "/collections/{id}", tag = "admin", security(("bearer" = [])),
    responses((status = 204), (status = 404)))]
async fn delete_collection(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, Error> {
    s.require(Role::Admin)?;
    let mut t = staff_tx(&st, &s).await?;
    catalog_desk::delete_collection(&mut t, id).await?;
    commit(t).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Every product of a collection, drafts included, in display order.
#[utoipa::path(get, path = "/collections/{id}/products", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = Vec<catalog_desk::CollectionProduct>), (status = 404)))]
async fn get_collection_products(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
) -> R<Vec<catalog_desk::CollectionProduct>> {
    let mut t = staff_tx(&st, &s).await?;
    let p = catalog_desk::collection_products(&mut t, id).await?;
    commit(t).await?;
    Ok(Json(p))
}

#[derive(Deserialize, ToSchema)]
pub struct CollectionProducts {
    /// Display order.
    pub product_ids: Vec<Uuid>,
}

#[utoipa::path(put, path = "/collections/{id}/products", tag = "admin", security(("bearer" = [])), request_body = CollectionProducts,
    responses((status = 204)))]
async fn set_collection_products(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
    Body(b): Body<CollectionProducts>,
) -> Result<StatusCode, Error> {
    s.require(Role::Admin)?;
    let mut t = staff_tx(&st, &s).await?;
    repo::set_collection_products(&mut t, s.shop_id, id, &b.product_ids).await?;
    commit(t).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ------------------------------------------------------------------ inventory

#[utoipa::path(get, path = "/locations", tag = "admin", security(("bearer" = [])), responses((status = 200, body = Vec<inventory::Location>)))]
async fn list_locations(State(st): State<AppState>, s: Staff) -> R<Vec<inventory::Location>> {
    let mut t = staff_tx(&st, &s).await?;
    let l = inventory::list_locations(&mut t).await?;
    commit(t).await?;
    Ok(Json(l))
}

#[derive(Deserialize, ToSchema)]
pub struct NewLocation {
    pub name: String,
}

#[utoipa::path(post, path = "/locations", tag = "admin", security(("bearer" = [])), request_body = NewLocation,
    responses((status = 201, body = inventory::Location)))]
async fn create_location(
    State(st): State<AppState>,
    s: Staff,
    Body(b): Body<NewLocation>,
) -> Result<(StatusCode, Json<inventory::Location>), Error> {
    s.require(Role::Admin)?;
    let mut t = staff_tx(&st, &s).await?;
    let l = inventory::create_location(&mut t, s.shop_id, &b.name, false).await?;
    commit(t).await?;
    Ok((StatusCode::CREATED, Json(l)))
}

/// Rename, close, reopen or make default. 409 when that would close the default location.
#[utoipa::path(patch, path = "/locations/{id}", tag = "admin", security(("bearer" = [])), request_body = inventory::LocationPatch,
    responses((status = 200, body = inventory::Location), (status = 404), (status = 409), (status = 422)))]
async fn update_location(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
    Body(b): Body<inventory::LocationPatch>,
) -> R<inventory::Location> {
    s.require(Role::Admin)?;
    let mut t = staff_tx(&st, &s).await?;
    let l = inventory::update_location(&mut t, id, &b).await?;
    commit(t).await?;
    Ok(Json(l))
}

/// Delete an empty location. 409 for the default one, or while it holds or owes stock.
#[utoipa::path(delete, path = "/locations/{id}", tag = "admin", security(("bearer" = [])),
    responses((status = 204), (status = 404), (status = 409)))]
async fn delete_location(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, Error> {
    s.require(Role::Admin)?;
    let mut t = staff_tx(&st, &s).await?;
    inventory::delete_location(&mut t, id).await?;
    commit(t).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Stock of every variant, by product title; `max_available` finds what runs low.
#[utoipa::path(get, path = "/inventory", tag = "admin", security(("bearer" = [])), params(inventory::StockQuery),
    responses((status = 200, body = inventory::StockPage)))]
async fn list_stock(
    State(st): State<AppState>,
    s: Staff,
    Query(q): Query<inventory::StockQuery>,
) -> R<inventory::StockPage> {
    let mut t = staff_tx(&st, &s).await?;
    let p = inventory::stock(&mut t, &q).await?;
    commit(t).await?;
    Ok(Json(p))
}

#[derive(Serialize, ToSchema)]
pub struct InventoryView {
    pub levels: Vec<inventory::Level>,
    /// Latest 50 ledger entries, newest first.
    pub history: Vec<inventory::Adjustment>,
}

#[utoipa::path(get, path = "/variants/{id}/inventory", tag = "admin", security(("bearer" = [])), responses((status = 200, body = InventoryView)))]
async fn get_inventory(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
) -> R<InventoryView> {
    let mut t = staff_tx(&st, &s).await?;
    let levels = inventory::levels_for_variant(&mut t, id).await?;
    if levels.is_empty() {
        return Err(Error::NotFound);
    }
    let history = inventory::history(&mut t, id, 50).await?;
    commit(t).await?;
    Ok(Json(InventoryView { levels, history }))
}

#[derive(Deserialize, ToSchema)]
pub struct SetInventory {
    /// Defaults to the shop's default location.
    pub location_id: Option<Uuid>,
    pub available: i32,
    /// Why, for the history.
    pub reference: Option<String>,
}

#[utoipa::path(put, path = "/variants/{id}/inventory", tag = "admin", security(("bearer" = [])), request_body = SetInventory,
    responses((status = 200, body = inventory::Level)))]
async fn set_inventory(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
    Body(b): Body<SetInventory>,
) -> R<inventory::Level> {
    s.require(Role::Staff)?;
    let mut t = staff_tx(&st, &s).await?;
    let loc = match b.location_id {
        Some(l) => l,
        None => inventory::default_location(&mut t).await?,
    };
    let l = inventory::set_available(
        &mut t,
        s.shop_id,
        id,
        loc,
        b.available,
        b.reference.as_deref(),
    )
    .await?;
    commit(t).await?;
    Ok(Json(l))
}

#[derive(Deserialize, ToSchema)]
pub struct AdjustInventory {
    pub location_id: Option<Uuid>,
    /// Change to `available`, e.g. +24 on receipt.
    pub delta: i32,
    pub reason: inventory::Reason,
    pub reference: Option<String>,
}

#[utoipa::path(post, path = "/variants/{id}/inventory/adjustments", tag = "admin", security(("bearer" = [])), request_body = AdjustInventory,
    responses((status = 200, body = inventory::Level), (status = 409)))]
async fn adjust_inventory(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
    Body(b): Body<AdjustInventory>,
) -> R<inventory::Level> {
    s.require(Role::Staff)?;
    if matches!(
        b.reason,
        inventory::Reason::OrderPlaced
            | inventory::Reason::OrderCancelled
            | inventory::Reason::Fulfilled
    ) {
        return Err(Error::invalid("order reasons are system-managed"));
    }
    let mut t = staff_tx(&st, &s).await?;
    let loc = match b.location_id {
        Some(l) => l,
        None => inventory::default_location(&mut t).await?,
    };
    let item = inventory::item_for_variant(&mut t, id).await?;
    inventory::ensure_level(&mut t, s.shop_id, item, loc).await?;
    let l = inventory::adjust(
        &mut t,
        s.shop_id,
        item,
        loc,
        b.delta,
        0,
        b.reason,
        b.reference.as_deref(),
    )
    .await?;
    commit(t).await?;
    Ok(Json(l))
}

// ------------------------------------------------------------------ customers

#[derive(Deserialize, IntoParams)]
pub struct CustomerQuery {
    pub limit: Option<i64>,
    pub before: Option<Uuid>,
    pub email: Option<String>,
}

#[utoipa::path(get, path = "/customers", tag = "admin", security(("bearer" = [])), params(CustomerQuery),
    responses((status = 200, body = Vec<customer::CustomerProfile>)))]
async fn list_customers(
    State(st): State<AppState>,
    s: Staff,
    Query(q): Query<CustomerQuery>,
) -> R<Vec<customer::CustomerProfile>> {
    let mut t = staff_tx(&st, &s).await?;
    let c = customer::list(&mut t, q.before, q.limit.unwrap_or(50), q.email.as_deref()).await?;
    commit(t).await?;
    Ok(Json(c))
}

#[utoipa::path(get, path = "/customers/{id}", tag = "admin", security(("bearer" = [])), responses((status = 200, body = customer::CustomerProfile)))]
async fn get_customer(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
) -> R<customer::CustomerProfile> {
    let mut t = staff_tx(&st, &s).await?;
    let c = customer::get(&mut t, id).await?;
    commit(t).await?;
    Ok(Json(c))
}

// ------------------------------------------------------------------ orders

#[utoipa::path(get, path = "/orders", tag = "admin", security(("bearer" = [])), params(StaffOrderQuery),
    responses((status = 200, body = Vec<StaffOrder>)))]
async fn list_orders(
    State(st): State<AppState>,
    s: Staff,
    Query(q): Query<StaffOrderQuery>,
) -> R<Vec<StaffOrder>> {
    let mut t = staff_tx(&st, &s).await?;
    let o = order::desk::search(&mut t, &q).await?;
    commit(t).await?;
    Ok(Json(o))
}

/// Everything the order page shows.
#[derive(Serialize, ToSchema)]
pub struct OrderPage {
    #[serde(flatten)]
    pub order: StaffOrder,
    #[serde(flatten)]
    pub money: MoneySide,
}

/// The page after a change, in the tx of that change.
async fn order_page(t: &mut Tx, id: Uuid) -> Result<OrderPage, Error> {
    Ok(OrderPage {
        order: order::desk::get(t, id).await?,
        money: payments::money_side(t, id).await?,
    })
}

#[utoipa::path(get, path = "/orders/{id}", tag = "admin", security(("bearer" = [])), responses((status = 200, body = OrderPage)))]
async fn get_order(State(st): State<AppState>, s: Staff, Path(id): Path<Uuid>) -> R<OrderPage> {
    let mut t = staff_tx(&st, &s).await?;
    let o = order_page(&mut t, id).await?;
    commit(t).await?;
    Ok(Json(o))
}

/// Change tags, email or shipping address.
#[utoipa::path(patch, path = "/orders/{id}", tag = "admin", security(("bearer" = [])), request_body = OrderPatch,
    responses((status = 200, body = OrderPage), (status = 409, description = "already shipped"), (status = 422)))]
async fn update_order(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
    Body(b): Body<OrderPatch>,
) -> R<OrderPage> {
    s.require(Role::Staff)?;
    let mut t = staff_tx(&st, &s).await?;
    order::desk::patch(&mut t, s.shop_id, id, &b).await?;
    let o = order_page(&mut t, id).await?;
    commit(t).await?;
    Ok(Json(o))
}

#[derive(Deserialize, ToSchema)]
pub struct NewNote {
    /// 1 to 5000 characters. Never shown to the customer.
    pub body: String,
}

#[utoipa::path(post, path = "/orders/{id}/notes", tag = "admin", security(("bearer" = [])), request_body = NewNote,
    responses((status = 200, body = OrderPage), (status = 422)))]
async fn add_order_note(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
    Body(b): Body<NewNote>,
) -> R<OrderPage> {
    s.require(Role::Staff)?;
    let mut t = staff_tx(&st, &s).await?;
    order::desk::add_note(&mut t, s.shop_id, id, &s.name, &b.body).await?;
    let o = order_page(&mut t, id).await?;
    commit(t).await?;
    Ok(Json(o))
}

/// Ship some or all lines. Send your own `id`: a repeated request then ships once.
#[utoipa::path(post, path = "/orders/{id}/fulfillments", tag = "admin", security(("bearer" = [])), request_body = Shipment,
    responses((status = 200, body = OrderPage), (status = 409, description = "more than is left, or not open"), (status = 422)))]
async fn ship_order(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
    Body(b): Body<Shipment>,
) -> R<OrderPage> {
    s.require(Role::Staff)?;
    let mut t = staff_tx(&st, &s).await?;
    order::desk::ship(&mut t, s.shop_id, id, &b).await?;
    let o = order_page(&mut t, id).await?;
    commit(t).await?;
    Ok(Json(o))
}

/// Refund part or all of what was paid. The answer lists the refund as `succeeded`, `pending` (the provider
/// did not confirm; retried automatically) or `failed` with the reason. Repeating the same `id` is safe.
#[utoipa::path(post, path = "/orders/{id}/refunds", tag = "admin", security(("bearer" = [])), request_body = NewRefund,
    responses((status = 200, body = OrderPage), (status = 409, description = "more than can be refunded"), (status = 422)))]
async fn refund_order(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
    Body(b): Body<NewRefund>,
) -> R<OrderPage> {
    s.require(Role::Admin)?;
    let mut t = staff_tx(&st, &s).await?;
    payments::begin(&mut t, s.shop_id, id, &s.name, &b).await?;
    commit(t).await?; // the pending row must survive whatever the provider call does
    st.desk.finish(s.shop_id, b.id).await?;
    let mut t = tx(&st, s.shop_id).await?;
    let o = order_page(&mut t, id).await?;
    commit(t).await?;
    Ok(Json(o))
}

/// Take the money of an authorized card payment.
#[utoipa::path(post, path = "/orders/{id}/capture", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = OrderPage), (status = 409)))]
async fn capture_order(State(st): State<AppState>, s: Staff, Path(id): Path<Uuid>) -> R<OrderPage> {
    s.require(Role::Admin)?;
    let mut t = staff_tx(&st, &s).await?;
    order::get(&mut t, id).await?; // 404 before 409
    commit(t).await?;
    st.desk.capture(s.shop_id, id).await?;
    let mut t = tx(&st, s.shop_id).await?;
    let o = order_page(&mut t, id).await?;
    commit(t).await?;
    Ok(Json(o))
}

#[derive(Deserialize, ToSchema)]
pub struct ResendEmail {
    pub email: OrderEmail,
}

/// Send the customer an email again.
#[utoipa::path(post, path = "/orders/{id}/emails", tag = "admin", security(("bearer" = [])), request_body = ResendEmail,
    responses((status = 200, body = OrderPage), (status = 409)))]
async fn resend_order_email(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
    Body(b): Body<ResendEmail>,
) -> R<OrderPage> {
    s.require(Role::Staff)?;
    let mut t = staff_tx(&st, &s).await?;
    order::desk::resend(&mut t, s.shop_id, id, b.email).await?;
    let o = order_page(&mut t, id).await?;
    commit(t).await?;
    Ok(Json(o))
}

#[derive(Deserialize, ToSchema)]
pub struct CancelOrder {
    #[serde(default)]
    pub reason: String,
}

#[utoipa::path(post, path = "/orders/{id}/cancel", tag = "admin", security(("bearer" = [])), request_body = CancelOrder,
    responses((status = 200, body = order::Order), (status = 409)))]
async fn cancel_order(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
    Body(b): Body<CancelOrder>,
) -> R<order::Order> {
    s.require(Role::Admin)?;
    let mut t = staff_tx(&st, &s).await?;
    let o = order::cancel(&mut t, s.shop_id, id, &b.reason).await?;
    commit(t).await?;
    Ok(Json(o))
}

#[derive(Deserialize, ToSchema)]
pub struct FulfillOrder {
    pub tracking: Option<String>,
}

/// Ship everything that is left; `/fulfillments` ships single lines.
#[utoipa::path(post, path = "/orders/{id}/fulfill", tag = "admin", security(("bearer" = [])), request_body = FulfillOrder,
    responses((status = 200, body = order::Order), (status = 409)))]
async fn fulfill_order(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
    Body(b): Body<FulfillOrder>,
) -> R<order::Order> {
    s.require(Role::Staff)?;
    let mut t = staff_tx(&st, &s).await?;
    let all = Shipment {
        tracking: b.tracking,
        ..Shipment::default()
    };
    let o = order::desk::ship(&mut t, s.shop_id, id, &all).await?;
    commit(t).await?;
    Ok(Json(o))
}

#[derive(Deserialize, ToSchema)]
pub struct ManualTransaction {
    pub event: order::PaymentEvent,
    /// e.g. "bank transfer 2026-12-09"
    pub reference: String,
}

/// Record an offline payment (cash, bank transfer) or refund through the financial state machine.
#[utoipa::path(post, path = "/orders/{id}/transactions", tag = "admin", security(("bearer" = [])), request_body = ManualTransaction,
    responses((status = 200, body = order::Order), (status = 409)))]
async fn record_transaction(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
    Body(b): Body<ManualTransaction>,
) -> R<order::Order> {
    s.require(Role::Admin)?;
    let mut t = staff_tx(&st, &s).await?;
    let out = order::record_payment(
        &mut t,
        s.shop_id,
        id,
        b.event,
        &format!("manual:{}", b.reference),
    )
    .await?;
    if out == order::Outcome::Rejected {
        commit(t).await?; // keep the timeline (audit) entry of the rejected event; state is unchanged
        return Err(Error::conflict(
            "transaction not allowed in the current financial state",
        ));
    }
    let o = order::get(&mut t, id).await?;
    commit(t).await?;
    Ok(Json(o))
}
