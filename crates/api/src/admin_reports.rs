//! `/admin/api/v1/reports`: sales, products, stock, discounts.

use axum::Json;
use axum::extract::{Query, State};
use commercerack_auth::Staff;
use commercerack_core::Error;
use commercerack_report::{
    self as report, DiscountReport, ProductReport, RangeQuery, SalesQuery, SalesReport,
    StockReport, StockReportQuery,
};
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::AppState;
use crate::extract::{commit, staff_tx};

type R<T> = Result<Json<T>, Error>;

pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(sales_report))
        .routes(routes!(product_report))
        .routes(routes!(stock_report))
        .routes(routes!(discount_report))
}

/// Orders by the day they were placed, in the shop's time zone, with what was refunded on them since.
#[utoipa::path(get, path = "/reports/sales", tag = "admin", security(("bearer" = [])), params(SalesQuery),
    responses((status = 200, body = SalesReport), (status = 422)))]
async fn sales_report(
    State(st): State<AppState>,
    s: Staff,
    Query(q): Query<SalesQuery>,
) -> R<SalesReport> {
    let mut t = staff_tx(&st, &s).await?;
    let r = report::sales(&mut t, &q).await?;
    commit(t).await?;
    Ok(Json(r))
}

#[utoipa::path(get, path = "/reports/products", tag = "admin", security(("bearer" = [])), params(RangeQuery),
    responses((status = 200, body = ProductReport), (status = 422)))]
async fn product_report(
    State(st): State<AppState>,
    s: Staff,
    Query(q): Query<RangeQuery>,
) -> R<ProductReport> {
    let mut t = staff_tx(&st, &s).await?;
    let r = report::products(&mut t, &q).await?;
    commit(t).await?;
    Ok(Json(r))
}

#[utoipa::path(get, path = "/reports/stock", tag = "admin", security(("bearer" = [])), params(StockReportQuery),
    responses((status = 200, body = StockReport), (status = 422)))]
async fn stock_report(
    State(st): State<AppState>,
    s: Staff,
    Query(q): Query<StockReportQuery>,
) -> R<StockReport> {
    let mut t = staff_tx(&st, &s).await?;
    let r = report::stock(&mut t, &q).await?;
    commit(t).await?;
    Ok(Json(r))
}

#[utoipa::path(get, path = "/reports/discounts", tag = "admin", security(("bearer" = [])), params(RangeQuery),
    responses((status = 200, body = DiscountReport), (status = 422)))]
async fn discount_report(
    State(st): State<AppState>,
    s: Staff,
    Query(q): Query<RangeQuery>,
) -> R<DiscountReport> {
    let mut t = staff_tx(&st, &s).await?;
    let r = report::discounts(&mut t, &q).await?;
    commit(t).await?;
    Ok(Json(r))
}
