//! commercerack-inventory: locations, per-variant inventory items, levels (available/committed/incoming)
//! and an append-only adjustment ledger. All fns take a tenant tx (`commercerack_db::tenant_tx`).
//! 🤓 concurrency: levels are mutated only via `UPDATE … RETURNING` row locks inside the caller's tx;
//! oversell guard is `available - qty >= 0` unless the item allows backorder.
//! Multi-location: sellable = sum over active locations; an order draws from the default location
//! first, then others ([`alloc::allocate`]); cancel / fulfill give back where the order's ledger rows
//! put it ([`alloc::take_back`]).

pub mod alloc;
pub mod desk;

pub use desk::{
    LocationPatch, StockPage, StockQuery, StockRow, delete_location, set_tracking, stock,
    update_location,
};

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
    /// Order id, or what the person wrote.
    pub reference: Option<String>,
    /// Staff member or API key; `null` = checkout or a background job.
    pub actor: Option<String>,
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

/// Sellable quantity per variant (sum over active locations); `None` = untracked or backorderable (unlimited).
pub async fn sellable(
    tx: &mut Tx,
    variant_ids: &[Uuid],
) -> Result<HashMap<Uuid, Option<i64>>, Error> {
    let rows: Vec<(Uuid, bool, bool, i64)> = sqlx::query_as(
        "SELECT i.variant_id, i.tracked, i.allow_backorder, coalesce(sum(l.available), 0)::bigint \
         FROM inventory_items i \
         LEFT JOIN (inventory_levels l JOIN locations loc ON loc.id = l.location_id AND loc.active) \
           ON l.inventory_item_id = i.id \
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

/// Set `available` to an absolute count (cycle count), recording the delta as a correction with `note`. The level
/// is created on first use at any location of the shop; unknown variant or location → `NotFound`.
pub async fn set_available(
    tx: &mut Tx,
    shop_id: Uuid,
    variant_id: Uuid,
    location: Uuid,
    available: i32,
    note: Option<&str>,
) -> Result<Level, Error> {
    let item = item_for_variant(tx, variant_id).await?;
    ensure_level(tx, shop_id, item, location).await?;
    let cur: i32 = sqlx::query_scalar(
        "SELECT available FROM inventory_levels WHERE inventory_item_id = $1 AND location_id = $2 FOR UPDATE",
    )
    .bind(item)
    .bind(location)
    .fetch_one(&mut **tx)
    .await
    .db()?;
    adjust(
        tx,
        shop_id,
        item,
        location,
        available
            .checked_sub(cur)
            .ok_or_else(|| Error::invalid("available out of range"))?,
        0,
        Reason::Correction,
        note,
    )
    .await
}

/// Make sure `item` has a level at `location` (stock can be kept at any of the shop's locations).
/// Unknown location (or another shop's: RLS + composite FK) → `NotFound`.
pub async fn ensure_level(
    tx: &mut Tx,
    shop_id: Uuid,
    item: Uuid,
    location: Uuid,
) -> Result<(), Error> {
    let known: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM locations WHERE id = $1)")
        .bind(location)
        .fetch_one(&mut **tx)
        .await
        .db()?;
    if !known {
        return Err(Error::NotFound);
    }
    sqlx::query(
        "INSERT INTO inventory_levels (shop_id, inventory_item_id, location_id) VALUES ($1, $2, $3) \
         ON CONFLICT (inventory_item_id, location_id) DO NOTHING",
    )
    .bind(shop_id)
    .bind(item)
    .bind(location)
    .execute(&mut **tx)
    .await
    .db()?;
    Ok(())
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
        "SELECT a.id, a.location_id, a.available_delta, a.committed_delta, a.reason, a.reference, a.actor, a.created_at \
         FROM inventory_adjustments a JOIN inventory_items i ON i.id = a.inventory_item_id \
         WHERE i.variant_id = $1 ORDER BY a.created_at DESC, a.id DESC LIMIT $2",
    )
    .bind(variant_id)
    .bind(limit)
    .fetch_all(&mut **tx)
    .await
    .db()
}

/// Order placement: move `qty` from available → committed, drawing from the default location first and
/// then the other active locations ([`alloc::allocate`]); one ledger row per location used.
/// Lines are locked in variant-id order to avoid deadlocks between concurrent checkouts.
pub async fn commit(
    tx: &mut Tx,
    shop_id: Uuid,
    lines: &[(Uuid, i32)],
    reference: &str,
) -> Result<(), Error> {
    for (variant, item, qty) in stocked(tx, lines).await? {
        let parts = allocation(tx, item, qty).await?.ok_or_else(|| {
            Error::conflict(format!("insufficient inventory for variant {variant}"))
        })?;
        for (loc, n) in parts {
            adjust(
                tx,
                shop_id,
                item,
                loc,
                -n,
                n,
                Reason::OrderPlaced,
                Some(reference),
            )
            .await
            .map_err(|e| insufficient(e, variant))?;
        }
    }
    Ok(())
}

