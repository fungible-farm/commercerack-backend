//! `/storefront/api/v1`: public, tenant from `X-Shop-Domain`/`Host`; optional customer bearer token.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use commercerack_auth::{Customer, MaybeCustomer, Shop, token};
use commercerack_cart as cart;
use commercerack_catalog::{self as catalog, repo};
use commercerack_core::{Address, Error};
use commercerack_customer as customer;
use commercerack_db::DbResultExt;
use commercerack_order as order;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};
use uuid::Uuid;

use crate::AppState;
use crate::extract::{Body, commit, tx};
use crate::limit::ClientIp;

type R<T> = Result<Json<T>, Error>;

pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(shop))
        .routes(routes!(list_products))
        .routes(routes!(get_product))
        .routes(routes!(list_collections))
        .routes(routes!(get_collection))
        .routes(routes!(register))
        .routes(routes!(login))
        .routes(routes!(logout))
        .routes(routes!(oidc_login))
        .routes(routes!(me, update_me))
        .routes(routes!(my_addresses, add_address))
        .routes(routes!(delete_address))
        .routes(routes!(my_orders))
        .routes(routes!(create_cart))
        .routes(routes!(get_cart, update_cart))
        .routes(routes!(add_line))
        .routes(routes!(set_line, remove_line))
        .routes(routes!(shipping_rates))
        .routes(routes!(apply_discount))
        .routes(routes!(remove_discount))
        .routes(routes!(add_gift_card))
        .routes(routes!(remove_gift_card))
        .routes(routes!(checkout))
        .routes(routes!(cart_order))
}

#[derive(Serialize, ToSchema)]
pub struct PublicShop {
    pub handle: String,
    pub name: String,
    pub currency: String,
}

#[utoipa::path(get, path = "/shop", tag = "storefront", responses((status = 200, body = PublicShop)))]
async fn shop(State(st): State<AppState>, s: Shop) -> R<PublicShop> {
    let name: String = sqlx::query_scalar("SELECT name FROM shops WHERE id = $1")
        .bind(s.id)
        .fetch_one(&st.pool)
        .await
        .db()?;
    Ok(Json(PublicShop {
        handle: s.handle,
        name,
        currency: s.currency.code().to_owned(),
    }))
}

// ------------------------------------------------------------------ catalog (active only)

#[utoipa::path(get, path = "/products", tag = "storefront", params(catalog::ProductQuery),
    responses((status = 200, body = catalog::Page<catalog::Product>)))]
async fn list_products(
    State(st): State<AppState>,
    s: Shop,
    Query(q): Query<catalog::ProductQuery>,
) -> R<catalog::Page<catalog::Product>> {
    let mut t = tx(&st, s.id).await?;
    let p = repo::list_products(&mut t, s.currency, &q, true).await?;
    commit(t).await?;
    Ok(Json(p))
}

#[utoipa::path(get, path = "/products/{handle}", tag = "storefront", responses((status = 200, body = catalog::Product), (status = 404)))]
async fn get_product(
    State(st): State<AppState>,
    s: Shop,
    Path(handle): Path<String>,
) -> R<catalog::Product> {
    let mut t = tx(&st, s.id).await?;
    let p = repo::get_active_by_handle(&mut t, s.currency, &handle).await?;
    commit(t).await?;
    Ok(Json(p))
}

#[utoipa::path(get, path = "/collections", tag = "storefront", responses((status = 200, body = Vec<catalog::Collection>)))]
async fn list_collections(State(st): State<AppState>, s: Shop) -> R<Vec<catalog::Collection>> {
    let mut t = tx(&st, s.id).await?;
    let c = repo::list_collections(&mut t, true).await?;
    commit(t).await?;
    Ok(Json(c))
}

#[utoipa::path(get, path = "/collections/{handle}", tag = "storefront", params(catalog::CollectionDetailQuery),
    responses((status = 200, body = catalog::CollectionDetail), (status = 404)))]
async fn get_collection(
    State(st): State<AppState>,
    s: Shop,
    Path(handle): Path<String>,
    Query(q): Query<catalog::CollectionDetailQuery>,
) -> R<catalog::CollectionDetail> {
    let mut t = tx(&st, s.id).await?;
    let collection = repo::get_collection_by_handle(&mut t, &handle, true).await?;
    let page = repo::list_products(
        &mut t,
        s.currency,
        &catalog::ProductQuery {
            limit: q.limit,
            collection: Some(collection.handle.clone()),
            ..catalog::ProductQuery::default()
        },
        true,
    )
    .await?;
    commit(t).await?;
    Ok(Json(catalog::CollectionDetail {
        collection,
        products: page.items,
        products_next: page.next,
    }))
}

