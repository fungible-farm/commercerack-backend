//! SQL for the catalog. Every fn runs inside a tenant tx; RLS + explicit shop_id double-scope writes.

use std::collections::HashMap;

use commercerack_core::{Currency, Error, Money, new_id};
use commercerack_db::{DbResultExt, Tx};
use commercerack_inventory as inventory;
use uuid::Uuid;
use validator::Validate;

use crate::variants::{self, handle_for};
use crate::{
    Collection, CollectionInput, Media, NewMedia, OptionInput, Page, Product, ProductInput,
    ProductOption, ProductPatch, ProductQuery, ProductStatus, Variant, VariantInput, VariantPatch,
};

#[derive(sqlx::FromRow)]
pub(crate) struct ProductRow {
    id: Uuid,
    handle: String,
    title: String,
    description: String,
    status: String,
    vendor: String,
    product_type: String,
    tags: Vec<String>,
    seo_title: String,
    seo_description: String,
    created_at: chrono::DateTime<chrono::Utc>,
    updated_at: chrono::DateTime<chrono::Utc>,
}

#[derive(sqlx::FromRow)]
struct VariantRow {
    id: Uuid,
    product_id: Uuid,
    title: String,
    sku: Option<String>,
    barcode: Option<String>,
    price_minor: i64,
    compare_at_minor: Option<i64>,
    weight_g: i32,
    position: i32,
    options: Vec<String>,
}

pub(crate) const PRODUCT_COLS: &str = "p.id, p.handle::text AS handle, p.title, p.description, p.status, p.vendor, p.product_type, p.tags, p.seo_title, p.seo_description, p.created_at, p.updated_at";

pub(crate) fn invalid(e: &validator::ValidationErrors) -> Error {
    Error::invalid(e.to_string().replace('\n', "; "))
}

pub async fn create_product(
    tx: &mut Tx,
    shop_id: Uuid,
    currency: Currency,
    input: ProductInput,
) -> Result<Product, Error> {
    input.validate().map_err(|e| invalid(&e))?;
    variants::validate(&input.options, &input.variants)?;
    let id = new_id();
    let handle = handle_for(input.handle.as_deref(), &input.title)?;
    sqlx::query(
        "INSERT INTO products (id, shop_id, handle, title, description, status, vendor, product_type, tags, seo_title, seo_description) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
    )
    .bind(id)
    .bind(shop_id)
    .bind(&handle)
    .bind(&input.title)
    .bind(&input.description)
    .bind(input.status.as_str())
    .bind(&input.vendor)
    .bind(&input.product_type)
    .bind(&input.tags)
    .bind(&input.seo_title)
    .bind(&input.seo_description)
    .execute(&mut **tx)
    .await
    .db()?;
    let value_ids = insert_options(tx, shop_id, id, &input.options).await?;
    for (pos, v) in (0i32..).zip(&input.variants) {
        let ids = pick_values(&value_ids, &v.options);
        insert_variant(tx, shop_id, id, pos, v, &ids).await?;
    }
    get_product(tx, currency, id).await
}

/// Insert a product's options; returns option value text → id, per option position.
pub(crate) async fn insert_options(
    tx: &mut Tx,
    shop_id: Uuid,
    product_id: Uuid,
    options: &[OptionInput],
) -> Result<Vec<HashMap<String, Uuid>>, Error> {
    let mut value_ids: Vec<HashMap<String, Uuid>> = Vec::new();
    for (pos, o) in (0i32..).zip(options) {
        let oid = new_id();
        sqlx::query("INSERT INTO product_options (id, shop_id, product_id, name, position) VALUES ($1, $2, $3, $4, $5)")
            .bind(oid)
            .bind(shop_id)
            .bind(product_id)
            .bind(&o.name)
            .bind(pos)
            .execute(&mut **tx)
            .await
            .db()?;
        let mut m = HashMap::new();
        for (vpos, v) in (0i32..).zip(&o.values) {
            let vid = new_id();
            sqlx::query("INSERT INTO product_option_values (id, shop_id, option_id, value, position) VALUES ($1, $2, $3, $4, $5)")
                .bind(vid)
                .bind(shop_id)
                .bind(oid)
                .bind(v)
                .bind(vpos)
                .execute(&mut **tx)
                .await
                .db()?;
            m.insert(v.clone(), vid);
        }
        value_ids.push(m);
    }
    Ok(value_ids)
}

