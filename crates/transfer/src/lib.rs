//! CSV files of the admin. An export is read page by page; an import is checked first, confirmed by staff,
//! then applied in batches that survive a worker that stops halfway.

use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use commercerack_core::Error;
use commercerack_db::{DbResultExt, Tx, tenant_tx};
use commercerack_rules::sheet::{self, Dataset, RowError};
use serde::Serialize;
use sqlx::PgPool;
use utoipa::ToSchema;
use uuid::Uuid;

mod apply;
pub mod export;
mod repo;

/// Largest file. Below the 6 MB request limit of AWS Lambda.
pub const MAX_BYTES: usize = 4 * 1024 * 1024;
/// Rows or products per transaction: a request that applies one batch answers within seconds.
pub const BATCH: i64 = 100;
/// Problems listed per import; `error_count` has them all.
const LISTED: i64 = 500;

#[derive(Debug, Clone, Serialize, ToSchema, sqlx::FromRow)]
pub struct Import {
    pub id: Uuid,
    #[schema(value_type = Dataset)]
    pub dataset: String,
    pub file_name: String,
    /// Who uploaded it.
    pub author: String,
    /// `checked`: waits for a confirmation, nothing has changed. `running`, then `done`.
    pub status: String,
    /// Rows in the file.
    pub rows: i32,
    /// What it applies: rows, or whole products, without those that have a problem.
    pub units: i32,
    pub changed: i32,
    /// Already as in the file.
    pub unchanged: i32,
    /// Could not be saved; their lines are in `errors`.
    pub failed: i32,
    /// Columns that mean nothing for this kind of file.
    #[sqlx(rename = "ignored")]
    pub ignored_columns: Vec<String>,
    pub error_count: i64,
    pub created_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ImportPage {
    #[serde(flatten)]
    pub import: Import,
    /// By line, the first 500.
    pub errors: Vec<RowError>,
}

/// Check a file and keep it. Nothing in the shop changes before [`confirm`].
///
/// # Errors
/// Invalid when the file as a whole cannot be used. Problems of rows are in the answer instead.
pub async fn check(
    tx: &mut Tx,
    shop_id: Uuid,
    author: &str,
    dataset: Dataset,
    file_name: &str,
    csv: &str,
) -> Result<ImportPage, Error> {
    if csv.len() > MAX_BYTES {
        return Err(Error::invalid("a file has at most 4 MB; split it"));
    }
    let exponent = repo::exponent(tx).await?;
    let mut checked = sheet::check(dataset, csv, exponent).map_err(Error::invalid)?;
    let unknown = repo::unknown(tx, &checked.units).await?;
    checked
        .units
        .retain(|u| !unknown.iter().any(|e| e.line == u.line));
    checked.errors.extend(unknown);
    checked.errors.sort_by_key(|e| e.line);
    let id = repo::insert(tx, shop_id, author, dataset, file_name, &checked).await?;
    get(tx, id).await
}

/// Newest first, up to 50.
pub async fn list(tx: &mut Tx) -> Result<Vec<Import>, Error> {
    repo::list(tx).await
}

pub async fn get(tx: &mut Tx, id: Uuid) -> Result<ImportPage, Error> {
    Ok(ImportPage {
        import: repo::get(tx, id).await?,
        errors: repo::errors(tx, id, LISTED).await?,
    })
}

/// Apply it: from now on [`step`] works on it. `false` when it was confirmed before.
pub async fn confirm(tx: &mut Tx, id: Uuid) -> Result<bool, Error> {
    repo::get(tx, id).await?; // 404 for an unknown import
    let r =
        sqlx::query("UPDATE imports SET status = 'running' WHERE id = $1 AND status = 'checked'")
            .bind(id)
            .execute(&mut **tx)
            .await
            .db()?;
    Ok(r.rows_affected() > 0)
}

/// Apply the next `batch` units of a running import. `false` when there is nothing to do here: finished,
/// not confirmed, or in the hands of another pass.
///
/// Units, counters and errors commit together, so stopping at any point loses and repeats nothing. A unit
/// that cannot be saved is recorded and skipped.
pub async fn step(tx: &mut Tx, shop_id: Uuid, id: Uuid, batch: i64) -> Result<bool, Error> {
    let Some(author) = repo::claim(tx, id).await? else {
        return Ok(false);
    };
    // whose name the stock history shows
    sqlx::query("SELECT set_config('crk.actor', $1, true)")
        .bind(&author)
        .execute(&mut **tx)
        .await
        .db()?;
    let ctx = apply::Shop {
        id: shop_id,
        currency: repo::currency(tx).await?,
    };
    let mut done = repo::Done::default();
    for (n, line, data) in repo::next(tx, id, batch).await? {
        done.last = Some(n);
        savepoint(tx, "SAVEPOINT unit").await?;
        match apply::unit(tx, &ctx, data).await {
            Ok(true) => done.changed += 1,
            Ok(false) => done.unchanged += 1,
            Err(e) => {
                savepoint(tx, "ROLLBACK TO SAVEPOINT unit").await?;
                done.errors.push(RowError {
                    line: u32::try_from(line).unwrap_or_default(),
                    column: String::new(),
                    message: reason(&e),
                });
            }
        }
        savepoint(tx, "RELEASE SAVEPOINT unit").await?;
    }
    repo::advance(tx, shop_id, id, &done).await?;
    Ok(true)
}

async fn savepoint(tx: &mut Tx, sql: &'static str) -> Result<(), Error> {
    sqlx::query(sql).execute(&mut **tx).await.db()?;
    Ok(())
}

/// For people, without internals.
fn reason(e: &Error) -> String {
    match e {
        Error::Invalid(m) | Error::Conflict(m) => match m.as_str() {
            "variants_shop_sku" => "another product has this SKU".to_owned(),
            m => m.to_owned(),
        },
        Error::NotFound => "not found".to_owned(),
        e => {
            tracing::error!(error = %e, "import row");
            "could not be saved".to_owned()
        }
    }
}

/// Work on all running imports until they are done or `budget` is spent, and drop uploads nobody confirmed
/// within a day. Returns the number of batches applied.
///
/// # Errors
/// Database failure; batches already applied stay.
pub async fn run_due(pool: &PgPool, budget: Duration, batch: i64) -> Result<usize, Error> {
    let start = Instant::now();
    let shops: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM shops ORDER BY id")
        .fetch_all(pool)
        .await
        .db()?;
    let mut batches = 0;
    for shop in shops {
        let mut tx = tenant_tx(pool, shop).await.db()?;
        let running = repo::prune(&mut tx).await?;
        tx.commit().await.db()?;
        for id in running {
            loop {
                if start.elapsed() >= budget {
                    return Ok(batches);
                }
                let mut tx = tenant_tx(pool, shop).await.db()?;
                let more = step(&mut tx, shop, id, batch).await?;
                tx.commit().await.db()?;
                if !more {
                    break;
                }
                batches += 1;
            }
        }
    }
    Ok(batches)
}
