//! Stock screens: the shop's stock list, and editing or closing a location.

use std::collections::HashMap;

use commercerack_core::Error;
use commercerack_db::{DbResultExt, Tx};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{LEVEL_SELECT, Level, Location};

#[derive(Debug, Clone, Default, Deserialize, utoipa::IntoParams)]
pub struct StockQuery {
    /// 1 to 250, default 50.
    pub limit: Option<i64>,
    /// `next` of the previous page.
    pub after: Option<Uuid>,
    /// Part of a product title, variant title or SKU.
    pub q: Option<String>,
    pub product_id: Option<Uuid>,
    /// Count only this location.
    pub location_id: Option<Uuid>,
    /// Low stock: only tracked variants with at most this many available.
    pub max_available: Option<i32>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct StockRow {
    pub variant_id: Uuid,
    pub product_id: Uuid,
    pub product_title: String,
    pub variant_title: String,
    pub sku: Option<String>,
    pub thumbnail_url: Option<String>,
    pub tracked: bool,
    pub allow_backorder: bool,
    /// Sum over the active locations, or the one asked for.
    pub available: i64,
    /// One per location that has ever held it.
    pub levels: Vec<Level>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct StockPage {
    pub items: Vec<StockRow>,
    /// Pass as `after` for the next page; `null` at the end.
    pub next: Option<Uuid>,
}

#[derive(sqlx::FromRow)]
struct Row {
    variant_id: Uuid,
    product_id: Uuid,
    product_title: String,
    variant_title: String,
    sku: Option<String>,
    thumbnail_url: Option<String>,
    tracked: bool,
    allow_backorder: bool,
    available: i64,
}

/// Every variant with its stock, by product title, then variant position.
pub async fn stock(tx: &mut Tx, q: &StockQuery) -> Result<StockPage, Error> {
    let limit = q.limit.unwrap_or(50).clamp(1, 250);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT v.id AS variant_id, p.id AS product_id, p.title AS product_title, v.title AS variant_title, v.sku, \
           (SELECT m.thumb_url FROM product_media m WHERE m.product_id = p.id ORDER BY m.position LIMIT 1) AS thumbnail_url, \
           i.tracked, i.allow_backorder, s.available \
         FROM variants v JOIN products p ON p.id = v.product_id JOIN inventory_items i ON i.variant_id = v.id \
         CROSS JOIN LATERAL (SELECT coalesce(sum(l.available), 0)::bigint AS available FROM inventory_levels l \
              JOIN locations loc ON loc.id = l.location_id \
              WHERE l.inventory_item_id = i.id AND CASE WHEN $4::uuid IS NULL THEN loc.active ELSE loc.id = $4 END) s \
         WHERE ($1::uuid IS NULL OR (p.title, p.id, v.position, v.id) > \
                (SELECT cp.title, cp.id, cv.position, cv.id FROM variants cv JOIN products cp ON cp.id = cv.product_id WHERE cv.id = $1)) \
           AND ($2::text IS NULL OR strpos(lower(p.title), lower($2)) > 0 OR strpos(lower(v.title), lower($2)) > 0 \
                OR strpos(lower(v.sku), lower($2)) > 0) \
           AND ($3::uuid IS NULL OR p.id = $3) \
           AND ($5::int IS NULL OR (i.tracked AND s.available <= $5)) \
         ORDER BY p.title, p.id, v.position, v.id LIMIT $6",
    )
    .bind(q.after)
    .bind(q.q.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    .bind(q.product_id)
    .bind(q.location_id)
    .bind(q.max_available)
    .bind(limit + 1)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    let page = usize::try_from(limit).unwrap_or(usize::MAX);
    let next = (rows.len() > page).then(|| rows[page - 1].variant_id);
    let ids: Vec<Uuid> = rows.iter().take(page).map(|r| r.variant_id).collect();
    let levels: Vec<Level> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{LEVEL_SELECT} JOIN locations loc ON loc.id = l.location_id WHERE i.variant_id = ANY($1) \
         ORDER BY loc.is_default DESC, loc.name"
    )))
    .bind(&ids)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    let mut by_variant: HashMap<Uuid, Vec<Level>> = HashMap::new();
    for l in levels {
        by_variant.entry(l.variant_id).or_default().push(l);
    }
    let items = rows
        .into_iter()
        .take(page)
        .map(|r| StockRow {
            levels: by_variant.remove(&r.variant_id).unwrap_or_default(),
            variant_id: r.variant_id,
            product_id: r.product_id,
            product_title: r.product_title,
            variant_title: r.variant_title,
            sku: r.sku,
            thumbnail_url: r.thumbnail_url,
            tracked: r.tracked,
            allow_backorder: r.allow_backorder,
            available: r.available,
        })
        .collect();
    Ok(StockPage { items, next })
}