// ------------------------------------------------------------------ customers

#[derive(Serialize, ToSchema)]
pub struct Session {
    pub token: String,
    pub customer: customer::CustomerProfile,
}

#[utoipa::path(post, path = "/customers", tag = "storefront", request_body = customer::Register,
    responses((status = 201, body = Session), (status = 409), (status = 422), (status = 429)))]
async fn register(
    State(st): State<AppState>,
    s: Shop,
    ip: ClientIp,
    Body(b): Body<customer::Register>,
) -> Result<(StatusCode, Json<Session>), Error> {
    let scope = format!("customer:{}", s.id);
    st.limits.login(&ip, &scope, &b.email)?;
    let hash = customer::password_hash(&b).await?;
    let mut t = tx(&st, s.id).await?;
    let c = customer::register(&mut t, s.id, b, &hash).await?;
    commit(t).await?;
    // not `login_succeeded`: unverified sign-ups must not fill the known-pair store (review round 3 R3-2)
    let token = token::create_session(
        &st.pool,
        s.id,
        token::Kind::Customer,
        c.id,
        st.cfg.session_ttl_hours,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(Session { token, customer: c })))
}

#[derive(Deserialize, ToSchema)]
pub struct Login {
    pub email: String,
    pub password: String,
}

#[utoipa::path(post, path = "/auth/login", tag = "storefront", request_body = Login,
    responses((status = 200, body = Session), (status = 401), (status = 429)))]
async fn login(
    State(st): State<AppState>,
    s: Shop,
    ip: ClientIp,
    Body(b): Body<Login>,
) -> R<Session> {
    let scope = format!("customer:{}", s.id);
    st.limits.login(&ip, &scope, &b.email)?;
    let mut t = tx(&st, s.id).await?;
    let found = customer::credentials(&mut t, &b.email).await?;
    commit(t).await?;
    let id = customer::authenticate(found, &b.password)
        .await
        .ok_or(Error::Unauthorized)?;
    let mut t = tx(&st, s.id).await?;
    let c = customer::get(&mut t, id).await?;
    commit(t).await?;
    st.limits.login_succeeded(&ip, &scope, &b.email);
    let token = token::create_session(
        &st.pool,
        s.id,
        token::Kind::Customer,
        id,
        st.cfg.session_ttl_hours,
    )
    .await?;
    Ok(Json(Session { token, customer: c }))
}

#[derive(Deserialize, ToSchema)]
pub struct OidcLogin {
    /// Access token (JWT) from the shop's OIDC provider (Zitadel), obtained by the client with
    /// authorization code + PKCE (web) or the device grant (Godot). Never an ID token.
    pub access_token: String,
}

/// Exchange an SSO (Zitadel) access token for a storefront session. One IdP login maps to one customer
/// per shop. Sent with a valid customer `Authorization: Bearer crk_…`, it links the SSO login to that
/// logged-in (password) account instead. Without one, the IdP must vouch for the email: the shop's guest
/// record for it becomes the account. 404 when the server has no `CRK_OIDC_ISSUER`.
#[utoipa::path(post, path = "/auth/oidc", tag = "storefront", request_body = OidcLogin,
    responses((status = 200, body = Session), (status = 401), (status = 404), (status = 409), (status = 422), (status = 429)))]
async fn oidc_login(
    State(st): State<AppState>,
    caller: MaybeCustomer,
    ip: ClientIp,
    Body(body): Body<OidcLogin>,
) -> R<Session> {
    let shop = caller.shop;
    let verifier = st
        .oidc
        .for_shop(&st.pool, shop.id)
        .await?
        .ok_or(Error::NotFound)?;
    st.limits.sso(&ip)?;
    let identity = verifier.verify(&body.access_token).await?;
    commercerack_auth::revoke::ensure_not_revoked(
        &st.pool,
        &identity.issuer,
        &identity.subject,
        identity.issued_at,
    )
    .await?;
    let mut t = tx(&st, shop.id).await?;
    let cid = customer::sign_in_oidc(&mut t, shop.id, &identity, caller.customer_id).await?;
    let profile = customer::get(&mut t, cid).await?;
    commit(t).await?;
    let token = token::create_idp_session(
        &st.pool,
        shop.id,
        token::Kind::Customer,
        cid,
        st.cfg.session_ttl_hours,
        (&identity.issuer, &identity.subject),
    )
    .await?;
    Ok(Json(Session {
        token,
        customer: profile,
    }))
}

