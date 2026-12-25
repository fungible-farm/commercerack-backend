//! Catalog screens of the admin: product list with filters, the option/variant grid, duplicate, bulk
//! edit, image order, and collections. Tenant tx required.

use std::collections::{HashMap, HashSet};

use commercerack_core::{Currency, Error};
use commercerack_db::{DbResultExt, Tx};
use commercerack_inventory as inventory;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;
use validator::Validate;

use crate::repo::{self, COLL_COLS, PRODUCT_COLS, ProductRow, escape_like, invalid};
use crate::variants::{self, handle_for};
use crate::{Collection, Media, OptionInput, Product, ProductInput, ProductStatus, VariantInput};

// ------------------------------------------------------------------ list

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProductSort {
    #[default]
    Newest,
    Oldest,
    Title,
}

#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct StaffProductQuery {
    /// 1 to 250, default 50.
    pub limit: Option<i64>,
    /// `next` of the previous page (same filters and sort).
    pub after: Option<Uuid>,
    /// Words of the title, tags or description, or part of a title or SKU.
    pub q: Option<String>,
    pub status: Option<ProductStatus>,
    pub vendor: Option<String>,
    pub product_type: Option<String>,
    pub tag: Option<String>,
    #[param(inline)]
    pub sort: Option<ProductSort>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ProductList {
    pub items: Vec<Product>,
    /// Pass as `after` for the next page; `null` at the end.
    pub next: Option<Uuid>,
    /// Products that match, on all pages.
    pub total: i64,
}

const MATCHES: &str = "($1::text IS NULL OR p.search @@ websearch_to_tsquery('english', $1) OR p.title ILIKE $2 \
        OR EXISTS (SELECT 1 FROM variants v WHERE v.product_id = p.id AND v.sku ILIKE $2)) \
     AND ($3::text IS NULL OR p.status = $3) AND ($4::text IS NULL OR p.vendor = $4) \
     AND ($5::text IS NULL OR p.product_type = $5) AND ($6::text IS NULL OR $6 = ANY(p.tags))";

pub async fn list(
    tx: &mut Tx,
    currency: Currency,
    q: &StaffProductQuery,
) -> Result<ProductList, Error> {
    let limit = q.limit.unwrap_or(50).clamp(1, 250);
    let text = q.q.as_deref().map(str::trim).filter(|t| !t.is_empty());
    let like = text.map(|t| format!("%{}%", escape_like(t)));
    let (cursor, order) = match q.sort.unwrap_or_default() {
        ProductSort::Newest => ("p.id < $7", "p.id DESC"),
        ProductSort::Oldest => ("p.id > $7", "p.id"),
        ProductSort::Title => (
            "(p.title, p.id) > (SELECT c.title, c.id FROM products c WHERE c.id = $7)",
            "p.title, p.id",
        ),
    };
    let rows: Vec<ProductRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {PRODUCT_COLS} FROM products p WHERE {MATCHES} AND ($7::uuid IS NULL OR {cursor}) ORDER BY {order} LIMIT $8"
    )))
    .bind(text)
    .bind(&like)
    .bind(q.status.map(ProductStatus::as_str))
    .bind(&q.vendor)
    .bind(&q.product_type)
    .bind(&q.tag)
    .bind(q.after)
    .bind(limit + 1)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    let total: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT count(*) FROM products p WHERE {MATCHES}"
    )))
    .bind(text)
    .bind(&like)
    .bind(q.status.map(ProductStatus::as_str))
    .bind(&q.vendor)
    .bind(&q.product_type)
    .bind(&q.tag)
    .fetch_one(&mut **tx)
    .await
    .db()?;
    let page = usize::try_from(limit).unwrap_or(usize::MAX);
    let more = rows.len() > page;
    let items = repo::hydrate(tx, currency, rows.into_iter().take(page).collect()).await?;
    let next = items.last().filter(|_| more).map(|p| p.id);
    Ok(ProductList { items, next, total })
}

