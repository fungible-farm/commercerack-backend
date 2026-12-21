//! `/admin/api/v1` discount codes + gift cards. Reads: staff; writes: admin.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use commercerack_auth::{Role, Staff};
use commercerack_core::Error;
use commercerack_core::money::parse_currency;
use commercerack_discount::repo::{self as discounts, DiscountCode, DiscountInput};
use commercerack_giftcard::repo::{self as cards, AdjustInput, GiftCard, IssueInput, Issued, Txn};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};
use uuid::Uuid;

use crate::AppState;
use crate::extract::{Body, commit, tx};

type R<T> = Result<Json<T>, Error>;
type Created<T> = Result<(StatusCode, Json<T>), Error>;

pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_discounts, create_discount))
        .routes(routes!(get_discount, update_discount, delete_discount))
        .routes(routes!(list_gift_cards, issue_gift_card))
        .routes(routes!(get_gift_card, set_gift_card))
        .routes(routes!(adjust_gift_card))
}

// ------------------------------------------------------------------ discount codes

#[utoipa::path(get, path = "/discount_codes", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = Vec<DiscountCode>)))]
async fn list_discounts(State(st): State<AppState>, s: Staff) -> R<Vec<DiscountCode>> {
    let mut t = tx(&st, s.shop_id).await?;
    let v = discounts::list(&mut t).await?;
    commit(t).await?;
    Ok(Json(v))
}

#[utoipa::path(post, path = "/discount_codes", tag = "admin", security(("bearer" = [])), request_body = DiscountInput,
    responses((status = 201, body = DiscountCode), (status = 409, description = "code exists"), (status = 422)))]
async fn create_discount(
    State(st): State<AppState>,
    s: Staff,
    Body(b): Body<DiscountInput>,
) -> Created<DiscountCode> {
    s.require(Role::Admin)?;
    let mut t = tx(&st, s.shop_id).await?;
    let d = discounts::create(&mut t, s.shop_id, b).await?;
    commit(t).await?;
    Ok((StatusCode::CREATED, Json(d)))
}

#[utoipa::path(get, path = "/discount_codes/{id}", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = DiscountCode), (status = 404)))]
async fn get_discount(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
) -> R<DiscountCode> {
    let mut t = tx(&st, s.shop_id).await?;
    let d = discounts::get(&mut t, id).await?;
    commit(t).await?;
    Ok(Json(d))
}

/// Replace the definition; `usage_count` is kept.
#[utoipa::path(put, path = "/discount_codes/{id}", tag = "admin", security(("bearer" = [])), request_body = DiscountInput,
    responses((status = 200, body = DiscountCode), (status = 404), (status = 422)))]
async fn update_discount(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
    Body(b): Body<DiscountInput>,
) -> R<DiscountCode> {
    s.require(Role::Admin)?;
    let mut t = tx(&st, s.shop_id).await?;
    let d = discounts::update(&mut t, id, b).await?;
    commit(t).await?;
    Ok(Json(d))
}

#[utoipa::path(delete, path = "/discount_codes/{id}", tag = "admin", security(("bearer" = [])),
    responses((status = 204), (status = 404)))]
async fn delete_discount(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, Error> {
    s.require(Role::Admin)?;
    let mut t = tx(&st, s.shop_id).await?;
    discounts::delete(&mut t, id).await?;
    commit(t).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ------------------------------------------------------------------ gift cards

#[utoipa::path(get, path = "/gift_cards", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = Vec<GiftCard>)))]
async fn list_gift_cards(State(st): State<AppState>, s: Staff) -> R<Vec<GiftCard>> {
    let mut t = tx(&st, s.shop_id).await?;
    let v = cards::list(&mut t).await?;
    commit(t).await?;
    Ok(Json(v))
}

/// Issue a card in the shop currency. The response is the only time `code` is shown.
#[utoipa::path(post, path = "/gift_cards", tag = "admin", security(("bearer" = [])), request_body = IssueInput,
    responses((status = 201, body = Issued), (status = 422)))]
async fn issue_gift_card(
    State(st): State<AppState>,
    s: Staff,
    Body(b): Body<IssueInput>,
) -> Created<Issued> {
    s.require(Role::Admin)?;
    let cur: String = sqlx::query_scalar("SELECT currency FROM shops WHERE id = $1")
        .bind(s.shop_id)
        .fetch_one(&st.pool)
        .await
        .map_err(commercerack_db::map_err)?;
    let mut t = tx(&st, s.shop_id).await?;
    let g = cards::issue(&mut t, s.shop_id, parse_currency(&cur)?, b).await?;
    commit(t).await?;
    Ok((StatusCode::CREATED, Json(g)))
}

#[derive(Serialize, ToSchema)]
pub struct GiftCardDetail {
    #[serde(flatten)]
    pub card: GiftCard,
    pub transactions: Vec<Txn>,
}

#[utoipa::path(get, path = "/gift_cards/{id}", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = GiftCardDetail), (status = 404)))]
async fn get_gift_card(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
) -> R<GiftCardDetail> {
    let mut t = tx(&st, s.shop_id).await?;
    let (card, transactions) = cards::get(&mut t, id).await?;
    commit(t).await?;
    Ok(Json(GiftCardDetail { card, transactions }))
}

#[derive(Deserialize, ToSchema)]
pub struct GiftCardPatch {
    pub active: bool,
}

/// Enable / disable a card (disabled cards cannot be applied or redeemed).
#[utoipa::path(patch, path = "/gift_cards/{id}", tag = "admin", security(("bearer" = [])), request_body = GiftCardPatch,
    responses((status = 200, body = GiftCard), (status = 404)))]
async fn set_gift_card(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
    Body(b): Body<GiftCardPatch>,
) -> R<GiftCard> {
    s.require(Role::Admin)?;
    let mut t = tx(&st, s.shop_id).await?;
    let g = cards::set_active(&mut t, id, b.active).await?;
    commit(t).await?;
    Ok(Json(g))
}

/// Manual credit (positive) or debit (negative); recorded in the ledger.
#[utoipa::path(post, path = "/gift_cards/{id}/adjustments", tag = "admin", security(("bearer" = [])), request_body = AdjustInput,
    responses((status = 200, body = GiftCard), (status = 404), (status = 422)))]
async fn adjust_gift_card(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
    Body(b): Body<AdjustInput>,
) -> R<GiftCard> {
    s.require(Role::Admin)?;
    let mut t = tx(&st, s.shop_id).await?;
    let g = cards::adjust(&mut t, s.shop_id, id, b).await?;
    commit(t).await?;
    Ok(Json(g))
}