/// The value ids of a variant's option texts.
pub(crate) fn pick_values(value_ids: &[HashMap<String, Uuid>], options: &[String]) -> Vec<Uuid> {
    value_ids
        .iter()
        .zip(options)
        .filter_map(|(m, val)| m.get(val).copied())
        .collect()
}

pub(crate) async fn insert_variant(
    tx: &mut Tx,
    shop_id: Uuid,
    product_id: Uuid,
    position: i32,
    v: &VariantInput,
    value_ids: &[Uuid],
) -> Result<Uuid, Error> {
    let vid = new_id();
    let title = v
        .title
        .clone()
        .unwrap_or_else(|| variants::title(&v.options));
    sqlx::query(
        "INSERT INTO variants (id, shop_id, product_id, title, sku, barcode, price_minor, compare_at_minor, weight_g, position) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
    )
    .bind(vid)
    .bind(shop_id)
    .bind(product_id)
    .bind(title)
    .bind(&v.sku)
    .bind(&v.barcode)
    .bind(v.price_minor)
    .bind(v.compare_at_minor)
    .bind(v.weight_g)
    .bind(position)
    .execute(&mut **tx)
    .await
    .db()?;
    link_values(tx, shop_id, vid, value_ids).await?;
    inventory::create_item(
        tx,
        shop_id,
        vid,
        v.track_inventory,
        v.allow_backorder,
        v.inventory_quantity,
    )
    .await?;
    Ok(vid)
}

pub(crate) async fn link_values(
    tx: &mut Tx,
    shop_id: Uuid,
    variant_id: Uuid,
    value_ids: &[Uuid],
) -> Result<(), Error> {
    sqlx::query(
        "INSERT INTO variant_option_values (shop_id, variant_id, option_value_id) SELECT $1, $2, unnest($3::uuid[])",
    )
    .bind(shop_id)
    .bind(variant_id)
    .bind(value_ids)
    .execute(&mut **tx)
    .await
    .db()?;
    Ok(())
}

/// Add a variant to an existing product; `options` must name a new, valid combination.
pub async fn add_variant(
    tx: &mut Tx,
    shop_id: Uuid,
    currency: Currency,
    product_id: Uuid,
    v: VariantInput,
) -> Result<Product, Error> {
    v.validate().map_err(|e| invalid(&e))?;
    // Lock the parent product row so concurrent add_variant calls cannot both validate against the same snapshot.
    sqlx::query("SELECT 1 FROM products WHERE id = $1 FOR UPDATE")
        .bind(product_id)
        .fetch_optional(&mut **tx)
        .await
        .db()?
        .ok_or(Error::NotFound)?;
    let p = get_product(tx, currency, product_id).await?;
    let opts: Vec<OptionInput> = p
        .options
        .iter()
        .map(|o| OptionInput {
            name: o.name.clone(),
            values: o.values.clone(),
        })
        .collect();
    let existing: Vec<VariantInput> = p
        .variants
        .iter()
        .map(|x| VariantInput {
            title: None,
            sku: x.sku.clone(),
            barcode: None,
            price_minor: 0,
            compare_at_minor: None,
            weight_g: 0,
            options: x.options.clone(),
            inventory_quantity: 0,
            track_inventory: true,
            allow_backorder: false,
        })
        .chain(std::iter::once(v.clone()))
        .collect();
    variants::validate(&opts, &existing)?;
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT ov.id FROM product_options o JOIN product_option_values ov ON ov.option_id = o.id \
         JOIN unnest($2::text[]) WITH ORDINALITY AS want(value, ord) ON want.value = ov.value AND want.ord = o.position + 1 \
         WHERE o.product_id = $1 ORDER BY o.position",
    )
    .bind(product_id)
    .bind(&v.options)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    let pos = i32::try_from(p.variants.len()).map_err(|_| Error::invalid("too many variants"))?;
    insert_variant(tx, shop_id, product_id, pos, &v, &ids).await?;
    get_product(tx, currency, product_id).await
}