#[utoipa::path(post, path = "/auth/logout", tag = "storefront", security(("bearer" = [])), responses((status = 204)))]
async fn logout(
    State(st): State<AppState>,
    _c: Customer,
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

#[utoipa::path(get, path = "/customers/me", tag = "storefront", security(("bearer" = [])), responses((status = 200, body = customer::CustomerProfile)))]
async fn me(State(st): State<AppState>, c: Customer) -> R<customer::CustomerProfile> {
    let mut t = tx(&st, c.shop.id).await?;
    let p = customer::get(&mut t, c.customer_id).await?;
    commit(t).await?;
    Ok(Json(p))
}

#[utoipa::path(patch, path = "/customers/me", tag = "storefront", security(("bearer" = [])), request_body = customer::ProfilePatch,
    responses((status = 200, body = customer::CustomerProfile)))]
async fn update_me(
    State(st): State<AppState>,
    c: Customer,
    Body(b): Body<customer::ProfilePatch>,
) -> R<customer::CustomerProfile> {
    let mut t = tx(&st, c.shop.id).await?;
    let p = customer::update(&mut t, c.customer_id, b).await?;
    commit(t).await?;
    Ok(Json(p))
}

#[utoipa::path(get, path = "/customers/me/addresses", tag = "storefront", security(("bearer" = [])),
    responses((status = 200, body = Vec<customer::SavedAddress>)))]
async fn my_addresses(State(st): State<AppState>, c: Customer) -> R<Vec<customer::SavedAddress>> {
    let mut t = tx(&st, c.shop.id).await?;
    let a = customer::addresses(&mut t, c.customer_id).await?;
    commit(t).await?;
    Ok(Json(a))
}

#[derive(Deserialize, ToSchema)]
pub struct NewAddress {
    #[serde(flatten)]
    pub address: Address,
    #[serde(default)]
    pub is_default: bool,
}

#[utoipa::path(post, path = "/customers/me/addresses", tag = "storefront", security(("bearer" = [])), request_body = NewAddress,
    responses((status = 201, body = customer::SavedAddress)))]
async fn add_address(
    State(st): State<AppState>,
    c: Customer,
    Body(b): Body<NewAddress>,
) -> Result<(StatusCode, Json<customer::SavedAddress>), Error> {
    let mut t = tx(&st, c.shop.id).await?;
    let a =
        customer::add_address(&mut t, c.shop.id, c.customer_id, b.address, b.is_default).await?;
    commit(t).await?;
    Ok((StatusCode::CREATED, Json(a)))
}

#[utoipa::path(delete, path = "/customers/me/addresses/{id}", tag = "storefront", security(("bearer" = [])), responses((status = 204)))]
async fn delete_address(
    State(st): State<AppState>,
    c: Customer,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, Error> {
    let mut t = tx(&st, c.shop.id).await?;
    customer::delete_address(&mut t, c.customer_id, id).await?;
    commit(t).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(get, path = "/customers/me/orders", tag = "storefront", security(("bearer" = [])), params(order::OrderQuery),
    responses((status = 200, body = Vec<order::Order>)))]
async fn my_orders(
    State(st): State<AppState>,
    c: Customer,
    Query(q): Query<order::OrderQuery>,
) -> R<Vec<order::Order>> {
    let mut t = tx(&st, c.shop.id).await?;
    let o = order::list(&mut t, Some(c.customer_id), &q).await?;
    commit(t).await?;
    Ok(Json(o.into_iter().map(order::Order::for_shopper).collect()))
}

// ------------------------------------------------------------------ cart + checkout

#[utoipa::path(post, path = "/carts", tag = "storefront", responses((status = 201, body = cart::Cart), (status = 429)))]
async fn create_cart(
    State(st): State<AppState>,
    m: MaybeCustomer,
    ip: ClientIp,
) -> Result<(StatusCode, Json<cart::Cart>), Error> {
    st.limits.cart(&ip)?;
    let mut t = tx(&st, m.shop.id).await?;
    let c = cart::create(&mut t, m.shop.id, m.shop.currency, m.customer_id).await?;
    commit(t).await?;
    Ok((StatusCode::CREATED, Json(c)))
}

#[utoipa::path(get, path = "/carts/{id}", tag = "storefront", responses((status = 200, body = cart::Cart), (status = 404)))]
async fn get_cart(
    State(st): State<AppState>,
    m: MaybeCustomer,
    Path(id): Path<Uuid>,
) -> R<cart::Cart> {
    let mut t = tx(&st, m.shop.id).await?;
    let c = cart::get(&mut t, id, m.customer_id).await?;
    commit(t).await?;
    Ok(Json(c))
}

#[utoipa::path(patch, path = "/carts/{id}", tag = "storefront", request_body = cart::CartPatch, responses((status = 200, body = cart::Cart)))]
async fn update_cart(
    State(st): State<AppState>,
    m: MaybeCustomer,
    Path(id): Path<Uuid>,
    Body(b): Body<cart::CartPatch>,
) -> R<cart::Cart> {
    let mut t = tx(&st, m.shop.id).await?;
    let c = cart::update(&mut t, id, m.customer_id, b).await?;
    commit(t).await?;
    Ok(Json(c))
}

#[derive(Deserialize, ToSchema)]
pub struct CodeBody {
    pub code: String,
}

/// Apply a discount code (one per cart; replaces the previous). 422 with the reason when it does not apply.
#[utoipa::path(post, path = "/carts/{id}/discount_codes", tag = "storefront", request_body = CodeBody,
    responses((status = 200, body = cart::Cart), (status = 404), (status = 422), (status = 429)))]