/// What the shop's products use, for filters and suggestions.
#[derive(Debug, Clone, Serialize, sqlx::FromRow, ToSchema)]
pub struct ProductFacets {
    pub vendors: Vec<String>,
    pub product_types: Vec<String>,
    pub tags: Vec<String>,
}

pub async fn facets(tx: &mut Tx) -> Result<ProductFacets, Error> {
    sqlx::query_as(
        "SELECT ARRAY(SELECT DISTINCT vendor FROM products WHERE vendor <> '' ORDER BY 1) AS vendors, \
           ARRAY(SELECT DISTINCT product_type FROM products WHERE product_type <> '' ORDER BY 1) AS product_types, \
           ARRAY(SELECT DISTINCT unnest(tags) FROM products ORDER BY 1) AS tags",
    )
    .fetch_one(&mut **tx)
    .await
    .db()
}

// ------------------------------------------------------------------ options and variants

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Validate, ToSchema)]
pub struct GridVariant {
    /// The variant this row changes; without it the row is a new variant.
    pub id: Option<Uuid>,
    /// `inventory_quantity` counts for new variants only: change stock with an adjustment.
    #[serde(flatten)]
    #[validate(nested)]
    pub fields: VariantInput,
}

/// A product's options and all its variants, in display order.
#[derive(Debug, Clone, Deserialize, Validate, ToSchema)]
pub struct Grid {
    #[validate(length(max = 3), nested)]
    pub options: Vec<OptionInput>,
    #[validate(length(min = 1, max = 100), nested)]
    pub variants: Vec<GridVariant>,
}

/// Replace options and variants in one step. Variants not named are deleted, with their stock.
pub async fn set_grid(
    tx: &mut Tx,
    shop_id: Uuid,
    currency: Currency,
    product_id: Uuid,
    g: Grid,
) -> Result<Product, Error> {
    g.validate().map_err(|e| invalid(&e))?;
    let fields: Vec<VariantInput> = g.variants.iter().map(|v| v.fields.clone()).collect();
    variants::validate(&g.options, &fields)?;
    lock_product(tx, product_id).await?;
    let current: HashSet<Uuid> =
        sqlx::query_scalar("SELECT id FROM variants WHERE product_id = $1")
            .bind(product_id)
            .fetch_all(&mut **tx)
            .await
            .db()?
            .into_iter()
            .collect();
    let mut kept = HashSet::new();
    for id in g.variants.iter().filter_map(|v| v.id) {
        if !current.contains(&id) {
            return Err(Error::conflict(
                "a variant was deleted meanwhile; load the product again",
            ));
        }
        if !kept.insert(id) {
            return Err(Error::invalid("a variant is named twice"));
        }
    }
    sqlx::query("DELETE FROM variants WHERE product_id = $1 AND id <> ALL($2)")
        .bind(product_id)
        .bind(kept.iter().copied().collect::<Vec<_>>())
        .execute(&mut **tx)
        .await
        .db()?;
    // SKUs may move between variants: free them all first
    sqlx::query("UPDATE variants SET sku = NULL WHERE product_id = $1")
        .bind(product_id)
        .execute(&mut **tx)
        .await
        .db()?;
    sqlx::query("DELETE FROM product_options WHERE product_id = $1")
        .bind(product_id)
        .execute(&mut **tx)
        .await
        .db()?;
    let value_ids = repo::insert_options(tx, shop_id, product_id, &g.options).await?;
    for (pos, v) in (0i32..).zip(&g.variants) {
        let values = repo::pick_values(&value_ids, &v.fields.options);
        let Some(id) = v.id else {
            repo::insert_variant(tx, shop_id, product_id, pos, &v.fields, &values).await?;
            continue;
        };
        let f = &v.fields;
        sqlx::query(
            "UPDATE variants SET title = $2, sku = $3, barcode = $4, price_minor = $5, compare_at_minor = $6, weight_g = $7, position = $8 \
             WHERE id = $1",
        )
        .bind(id)
        .bind(f.title.clone().unwrap_or_else(|| variants::title(&f.options)))
        .bind(&f.sku)
        .bind(&f.barcode)
        .bind(f.price_minor)
        .bind(f.compare_at_minor)
        .bind(f.weight_g)
        .bind(pos)
        .execute(&mut **tx)
        .await
        .db()?;
        repo::link_values(tx, shop_id, id, &values).await?;
        inventory::set_tracking(tx, id, Some(f.track_inventory), Some(f.allow_backorder)).await?;
    }
    repo::get_product(tx, currency, product_id).await
}