pub async fn update_variant(
    tx: &mut Tx,
    currency: Currency,
    variant_id: Uuid,
    p: VariantPatch,
) -> Result<Product, Error> {
    p.validate().map_err(|e| invalid(&e))?;
    let product_id: Uuid = sqlx::query_scalar(
        "UPDATE variants SET title = coalesce($2, title), \
           sku = CASE WHEN $3::text IS NULL THEN sku ELSE nullif($3, '') END, \
           barcode = CASE WHEN $4::text IS NULL THEN barcode ELSE nullif($4, '') END, \
           price_minor = coalesce($5, price_minor), \
           compare_at_minor = CASE WHEN $6::bigint IS NULL THEN compare_at_minor WHEN $6 = 0 THEN NULL ELSE $6 END, \
           weight_g = coalesce($7, weight_g) \
         WHERE id = $1 RETURNING product_id",
    )
    .bind(variant_id)
    .bind(p.title)
    .bind(p.sku)
    .bind(p.barcode)
    .bind(p.price_minor)
    .bind(p.compare_at_minor)
    .bind(p.weight_g)
    .fetch_optional(&mut **tx)
    .await
    .db()?
    .ok_or(Error::NotFound)?;
    inventory::set_tracking(tx, variant_id, p.track_inventory, p.allow_backorder).await?;
    get_product(tx, currency, product_id).await
}

pub async fn delete_variant(tx: &mut Tx, variant_id: Uuid) -> Result<(), Error> {
    let (product_id,): (Uuid,) = sqlx::query_as("SELECT product_id FROM variants WHERE id = $1")
        .bind(variant_id)
        .fetch_optional(&mut **tx)
        .await
        .db()?
        .ok_or(Error::NotFound)?;
    // Lock the product row to serialize concurrent deletes so the at-least-one-variant guard holds.
    sqlx::query("SELECT 1 FROM products WHERE id = $1 FOR UPDATE")
        .bind(product_id)
        .execute(&mut **tx)
        .await
        .db()?;
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM variants WHERE product_id = $1")
        .bind(product_id)
        .fetch_one(&mut **tx)
        .await
        .db()?;
    if n <= 1 {
        return Err(Error::invalid("a product needs at least one variant"));
    }
    sqlx::query("DELETE FROM variants WHERE id = $1")
        .bind(variant_id)
        .execute(&mut **tx)
        .await
        .db()?;
    Ok(())
}

pub async fn update_product(
    tx: &mut Tx,
    currency: Currency,
    id: Uuid,
    p: ProductPatch,
) -> Result<Product, Error> {
    p.validate().map_err(|e| invalid(&e))?;
    let handle = p
        .handle
        .as_deref()
        .map(|h| handle_for(Some(h), h))
        .transpose()?;
    let n = sqlx::query(
        "UPDATE products SET handle = coalesce($2, handle), title = coalesce($3, title), description = coalesce($4, description), \
           status = coalesce($5, status), vendor = coalesce($6, vendor), product_type = coalesce($7, product_type), tags = coalesce($8, tags), \
           seo_title = coalesce($9, seo_title), seo_description = coalesce($10, seo_description) \
         WHERE id = $1",
    )
    .bind(id)
    .bind(handle)
    .bind(p.title)
    .bind(p.description)
    .bind(p.status.map(ProductStatus::as_str))
    .bind(p.vendor)
    .bind(p.product_type)
    .bind(p.tags)
    .bind(p.seo_title)
    .bind(p.seo_description)
    .execute(&mut **tx)
    .await
    .db()?
    .rows_affected();
    if n == 0 {
        return Err(Error::NotFound);
    }
    get_product(tx, currency, id).await
}

pub async fn delete_product(tx: &mut Tx, id: Uuid) -> Result<(), Error> {
    let n = sqlx::query("DELETE FROM products WHERE id = $1")
        .bind(id)
        .execute(&mut **tx)
        .await
        .db()?
        .rows_affected();
    if n == 0 { Err(Error::NotFound) } else { Ok(()) }
}

pub async fn get_product(tx: &mut Tx, currency: Currency, id: Uuid) -> Result<Product, Error> {
    let row: ProductRow = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {PRODUCT_COLS} FROM products p WHERE p.id = $1"
    )))
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .db()?
    .ok_or(Error::NotFound)?;
    Ok(hydrate(tx, currency, vec![row]).await?.remove(0))
}

