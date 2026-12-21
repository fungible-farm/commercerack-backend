//! Persistence for zones and rates (tenant-scoped via `tenant_tx`).

use commercerack_core::{Error, new_id, normalize_country, normalize_region};
use commercerack_db::{DbResultExt, Tx};
use serde::Deserialize;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{CartSummary, Rate, RateKind, RateQuote, Zone, quote};

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct ZoneInput {
    pub name: String,
    /// ISO 3166-1 alpha-2 codes; at least one.
    pub countries: Vec<String>,
    /// Province/state codes; omit or empty = whole country.
    #[serde(default)]
    pub provinces: Vec<String>,
}

impl ZoneInput {
    fn normalized(self) -> Result<Self, Error> {
        let name = self.name.trim().to_owned();
        if name.is_empty() {
            return Err(Error::invalid("name is required"));
        }
        if self.countries.is_empty() {
            return Err(Error::invalid("countries must not be empty"));
        }
        let countries = self
            .countries
            .iter()
            .map(|c| normalize_country(c))
            .collect::<Result<Vec<_>, _>>()?;
        let provinces = self
            .provinces
            .iter()
            .map(|p| normalize_region(p))
            .filter(|p| !p.is_empty())
            .collect();
        Ok(Self {
            name,
            countries,
            provinces,
        })
    }
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct RateInput {
    pub zone_id: Uuid,
    pub name: String,
    pub kind: RateKind,
    #[serde(default)]
    pub min_value: i64,
    pub max_value: Option<i64>,
    pub price_minor: i64,
    pub free_over_minor: Option<i64>,
}

impl RateInput {
    fn check(&self) -> Result<(), Error> {
        if self.name.trim().is_empty() {
            return Err(Error::invalid("name is required"));
        }
        if self.min_value < 0 || self.price_minor < 0 || self.free_over_minor.is_some_and(|f| f < 0)
        {
            return Err(Error::invalid("amounts and bounds must be >= 0"));
        }
        if self.max_value.is_some_and(|m| m <= self.min_value) {
            return Err(Error::invalid("max_value must be greater than min_value"));
        }
        Ok(())
    }
}

#[derive(sqlx::FromRow)]
struct RateRow {
    id: Uuid,
    zone_id: Uuid,
    name: String,
    kind: String,
    min_value: i64,
    max_value: Option<i64>,
    price_minor: i64,
    free_over_minor: Option<i64>,
}

impl TryFrom<RateRow> for Rate {
    type Error = Error;
    fn try_from(r: RateRow) -> Result<Self, Error> {
        Ok(Rate {
            kind: RateKind::parse(&r.kind)
                .ok_or_else(|| Error::Internal(format!("bad rate kind {}", r.kind)))?,
            id: r.id,
            zone_id: r.zone_id,
            name: r.name,
            min_value: r.min_value,
            max_value: r.max_value,
            price_minor: r.price_minor,
            free_over_minor: r.free_over_minor,
        })
    }
}

const ZONE_COLS: &str = "id, name, countries, provinces";
const RATE_COLS: &str =
    "id, zone_id, name, kind, min_value, max_value, price_minor, free_over_minor";

#[derive(sqlx::FromRow)]
struct ZoneRow {
    id: Uuid,
    name: String,
    countries: Vec<String>,
    provinces: Vec<String>,
}

impl From<ZoneRow> for Zone {
    fn from(z: ZoneRow) -> Self {
        Zone {
            id: z.id,
            name: z.name,
            countries: z.countries,
            provinces: z.provinces,
        }
    }
}

pub async fn list_zones(tx: &mut Tx) -> Result<Vec<Zone>, Error> {
    let rows: Vec<ZoneRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {ZONE_COLS} FROM shipping_zones ORDER BY name"
    )))
    .fetch_all(&mut **tx)
    .await
    .db()?;
    Ok(rows.into_iter().map(Zone::from).collect())
}

pub async fn create_zone(tx: &mut Tx, shop_id: Uuid, z: ZoneInput) -> Result<Zone, Error> {
    let z = z.normalized()?;
    let row: ZoneRow = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "INSERT INTO shipping_zones (id, shop_id, name, countries, provinces) VALUES ($1, $2, $3, $4, $5) RETURNING {ZONE_COLS}"
    )))
    .bind(new_id())
    .bind(shop_id)
    .bind(&z.name)
    .bind(&z.countries)
    .bind(&z.provinces)
    .fetch_one(&mut **tx)
    .await
    .db()?;
    Ok(row.into())
}

