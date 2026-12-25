//! Reports for staff, read from the orders as they are now. Days are those of the shop's time zone.
//!
//! An order counts on the day it was placed, with everything refunded on it since, so the totals of a report
//! are the sums of the orders behind it. Cancelled orders do not count.

use chrono::{Days, NaiveDate};
use commercerack_core::Error;
use commercerack_db::{DbResultExt, Tx};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

/// Days in a report without `from` and `days`.
const DEFAULT_DAYS: u16 = 30;
/// Longest range, and longest range with a row per day.
const MAX_DAYS: i64 = 3660;
const MAX_DAILY: i64 = 400;

/// Orders of the shop between two days, both included. `$1`, `$2`: the days.
const PLACED: &str = "o.status <> 'cancelled' \
    AND o.created_at >= $1::timestamp AT TIME ZONE s.timezone \
    AND o.created_at < ($2::date + 1)::timestamp AT TIME ZONE s.timezone";
const SHOP: &str = "shops s ON s.id = o.shop_id";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Period {
    #[default]
    Day,
    /// From Monday.
    Week,
    Month,
}

impl Period {
    fn as_str(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
pub struct SalesQuery {
    /// First day.
    pub from: Option<NaiveDate>,
    /// Without `from`: this many days up to `to`, default 30.
    pub days: Option<u16>,
    /// Last day; by default today in the shop's time zone.
    pub to: Option<NaiveDate>,
    /// One row per `day` (default), `week` or `month`.
    #[param(inline)]
    pub by: Option<Period>,
}

#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
pub struct RangeQuery {
    /// First day.
    pub from: Option<NaiveDate>,
    /// Without `from`: this many days up to `to`, default 30.
    pub days: Option<u16>,
    /// Last day; by default today in the shop's time zone.
    pub to: Option<NaiveDate>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, ToSchema, sqlx::FromRow)]
pub struct Sales {
    pub orders: i64,
    /// Units sold.
    pub items: i64,
    pub subtotal_minor: i64,
    pub discount_minor: i64,
    pub shipping_minor: i64,
    pub tax_minor: i64,
    /// Subtotal, shipping and tax, less discounts.
    pub total_minor: i64,
    pub refunded_minor: i64,
    /// Total less refunds.
    pub net_minor: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema, sqlx::FromRow)]
pub struct SalesRow {
    /// First day of the period.
    pub start: NaiveDate,
    #[serde(flatten)]
    #[sqlx(flatten)]
    pub sales: Sales,
}

/// Work that waits for staff, now.
#[derive(Debug, Clone, Copy, Serialize, ToSchema, sqlx::FromRow)]
pub struct Waiting {
    /// Open orders: paid, nothing shipped.
    pub to_ship: i64,
    /// Open orders: some items shipped.
    pub partly_shipped: i64,
    /// Open orders: payment pending.
    pub unpaid: i64,
    /// Open orders: card payment authorized, not captured.
    pub to_capture: i64,
    /// Tracked variants of active products with nothing left to sell.
    pub out_of_stock: i64,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SalesReport {
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub timezone: String,
    pub currency: String,
    /// Every period of the range, also those without orders.
    pub rows: Vec<SalesRow>,
    pub total: Sales,
    /// The same number of days before `from`.
    pub previous: Sales,
    pub waiting: Waiting,
}

struct Range {
    from: NaiveDate,
    to: NaiveDate,
    timezone: String,
    currency: String,
}

impl Range {
    async fn new(
        tx: &mut Tx,
        from: Option<NaiveDate>,
        to: Option<NaiveDate>,
        days: Option<u16>,
    ) -> Result<Self, Error> {
        let (today, timezone, currency): (NaiveDate, String, String) = sqlx::query_as(
            "SELECT (now() AT TIME ZONE timezone)::date, timezone, currency FROM shops \
             WHERE id = current_setting('app.shop_id')::uuid",
        )
        .fetch_one(&mut **tx)
        .await
        .db()?;
        let to = to.unwrap_or(today);
        let from =
            from.unwrap_or(to + Days::new(1) - Days::new(days.unwrap_or(DEFAULT_DAYS).into()));
        let r = Self {
            from,
            to,
            timezone,
            currency,
        };
        if !(1..=MAX_DAYS).contains(&r.days()) {
            return Err(Error::invalid(format!(
                "from must not be after to, and a report covers at most {MAX_DAYS} days"
            )));
        }
        Ok(r)
    }