async fn lock_product(tx: &mut Tx, id: Uuid) -> Result<(), Error> {
    sqlx::query("SELECT 1 FROM products WHERE id = $1 FOR UPDATE")
        .bind(id)
        .fetch_optional(&mut **tx)
        .await
        .db()?
        .ok_or(Error::NotFound)?;
    Ok(())
}

// ------------------------------------------------------------------ duplicate

/// `(tracked, allow_backorder)` of every variant of these products.
pub async fn tracking(
    tx: &mut Tx,
    products: &[Uuid],
) -> Result<HashMap<Uuid, (bool, bool)>, Error> {
    let rows: Vec<(Uuid, bool, bool)> = sqlx::query_as(
        "SELECT i.variant_id, i.tracked, i.allow_backorder FROM inventory_items i JOIN variants v ON v.id = i.variant_id WHERE v.product_id = ANY($1)",
    )
    .bind(products)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    Ok(rows.into_iter().map(|(v, t, b)| (v, (t, b))).collect())
}

/// A copy of a product as input for [`repo::create_product`]: a draft with a free handle, no SKUs or
/// barcodes (they name one article) and no stock.
pub async fn copy_of(tx: &mut Tx, currency: Currency, id: Uuid) -> Result<ProductInput, Error> {
    let p = repo::get_product(tx, currency, id).await?;
    let tracking = tracking(tx, &[id]).await?;
    let title: String = p.title.chars().take(248).collect();
    let short: String = p.handle.chars().take(240).collect();
    let base = format!("{short}-copy");
    let taken: HashSet<String> = sqlx::query_scalar(
        "SELECT handle::text FROM products WHERE handle::text = $1 OR starts_with(handle::text, $1 || '-')",
    )
    .bind(&base)
    .fetch_all(&mut **tx)
    .await
    .db()?
    .into_iter()
    .collect();
    let handle = std::iter::once(base.clone())
        .chain((2..=taken.len() + 1).map(|n| format!("{base}-{n}")))
        .find(|h| !taken.contains(h));
    Ok(ProductInput {
        handle,
        title: format!("{title} (copy)"),
        description: p.description,
        status: ProductStatus::Draft,
        vendor: p.vendor,
        product_type: p.product_type,
        tags: p.tags,
        seo_title: p.seo_title,
        seo_description: p.seo_description,
        options: p
            .options
            .into_iter()
            .map(|o| OptionInput {
                name: o.name,
                values: o.values,
            })
            .collect(),
        variants: p
            .variants
            .into_iter()
            .map(|v| {
                let (track_inventory, allow_backorder) =
                    tracking.get(&v.id).copied().unwrap_or((true, false));
                VariantInput {
                    title: Some(v.title),
                    sku: None,
                    barcode: None,
                    price_minor: v.price.amount_minor,
                    compare_at_minor: v.compare_at_price.map(|m| m.amount_minor),
                    weight_g: v.weight_g,
                    options: v.options,
                    inventory_quantity: 0,
                    track_inventory,
                    allow_backorder,
                }
            })
            .collect(),
    })
}

// ------------------------------------------------------------------ bulk edit

/// One price of a bulk change, as the person saw it.
#[derive(Debug, Clone, Serialize, Deserialize, Validate, ToSchema)]
pub struct PriceEdit {
    pub variant_id: Uuid,
    /// The price the preview started from; the whole edit is refused (409) if it has changed since.
    pub from_minor: i64,
    #[validate(range(min = 0))]
    pub to_minor: i64,
}

