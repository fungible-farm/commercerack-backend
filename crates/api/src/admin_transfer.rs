//! `/admin/api/v1/exports` and `/imports`: CSV files.

use axum::Json;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::StatusCode;
use commercerack_auth::{Role, Staff, audit};
use commercerack_core::Error;
use commercerack_rules::sheet::Dataset;
use commercerack_transfer::export::{self, ExportPage};
use commercerack_transfer::{self as transfer, Import, ImportPage};
use serde::Deserialize;
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::{router::OpenApiRouter, routes};
use uuid::Uuid;

use crate::AppState;
use crate::extract::{Body, commit, staff_tx, tx};

type R<T> = Result<Json<T>, Error>;

/// A file of `transfer::MAX_BYTES` as a JSON string; quotes and line ends count double.
const BODY_CEILING: usize = 6 * 1024 * 1024;

pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(export_page))
        .routes(routes!(list_imports, check_import))
        .routes(routes!(get_import))
        .routes(routes!(run_import))
        .layer(DefaultBodyLimit::max(BODY_CEILING))
}

#[derive(Debug, Deserialize, IntoParams)]
struct ExportQuery {
    /// `next` of the previous page.
    after: Option<Uuid>,
}

/// Next part of a CSV file. 🚩 Customers and orders hold personal data, so the start of every export is in
/// the audit log.
#[utoipa::path(post, path = "/exports/{dataset}", tag = "admin", security(("bearer" = [])),
    params(("dataset" = Dataset, Path), ExportQuery),
    responses((status = 200, body = ExportPage), (status = 403), (status = 404)))]
async fn export_page(
    State(st): State<AppState>,
    s: Staff,
    Path(dataset): Path<String>,
    Query(q): Query<ExportQuery>,
) -> R<ExportPage> {
    s.require(Role::Staff)?;
    let dataset = Dataset::parse(&dataset).ok_or(Error::NotFound)?;
    let mut t = if q.after.is_none() {
        staff_tx(&st, &s).await?
    } else {
        tx(&st, s.shop_id).await?
    };
    let page = export::page(&mut t, dataset, q.after, 250).await?;
    commit(t).await?;
    Ok(Json(page))
}

/// The 50 newest imports.
#[utoipa::path(get, path = "/imports", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = Vec<Import>)))]
async fn list_imports(State(st): State<AppState>, s: Staff) -> R<Vec<Import>> {
    let mut t = staff_tx(&st, &s).await?;
    let l = transfer::list(&mut t).await?;
    commit(t).await?;
    Ok(Json(l))
}

#[derive(Debug, Deserialize, ToSchema)]
struct NewImport {
    dataset: Dataset,
    file_name: String,
    /// The file as text, up to 4 MB and 20,000 rows. Columns as in an export, in any order; a column that is
    /// left out keeps its values.
    csv: String,
}

/// Check a file. Nothing changes until it is run; unconfirmed files are dropped after a day.
#[utoipa::path(post, path = "/imports", tag = "admin", security(("bearer" = [])), request_body = NewImport,
    responses((status = 201, body = ImportPage), (status = 403), (status = 422, description = "the file cannot be read")))]
async fn check_import(
    State(st): State<AppState>,
    s: Staff,
    Body(b): Body<NewImport>,
) -> Result<(StatusCode, Json<ImportPage>), Error> {
    s.require(Role::Staff)?;
    let mut t = staff_tx(&st, &s).await?;
    let i = transfer::check(&mut t, s.shop_id, &s.name, b.dataset, &b.file_name, &b.csv).await?;
    commit(t).await?;
    Ok((StatusCode::CREATED, Json(i)))
}

#[utoipa::path(get, path = "/imports/{id}", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = ImportPage), (status = 404)))]
async fn get_import(State(st): State<AppState>, s: Staff, Path(id): Path<Uuid>) -> R<ImportPage> {
    let mut t = staff_tx(&st, &s).await?;
    let i = transfer::get(&mut t, id).await?;
    commit(t).await?;
    Ok(Json(i))
}

/// Confirm an import and apply its next 100 rows or products. Call it until `status` is `done`; the
/// worker goes on when nobody does. Rows with a problem are skipped.
#[utoipa::path(post, path = "/imports/{id}/run", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = ImportPage), (status = 403), (status = 404)))]
async fn run_import(State(st): State<AppState>, s: Staff, Path(id): Path<Uuid>) -> R<ImportPage> {
    s.require(Role::Staff)?;
    let mut t = tx(&st, s.shop_id).await?;
    if transfer::confirm(&mut t, id).await? {
        audit::record(&mut t, &s).await?; // once, not per batch
    }
    transfer::step(&mut t, s.shop_id, id, transfer::BATCH).await?;
    let i = transfer::get(&mut t, id).await?;
    commit(t).await?;
    Ok(Json(i))
}