async fn apply_discount(
    State(st): State<AppState>,
    m: MaybeCustomer,
    ip: ClientIp,
    Path(id): Path<Uuid>,
    Body(b): Body<CodeBody>,
) -> R<cart::Cart> {
    st.limits.code(&ip)?;
    let mut t = tx(&st, m.shop.id).await?;
    let c = cart::apply_discount(&mut t, id, m.customer_id, &b.code).await?;
    commit(t).await?;
    Ok(Json(c))
}

#[utoipa::path(delete, path = "/carts/{id}/discount_codes/{code}", tag = "storefront",
    responses((status = 200, body = cart::Cart), (status = 404)))]
async fn remove_discount(
    State(st): State<AppState>,
    m: MaybeCustomer,
    Path((id, code)): Path<(Uuid, String)>,
) -> R<cart::Cart> {
    let mut t = tx(&st, m.shop.id).await?;
    let c = cart::remove_discount(&mut t, id, m.customer_id, &code).await?;
    commit(t).await?;
    Ok(Json(c))
}

/// Apply a gift card by code (tender: reduces `totals.due`, debited at checkout).
#[utoipa::path(post, path = "/carts/{id}/gift_cards", tag = "storefront", request_body = CodeBody,
    responses((status = 200, body = cart::Cart), (status = 404), (status = 422), (status = 429)))]
async fn add_gift_card(
    State(st): State<AppState>,
    m: MaybeCustomer,
    ip: ClientIp,
    Path(id): Path<Uuid>,
    Body(b): Body<CodeBody>,
) -> R<cart::Cart> {
    st.limits.code(&ip)?;
    let mut t = tx(&st, m.shop.id).await?;
    let c = cart::add_gift_card(&mut t, m.shop.id, id, m.customer_id, &b.code).await?;
    commit(t).await?;
    Ok(Json(c))
}

#[utoipa::path(delete, path = "/carts/{id}/gift_cards/{gift_card_id}", tag = "storefront",
    responses((status = 200, body = cart::Cart), (status = 404)))]
async fn remove_gift_card(
    State(st): State<AppState>,
    m: MaybeCustomer,
    Path((id, gift_card_id)): Path<(Uuid, Uuid)>,
) -> R<cart::Cart> {
    let mut t = tx(&st, m.shop.id).await?;
    let c = cart::remove_gift_card(&mut t, id, m.customer_id, gift_card_id).await?;
    commit(t).await?;
    Ok(Json(c))
}

#[utoipa::path(post, path = "/carts/{id}/lines", tag = "storefront", request_body = cart::AddLine, responses((status = 200, body = cart::Cart)))]
async fn add_line(
    State(st): State<AppState>,
    m: MaybeCustomer,
    Path(id): Path<Uuid>,
    Body(b): Body<cart::AddLine>,
) -> R<cart::Cart> {
    let mut t = tx(&st, m.shop.id).await?;
    let c = cart::add_line(&mut t, m.shop.id, id, m.customer_id, b).await?;
    commit(t).await?;
    Ok(Json(c))
}

#[utoipa::path(patch, path = "/carts/{id}/lines/{variant_id}", tag = "storefront", request_body = cart::SetQuantity,
    responses((status = 200, body = cart::Cart)))]
