//! Bring one unit of a file into the shop. `Ok(false)` = it was so already, and nothing was written.

use commercerack_catalog::desk::{self as products, Grid, GridVariant};
use commercerack_catalog::model::{
    OptionInput, Product, ProductInput, ProductPatch, ProductStatus, VariantInput,
};
use commercerack_catalog::repo as catalog;
use commercerack_core::money::Currency;
use commercerack_core::{Error, normalize_tags};
use commercerack_customer::desk::{self as customers, CustomerPatch, NewCustomer};
use commercerack_db::{DbResultExt, Tx};
use commercerack_inventory as inventory;
use commercerack_order::desk::{self as orders, Shipment};
use commercerack_rules::sheet::{
    CustomerRecord, ProductRecord, Record, ShipmentRecord, StockRecord, VariantRecord,
};
use uuid::Uuid;

pub struct Shop {
    pub id: Uuid,
    pub currency: Currency,
}

pub async fn unit(tx: &mut Tx, shop: &Shop, data: serde_json::Value) -> Result<bool, Error> {
    match serde_json::from_value(data).map_err(|e| Error::Internal(e.to_string()))? {
        Record::Product(r) => product(tx, shop, r).await,
        Record::Stock(r) => stock(tx, shop, &r).await,
        Record::Customer(r) => customer(tx, shop, r).await,
        Record::Shipment(r) => shipment(tx, shop, &r).await,
    }
}

/// `new` when it differs from `now`.
fn differs<T: PartialEq>(new: Option<T>, now: &T) -> Option<T> {
    new.filter(|n| n != now)
}

// ------------------------------------------------------------------ products

async fn product(tx: &mut Tx, shop: &Shop, r: ProductRecord) -> Result<bool, Error> {
    let id: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM products WHERE handle = $1::citext FOR UPDATE")
            .bind(&r.handle)
            .fetch_optional(&mut **tx)
            .await
            .db()?;
    let Some(id) = id else {
        let input = new_product(r)?;
        catalog::create_product(tx, shop.id, shop.currency, input).await?;
        return Ok(true);
    };
    let now = catalog::get_product(tx, shop.currency, id).await?;
    let tracking = products::tracking(tx, &[id]).await?;
    let before: Vec<GridVariant> = now
        .variants
        .iter()
        .map(|v| {
            let (track_inventory, allow_backorder) =
                tracking.get(&v.id).copied().unwrap_or((true, false));
            GridVariant {
                id: Some(v.id),
                fields: VariantInput {
                    title: Some(v.title.clone()),
                    sku: v.sku.clone(),
                    barcode: v.barcode.clone(),
                    price_minor: v.price.amount_minor,
                    compare_at_minor: v.compare_at_price.map(|m| m.amount_minor),
                    weight_g: v.weight_g,
                    options: v.options.clone(),
                    inventory_quantity: 0,
                    track_inventory,
                    allow_backorder,
                },
            }
        })
        .collect();
    let grid = grid(&now, before.clone(), &r)?;
    let patch = patch(&now, r);
    let mut changed = false;
    if patch != ProductPatch::default() {
        catalog::update_product(tx, shop.currency, id, patch).await?;
        changed = true;
    }
    if grid.variants != before {
        products::set_grid(tx, shop.id, shop.currency, id, grid).await?;
        changed = true;
    }
    Ok(changed)
}

fn patch(now: &Product, r: ProductRecord) -> ProductPatch {
    ProductPatch {
        handle: None,
        title: differs(r.title, &now.title),
        description: differs(r.description, &now.description),
        status: differs(r.status.as_deref().map(ProductStatus::parse), &now.status),
        vendor: differs(r.vendor, &now.vendor),
        product_type: differs(r.product_type, &now.product_type),
        tags: differs(r.tags, &now.tags),
        seo_title: differs(r.seo_title, &now.seo_title),
        seo_description: differs(r.seo_description, &now.seo_description),
    }
}

