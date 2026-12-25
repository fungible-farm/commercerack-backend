//! Exports, page by page: nothing is stored, and a page stays far below the response limit of AWS Lambda.

use std::fmt::Write;

use chrono::{DateTime, SecondsFormat, Utc};
use commercerack_catalog::desk::{self as products, StaffProductQuery};
use commercerack_catalog::model::Product;
use commercerack_core::Error;
use commercerack_db::{DbResultExt, Tx};
use commercerack_rules::sheet::{Dataset, amount, line, list, text, yes_no};
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{apply::TRACKING, repo};

/// Part of a file. Join the `csv` of all pages in order.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ExportPage {
    /// The first page starts with the header.
    pub csv: String,
    /// Pass as `after` for the next page; `null` at the end.
    pub next: Option<Uuid>,
}

/// `limit` (up to 250): products, variants, customers or orders per page.
pub async fn page(
    tx: &mut Tx,
    dataset: Dataset,
    after: Option<Uuid>,
    limit: i64,
) -> Result<ExportPage, Error> {
    let exponent = repo::exponent(tx).await?;
    let mut csv = String::new();
    if after.is_none() {
        csv.push_str(&line(dataset.columns()));
    }
    let (rows, next) = match dataset {
        Dataset::Products => product_rows(tx, exponent, after, limit).await?,
        Dataset::Stock => stock_rows(tx, after, limit).await?,
        Dataset::Customers => customer_rows(tx, after, limit).await?,
        Dataset::Orders => order_rows(tx, exponent, after, limit).await?,
    };
    for r in rows {
        write!(csv, "{}", line(&r)).map_err(|e| Error::Internal(e.to_string()))?;
    }
    Ok(ExportPage { csv, next })
}

type Rows = (Vec<Vec<String>>, Option<Uuid>);

/// The id to go on from when a page is full.
fn next(ids: &[Uuid], limit: i64) -> Option<Uuid> {
    let full = i64::try_from(ids.len()).is_ok_and(|n| n >= limit);
    ids.last().copied().filter(|_| full)
}

async fn product_rows(
    tx: &mut Tx,
    exponent: u32,
    after: Option<Uuid>,
    limit: i64,
) -> Result<Rows, Error> {
    let currency = repo::currency(tx).await?;
    let q = StaffProductQuery {
        limit: Some(limit),
        after,
        ..StaffProductQuery::default()
    };
    let page = products::list(tx, currency, &q).await?;
    let ids: Vec<Uuid> = page.items.iter().map(|p| p.id).collect();
    let tracking = products::tracking(tx, &ids).await?;
    let rows = page
        .items
        .iter()
        .flat_map(|p| {
            let tracking = &tracking;
            p.variants.iter().map(move |v| {
                let mut row = product_cells(p);
                for i in 0..3 {
                    row.push(p.options.get(i).map(|o| text(&o.name)).unwrap_or_default());
                    row.push(v.options.get(i).map(|v| text(v)).unwrap_or_default());
                }
                let (tracked, backorder) = tracking.get(&v.id).copied().unwrap_or((true, false));
                row.extend([
                    text(v.sku.as_deref().unwrap_or_default()),
                    text(v.barcode.as_deref().unwrap_or_default()),
                    amount(v.price.amount_minor, exponent),
                    v.compare_at_price
                        .map(|m| amount(m.amount_minor, exponent))
                        .unwrap_or_default(),
                    v.weight_g.to_string(),
                    yes_no(tracked).to_owned(),
                    yes_no(backorder).to_owned(),
                ]);
                row
            })
        })
        .collect();
    Ok((rows, page.next))
}

fn product_cells(p: &Product) -> Vec<String> {
    vec![
        p.handle.clone(),
        text(&p.title),
        text(&p.description),
        p.status.as_str().to_owned(),
        text(&p.vendor),
        text(&p.product_type),
        text(&list(&p.tags)),
        text(&p.seo_title),
        text(&p.seo_description),
    ]
}