    fn days(&self) -> i64 {
        (self.to - self.from).num_days() + 1
    }
}

/// What [`Sales`] sums, over `orders o` with their units in `i.items`.
const SUMS: &str = "count(o.id) AS orders, coalesce(sum(i.items), 0)::bigint AS items, \
    coalesce(sum(o.subtotal_minor), 0)::bigint AS subtotal_minor, coalesce(sum(o.discount_minor), 0)::bigint AS discount_minor, \
    coalesce(sum(o.shipping_minor), 0)::bigint AS shipping_minor, coalesce(sum(o.tax_minor), 0)::bigint AS tax_minor, \
    coalesce(sum(o.total_minor), 0)::bigint AS total_minor, coalesce(sum(o.refunded_minor), 0)::bigint AS refunded_minor, \
    coalesce(sum(o.total_minor - o.refunded_minor), 0)::bigint AS net_minor";
const ITEMS: &str =
    "LATERAL (SELECT sum(quantity) AS items FROM order_lines l WHERE l.order_id = o.id) i";

async fn sales_between(tx: &mut Tx, from: NaiveDate, to: NaiveDate) -> Result<Sales, Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {SUMS} FROM orders o JOIN {SHOP} CROSS JOIN {ITEMS} WHERE {PLACED}"
    )))
    .bind(from)
    .bind(to)
    .fetch_one(&mut **tx)
    .await
    .db()
}

pub async fn sales(tx: &mut Tx, q: &SalesQuery) -> Result<SalesReport, Error> {
    let r = Range::new(tx, q.from, q.to, q.days).await?;
    let by = q.by.unwrap_or_default();
    if by == Period::Day && r.days() > MAX_DAILY {
        return Err(Error::invalid(format!(
            "a report by day covers at most {MAX_DAILY} days"
        )));
    }
    let rows: Vec<SalesRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT p.start::date AS start, {SUMS} \
         FROM generate_series(date_trunc($3, $1::timestamp), $2::timestamp, ('1 ' || $3)::interval) AS p(start) \
         LEFT JOIN (orders o JOIN {SHOP}) \
           ON date_trunc($3, o.created_at AT TIME ZONE s.timezone) = p.start AND {PLACED} \
         LEFT JOIN {ITEMS} ON true GROUP BY p.start ORDER BY p.start"
    )))
    .bind(r.from)
    .bind(r.to)
    .bind(by.as_str())
    .fetch_all(&mut **tx)
    .await
    .db()?;
    let total = sales_between(tx, r.from, r.to).await?;
    let before = r.from - Days::new(1);
    let length = Days::new(r.days().unsigned_abs());
    let previous = sales_between(tx, r.from - length, before).await?;
    let waiting = sqlx::query_as(
        "SELECT o.*, \
           (SELECT count(*) FROM inventory_items i JOIN variants v ON v.id = i.variant_id JOIN products p ON p.id = v.product_id \
             WHERE i.tracked AND p.status = 'active' AND NOT EXISTS (SELECT 1 FROM inventory_levels l \
               JOIN locations loc ON loc.id = l.location_id WHERE l.inventory_item_id = i.id AND loc.active \
               GROUP BY l.inventory_item_id HAVING sum(l.available) > 0)) AS out_of_stock \
         FROM (SELECT count(*) FILTER (WHERE financial_status = 'paid' AND fulfillment_status = 'unfulfilled') AS to_ship, \
             count(*) FILTER (WHERE fulfillment_status = 'partially_fulfilled') AS partly_shipped, \
             count(*) FILTER (WHERE financial_status = 'pending') AS unpaid, \
             count(*) FILTER (WHERE financial_status = 'authorized') AS to_capture \
           FROM orders WHERE status = 'open') o",
    )
    .fetch_one(&mut **tx)
    .await
    .db()?;
    Ok(SalesReport {
        from: r.from,
        to: r.to,
        timezone: r.timezone,
        currency: r.currency,
        rows,
        total,
        previous,
        waiting,
    })
}

/// One variant as it was sold. Prices before order discounts, shipping and tax.
#[derive(Debug, Clone, Serialize, ToSchema, sqlx::FromRow)]
pub struct ProductSales {
    /// `null` once the product is deleted.
    pub product_id: Option<Uuid>,
    pub title: String,
    pub variant_title: String,
    pub sku: Option<String>,
    pub orders: i64,
    pub quantity: i64,
    /// Units that came back with a refund.
    pub returned: i64,
    pub sales_minor: i64,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ProductReport {
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub currency: String,
    /// Best sellers by money first, up to 1000.
    pub rows: Vec<ProductSales>,
    /// Of all products, also those beyond `rows`. `sales_minor` equals the subtotal of the sales report.
    pub quantity: i64,
    pub sales_minor: i64,
}

pub async fn products(tx: &mut Tx, q: &RangeQuery) -> Result<ProductReport, Error> {
    let r = Range::new(tx, q.from, q.to, q.days).await?;
    let rows = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT (array_agg(p.id))[1] AS product_id, max(l.title) AS title, max(l.variant_title) AS variant_title, \
           max(l.sku) AS sku, count(DISTINCT o.id) AS orders, sum(l.quantity)::bigint AS quantity, \
           coalesce(sum(b.returned), 0)::bigint AS returned, sum(l.total_minor)::bigint AS sales_minor \
         FROM orders o JOIN {SHOP} JOIN order_lines l ON l.order_id = o.id LEFT JOIN products p ON p.id = l.product_id \
         CROSS JOIN LATERAL (SELECT sum(rl.quantity) AS returned FROM refund_lines rl JOIN refunds f ON f.id = rl.refund_id \
           WHERE rl.order_line_id = l.id AND f.status = 'succeeded') b \
         WHERE {PLACED} \
         GROUP BY coalesce(l.variant_id::text, jsonb_build_array(l.sku, l.title, l.variant_title)::text) \
         ORDER BY sales_minor DESC, title, variant_title LIMIT 1000"
    )))
    .bind(r.from)
    .bind(r.to)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    let total = sales_between(tx, r.from, r.to).await?;
    Ok(ProductReport {
        from: r.from,
        to: r.to,
        currency: r.currency,
        rows,
        quantity: total.items,
        sales_minor: total.subtotal_minor,
    })
}