/// The product's variants with the file's rows worked in. Variants that are not in the file stay.
fn grid(now: &Product, before: Vec<GridVariant>, r: &ProductRecord) -> Result<Grid, Error> {
    let mut options: Vec<OptionInput> = now
        .options
        .iter()
        .map(|o| OptionInput {
            name: o.name.clone(),
            values: o.values.clone(),
        })
        .collect();
    let named = !r.options.is_empty();
    let same = r.options.len() == options.len()
        && r.options
            .iter()
            .zip(&options)
            .all(|(a, b)| a.eq_ignore_ascii_case(&b.name));
    if named && !same {
        return Err(Error::conflict(
            "the product has other options; change them on its page first",
        ));
    }
    let mut variants = before;
    for v in &r.variants {
        let sku = v.sku.as_deref().filter(|s| !s.is_empty());
        // a file without option columns names the variant by its SKU
        let found = variants.iter_mut().find(|g| {
            if named || options.is_empty() {
                g.fields.options == v.options
            } else {
                sku.is_some() && g.fields.sku.as_deref() == sku
            }
        });
        if let Some(g) = found {
            change(&mut g.fields, v);
        } else if named {
            for (o, value) in options.iter_mut().zip(&v.options) {
                if !o.values.contains(value) {
                    o.values.push(value.clone());
                }
            }
            variants.push(GridVariant {
                id: None,
                fields: new_variant(v)?,
            });
        } else {
            return Err(Error::conflict(format!(
                "line {}: no variant of this product has this SKU; add the option columns for a new variant",
                v.line
            )));
        }
    }
    Ok(Grid { options, variants })
}

fn change(f: &mut VariantInput, v: &VariantRecord) {
    let text = |s: &String| Some(s.clone()).filter(|s| !s.is_empty());
    if let Some(s) = &v.sku {
        f.sku = text(s);
    }
    if let Some(s) = &v.barcode {
        f.barcode = text(s);
    }
    f.price_minor = v.price_minor.unwrap_or(f.price_minor);
    if let Some(c) = v.compare_at_minor {
        f.compare_at_minor = Some(c).filter(|c| *c != 0);
    }
    f.weight_g = v.weight_g.unwrap_or(f.weight_g);
    f.track_inventory = v.track_inventory.unwrap_or(f.track_inventory);
    f.allow_backorder = v.allow_backorder.unwrap_or(f.allow_backorder);
}

fn new_variant(v: &VariantRecord) -> Result<VariantInput, Error> {
    let price_minor = v
        .price_minor
        .ok_or_else(|| Error::invalid(format!("line {}: a new variant needs a price", v.line)))?;
    let mut f = VariantInput {
        title: None,
        sku: None,
        barcode: None,
        price_minor,
        compare_at_minor: None,
        weight_g: 0,
        options: v.options.clone(),
        inventory_quantity: 0,
        track_inventory: true,
        allow_backorder: false,
    };
    change(&mut f, v);
    Ok(f)
}

fn new_product(r: ProductRecord) -> Result<ProductInput, Error> {
    let title = r
        .title
        .ok_or_else(|| Error::invalid("a new product needs a title"))?;
    let options = r
        .options
        .into_iter()
        .enumerate()
        .map(|(i, name)| {
            let mut values: Vec<String> = Vec::new();
            for v in &r.variants {
                if !values.contains(&v.options[i]) {
                    values.push(v.options[i].clone());
                }
            }
            OptionInput { name, values }
        })
        .collect();
    Ok(ProductInput {
        handle: Some(r.handle),
        title,
        description: r.description.unwrap_or_default(),
        status: r
            .status
            .as_deref()
            .map(ProductStatus::parse)
            .unwrap_or_default(),
        vendor: r.vendor.unwrap_or_default(),
        product_type: r.product_type.unwrap_or_default(),
        tags: r.tags.unwrap_or_default(),
        seo_title: r.seo_title.unwrap_or_default(),
        seo_description: r.seo_description.unwrap_or_default(),
        options,
        variants: r
            .variants
            .iter()
            .map(new_variant)
            .collect::<Result<_, _>>()?,
    })
}

// ------------------------------------------------------------------ stock

