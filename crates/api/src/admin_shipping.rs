//! `/admin/api/v1` shipping zones, shipping rates, tax rates. Reads: staff; writes: admin.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use commercerack_auth::{Role, Staff};
use commercerack_core::Error;
use commercerack_shipping::{self as shipping, repo as ship};
use commercerack_tax::{self as tax, repo as taxr};
use utoipa_axum::{router::OpenApiRouter, routes};
use uuid::Uuid;

use crate::AppState;
use crate::extract::{Body, commit, tx};

type R<T> = Result<Json<T>, Error>;
type Created<T> = Result<(StatusCode, Json<T>), Error>;

pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_zones, create_zone))
        .routes(routes!(update_zone, delete_zone))
        .routes(routes!(list_rates, create_rate))
        .routes(routes!(update_rate, delete_rate))
        .routes(routes!(list_tax_rates, create_tax_rate))
        .routes(routes!(update_tax_rate, delete_tax_rate))
}

// ------------------------------------------------------------------ zones

#[utoipa::path(get, path = "/shipping_zones", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = Vec<shipping::Zone>)))]
async fn list_zones(State(st): State<AppState>, s: Staff) -> R<Vec<shipping::Zone>> {
    let mut t = tx(&st, s.shop_id).await?;
    let z = ship::list_zones(&mut t).await?;
    commit(t).await?;
    Ok(Json(z))
}

#[utoipa::path(post, path = "/shipping_zones", tag = "admin", security(("bearer" = [])), request_body = ship::ZoneInput,
    responses((status = 201, body = shipping::Zone), (status = 409), (status = 422)))]
async fn create_zone(
    State(st): State<AppState>,
    s: Staff,
    Body(b): Body<ship::ZoneInput>,
) -> Created<shipping::Zone> {
    s.require(Role::Admin)?;
    let mut t = tx(&st, s.shop_id).await?;
    let z = ship::create_zone(&mut t, s.shop_id, b).await?;
    commit(t).await?;
    Ok((StatusCode::CREATED, Json(z)))
}

#[utoipa::path(put, path = "/shipping_zones/{id}", tag = "admin", security(("bearer" = [])), request_body = ship::ZoneInput,
    responses((status = 200, body = shipping::Zone), (status = 404), (status = 422)))]
async fn update_zone(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
    Body(b): Body<ship::ZoneInput>,
) -> R<shipping::Zone> {
    s.require(Role::Admin)?;
    let mut t = tx(&st, s.shop_id).await?;
    let z = ship::update_zone(&mut t, id, b).await?;
    commit(t).await?;
    Ok(Json(z))
}

/// Also deletes the zone's rates.
#[utoipa::path(delete, path = "/shipping_zones/{id}", tag = "admin", security(("bearer" = [])),
    responses((status = 204), (status = 404)))]
async fn delete_zone(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, Error> {
    s.require(Role::Admin)?;
    let mut t = tx(&st, s.shop_id).await?;
    ship::delete_zone(&mut t, id).await?;
    commit(t).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ------------------------------------------------------------------ rates

#[utoipa::path(get, path = "/shipping_rates", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = Vec<shipping::Rate>)))]
async fn list_rates(State(st): State<AppState>, s: Staff) -> R<Vec<shipping::Rate>> {
    let mut t = tx(&st, s.shop_id).await?;
    let r = ship::list_rates(&mut t).await?;
    commit(t).await?;
    Ok(Json(r))
}

#[utoipa::path(post, path = "/shipping_rates", tag = "admin", security(("bearer" = [])), request_body = ship::RateInput,
    responses((status = 201, body = shipping::Rate), (status = 422)))]
async fn create_rate(
    State(st): State<AppState>,
    s: Staff,
    Body(b): Body<ship::RateInput>,
) -> Created<shipping::Rate> {
    s.require(Role::Admin)?;
    let mut t = tx(&st, s.shop_id).await?;
    let r = ship::create_rate(&mut t, s.shop_id, b).await?;
    commit(t).await?;
    Ok((StatusCode::CREATED, Json(r)))
}

#[utoipa::path(put, path = "/shipping_rates/{id}", tag = "admin", security(("bearer" = [])), request_body = ship::RateInput,
    responses((status = 200, body = shipping::Rate), (status = 404), (status = 422)))]
async fn update_rate(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
    Body(b): Body<ship::RateInput>,
) -> R<shipping::Rate> {
    s.require(Role::Admin)?;
    let mut t = tx(&st, s.shop_id).await?;
    let r = ship::update_rate(&mut t, id, b).await?;
    commit(t).await?;
    Ok(Json(r))
}

#[utoipa::path(delete, path = "/shipping_rates/{id}", tag = "admin", security(("bearer" = [])),
    responses((status = 204), (status = 404)))]
async fn delete_rate(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, Error> {
    s.require(Role::Admin)?;
    let mut t = tx(&st, s.shop_id).await?;
    ship::delete_rate(&mut t, id).await?;
    commit(t).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ------------------------------------------------------------------ tax

#[utoipa::path(get, path = "/tax_rates", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = Vec<tax::TaxRate>)))]
async fn list_tax_rates(State(st): State<AppState>, s: Staff) -> R<Vec<tax::TaxRate>> {
    let mut t = tx(&st, s.shop_id).await?;
    let r = taxr::list(&mut t).await?;
    commit(t).await?;
    Ok(Json(r))
}

/// One rate per (country, province); country-wide and province rates stack.
#[utoipa::path(post, path = "/tax_rates", tag = "admin", security(("bearer" = [])), request_body = taxr::TaxRateInput,
    responses((status = 201, body = tax::TaxRate), (status = 409), (status = 422)))]
async fn create_tax_rate(
    State(st): State<AppState>,
    s: Staff,
    Body(b): Body<taxr::TaxRateInput>,
) -> Created<tax::TaxRate> {
    s.require(Role::Admin)?;
    let mut t = tx(&st, s.shop_id).await?;
    let r = taxr::create(&mut t, s.shop_id, b).await?;
    commit(t).await?;
    Ok((StatusCode::CREATED, Json(r)))
}

#[utoipa::path(put, path = "/tax_rates/{id}", tag = "admin", security(("bearer" = [])), request_body = taxr::TaxRateInput,
    responses((status = 200, body = tax::TaxRate), (status = 404), (status = 422)))]
async fn update_tax_rate(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
    Body(b): Body<taxr::TaxRateInput>,
) -> R<tax::TaxRate> {
    s.require(Role::Admin)?;
    let mut t = tx(&st, s.shop_id).await?;
    let r = taxr::update(&mut t, id, b).await?;
    commit(t).await?;
    Ok(Json(r))
}

#[utoipa::path(delete, path = "/tax_rates/{id}", tag = "admin", security(("bearer" = [])),
    responses((status = 204), (status = 404)))]
async fn delete_tax_rate(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, Error> {
    s.require(Role::Admin)?;
    let mut t = tx(&st, s.shop_id).await?;
    taxr::delete(&mut t, id).await?;
    commit(t).await?;
    Ok(StatusCode::NO_CONTENT)
}