#[derive(Debug, Clone, Deserialize, Validate, ToSchema)]
pub struct BulkEdit {
    #[validate(length(min = 1, max = 250))]
    pub product_ids: Vec<Uuid>,
    pub status: Option<ProductStatus>,
    #[serde(default)]
    #[validate(length(max = 50))]
    pub add_tags: Vec<String>,
    #[serde(default)]
    pub remove_tags: Vec<String>,
    /// Variants of `product_ids`.
    #[serde(default)]
    #[validate(length(max = 5000), nested)]
    pub prices: Vec<PriceEdit>,
}

/// Change many products, all or nothing. Prices are compare-and-set, so sending the same edit twice
/// (a double press) changes them once.
pub async fn bulk_edit(tx: &mut Tx, e: BulkEdit) -> Result<(), Error> {
    e.validate().map_err(|e| invalid(&e))?;
    let ids: HashSet<Uuid> = e.product_ids.iter().copied().collect();
    let ids: Vec<Uuid> = ids.into_iter().collect();
    let clean = |tags: &[String]| -> Vec<String> {
        tags.iter()
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty())
            .collect()
    };
    let n = sqlx::query(
        "UPDATE products SET status = coalesce($2, status), \
           tags = CASE WHEN $3::text[] = '{}' AND $4::text[] = '{}' THEN tags ELSE \
             ARRAY(SELECT t FROM unnest(tags || $3::text[]) WITH ORDINALITY AS u(t, ord) \
                   WHERE t <> ALL($4::text[]) GROUP BY t ORDER BY min(ord)) END \
         WHERE id = ANY($1)",
    )
    .bind(&ids)
    .bind(e.status.map(ProductStatus::as_str))
    .bind(clean(&e.add_tags))
    .bind(clean(&e.remove_tags))
    .execute(&mut **tx)
    .await
    .db()?
    .rows_affected();
    if n != ids.len() as u64 {
        return Err(Error::conflict(
            "a product was deleted meanwhile; load the list again",
        ));
    }
    let n = sqlx::query(
        "UPDATE variants v SET price_minor = e.new FROM unnest($2::uuid[], $3::bigint[], $4::bigint[]) AS e(id, old, new) \
         WHERE v.id = e.id AND v.price_minor = e.old AND v.product_id = ANY($1)",
    )
    .bind(&ids)
    .bind(e.prices.iter().map(|p| p.variant_id).collect::<Vec<_>>())
    .bind(e.prices.iter().map(|p| p.from_minor).collect::<Vec<_>>())
    .bind(e.prices.iter().map(|p| p.to_minor).collect::<Vec<_>>())
    .execute(&mut **tx)
    .await
    .db()?
    .rows_affected();
    if n != e.prices.len() as u64 {
        return Err(Error::conflict(
            "prices changed since the preview; nothing was changed",
        ));
    }
    Ok(())
}

// ------------------------------------------------------------------ images

#[derive(Debug, Clone, Serialize, Deserialize, Validate, ToSchema)]
pub struct MediaEdit {
    pub id: Uuid,
    #[serde(default)]
    #[validate(length(max = 512))]
    pub alt: String,
}

/// All images of a product in display order; the first is its main image.
#[derive(Debug, Clone, Deserialize, Validate, ToSchema)]
pub struct MediaOrder {
    #[validate(nested)]
    pub media: Vec<MediaEdit>,
}

/// Set order and alt texts. Images added or deleted meanwhile → `Conflict`.
pub async fn arrange_media(
    tx: &mut Tx,
    currency: Currency,
    product_id: Uuid,
    o: MediaOrder,
) -> Result<Vec<Media>, Error> {
    o.validate().map_err(|e| invalid(&e))?;
    lock_product(tx, product_id).await?;
    let mut have: Vec<Uuid> =
        sqlx::query_scalar("SELECT id FROM product_media WHERE product_id = $1")
            .bind(product_id)
            .fetch_all(&mut **tx)
            .await
            .db()?;
    let mut want: Vec<Uuid> = o.media.iter().map(|m| m.id).collect();
    have.sort_unstable();
    want.sort_unstable();
    if have != want {
        return Err(Error::conflict(
            "the images changed meanwhile; load the product again",
        ));
    }
    sqlx::query(
        "UPDATE product_media m SET position = o.ord - 1, alt = o.alt \
         FROM unnest($2::uuid[], $3::text[]) WITH ORDINALITY AS o(id, alt, ord) WHERE m.product_id = $1 AND m.id = o.id",
    )
    .bind(product_id)
    .bind(o.media.iter().map(|m| m.id).collect::<Vec<_>>())
    .bind(o.media.iter().map(|m| m.alt.clone()).collect::<Vec<_>>())
    .execute(&mut **tx)
    .await
    .db()?;
    Ok(repo::get_product(tx, currency, product_id).await?.media)
}