async fn stock(tx: &mut Tx, shop: &Shop, r: &StockRecord) -> Result<bool, Error> {
    let found: Option<(Uuid, bool)> = sqlx::query_as(
        "SELECT v.id, i.tracked FROM variants v JOIN inventory_items i ON i.variant_id = v.id \
         WHERE CASE WHEN $1 = '' THEN v.sku = $2 ELSE v.id::text = $1 END",
    )
    .bind(&r.variant_id)
    .bind(&r.sku)
    .fetch_optional(&mut **tx)
    .await
    .db()?;
    let (variant, tracked) = found.ok_or_else(|| Error::conflict("the variant is gone"))?;
    if !tracked {
        return Err(Error::conflict("the stock of this variant is not tracked"));
    }
    let location = if r.location.is_empty() {
        inventory::default_location(tx).await?
    } else {
        sqlx::query_scalar(
            "SELECT id FROM locations WHERE lower(name) = lower($1) ORDER BY id LIMIT 1",
        )
        .bind(&r.location)
        .fetch_optional(&mut **tx)
        .await
        .db()?
        .ok_or_else(|| Error::conflict("the location is gone"))?
    };
    let now = inventory::levels_for_variant(tx, variant).await?;
    if now
        .iter()
        .any(|l| l.location_id == location && l.available == r.available)
    {
        return Ok(false);
    }
    inventory::set_available(tx, shop.id, variant, location, r.available, Some("import")).await?;
    Ok(true)
}

// ------------------------------------------------------------------ customers

async fn customer(tx: &mut Tx, shop: &Shop, r: CustomerRecord) -> Result<bool, Error> {
    // a guest and an account can share an email: the account is the one people mean
    let id: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM customers WHERE email = $1::citext ORDER BY password_hash IS NULL LIMIT 1",
    )
    .bind(&r.email)
    .fetch_optional(&mut **tx)
    .await
    .db()?;
    let tags = r.tags.as_deref().map(normalize_tags).transpose()?;
    let trimmed = |s: Option<String>| s.map(|s| s.trim().to_owned());
    let (first_name, last_name, phone) = (
        trimmed(r.first_name),
        trimmed(r.last_name),
        trimmed(r.phone),
    );
    let Some(id) = id else {
        let new = NewCustomer {
            email: r.email,
            first_name: first_name.unwrap_or_default(),
            last_name: last_name.unwrap_or_default(),
            phone,
            accepts_marketing: r.accepts_marketing.unwrap_or_default(),
        };
        let id = customers::create(tx, shop.id, new)
            .await?
            .customer
            .profile
            .id;
        if tags.is_some() {
            let patch = CustomerPatch {
                tags,
                ..CustomerPatch::default()
            };
            customers::patch(tx, id, patch).await?;
        }
        return Ok(true);
    };
    let now = customers::get(tx, id).await?.customer;
    let patch = CustomerPatch {
        email: None,
        first_name: differs(first_name, &now.profile.first_name),
        last_name: differs(last_name, &now.profile.last_name),
        phone: differs(phone, &now.profile.phone.unwrap_or_default()),
        accepts_marketing: differs(r.accepts_marketing, &now.profile.accepts_marketing),
        tags: differs(tags, &now.tags),
    };
    if patch == CustomerPatch::default() {
        return Ok(false);
    }
    customers::patch(tx, id, patch).await?;
    Ok(true)
}

// ------------------------------------------------------------------ orders

/// Tracking numbers of an order as the export writes them.
pub const TRACKING: &str = "coalesce((SELECT string_agg(f.tracking, ', ' ORDER BY f.id) FROM fulfillments f WHERE f.order_id = o.id), '')";

async fn shipment(tx: &mut Tx, shop: &Shop, r: &ShipmentRecord) -> Result<bool, Error> {
    if r.tracking.is_empty() {
        return Ok(false);
    }
    let found: Option<(Uuid, String, bool)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT o.id, {TRACKING}, o.fulfillment_status = 'fulfilled' FROM orders o WHERE o.number = $1"
    )))
    .bind(r.number)
    .fetch_optional(&mut **tx)
    .await
    .db()?;
    let (id, tracking, shipped) = found.ok_or_else(|| Error::conflict("the order is gone"))?;
    if tracking == r.tracking {
        return Ok(false);
    }
    if shipped {
        return Err(Error::conflict(
            "already shipped with another tracking number",
        ));
    }
    let s = Shipment {
        tracking: Some(r.tracking.clone()),
        carrier: Some(r.carrier.clone()),
        ..Shipment::default()
    };
    orders::ship(tx, shop.id, id, &s).await?;
    Ok(true)
}
