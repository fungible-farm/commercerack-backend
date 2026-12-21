//! Persistence for tax rates (tenant-scoped via `tenant_tx`).

use commercerack_core::{Error, new_id, normalize_country, normalize_region};
use commercerack_db::{DbResultExt, Tx};
use serde::Deserialize;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::TaxRate;

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct TaxRateInput {
    pub country: String,
    #[serde(default)]
    pub province: Option<String>,
    /// 0..=10000 (basis points).
    pub rate_bps: i32,
    pub name: String,
    #[serde(default)]
    pub shipping_taxable: bool,
}

impl TaxRateInput {
    fn normalized(self) -> Result<Self, Error> {
        if !(0..=10_000).contains(&self.rate_bps) {
            return Err(Error::invalid("rate_bps must be between 0 and 10000"));
        }
        let name = self.name.trim().to_owned();
        if name.is_empty() {
            return Err(Error::invalid("name is required"));
        }
        Ok(Self {
            country: normalize_country(&self.country)?,
            province: self
                .province
                .map(|p| normalize_region(&p))
                .filter(|p| !p.is_empty()),
            name,
            ..self
        })
    }
}

const COLS: &str = "id, country::text AS country, province, rate_bps, name, shipping_taxable";

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    country: String,
    province: Option<String>,
    rate_bps: i32,
    name: String,
    shipping_taxable: bool,
}

impl From<Row> for TaxRate {
    fn from(r: Row) -> Self {
        TaxRate {
            id: r.id,
            country: r.country,
            province: r.province,
            rate_bps: r.rate_bps,
            name: r.name,
            shipping_taxable: r.shipping_taxable,
        }
    }
}

pub async fn list(tx: &mut Tx) -> Result<Vec<TaxRate>, Error> {
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLS} FROM tax_rates ORDER BY country, province NULLS FIRST"
    )))
    .fetch_all(&mut **tx)
    .await
    .db()?;
    Ok(rows.into_iter().map(TaxRate::from).collect())
}

/// Rates that could apply to `country` (province filtering happens in `compute`).
pub async fn for_country(tx: &mut Tx, country: &str) -> Result<Vec<TaxRate>, Error> {
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLS} FROM tax_rates WHERE country = upper($1)"
    )))
    .bind(country.trim())
    .fetch_all(&mut **tx)
    .await
    .db()?;
    Ok(rows.into_iter().map(TaxRate::from).collect())
}

pub async fn create(tx: &mut Tx, shop_id: Uuid, r: TaxRateInput) -> Result<TaxRate, Error> {
    let r = r.normalized()?;
    let row: Row = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "INSERT INTO tax_rates (id, shop_id, country, province, rate_bps, name, shipping_taxable) \
         VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING {COLS}"
    )))
    .bind(new_id())
    .bind(shop_id)
    .bind(&r.country)
    .bind(&r.province)
    .bind(r.rate_bps)
    .bind(&r.name)
    .bind(r.shipping_taxable)
    .fetch_one(&mut **tx)
    .await
    .db()?;
    Ok(row.into())
}

pub async fn update(tx: &mut Tx, id: Uuid, r: TaxRateInput) -> Result<TaxRate, Error> {
    let r = r.normalized()?;
    let row: Row = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "UPDATE tax_rates SET country = $2, province = $3, rate_bps = $4, name = $5, shipping_taxable = $6 \
         WHERE id = $1 RETURNING {COLS}"
    )))
    .bind(id)
    .bind(&r.country)
    .bind(&r.province)
    .bind(r.rate_bps)
    .bind(&r.name)
    .bind(r.shipping_taxable)
    .fetch_optional(&mut **tx)
    .await
    .db()?
    .ok_or(Error::NotFound)?;
    Ok(row.into())
}

pub async fn delete(tx: &mut Tx, id: Uuid) -> Result<(), Error> {
    let n = sqlx::query("DELETE FROM tax_rates WHERE id = $1")
        .bind(id)
        .execute(&mut **tx)
        .await
        .db()?
        .rows_affected();
    if n == 0 { Err(Error::NotFound) } else { Ok(()) }
}
