//! `/admin/api/v1/customers`: search, edit, addresses, notes, erase.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use commercerack_auth::{Role, Staff};
use commercerack_core::Error;
use commercerack_customer::desk::{
    self, CustomerPage, CustomerPatch, CustomerQuery, NewCustomer, StaffCustomer,
};
use commercerack_customer::{self as customer, erase};
use utoipa_axum::{router::OpenApiRouter, routes};
use uuid::Uuid;

use crate::AppState;
use crate::admin::NewNote;
use crate::extract::{Body, commit, staff_tx};
use crate::storefront::NewAddress;

type R<T> = Result<Json<T>, Error>;

pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_customers, create_customer))
        .routes(routes!(get_customer, update_customer, erase_customer))
        .routes(routes!(add_customer_address))
        .routes(routes!(update_customer_address, delete_customer_address))
        .routes(routes!(add_customer_note))
}

#[utoipa::path(get, path = "/customers", tag = "admin", security(("bearer" = [])), params(CustomerQuery),
    responses((status = 200, body = Vec<StaffCustomer>)))]
async fn list_customers(
    State(st): State<AppState>,
    s: Staff,
    Query(q): Query<CustomerQuery>,
) -> R<Vec<StaffCustomer>> {
    let mut t = staff_tx(&st, &s).await?;
    let c = desk::search(&mut t, &q).await?;
    commit(t).await?;
    Ok(Json(c))
}

/// Add a customer without a login. Later guest orders with this email become theirs.
#[utoipa::path(post, path = "/customers", tag = "admin", security(("bearer" = [])), request_body = NewCustomer,
    responses((status = 201, body = CustomerPage), (status = 409, description = "the email is in use"), (status = 422)))]
async fn create_customer(
    State(st): State<AppState>,
    s: Staff,
    Body(b): Body<NewCustomer>,
) -> Result<(StatusCode, Json<CustomerPage>), Error> {
    s.require(Role::Staff)?;
    let mut t = staff_tx(&st, &s).await?;
    let c = desk::create(&mut t, s.shop_id, b).await?;
    commit(t).await?;
    Ok((StatusCode::CREATED, Json(c)))
}

#[utoipa::path(get, path = "/customers/{id}", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = CustomerPage), (status = 404)))]
async fn get_customer(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
) -> R<CustomerPage> {
    let mut t = staff_tx(&st, &s).await?;
    let c = desk::get(&mut t, id).await?;
    commit(t).await?;
    Ok(Json(c))
}

#[utoipa::path(patch, path = "/customers/{id}", tag = "admin", security(("bearer" = [])), request_body = CustomerPatch,
    responses((status = 200, body = CustomerPage), (status = 404), (status = 409, description = "the email is in use, or they sign in with it"), (status = 422)))]
async fn update_customer(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
    Body(b): Body<CustomerPatch>,
) -> R<CustomerPage> {
    s.require(Role::Staff)?;
    let mut t = staff_tx(&st, &s).await?;
    let c = desk::patch(&mut t, id, b).await?;
    commit(t).await?;
    Ok(Json(c))
}

/// Erase their personal data. Orders keep their amounts, lines, country and region. This cannot be undone.
#[utoipa::path(delete, path = "/customers/{id}", tag = "admin", security(("bearer" = [])),
    responses((status = 204), (status = 403), (status = 404), (status = 409, description = "an order is still open")))]
async fn erase_customer(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, Error> {
    s.require(Role::Admin)?;
    let mut t = staff_tx(&st, &s).await?;
    erase::erase(&mut t, s.shop_id, id).await?;
    commit(t).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(post, path = "/customers/{id}/addresses", tag = "admin", security(("bearer" = [])), request_body = NewAddress,
    responses((status = 201, body = CustomerPage), (status = 404), (status = 422)))]
async fn add_customer_address(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
    Body(b): Body<NewAddress>,
) -> Result<(StatusCode, Json<CustomerPage>), Error> {
    s.require(Role::Staff)?;
    let mut t = staff_tx(&st, &s).await?;
    customer::get(&mut t, id).await?; // 404 for an unknown customer
    customer::add_address(&mut t, s.shop_id, id, b.address, b.is_default).await?;
    let c = desk::get(&mut t, id).await?;
    commit(t).await?;
    Ok((StatusCode::CREATED, Json(c)))
}

/// `is_default: true` makes it the default; `false` leaves the default as it is.
#[utoipa::path(put, path = "/customers/{id}/addresses/{address_id}", tag = "admin", security(("bearer" = [])), request_body = NewAddress,
    responses((status = 200, body = CustomerPage), (status = 404), (status = 422)))]
async fn update_customer_address(
    State(st): State<AppState>,
    s: Staff,
    Path((id, address_id)): Path<(Uuid, Uuid)>,
    Body(b): Body<NewAddress>,
) -> R<CustomerPage> {
    s.require(Role::Staff)?;
    let mut t = staff_tx(&st, &s).await?;
    customer::update_address(&mut t, id, address_id, b.address, b.is_default).await?;
    let c = desk::get(&mut t, id).await?;
    commit(t).await?;
    Ok(Json(c))
}

#[utoipa::path(delete, path = "/customers/{id}/addresses/{address_id}", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = CustomerPage), (status = 404)))]
async fn delete_customer_address(
    State(st): State<AppState>,
    s: Staff,
    Path((id, address_id)): Path<(Uuid, Uuid)>,
) -> R<CustomerPage> {
    s.require(Role::Staff)?;
    let mut t = staff_tx(&st, &s).await?;
    customer::delete_address(&mut t, id, address_id).await?;
    let c = desk::get(&mut t, id).await?;
    commit(t).await?;
    Ok(Json(c))
}

/// Add a note for staff. The customer never sees it.
#[utoipa::path(post, path = "/customers/{id}/notes", tag = "admin", security(("bearer" = [])), request_body = NewNote,
    responses((status = 201, body = CustomerPage), (status = 404), (status = 422)))]
async fn add_customer_note(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
    Body(b): Body<NewNote>,
) -> Result<(StatusCode, Json<CustomerPage>), Error> {
    s.require(Role::Staff)?;
    let mut t = staff_tx(&st, &s).await?;
    let c = desk::add_note(&mut t, s.shop_id, id, &s.name, &b.body).await?;
    commit(t).await?;
    Ok((StatusCode::CREATED, Json(c)))
}