async fn set_line(
    State(st): State<AppState>,
    m: MaybeCustomer,
    Path((id, variant_id)): Path<(Uuid, Uuid)>,
    Body(b): Body<cart::SetQuantity>,
) -> R<cart::Cart> {
    let mut t = tx(&st, m.shop.id).await?;
    let c = cart::set_quantity(&mut t, id, m.customer_id, variant_id, b).await?;
    commit(t).await?;
    Ok(Json(c))
}

#[utoipa::path(delete, path = "/carts/{id}/lines/{variant_id}", tag = "storefront", responses((status = 200, body = cart::Cart)))]
async fn remove_line(
    State(st): State<AppState>,
    m: MaybeCustomer,
    Path((id, variant_id)): Path<(Uuid, Uuid)>,
) -> R<cart::Cart> {
    let mut t = tx(&st, m.shop.id).await?;
    let c = cart::set_quantity(
        &mut t,
        id,
        m.customer_id,
        variant_id,
        cart::SetQuantity { quantity: 0 },
    )
    .await?;
    commit(t).await?;
    Ok(Json(c))
}

/// Rates for the cart's lines + shipping address (422 without an address), cheapest first.
/// Pick one with `PATCH /carts/{id} {"shipping_rate_id": …}`.
#[utoipa::path(get, path = "/carts/{id}/shipping_rates", tag = "storefront",
    responses((status = 200, body = Vec<commercerack_shipping::RateQuote>), (status = 404), (status = 422)))]
async fn shipping_rates(
    State(st): State<AppState>,
    m: MaybeCustomer,
    Path(id): Path<Uuid>,
) -> R<Vec<commercerack_shipping::RateQuote>> {
    let mut t = tx(&st, m.shop.id).await?;
    let r = cart::shipping_rates(&mut t, id, m.customer_id).await?;
    commit(t).await?;
    Ok(Json(r))
}

/// Place the order. Idempotent: repeating it for the same cart returns the same order.
/// Next step: `POST /storefront/api/v1/payments/intents` with the order id (+ `cart_id` for guests).
#[utoipa::path(post, path = "/carts/{id}/checkout", tag = "storefront",
    responses((status = 201, body = order::Order), (status = 409, description = "insufficient inventory"), (status = 422),
        (status = 429, description = "too many orders from this address, or too many unpaid ones of this customer")))]
async fn checkout(
    State(st): State<AppState>,
    m: MaybeCustomer,
    ip: ClientIp,
    Path(id): Path<Uuid>,
) -> Result<(StatusCode, Json<order::Order>), Error> {
    st.limits.checkout(&ip)?;
    let mut t = tx(&st, m.shop.id).await?;
    let o = order::checkout(&mut t, m.shop.id, id, m.customer_id).await?;
    cart_opens(&o, m.customer_id, st.cfg.cart_ttl_days)?;
    order::check_unpaid(&mut t, &o, st.cfg.max_unpaid_orders_per_hour).await?; // rolls the order back
    commit(t).await?;
    Ok((StatusCode::CREATED, Json(o.for_shopper())))
}

/// A cart id lies in browser histories and mails, so it opens the order (name, address) only for
/// `CRK_CART_TTL_DAYS`. The signed-in customer keeps their own orders.
fn cart_opens(o: &order::Order, who: Option<Uuid>, days: u32) -> Result<(), Error> {
    let age = chrono::Utc::now() - o.created_at;
    let own = who.is_some() && who == o.customer_id;
    if own || days == 0 || age < chrono::Duration::days(days.into()) {
        Ok(())
    } else {
        Err(Error::NotFound)
    }
}

/// Guest order status: the cart id is the capability, for `CRK_CART_TTL_DAYS`.
#[utoipa::path(get, path = "/carts/{id}/order", tag = "storefront", responses((status = 200, body = order::Order), (status = 404)))]
async fn cart_order(
    State(st): State<AppState>,
    m: MaybeCustomer,
    Path(id): Path<Uuid>,
) -> R<order::Order> {
    let mut t = tx(&st, m.shop.id).await?;
    cart::get(&mut t, id, m.customer_id).await?; // ownership check
    let oid: Uuid = sqlx::query_scalar("SELECT id FROM orders WHERE cart_id = $1")
        .bind(id)
        .fetch_optional(&mut *t)
        .await
        .db()?
        .ok_or(Error::NotFound)?;
    let o = order::get(&mut t, oid).await?;
    cart_opens(&o, m.customer_id, st.cfg.cart_ttl_days)?;
    commit(t).await?;
    Ok(Json(o.for_shopper()))
}