/// Storefront lookup: only `active` products are visible.
pub async fn get_active_by_handle(
    tx: &mut Tx,
    currency: Currency,
    handle: &str,
) -> Result<Product, Error> {
    let row: ProductRow = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {PRODUCT_COLS} FROM products p WHERE p.handle = $1::citext AND p.status = 'active'"
    )))
    .bind(handle)
    .fetch_optional(&mut **tx)
    .await
    .db()?
    .ok_or(Error::NotFound)?;
    Ok(hydrate(tx, currency, vec![row]).await?.remove(0))
}

/// Keyset-paginated list. `storefront` forces status=active and published collections.
pub async fn list_products(
    tx: &mut Tx,
    currency: Currency,
    q: &ProductQuery,
    storefront: bool,
) -> Result<Page<Product>, Error> {
    let limit = q.limit.unwrap_or(50).clamp(1, 250);
    let status = if storefront {
        Some(ProductStatus::Active)
    } else {
        q.status
    };
    // 🤓 with `collection`, order (and the keyset cursor) is (position, id) inside that collection;
    // without it, m.position is NULL for every row and the order is plain id (uuid v7 = creation).
    let like = q.q.as_deref().map(|t| format!("%{}%", escape_like(t)));
    let rows: Vec<ProductRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {PRODUCT_COLS} FROM products p \
         LEFT JOIN LATERAL (SELECT cp.position FROM collection_products cp JOIN collections c ON c.id = cp.collection_id \
              WHERE $4::citext IS NOT NULL AND cp.product_id = p.id AND c.handle = $4::citext AND (c.published OR NOT $5)) m ON true \
         WHERE ($4::citext IS NULL OR m.position IS NOT NULL) \
           AND ($1::uuid IS NULL OR CASE WHEN $4::citext IS NULL THEN p.id > $1 ELSE (m.position, p.id) > (( \
                SELECT cp.position FROM collection_products cp JOIN collections c ON c.id = cp.collection_id \
                WHERE cp.product_id = $1 AND c.handle = $4::citext), $1) END) \
           AND ($2::text IS NULL OR p.status = $2) \
           AND ($3::text IS NULL OR p.search @@ websearch_to_tsquery('english', $3) OR p.title ILIKE $7 \
                OR EXISTS (SELECT 1 FROM variants v WHERE v.product_id = p.id AND v.sku ILIKE $7)) \
         ORDER BY m.position, p.id LIMIT $6"
    )))
    .bind(q.after)
    .bind(status.map(ProductStatus::as_str))
    .bind(q.q.as_deref())
    .bind(q.collection.as_deref())
    .bind(storefront)
    .bind(limit + 1)
    .bind(like)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    let more = i64::try_from(rows.len()).unwrap_or(i64::MAX) > limit;
    let mut items = hydrate(tx, currency, rows).await?;
    if more {
        items.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
    }
    let next = if more {
        items.last().map(|p| p.id)
    } else {
        None
    };
    Ok(Page { items, next })
}

