//! commercerack-inventory: locations, per-variant inventory items, levels (available/committed/incoming)
//! and an append-only adjustment ledger. All fns take a tenant tx (`commercerack_db::tenant_tx`).
//! 🤓 concurrency: levels are mutated only via `UPDATE … RETURNING` row locks inside the caller's tx;
//! oversell guard is `available - qty >= 0` unless the item allows backorder.

use std::collections::HashMap;

use commercerack_core::{Error, new_id};
use commercerack_db::{DbResultExt, Tx};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Received,
    Correction,
    OrderPlaced,
    OrderCancelled,
    Fulfilled,
    Restock,
}

impl Reason {
    fn as_str(self) -> &'static str {
        match self {
            Reason::Received => "received",
            Reason::Correction => "correction",
            Reason::OrderPlaced => "order_placed",
            Reason::OrderCancelled => "order_cancelled",
            Reason::Fulfilled => "fulfilled",
            Reason::Restock => "restock",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct Location {
    pub id: Uuid,
    pub name: String,
    pub is_default: bool,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct Level {
    pub variant_id: Uuid,
    pub inventory_item_id: Uuid,
    pub location_id: Uuid,
    pub tracked: bool,
    pub allow_backorder: bool,
    pub available: i32,
    pub committed: i32,
    pub incoming: i32,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct Adjustment {
    pub id: Uuid,
    pub location_id: Uuid,
    pub available_delta: i32,
    pub committed_delta: i32,
    pub reason: String,
    pub reference: Option<String>,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

pub async fn create_location(
    tx: &mut Tx,
    shop_id: Uuid,
    name: &str,
    is_default: bool,
) -> Result<Location, Error> {
    sqlx::query_as("INSERT INTO locations (id, shop_id, name, is_default) VALUES ($1, $2, $3, $4) RETURNING id, name, is_default, active")
        .bind(new_id())
        .bind(shop_id)
        .bind(name)
        .bind(is_default)
        .fetch_one(&mut **tx)
        .await
        .db()
}

pub async fn list_locations(tx: &mut Tx) -> Result<Vec<Location>, Error> {
    sqlx::query_as(
        "SELECT id, name, is_default, active FROM locations ORDER BY is_default DESC, name",
    )
    .fetch_all(&mut **tx)
    .await
    .db()
}

pub async fn default_location(tx: &mut Tx) -> Result<Uuid, Error> {
    sqlx::query_scalar("SELECT id FROM locations WHERE is_default")
        .fetch_optional(&mut **tx)
        .await
        .db()?
        .ok_or_else(|| Error::invalid("shop has no default location"))
}

/// Create the inventory item for a new variant, with a level at the default location.
pub async fn create_item(
    tx: &mut Tx,
    shop_id: Uuid,
    variant_id: Uuid,
    tracked: bool,
    allow_backorder: bool,
    initial: i32,
) -> Result<Uuid, Error> {
    let loc = default_location(tx).await?;
    let item: Uuid = sqlx::query_scalar(
        "INSERT INTO inventory_items (id, shop_id, variant_id, tracked, allow_backorder) VALUES ($1, $2, $3, $4, $5) RETURNING id",
    )
    .bind(new_id())
    .bind(shop_id)
    .bind(variant_id)
    .bind(tracked)
    .bind(allow_backorder)
    .fetch_one(&mut **tx)
    .await
    .db()?;
    sqlx::query("INSERT INTO inventory_levels (shop_id, inventory_item_id, location_id) VALUES ($1, $2, $3)")
        .bind(shop_id)
        .bind(item)
        .bind(loc)
        .execute(&mut **tx)
        .await
        .db()?;
    if initial != 0 {
        adjust(tx, shop_id, item, loc, initial, 0, Reason::Received, None).await?;
    }
    Ok(item)
}

/// Apply deltas to one level and append a ledger row. Rejects negative `available` unless backorder allowed
/// or the reason is a correction.
#[allow(clippy::too_many_arguments)]
pub async fn adjust(
    tx: &mut Tx,
    shop_id: Uuid,
    item: Uuid,
    location: Uuid,
    available_delta: i32,
    committed_delta: i32,
    reason: Reason,
    reference: Option<&str>,
) -> Result<Level, Error> {
    let lvl: Option<Level> = sqlx::query_as(
        "UPDATE inventory_levels l SET available = l.available + $3, committed = l.committed + $4 \
         FROM inventory_items i \
         WHERE l.inventory_item_id = $1 AND l.location_id = $2 AND i.id = l.inventory_item_id \
           AND (l.available + $3 >= 0 OR $3 >= 0 OR i.allow_backorder OR NOT i.tracked OR $5) \
         RETURNING i.variant_id, l.inventory_item_id, l.location_id, i.tracked, i.allow_backorder, l.available, l.committed, l.incoming",
    )
    .bind(item)
    .bind(location)
    .bind(available_delta)
    .bind(committed_delta)
    .bind(reason == Reason::Correction)
    .fetch_optional(&mut **tx)
    .await
    .db()?;
    let lvl = lvl.ok_or_else(|| Error::conflict("insufficient inventory"))?;
    sqlx::query(
        "INSERT INTO inventory_adjustments (id, shop_id, inventory_item_id, location_id, available_delta, committed_delta, reason, reference) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(new_id())
    .bind(shop_id)
    .bind(item)
    .bind(location)
    .bind(available_delta)
    .bind(committed_delta)
    .bind(reason.as_str())
    .bind(reference)
    .execute(&mut **tx)
    .await
    .db()?;
    Ok(lvl)
}

const LEVEL_SELECT: &str = "SELECT i.variant_id, l.inventory_item_id, l.location_id, i.tracked, i.allow_backorder, \
     l.available, l.committed, l.incoming FROM inventory_items i JOIN inventory_levels l ON l.inventory_item_id = i.id";

pub async fn levels_for_variant(tx: &mut Tx, variant_id: Uuid) -> Result<Vec<Level>, Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{LEVEL_SELECT} WHERE i.variant_id = $1 ORDER BY l.location_id"
    )))
    .bind(variant_id)
    .fetch_all(&mut **tx)
    .await
    .db()
}

/// Sellable quantity per variant (sum over locations); `None` = untracked or backorderable (unlimited).
pub async fn sellable(
    tx: &mut Tx,
    variant_ids: &[Uuid],
) -> Result<HashMap<Uuid, Option<i64>>, Error> {
    let rows: Vec<(Uuid, bool, bool, i64)> = sqlx::query_as(
        "SELECT i.variant_id, i.tracked, i.allow_backorder, coalesce(sum(l.available), 0)::bigint \
         FROM inventory_items i LEFT JOIN inventory_levels l ON l.inventory_item_id = i.id \
         WHERE i.variant_id = ANY($1) GROUP BY 1, 2, 3",
    )
    .bind(variant_ids)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    Ok(rows
        .into_iter()
        .map(|(v, tracked, backorder, n)| (v, (tracked && !backorder).then_some(n)))
        .collect())
}

/// Set `available` to an absolute count (cycle count), recording the delta as a correction.
pub async fn set_available(
    tx: &mut Tx,
    shop_id: Uuid,
    variant_id: Uuid,
    location: Uuid,
    available: i32,
) -> Result<Level, Error> {
    let (item, cur): (Uuid, i32) = sqlx::query_as(
        "SELECT l.inventory_item_id, l.available FROM inventory_levels l JOIN inventory_items i ON i.id = l.inventory_item_id \
         WHERE i.variant_id = $1 AND l.location_id = $2 FOR UPDATE OF l",
    )
    .bind(variant_id)
    .bind(location)
    .fetch_optional(&mut **tx)
    .await
    .db()?
    .ok_or(Error::NotFound)?;
    adjust(
        tx,
        shop_id,
        item,
        location,
        available - cur,
        0,
        Reason::Correction,
        None,
    )
    .await
}

pub async fn item_for_variant(tx: &mut Tx, variant_id: Uuid) -> Result<Uuid, Error> {
    sqlx::query_scalar("SELECT id FROM inventory_items WHERE variant_id = $1")
        .bind(variant_id)
        .fetch_optional(&mut **tx)
        .await
        .db()?
        .ok_or(Error::NotFound)
}

pub async fn history(tx: &mut Tx, variant_id: Uuid, limit: i64) -> Result<Vec<Adjustment>, Error> {
    sqlx::query_as(
        "SELECT a.id, a.location_id, a.available_delta, a.committed_delta, a.reason, a.reference, a.created_at \
         FROM inventory_adjustments a JOIN inventory_items i ON i.id = a.inventory_item_id \
         WHERE i.variant_id = $1 ORDER BY a.created_at DESC, a.id DESC LIMIT $2",
    )
    .bind(variant_id)
    .bind(limit)
    .fetch_all(&mut **tx)
    .await
    .db()
}

/// Order placement: move `qty` from available → committed at the default location for each variant.
/// Lines are locked in variant-id order to avoid deadlocks between concurrent checkouts.
pub async fn commit(
    tx: &mut Tx,
    shop_id: Uuid,
    lines: &[(Uuid, i32)],
    reference: &str,
) -> Result<(), Error> {
    move_stock(tx, shop_id, lines, reference, -1, 1, Reason::OrderPlaced).await
}

/// Order cancellation: committed → available.
pub async fn release(
    tx: &mut Tx,
    shop_id: Uuid,
    lines: &[(Uuid, i32)],
    reference: &str,
) -> Result<(), Error> {
    move_stock(tx, shop_id, lines, reference, 1, -1, Reason::OrderCancelled).await
}

/// Fulfillment: committed stock leaves the building.
pub async fn fulfill(
    tx: &mut Tx,
    shop_id: Uuid,
    lines: &[(Uuid, i32)],
    reference: &str,
) -> Result<(), Error> {
    move_stock(tx, shop_id, lines, reference, 0, -1, Reason::Fulfilled).await
}

async fn move_stock(
    tx: &mut Tx,
    shop_id: Uuid,
    lines: &[(Uuid, i32)],
    reference: &str,
    a: i32,
    c: i32,
    reason: Reason,
) -> Result<(), Error> {
    let loc = default_location(tx).await?;
    let mut sorted = lines.to_vec();
    sorted.sort_unstable();
    for (variant, qty) in sorted {
        let Ok(item) = item_for_variant(tx, variant).await else {
            continue; // variant has no inventory item → not stocked
        };
        adjust(
            tx,
            shop_id,
            item,
            loc,
            a * qty,
            c * qty,
            reason,
            Some(reference),
        )
        .await
        .map_err(|e| match e {
            Error::Conflict(_) => {
                Error::conflict(format!("insufficient inventory for variant {variant}"))
            }
            e => e,
        })?;
    }
    Ok(())
}