#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
pub struct StockReportQuery {
    /// Sales of this many past days tell how long the stock lasts: 1 to 365, default 30.
    pub days: Option<i32>,
}

#[derive(Debug, Clone, Serialize, ToSchema, sqlx::FromRow)]
pub struct StockReportRow {
    pub variant_id: Uuid,
    pub product_id: Uuid,
    pub product_title: String,
    pub variant_title: String,
    pub sku: Option<String>,
    pub available: i64,
    /// Units sold in the past `days`.
    pub sold: i64,
    /// At the pace of the past `days`; `null` when nothing was sold.
    pub days_left: Option<i64>,
    /// At today's price.
    pub value_minor: i64,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct StockReport {
    pub days: i32,
    pub currency: String,
    /// Tracked variants of products that are not archived, the first to run out first, up to 1000.
    pub rows: Vec<StockReportRow>,
    /// Of all of them, also those beyond `rows`.
    pub units: i64,
    pub value_minor: i64,
}

pub async fn stock(tx: &mut Tx, q: &StockReportQuery) -> Result<StockReport, Error> {
    let days = q.days.unwrap_or(30);
    if !(1..=365).contains(&days) {
        return Err(Error::invalid("days: 1 to 365"));
    }
    let r = Range::new(tx, None, None, None).await?;
    let all = "SELECT v.id AS variant_id, p.id AS product_id, p.title AS product_title, v.title AS variant_title, v.sku, \
           a.available, greatest(a.available, 0) * v.price_minor AS value_minor \
         FROM variants v JOIN products p ON p.id = v.product_id JOIN inventory_items i ON i.variant_id = v.id \
         CROSS JOIN LATERAL (SELECT coalesce(sum(l.available), 0)::bigint AS available FROM inventory_levels l \
           JOIN locations loc ON loc.id = l.location_id WHERE l.inventory_item_id = i.id AND loc.active) a \
         WHERE i.tracked AND p.status <> 'archived'";
    let rows = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT a.*, coalesce(s.sold, 0) AS sold, greatest(a.available, 0) * $1 / s.sold AS days_left FROM ({all}) a \
         LEFT JOIN (SELECT l.variant_id, sum(l.quantity)::bigint AS sold FROM order_lines l JOIN orders o ON o.id = l.order_id \
           WHERE o.status <> 'cancelled' AND o.created_at > now() - make_interval(days => $1) GROUP BY 1) s USING (variant_id) \
         ORDER BY days_left NULLS LAST, a.available, product_title, variant_title LIMIT 1000"
    )))
    .bind(days)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    let (units, value_minor) = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT coalesce(sum(greatest(available, 0)), 0)::bigint, coalesce(sum(value_minor), 0)::bigint FROM ({all}) a"
    )))
    .fetch_one(&mut **tx)
    .await
    .db()?;
    Ok(StockReport {
        days,
        currency: r.currency,
        rows,
        units,
        value_minor,
    })
}

#[derive(Debug, Clone, Serialize, ToSchema, sqlx::FromRow)]
pub struct DiscountSales {
    pub code: String,
    pub orders: i64,
    /// Taken off by the code.
    pub discount_minor: i64,
    /// Totals of the orders that used it.
    pub total_minor: i64,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct DiscountReport {
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub currency: String,
    /// Codes that were used and still exist, most used first.
    pub rows: Vec<DiscountSales>,
    /// Discounts on all orders, as in the sales report.
    pub discount_minor: i64,
}

pub async fn discounts(tx: &mut Tx, q: &RangeQuery) -> Result<DiscountReport, Error> {
    let r = Range::new(tx, q.from, q.to, q.days).await?;
    let rows = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT d.code::text AS code, count(*) AS orders, sum(u.amount_minor)::bigint AS discount_minor, \
           sum(o.total_minor)::bigint AS total_minor \
         FROM orders o JOIN {SHOP} JOIN discount_redemptions u ON u.order_id = o.id JOIN discount_codes d ON d.id = u.discount_id \
         WHERE {PLACED} GROUP BY d.id, d.code ORDER BY orders DESC, d.code LIMIT 1000"
    )))
    .bind(r.from)
    .bind(r.to)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    let total = sales_between(tx, r.from, r.to).await?;
    Ok(DiscountReport {
        from: r.from,
        to: r.to,
        currency: r.currency,
        rows,
        discount_minor: total.discount_minor,
    })
}