/// Escape `%`, `_` and `\\` so user text is matched literally by `ILIKE` (default escape `\\`).
#[must_use]
pub fn escape_like(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if matches!(ch, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// Load options + variants (+ sellable stock) for many products in 3 queries.
pub(crate) async fn hydrate(
    tx: &mut Tx,
    currency: Currency,
    rows: Vec<ProductRow>,
) -> Result<Vec<Product>, Error> {
    let ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
    let opts: Vec<(Uuid, Uuid, String, i32, Vec<String>)> = sqlx::query_as(
        "SELECT o.product_id, o.id, o.name, o.position, \
           coalesce(array_agg(v.value ORDER BY v.position) FILTER (WHERE v.id IS NOT NULL), '{}') \
         FROM product_options o LEFT JOIN product_option_values v ON v.option_id = o.id \
         WHERE o.product_id = ANY($1) GROUP BY o.id ORDER BY o.product_id, o.position",
    )
    .bind(&ids)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    let vars: Vec<VariantRow> = sqlx::query_as(
        "SELECT v.id, v.product_id, v.title, v.sku, v.barcode, v.price_minor, v.compare_at_minor, v.weight_g, v.position, \
           coalesce((SELECT array_agg(pov.value ORDER BY po.position) FROM variant_option_values vov \
             JOIN product_option_values pov ON pov.id = vov.option_value_id JOIN product_options po ON po.id = pov.option_id \
             WHERE vov.variant_id = v.id), '{}') AS options \
         FROM variants v WHERE v.product_id = ANY($1) ORDER BY v.product_id, v.position",
    )
    .bind(&ids)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    let stock = inventory::sellable(tx, &vars.iter().map(|v| v.id).collect::<Vec<_>>()).await?;
    let mut by_media = media_for(tx, &ids).await?;
    let mut by_opt: HashMap<Uuid, Vec<ProductOption>> = HashMap::new();
    for (pid, id, name, position, values) in opts {
        by_opt.entry(pid).or_default().push(ProductOption {
            id,
            name,
            position,
            values,
        });
    }
    let mut by_var: HashMap<Uuid, Vec<Variant>> = HashMap::new();
    for v in vars {
        by_var.entry(v.product_id).or_default().push(Variant {
            available: stock.get(&v.id).copied().flatten(),
            id: v.id,
            product_id: v.product_id,
            title: v.title,
            sku: v.sku,
            barcode: v.barcode,
            price: Money::new(v.price_minor, currency),
            compare_at_price: v.compare_at_minor.map(|c| Money::new(c, currency)),
            weight_g: v.weight_g,
            position: v.position,
            options: v.options,
        });
    }
    Ok(rows
        .into_iter()
        .map(|r| Product {
            options: by_opt.remove(&r.id).unwrap_or_default(),
            variants: by_var.remove(&r.id).unwrap_or_default(),
            media: by_media.remove(&r.id).unwrap_or_default(),
            id: r.id,
            handle: r.handle,
            title: r.title,
            description: r.description,
            status: ProductStatus::parse(&r.status),
            vendor: r.vendor,
            product_type: r.product_type,
            tags: r.tags,
            seo_title: r.seo_title,
            seo_description: r.seo_description,
            created_at: r.created_at,
            updated_at: r.updated_at,
        })
        .collect())
}

// ------------------------------------------------------------------ media

async fn media_for(tx: &mut Tx, ids: &[Uuid]) -> Result<HashMap<Uuid, Vec<Media>>, Error> {
    let rows: Vec<(Uuid, Uuid, String, String, i32, i32, String)> = sqlx::query_as(
        "SELECT product_id, id, url, alt, width, height, thumb_url FROM product_media \
         WHERE product_id = ANY($1) ORDER BY product_id, position",
    )
    .bind(ids)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    let mut out: HashMap<Uuid, Vec<Media>> = HashMap::new();
    for (pid, id, url, alt, width, height, thumbnail_url) in rows {
        out.entry(pid).or_default().push(Media {
            id,
            url,
            alt,
            width,
            height,
            thumbnail_url,
        });
    }
    Ok(out)
}

/// Append an image after the product's last one (product row locked → positions stay unique).
pub async fn add_media(
    tx: &mut Tx,
    shop_id: Uuid,
    product_id: Uuid,
    m: &NewMedia,
) -> Result<Media, Error> {
    if m.alt.chars().count() > 512 {
        return Err(Error::invalid("alt: at most 512 characters"));
    }
    sqlx::query("SELECT 1 FROM products WHERE id = $1 FOR UPDATE")
        .bind(product_id)
        .fetch_optional(&mut **tx)
        .await
        .db()?
        .ok_or(Error::NotFound)?;
    sqlx::query(
        "INSERT INTO product_media (id, shop_id, product_id, position, alt, content_type, byte_size, width, height, key, url, thumb_key, thumb_url) \
         VALUES ($1, $2, $3, (SELECT coalesce(max(position) + 1, 0) FROM product_media WHERE product_id = $3), $4, $5, $6, $7, $8, $9, $10, $11, $12)",
    )
    .bind(m.id)
    .bind(shop_id)
    .bind(product_id)
    .bind(&m.alt)
    .bind(&m.content_type)
    .bind(m.byte_size)
    .bind(m.width)
    .bind(m.height)
    .bind(&m.key)
    .bind(&m.url)
    .bind(&m.thumb_key)
    .bind(&m.thumb_url)
    .execute(&mut **tx)
    .await
    .db()?;
    Ok(Media {
        id: m.id,
        url: m.url.clone(),
        alt: m.alt.clone(),
        width: m.width,
        height: m.height,
        thumbnail_url: m.thumb_url.clone(),
    })
}

/// Delete one image; returns its storage keys (original, thumbnail) for the caller to remove.
pub async fn delete_media(
    tx: &mut Tx,
    product_id: Uuid,
    media_id: Uuid,
) -> Result<(String, String), Error> {
    sqlx::query_as(
        "DELETE FROM product_media WHERE id = $1 AND product_id = $2 RETURNING key, thumb_key",
    )
    .bind(media_id)
    .bind(product_id)
    .fetch_optional(&mut **tx)
    .await
    .db()?
    .ok_or(Error::NotFound)
}

/// Every image of a product as stored, in display order (to copy them).
pub async fn media_files(tx: &mut Tx, product_id: Uuid) -> Result<Vec<NewMedia>, Error> {
    sqlx::query_as(
        "SELECT id, alt, content_type, byte_size, width, height, key, url, thumb_key, thumb_url \
         FROM product_media WHERE product_id = $1 ORDER BY position",
    )
    .bind(product_id)
    .fetch_all(&mut **tx)
    .await
    .db()
}

/// Storage keys of every image of a product (to clean up after deleting the product).
pub async fn media_keys(tx: &mut Tx, product_id: Uuid) -> Result<Vec<String>, Error> {
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT key, thumb_key FROM product_media WHERE product_id = $1")
            .bind(product_id)
            .fetch_all(&mut **tx)
            .await
            .db()?;
    Ok(rows.into_iter().flat_map(|(a, b)| [a, b]).collect())
}

// ------------------------------------------------------------------ collections

pub(crate) const COLL_COLS: &str =
    "id, handle::text AS handle, title, description, published, created_at, updated_at";

pub async fn create_collection(
    tx: &mut Tx,
    shop_id: Uuid,
    c: CollectionInput,
) -> Result<Collection, Error> {
    c.validate().map_err(|e| invalid(&e))?;
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "INSERT INTO collections (id, shop_id, handle, title, description, published) VALUES ($1, $2, $3, $4, $5, $6) RETURNING {COLL_COLS}"
    )))
    .bind(new_id())
    .bind(shop_id)
    .bind(handle_for(c.handle.as_deref(), &c.title)?)
    .bind(&c.title)
    .bind(&c.description)
    .bind(c.published)
    .fetch_one(&mut **tx)
    .await
    .db()
}