pub async fn update_zone(tx: &mut Tx, id: Uuid, z: ZoneInput) -> Result<Zone, Error> {
    let z = z.normalized()?;
    let row: ZoneRow = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "UPDATE shipping_zones SET name = $2, countries = $3, provinces = $4 WHERE id = $1 RETURNING {ZONE_COLS}"
    )))
    .bind(id)
    .bind(&z.name)
    .bind(&z.countries)
    .bind(&z.provinces)
    .fetch_optional(&mut **tx)
    .await
    .db()?
    .ok_or(Error::NotFound)?;
    Ok(row.into())
}

/// Deletes the zone and its rates.
pub async fn delete_zone(tx: &mut Tx, id: Uuid) -> Result<(), Error> {
    delete(tx, "shipping_zones", id).await
}

pub async fn list_rates(tx: &mut Tx) -> Result<Vec<Rate>, Error> {
    let rows: Vec<RateRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {RATE_COLS} FROM shipping_rates ORDER BY zone_id, price_minor, name"
    )))
    .fetch_all(&mut **tx)
    .await
    .db()?;
    rows.into_iter().map(Rate::try_from).collect()
}

pub async fn get_rate(tx: &mut Tx, id: Uuid) -> Result<Rate, Error> {
    let row: RateRow = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {RATE_COLS} FROM shipping_rates WHERE id = $1"
    )))
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .db()?
    .ok_or(Error::NotFound)?;
    row.try_into()
}

pub async fn create_rate(tx: &mut Tx, shop_id: Uuid, r: RateInput) -> Result<Rate, Error> {
    r.check()?;
    let row: RateRow = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "INSERT INTO shipping_rates (id, shop_id, zone_id, name, kind, min_value, max_value, price_minor, free_over_minor) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) RETURNING {RATE_COLS}"
    )))
    .bind(new_id())
    .bind(shop_id)
    .bind(r.zone_id)
    .bind(r.name.trim())
    .bind(r.kind.as_str())
    .bind(r.min_value)
    .bind(r.max_value)
    .bind(r.price_minor)
    .bind(r.free_over_minor)
    .fetch_one(&mut **tx)
    .await
    .db()?;
    row.try_into()
}

pub async fn update_rate(tx: &mut Tx, id: Uuid, r: RateInput) -> Result<Rate, Error> {
    r.check()?;
    let row: RateRow = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "UPDATE shipping_rates SET zone_id = $2, name = $3, kind = $4, min_value = $5, max_value = $6, \
         price_minor = $7, free_over_minor = $8 WHERE id = $1 RETURNING {RATE_COLS}"
    )))
    .bind(id)
    .bind(r.zone_id)
    .bind(r.name.trim())
    .bind(r.kind.as_str())
    .bind(r.min_value)
    .bind(r.max_value)
    .bind(r.price_minor)
    .bind(r.free_over_minor)
    .fetch_optional(&mut **tx)
    .await
    .db()?
    .ok_or(Error::NotFound)?;
    row.try_into()
}

pub async fn delete_rate(tx: &mut Tx, id: Uuid) -> Result<(), Error> {
    delete(tx, "shipping_rates", id).await
}

async fn delete(tx: &mut Tx, table: &'static str, id: Uuid) -> Result<(), Error> {
    let n = sqlx::query(sqlx::AssertSqlSafe(format!(
        "DELETE FROM {table} WHERE id = $1"
    )))
    .bind(id)
    .execute(&mut **tx)
    .await
    .db()?
    .rows_affected();
    if n == 0 { Err(Error::NotFound) } else { Ok(()) }
}

/// True when the shop has configured any rate (then carts must pick one to check out).
pub async fn any_rates(tx: &mut Tx) -> Result<bool, Error> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM shipping_rates)")
        .fetch_one(&mut **tx)
        .await
        .db()
}

/// Load the shop's zones + rates and quote `s`.
pub async fn quote_for(tx: &mut Tx, s: &CartSummary) -> Result<Vec<RateQuote>, Error> {
    let zones = list_zones(tx).await?;
    let rates = list_rates(tx).await?;
    Ok(quote(s, &zones, &rates))
}
