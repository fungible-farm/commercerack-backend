//! Product files: one row per variant, rows with the same handle are one product.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use super::{Problem, Record, Row, RowError, Unit, at, parse_amount, problem};

/// Variants of one product, as in the product editor.
const MAX_VARIANTS: usize = 100;
const OPTIONS: [(&str, &str); 3] = [
    ("option1_name", "option1_value"),
    ("option2_name", "option2_value"),
    ("option3_name", "option3_value"),
];
const STATUSES: [&str; 3] = ["draft", "active", "archived"];

/// Add or change the product with this handle. `None` = the file has no such column.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProductRecord {
    pub handle: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub status: Option<String>,
    pub vendor: Option<String>,
    pub product_type: Option<String>,
    pub tags: Option<Vec<String>>,
    pub seo_title: Option<String>,
    pub seo_description: Option<String>,
    /// Up to three, e.g. `["Size"]`.
    pub options: Vec<String>,
    /// Variants of the product that are not in the file stay as they are.
    pub variants: Vec<VariantRecord>,
}

/// One row. `None` = the file has no such column.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VariantRecord {
    pub line: u32,
    /// One value per option.
    pub options: Vec<String>,
    /// Empty = none.
    pub sku: Option<String>,
    /// Empty = none.
    pub barcode: Option<String>,
    pub price_minor: Option<i64>,
    /// 0 = none.
    pub compare_at_minor: Option<i64>,
    pub weight_g: Option<i32>,
    pub track_inventory: Option<bool>,
    pub allow_backorder: Option<bool>,
}

pub(super) fn read(rows: &[Row<'_>], exponent: u32, errors: &mut Vec<RowError>) -> Vec<Unit> {
    let mut order: Vec<String> = Vec::new();
    let mut groups: HashMap<String, Vec<&Row<'_>>> = HashMap::new();
    for row in rows {
        match handle(row) {
            Ok(h) => {
                let group = groups.entry(h.clone()).or_default();
                if group.is_empty() {
                    order.push(h);
                }
                group.push(row);
            }
            Err(p) => errors.push(at(row.line, p)),
        }
    }
    let mut skus: HashMap<String, u32> = HashMap::new();
    let mut units = Vec::new();
    for h in order {
        let group = &groups[&h];
        let before = errors.len();
        let record = product(h, group, exponent, &mut skus, errors);
        if errors.len() == before {
            units.push(Unit {
                line: group[0].line,
                record: Record::Product(record),
            });
        }
    }
    units
}

fn handle(row: &Row<'_>) -> Result<String, Problem> {
    let h = row.key("handle", 255)?.to_lowercase();
    let valid = h
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if h.is_empty() || !valid {
        return problem("handle", "letters, digits and hyphens, like red-tea");
    }
    Ok(h)
}

fn product(
    handle: String,
    group: &[&Row<'_>],
    exponent: u32,
    skus: &mut HashMap<String, u32>,
    errors: &mut Vec<RowError>,
) -> ProductRecord {
    let first = group[0];
    let mut out = match fields(first) {
        Ok(p) => ProductRecord { handle, ..p },
        Err(p) => {
            errors.push(at(first.line, p));
            return ProductRecord::default();
        }
    };
    if group.len() > MAX_VARIANTS {
        let message = format!("a product has at most {MAX_VARIANTS} variants");
        errors.push(at(first.line, ("handle", message)));
    }
    let mut values = HashSet::new();
    for row in group {
        let v = same_product(first, row)
            .and_then(|()| variant(row, &out.options, exponent))
            .and_then(|v| {
                if !values.insert(v.options.clone()) {
                    return problem(
                        "handle",
                        "this product already has a variant with these options",
                    );
                }
                let sku = v.sku.clone().filter(|s| !s.is_empty());
                if let Some(first) = sku.and_then(|s| skus.insert(s, row.line)) {
                    return problem("sku", &format!("already on line {first}"));
                }
                Ok(v)
            });
        match v {
            Ok(v) => out.variants.push(v),
            Err(p) => errors.push(at(row.line, p)),
        }
    }
    out
}

/// What the first row says about the product as a whole.
fn fields(row: &Row<'_>) -> Result<ProductRecord, Problem> {
    let title = row.text("title", 255)?;
    if title.as_ref().is_some_and(|t| t.trim().is_empty()) {
        return problem("title", "a title is needed");
    }
    let status = match row.filled("status").map(str::to_lowercase) {
        Some(s) if !STATUSES.contains(&s.as_str()) => {
            return problem("status", "draft, active or archived");
        }
        s => s,
    };
    let mut options = Vec::new();
    for (name, _) in OPTIONS {
        let n = row.key(name, 64)?;
        if !n.is_empty() {
            options.push(n);
        }
    }
    Ok(ProductRecord {
        title,
        description: row.text("description", usize::MAX)?,
        status,
        vendor: row.text("vendor", 255)?,
        product_type: row.text("product_type", 255)?,
        tags: row.list("tags")?,
        seo_title: row.text("seo_title", 255)?,
        seo_description: row.text("seo_description", 1024)?,
        options,
        ..ProductRecord::default()
    })
}

/// Later rows may leave the product's own cells empty, but not contradict the first row.
fn same_product(first: &Row<'_>, row: &Row<'_>) -> Result<(), Problem> {
    for column in [
        "title",
        "description",
        "status",
        "vendor",
        "product_type",
        "tags",
        "seo_title",
        "seo_description",
        "option1_name",
        "option2_name",
        "option3_name",
    ] {
        if row
            .filled(column)
            .is_some_and(|c| first.filled(column) != Some(c))
        {
            return problem(column, &format!("differs from line {}", first.line));
        }
    }
    Ok(())
}

fn variant(row: &Row<'_>, names: &[String], exponent: u32) -> Result<VariantRecord, Problem> {
    let mut options = Vec::new();
    for (i, (name, value)) in OPTIONS.into_iter().enumerate() {
        let v = row.key(value, 255)?;
        match (i < names.len(), v.is_empty()) {
            (true, false) => options.push(v),
            (false, true) => {}
            (true, true) => return problem(value, "a value is needed for this option"),
            (false, false) => return problem(name, "an option needs a name, from option1 on"),
        }
    }
    let price = |column| {
        row.filled(column)
            .map(|c| parse_amount(c, exponent).or_else(|m| problem(column, &m)))
            .transpose()
    };
    let price_minor = price("price")?;
    if row.has("price") && price_minor.is_none() {
        return problem("price", "a price is needed");
    }
    let compare_at_minor =
        price("compare_at_price")?.or_else(|| row.has("compare_at_price").then_some(0));
    let weight_g = row.number::<i32>("weight_g")?;
    if weight_g.is_some_and(|w| w < 0) {
        return problem("weight_g", "zero or more");
    }
    Ok(VariantRecord {
        line: row.line,
        options,
        sku: row.has("sku").then(|| row.key("sku", 128)).transpose()?,
        barcode: row
            .has("barcode")
            .then(|| row.key("barcode", 255))
            .transpose()?,
        price_minor,
        compare_at_minor,
        weight_g,
        track_inventory: row.yes_no("track_inventory")?,
        allow_backorder: row.yes_no("allow_backorder")?,
    })
}