pub async fn list_collections(tx: &mut Tx, published_only: bool) -> Result<Vec<Collection>, Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLL_COLS} FROM collections WHERE published OR NOT $1 ORDER BY title"
    )))
    .bind(published_only)
    .fetch_all(&mut **tx)
    .await
    .db()
}

pub async fn get_collection_by_handle(
    tx: &mut Tx,
    handle: &str,
    published_only: bool,
) -> Result<Collection, Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLL_COLS} FROM collections WHERE handle = $1::citext AND (published OR NOT $2)"
    )))
    .bind(handle)
    .bind(published_only)
    .fetch_optional(&mut **tx)
    .await
    .db()?
    .ok_or(Error::NotFound)
}

/// Replace collection membership; order of `product_ids` is the display order.
pub async fn set_collection_products(
    tx: &mut Tx,
    shop_id: Uuid,
    collection_id: Uuid,
    product_ids: &[Uuid],
) -> Result<(), Error> {
    sqlx::query("SELECT 1 FROM collections WHERE id = $1 FOR UPDATE")
        .bind(collection_id)
        .fetch_optional(&mut **tx)
        .await
        .db()?
        .ok_or(Error::NotFound)?;
    sqlx::query("DELETE FROM collection_products WHERE collection_id = $1")
        .bind(collection_id)
        .execute(&mut **tx)
        .await
        .db()?;
    sqlx::query(
        "INSERT INTO collection_products (shop_id, collection_id, product_id, position) \
         SELECT $1, $2, pid, (ord - 1)::int FROM unnest($3::uuid[]) WITH ORDINALITY AS t(pid, ord)",
    )
    .bind(shop_id)
    .bind(collection_id)
    .bind(product_ids)
    .execute(&mut **tx)
    .await
    .db()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::escape_like;

    #[test]
    fn like_metacharacters_are_literal() {
        assert_eq!(escape_like(r"100%_a\b"), r"100\%\_a\\b");
        assert_eq!(escape_like("tee"), "tee");
    }
}