// ------------------------------------------------------------------ collections

#[derive(Debug, Clone, Serialize, ToSchema, sqlx::FromRow)]
pub struct StaffCollection {
    #[serde(flatten)]
    #[sqlx(flatten)]
    pub collection: Collection,
    pub product_count: i64,
}

#[derive(Debug, Clone, Default, Deserialize, Validate, ToSchema)]
pub struct CollectionPatch {
    #[validate(length(min = 1, max = 255))]
    pub handle: Option<String>,
    #[validate(length(min = 1, max = 255))]
    pub title: Option<String>,
    pub description: Option<String>,
    pub published: Option<bool>,
}

/// A product as listed inside a collection.
#[derive(Debug, Clone, Serialize, ToSchema, sqlx::FromRow)]
pub struct CollectionProduct {
    pub id: Uuid,
    pub title: String,
    pub handle: String,
    /// `draft`, `active` or `archived`; only active ones show in the store.
    pub status: String,
    pub thumbnail_url: Option<String>,
}

fn count_cols() -> String {
    format!(
        "{COLL_COLS}, (SELECT count(*) FROM collection_products cp WHERE cp.collection_id = collections.id) AS product_count"
    )
}

pub async fn collections(tx: &mut Tx) -> Result<Vec<StaffCollection>, Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM collections ORDER BY title, id",
        count_cols()
    )))
    .fetch_all(&mut **tx)
    .await
    .db()
}

pub async fn collection(tx: &mut Tx, id: Uuid) -> Result<StaffCollection, Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM collections WHERE id = $1",
        count_cols()
    )))
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .db()?
    .ok_or(Error::NotFound)
}

pub async fn update_collection(
    tx: &mut Tx,
    id: Uuid,
    p: CollectionPatch,
) -> Result<StaffCollection, Error> {
    p.validate().map_err(|e| invalid(&e))?;
    let handle = p
        .handle
        .as_deref()
        .map(|h| handle_for(Some(h), h))
        .transpose()?;
    sqlx::query(
        "UPDATE collections SET handle = coalesce($2, handle), title = coalesce($3, title), \
           description = coalesce($4, description), published = coalesce($5, published) WHERE id = $1",
    )
    .bind(id)
    .bind(handle)
    .bind(p.title)
    .bind(p.description)
    .bind(p.published)
    .execute(&mut **tx)
    .await
    .db()?;
    collection(tx, id).await
}

/// Products stay; only the grouping goes.
pub async fn delete_collection(tx: &mut Tx, id: Uuid) -> Result<(), Error> {
    let n = sqlx::query("DELETE FROM collections WHERE id = $1")
        .bind(id)
        .execute(&mut **tx)
        .await
        .db()?
        .rows_affected();
    if n == 0 { Err(Error::NotFound) } else { Ok(()) }
}

/// Every product of a collection, whatever its status, in display order.
pub async fn collection_products(tx: &mut Tx, id: Uuid) -> Result<Vec<CollectionProduct>, Error> {
    collection(tx, id).await?;
    sqlx::query_as(
        "SELECT p.id, p.title, p.handle::text AS handle, p.status, \
           (SELECT m.thumb_url FROM product_media m WHERE m.product_id = p.id ORDER BY m.position LIMIT 1) AS thumbnail_url \
         FROM collection_products cp JOIN products p ON p.id = cp.product_id \
         WHERE cp.collection_id = $1 ORDER BY cp.position, p.id",
    )
    .bind(id)
    .fetch_all(&mut **tx)
    .await
    .db()
}