async fn stock_rows(tx: &mut Tx, after: Option<Uuid>, limit: i64) -> Result<Rows, Error> {
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT v.id FROM variants v JOIN inventory_items i ON i.variant_id = v.id \
         WHERE i.tracked AND ($1::uuid IS NULL OR v.id > $1) ORDER BY v.id LIMIT $2",
    )
    .bind(after)
    .bind(limit)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    let rows: Vec<(Uuid, String, String, String, String, i32)> = sqlx::query_as(
        "SELECT v.id, coalesce(v.sku, ''), p.title, v.title, loc.name, l.available FROM variants v \
         JOIN products p ON p.id = v.product_id JOIN inventory_items i ON i.variant_id = v.id \
         JOIN inventory_levels l ON l.inventory_item_id = i.id JOIN locations loc ON loc.id = l.location_id \
         WHERE v.id = ANY($1) AND loc.active ORDER BY v.id, loc.is_default DESC, loc.name",
    )
    .bind(&ids)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    let rows = rows
        .into_iter()
        .map(|(id, sku, product, variant, location, available)| {
            vec![
                text(&sku),
                text(&product),
                text(&variant),
                text(&location),
                available.to_string(),
                id.to_string(),
            ]
        })
        .collect();
    Ok((rows, next(&ids, limit)))
}

type CustomerRow = (Uuid, String, String, String, String, bool, Vec<String>);

async fn customer_rows(tx: &mut Tx, after: Option<Uuid>, limit: i64) -> Result<Rows, Error> {
    // an email with an account and guest orders is one row: the account
    let rows: Vec<CustomerRow> = sqlx::query_as(
        "SELECT id, email::text, first_name, last_name, coalesce(phone, ''), accepts_marketing, tags FROM customers c \
         WHERE ($1::uuid IS NULL OR id > $1) AND (password_hash IS NOT NULL OR NOT EXISTS \
           (SELECT 1 FROM customers a WHERE a.email = c.email AND a.password_hash IS NOT NULL)) ORDER BY id LIMIT $2",
    )
    .bind(after)
    .bind(limit)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    let ids: Vec<Uuid> = rows.iter().map(|r| r.0).collect();
    let rows = rows
        .into_iter()
        .map(|(_, email, first, last, phone, marketing, tags)| {
            vec![
                text(&email),
                text(&first),
                text(&last),
                text(&phone),
                yes_no(marketing).to_owned(),
                text(&list(&tags)),
            ]
        })
        .collect();
    Ok((rows, next(&ids, limit)))
}

#[derive(sqlx::FromRow)]
struct OrderRow {
    id: Uuid,
    number: i64,
    created_at: DateTime<Utc>,
    status: String,
    financial_status: String,
    fulfillment_status: String,
    email: String,
    ship_to: String,
    country: String,
    items: i64,
    currency: String,
    subtotal_minor: i64,
    discount_minor: i64,
    shipping_minor: i64,
    tax_minor: i64,
    total_minor: i64,
    paid_minor: i64,
    refunded_minor: i64,
    tracking: String,
    carrier: String,
}

async fn order_rows(
    tx: &mut Tx,
    exponent: u32,
    after: Option<Uuid>,
    limit: i64,
) -> Result<Rows, Error> {
    let rows: Vec<OrderRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT o.id, o.number, o.created_at, o.status, o.financial_status, o.fulfillment_status, o.email::text AS email, \
           coalesce(btrim(a.first_name || ' ' || a.last_name), '') AS ship_to, coalesce(a.country, '') AS country, \
           (SELECT coalesce(sum(quantity), 0) FROM order_lines l WHERE l.order_id = o.id) AS items, o.currency, \
           o.subtotal_minor, o.discount_minor, o.shipping_minor, o.tax_minor, o.total_minor, o.paid_minor, o.refunded_minor, \
           {TRACKING} AS tracking, \
           coalesce((SELECT string_agg(f.carrier, ', ' ORDER BY f.id) FROM fulfillments f WHERE f.order_id = o.id), '') AS carrier \
         FROM orders o LEFT JOIN order_addresses a ON a.order_id = o.id AND a.kind = 'shipping' \
         WHERE ($1::uuid IS NULL OR o.id > $1) ORDER BY o.id LIMIT $2"
    )))
    .bind(after)
    .bind(limit)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    let ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
    let money = |minor| amount(minor, exponent);
    let rows = rows
        .into_iter()
        .map(|o| {
            vec![
                o.number.to_string(),
                o.created_at.to_rfc3339_opts(SecondsFormat::Secs, true),
                o.status,
                o.financial_status,
                o.fulfillment_status,
                text(&o.email),
                text(&o.ship_to),
                text(&o.country),
                o.items.to_string(),
                o.currency,
                money(o.subtotal_minor),
                money(o.discount_minor),
                money(o.shipping_minor),
                money(o.tax_minor),
                money(o.total_minor),
                money(o.paid_minor),
                money(o.refunded_minor),
                text(&o.tracking),
                text(&o.carrier),
            ]
        })
        .collect();
    Ok((rows, next(&ids, limit)))
}