#[derive(Debug, Clone, Default, Deserialize, utoipa::ToSchema)]
pub struct LocationPatch {
    pub name: Option<String>,
    /// `true` makes it the default; the previous default stops being it. `false` is refused.
    pub is_default: Option<bool>,
    /// `false` closes the location: its stock stays counted but is no longer for sale.
    pub active: Option<bool>,
}

/// Rename, close, reopen, or make default. The default location is always open.
pub async fn update_location(tx: &mut Tx, id: Uuid, p: &LocationPatch) -> Result<Location, Error> {
    let cur = lock(tx, id).await?;
    let name = p.name.as_deref().map(str::trim);
    if name == Some("") {
        return Err(Error::invalid("a location needs a name"));
    }
    if p.is_default == Some(false) && cur.is_default {
        return Err(Error::invalid("make another location the default instead"));
    }
    let is_default = cur.is_default || p.is_default == Some(true);
    if is_default && !p.active.unwrap_or(cur.active) {
        return Err(Error::conflict("the default location cannot be closed"));
    }
    if is_default && !cur.is_default {
        sqlx::query("UPDATE locations SET is_default = false WHERE is_default")
            .execute(&mut **tx)
            .await
            .db()?;
    }
    sqlx::query_as(
        "UPDATE locations SET name = coalesce($2, name), is_default = $3, active = coalesce($4, active) \
         WHERE id = $1 RETURNING id, name, is_default, active",
    )
    .bind(id)
    .bind(name)
    .bind(is_default)
    .bind(p.active)
    .fetch_one(&mut **tx)
    .await
    .db()
}

/// Delete an empty location. The default, or one that still holds or owes stock, → `Conflict`.
pub async fn delete_location(tx: &mut Tx, id: Uuid) -> Result<(), Error> {
    if lock(tx, id).await?.is_default {
        return Err(Error::conflict("the default location cannot be deleted"));
    }
    let used: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM inventory_levels WHERE location_id = $1 AND (available, committed, incoming) <> (0, 0, 0))",
    )
    .bind(id)
    .fetch_one(&mut **tx)
    .await
    .db()?;
    if used {
        return Err(Error::conflict(
            "the location still has stock; move it or set it to zero, or close the location",
        ));
    }
    sqlx::query("DELETE FROM locations WHERE id = $1")
        .bind(id)
        .execute(&mut **tx)
        .await
        .db()?;
    Ok(())
}

/// Locks the shop's locations (few rows), so two edits cannot leave the shop without a default.
async fn lock(tx: &mut Tx, id: Uuid) -> Result<Location, Error> {
    let all: Vec<Location> =
        sqlx::query_as("SELECT id, name, is_default, active FROM locations ORDER BY id FOR UPDATE")
            .fetch_all(&mut **tx)
            .await
            .db()?;
    all.into_iter().find(|l| l.id == id).ok_or(Error::NotFound)
}

/// Change whether a variant's stock is counted, and whether it sells beyond it.
pub async fn set_tracking(
    tx: &mut Tx,
    variant_id: Uuid,
    tracked: Option<bool>,
    allow_backorder: Option<bool>,
) -> Result<(), Error> {
    sqlx::query(
        "UPDATE inventory_items SET tracked = coalesce($2, tracked), allow_backorder = coalesce($3, allow_backorder) \
         WHERE variant_id = $1",
    )
    .bind(variant_id)
    .bind(tracked)
    .bind(allow_backorder)
    .execute(&mut **tx)
    .await
    .db()?;
    Ok(())
}