/// Order cancellation: committed → available, at the locations the order drew from.
pub async fn release(
    tx: &mut Tx,
    shop_id: Uuid,
    lines: &[(Uuid, i32)],
    reference: &str,
) -> Result<(), Error> {
    give_back(tx, shop_id, lines, reference, 1, Reason::OrderCancelled).await
}

/// Fulfillment: committed stock leaves the building, from the locations the order drew from.
pub async fn fulfill(
    tx: &mut Tx,
    shop_id: Uuid,
    lines: &[(Uuid, i32)],
    reference: &str,
) -> Result<(), Error> {
    give_back(tx, shop_id, lines, reference, 0, Reason::Fulfilled).await
}

/// Returned goods: back to available at the default location.
pub async fn restock(
    tx: &mut Tx,
    shop_id: Uuid,
    lines: &[(Uuid, i32)],
    reference: &str,
) -> Result<(), Error> {
    let stocked = stocked(tx, lines).await?;
    if stocked.is_empty() {
        return Ok(());
    }
    let loc = default_location(tx).await?;
    for (_, item, qty) in stocked {
        ensure_level(tx, shop_id, item, loc).await?;
        adjust(
            tx,
            shop_id,
            item,
            loc,
            qty,
            0,
            Reason::Restock,
            Some(reference),
        )
        .await?;
    }
    Ok(())
}

/// `(variant, item, qty)` for lines whose variant has an inventory item, sorted by variant id.
async fn stocked(tx: &mut Tx, lines: &[(Uuid, i32)]) -> Result<Vec<(Uuid, Uuid, i32)>, Error> {
    let mut sorted = lines.to_vec();
    sorted.sort_unstable();
    let mut out = Vec::with_capacity(sorted.len());
    for (variant, qty) in sorted {
        match item_for_variant(tx, variant).await {
            Ok(item) => out.push((variant, item, qty)),
            Err(Error::NotFound) => {} // variant has no inventory item → not stocked
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}

/// Lock the item's levels at active locations (default first, then most stock) and split `qty`.
async fn allocation(tx: &mut Tx, item: Uuid, qty: i32) -> Result<Option<Vec<(Uuid, i32)>>, Error> {
    let oversell: bool = sqlx::query_scalar(
        "SELECT allow_backorder OR NOT tracked FROM inventory_items WHERE id = $1",
    )
    .bind(item)
    .fetch_one(&mut **tx)
    .await
    .db()?;
    let levels: Vec<(Uuid, i32)> = sqlx::query_as(
        "SELECT l.location_id, l.available FROM inventory_levels l \
         JOIN locations loc ON loc.id = l.location_id AND loc.active \
         WHERE l.inventory_item_id = $1 \
         ORDER BY loc.is_default DESC, l.available DESC, l.location_id FOR UPDATE OF l",
    )
    .bind(item)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    Ok(alloc::allocate(&levels, qty, oversell))
}

/// Move what `reference` still holds committed back: `a` = +1 to available (cancel) or 0 (shipped).
/// Orders placed before this change have their ledger rows at the default location, so they are
/// covered the same way.
async fn give_back(
    tx: &mut Tx,
    shop_id: Uuid,
    lines: &[(Uuid, i32)],
    reference: &str,
    a: i32,
    reason: Reason,
) -> Result<(), Error> {
    for (variant, item, qty) in stocked(tx, lines).await? {
        let held: Vec<(Uuid, i32)> = sqlx::query_as(
            "SELECT a.location_id, sum(a.committed_delta)::int FROM inventory_adjustments a \
             LEFT JOIN locations loc ON loc.id = a.location_id \
             WHERE a.inventory_item_id = $1 AND a.reference = $2 \
             GROUP BY a.location_id, loc.is_default HAVING sum(a.committed_delta) > 0 \
             ORDER BY loc.is_default DESC NULLS LAST, a.location_id",
        )
        .bind(item)
        .bind(reference)
        .fetch_all(&mut **tx)
        .await
        .db()?;
        // Only what this reference committed comes back: every checkout writes per-location ledger
        // rows, so a remainder means the stock was never committed here (e.g. the item was created
        // after the order) and must not touch other orders' committed counts.
        let (parts, _never_committed) = alloc::take_back(&held, qty);
        for (loc, n) in parts {
            adjust(tx, shop_id, item, loc, a * n, -n, reason, Some(reference))
                .await
                .map_err(|e| insufficient(e, variant))?;
        }
    }
    Ok(())
}

fn insufficient(e: Error, variant: Uuid) -> Error {
    match e {
        Error::Conflict(_) => {
            Error::conflict(format!("insufficient inventory for variant {variant}"))
        }
        e => e,
    }
}
