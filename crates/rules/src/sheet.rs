//! CSV files of the admin: columns, cell formats and row checks. The browser runs [`check`] before it
//! uploads a file, the server runs it again and keeps only rows that pass.
//!
//! A column that is left out keeps its values; an empty cell empties them. What [`text`], [`amount`] and
//! [`list`] write, [`check`] reads back unchanged, so an exported file imports as "no change".

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

mod product;
#[cfg(test)]
mod tests;

pub use product::{ProductRecord, VariantRecord};

/// Rows in one file, without the header.
pub const MAX_ROWS: usize = 20_000;

/// What a file holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Dataset {
    /// One row per variant; rows with the same handle are one product.
    Products,
    /// One row per variant and location.
    Stock,
    Customers,
    /// Export: everything about an order. Import: tracking numbers, which mark orders as shipped.
    Orders,
}

impl Dataset {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Products => "products",
            Self::Stock => "stock",
            Self::Customers => "customers",
            Self::Orders => "orders",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        [Self::Products, Self::Stock, Self::Customers, Self::Orders]
            .into_iter()
            .find(|d| d.as_str() == s)
    }

    /// Columns of an export, in order. An import also accepts any other order and fewer columns.
    #[must_use]
    pub fn columns(self) -> &'static [&'static str] {
        match self {
            Self::Products => &[
                "handle",
                "title",
                "description",
                "status",
                "vendor",
                "product_type",
                "tags",
                "seo_title",
                "seo_description",
                "option1_name",
                "option1_value",
                "option2_name",
                "option2_value",
                "option3_name",
                "option3_value",
                "sku",
                "barcode",
                "price",
                "compare_at_price",
                "weight_g",
                "track_inventory",
                "allow_backorder",
            ],
            Self::Stock => &[
                "sku",
                "product",
                "variant",
                "location",
                "available",
                "variant_id",
            ],
            Self::Customers => &[
                "email",
                "first_name",
                "last_name",
                "phone",
                "accepts_marketing",
                "tags",
            ],
            Self::Orders => &[
                "number",
                "created_at",
                "status",
                "financial_status",
                "fulfillment_status",
                "email",
                "ship_to",
                "country",
                "items",
                "currency",
                "subtotal",
                "discount",
                "shipping",
                "tax",
                "total",
                "paid",
                "refunded",
                "tracking",
                "carrier",
            ],
        }
    }

    /// Columns an import cannot do without.
    fn required(self) -> &'static [&'static str] {
        match self {
            Self::Products => &["handle"],
            Self::Stock => &["available"],
            Self::Customers => &["email"],
            Self::Orders => &["number", "tracking"],
        }
    }
}

/// A problem with one row. Never repeats the cell: files hold personal data, and problems are kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RowError {
    /// Line in the file; the header is line 1.
    pub line: u32,
    /// Empty when the problem is the whole row.
    pub column: String,
    pub message: String,
}

/// Set the count of one variant at one location.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StockRecord {
    /// Used when it is there, otherwise `sku`.
    pub variant_id: String,
    pub sku: String,
    /// Name; empty = the default location.
    pub location: String,
    pub available: i32,
}

/// Add or change the customer with this email.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomerRecord {
    /// Lower case.
    pub email: String,
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub phone: Option<String>,
    pub accepts_marketing: Option<bool>,
    pub tags: Option<Vec<String>>,
}

/// Ship what is left of an order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShipmentRecord {
    pub number: i64,
    pub tracking: String,
    pub carrier: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Record {
    Product(ProductRecord),
    Stock(StockRecord),
    Customer(CustomerRecord),
    Shipment(ShipmentRecord),
}

/// What is applied as a whole or not at all: a row, or all rows of a product.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unit {
    /// First line it comes from.
    pub line: u32,
    pub record: Record,
}

/// A file that could be read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Checked {
    /// Rows in the file.
    pub rows: usize,
    /// What an import would apply: everything without a problem.
    pub units: Vec<Unit>,
    pub errors: Vec<RowError>,
    /// Columns that mean nothing here.
    pub ignored: Vec<String>,
}

/// Read a file. `exponent`: decimals of the shop's currency (USD 2, JPY 0).
///
/// # Errors
/// The file as a whole cannot be used: not text, no header, a column missing or named twice, too many rows.
pub fn check(dataset: Dataset, file: &str, exponent: u32) -> Result<Checked, String> {
    let file = file.strip_prefix('\u{feff}').unwrap_or(file);
    if file.contains('\0') {
        return Err("this is not a CSV file in UTF-8".to_owned());
    }
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delimiter(file))
        .has_headers(false)
        .flexible(true)
        .from_reader(file.as_bytes());
    let mut records = reader.records();
    let header = records
        .next()
        .transpose()
        .map_err(|e| e.to_string())?
        .ok_or("the file is empty")?;
    let (index, ignored) = columns(dataset, &header)?;

    let mut rows = Vec::new();
    let mut errors = Vec::new();
    let mut count = 0;
    for r in records {
        let cells = r.map_err(|e| e.to_string())?;
        if cells.iter().all(|c| c.trim().is_empty()) {
            continue; // spreadsheets leave empty rows at the end
        }
        count += 1;
        if count > MAX_ROWS {
            return Err(format!("a file has at most {MAX_ROWS} rows; split it"));
        }
        let line = cells.position().map_or(0, csv::Position::line);
        let line = u32::try_from(line).unwrap_or(u32::MAX);
        if cells.len() == header.len() {
            rows.push(Row {
                line,
                cells,
                index: &index,
            });
        } else {
            errors.push(RowError {
                line,
                column: String::new(),
                message: format!("{} cells, but the header has {}", cells.len(), header.len()),
            });
        }
    }
    let units = match dataset {
        Dataset::Products => product::read(&rows, exponent, &mut errors),
        Dataset::Stock => each(&rows, &mut errors, stock),
        Dataset::Customers => each(&rows, &mut errors, customer),
        Dataset::Orders => each(&rows, &mut errors, shipment),
    };
    errors.sort_by_key(|e| e.line);
    Ok(Checked {
        rows: count,
        units,
        errors,
        ignored,
    })
}

/// Spreadsheets in much of Europe write `;`, and a copied range has tabs.
fn delimiter(file: &str) -> u8 {
    let header = file.lines().next().unwrap_or_default();
    *b",;\t"
        .iter()
        .find(|d| header.contains(char::from(**d)))
        .unwrap_or(&b',')
}

type Index = HashMap<&'static str, usize>;

/// Where each known column is, and the columns that are not known.
fn columns(dataset: Dataset, header: &csv::StringRecord) -> Result<(Index, Vec<String>), String> {
    let mut index = Index::new();
    let mut ignored = Vec::new();
    for (i, name) in header.iter().map(str::trim).enumerate() {
        let known = dataset
            .columns()
            .iter()
            .find(|c| c.eq_ignore_ascii_case(name));
        match known {
            Some(c) if index.insert(c, i).is_some() => {
                return Err(format!("the column {c} is there twice"));
            }
            Some(_) => {}
            None if name.is_empty() => {}
            None => ignored.push(name.to_owned()),
        }
    }
    if let Some(c) = dataset.required().iter().find(|c| !index.contains_key(*c)) {
        return Err(format!("the column {c} is missing"));
    }
    Ok((index, ignored))
}

/// Problem of a row: column and message.
type Problem = (&'static str, String);

fn problem<T>(column: &'static str, message: &str) -> Result<T, Problem> {
    Err((column, message.to_owned()))
}

struct Row<'a> {
    line: u32,
    cells: csv::StringRecord,
    index: &'a Index,
}

impl Row<'_> {
    /// `None` when the file has no such column.
    fn text(&self, column: &'static str, max: usize) -> Result<Option<String>, Problem> {
        let Some(cell) = self.index.get(column).and_then(|i| self.cells.get(*i)) else {
            return Ok(None);
        };
        let cell = unguard(cell);
        if cell.chars().count() > max {
            return problem(column, &format!("at most {max} characters"));
        }
        Ok(Some(cell.to_owned()))
    }

    /// Trimmed; empty when the file has no such column.
    fn key(&self, column: &'static str, max: usize) -> Result<String, Problem> {
        Ok(self
            .text(column, max)?
            .map(|s| s.trim().to_owned())
            .unwrap_or_default())
    }

    /// `None` when there is no such column or the cell is empty.
    fn filled(&self, column: &'static str) -> Option<&str> {
        let cell = self.cells.get(*self.index.get(column)?)?.trim();
        (!cell.is_empty()).then_some(cell)
    }

    fn has(&self, column: &'static str) -> bool {
        self.index.contains_key(column)
    }

    fn yes_no(&self, column: &'static str) -> Result<Option<bool>, Problem> {
        let Some(cell) = self.filled(column) else {
            return Ok(None);
        };
        match cell.to_ascii_lowercase().as_str() {
            "yes" | "true" | "1" => Ok(Some(true)),
            "no" | "false" | "0" => Ok(Some(false)),
            _ => problem(column, "yes or no"),
        }
    }

    fn number<T: std::str::FromStr>(&self, column: &'static str) -> Result<Option<T>, Problem> {
        self.filled(column)
            .map(|c| c.parse().or_else(|_| problem(column, "a whole number")))
            .transpose()
    }

    fn list(&self, column: &'static str) -> Result<Option<Vec<String>>, Problem> {
        self.text(column, usize::MAX)?
            .map(|s| parse_list(&s).or_else(|()| problem(column, "a list separated by commas")))
            .transpose()
    }
}

/// One unit per row. The key returned by `read` may be in the file once.
fn each<F>(rows: &[Row<'_>], errors: &mut Vec<RowError>, read: F) -> Vec<Unit>
where
    F: Fn(&Row<'_>) -> Result<(&'static str, String, Record), Problem>,
{
    let mut seen: HashMap<String, u32> = HashMap::new();
    let mut units = Vec::new();
    for row in rows {
        let found = read(row).and_then(|(column, key, record)| {
            if let Some(first) = seen.get(&key) {
                return problem(column, &format!("already on line {first}"));
            }
            seen.insert(key, row.line);
            Ok(record)
        });
        match found {
            Ok(record) => units.push(Unit {
                line: row.line,
                record,
            }),
            Err(p) => errors.push(at(row.line, p)),
        }
    }
    units
}

fn at(line: u32, (column, message): Problem) -> RowError {
    RowError {
        line,
        column: column.to_owned(),
        message,
    }
}

fn stock(row: &Row<'_>) -> Result<(&'static str, String, Record), Problem> {
    let r = StockRecord {
        variant_id: row.key("variant_id", 36)?.to_ascii_lowercase(),
        sku: row.key("sku", 128)?,
        location: row.key("location", 255)?,
        available: match row.number("available")? {
            Some(n) => n,
            None => return problem("available", "a whole number"),
        },
    };
    if r.variant_id.is_empty() && r.sku.is_empty() {
        return problem("sku", "a SKU or a variant_id is needed");
    }
    let id = if r.variant_id.is_empty() {
        &r.sku
    } else {
        &r.variant_id
    };
    let key = format!("{id}\n{}", r.location.to_lowercase());
    Ok(("sku", key, Record::Stock(r)))
}

fn customer(row: &Row<'_>) -> Result<(&'static str, String, Record), Problem> {
    let email = row.key("email", 254)?.to_lowercase();
    let valid = email.split_once('@').is_some_and(|(name, host)| {
        !name.is_empty()
            && !host.is_empty()
            && !host.contains('@')
            && !email.contains(char::is_whitespace)
    });
    if !valid {
        return problem("email", "an email address");
    }
    let tags = row.list("tags")?;
    if tags
        .as_ref()
        .is_some_and(|t| t.len() > 20 || t.iter().any(|t| t.chars().count() > 40))
    {
        return problem("tags", "up to 20 tags of up to 40 characters each");
    }
    let r = CustomerRecord {
        email: email.clone(),
        first_name: row.text("first_name", 200)?,
        last_name: row.text("last_name", 200)?,
        phone: row.text("phone", 50)?,
        accepts_marketing: row.yes_no("accepts_marketing")?,
        tags,
    };
    Ok(("email", email, Record::Customer(r)))
}

fn shipment(row: &Row<'_>) -> Result<(&'static str, String, Record), Problem> {
    let Some(number) = row.number("number")? else {
        return problem("number", "a whole number");
    };
    let r = ShipmentRecord {
        number,
        tracking: row.key("tracking", 200)?,
        carrier: row.key("carrier", 200)?,
    };
    Ok(("number", number.to_string(), Record::Shipment(r)))
}

// ------------------------------------------------------------------ cells

/// 🚩 A spreadsheet runs a cell that starts with one of these as a formula, and shoppers choose their names.
fn formula(cell: &str) -> bool {
    cell.trim_start_matches('\'')
        .starts_with(['=', '+', '-', '@', '\t', '\r'])
}

/// A text cell that no spreadsheet runs as a formula: `=1+1` → `'=1+1`.
#[must_use]
pub fn text(s: &str) -> String {
    if formula(s) {
        format!("'{s}")
    } else {
        s.to_owned()
    }
}

/// Undo [`text`].
fn unguard(cell: &str) -> &str {
    match cell.strip_prefix('\'') {
        Some(rest) if formula(rest) => rest,
        _ => cell,
    }
}

/// Minor units as a decimal: `amount(1999, 2)` → `19.99`, `amount(500, 0)` → `500`.
#[must_use]
pub fn amount(minor: i64, exponent: u32) -> String {
    let sign = if minor < 0 { "-" } else { "" };
    let digits = format!(
        "{:0>width$}",
        minor.unsigned_abs(),
        width = exponent as usize + 1
    );
    let (whole, cents) = digits.split_at(digits.len() - exponent as usize);
    if cents.is_empty() {
        format!("{sign}{whole}")
    } else {
        format!("{sign}{whole}.{cents}")
    }
}

/// A price of zero or more, in minor units: `parse_amount("19.9", 2)` → `1990`.
///
/// # Errors
/// Anything but digits with a decimal point, or more decimals than the currency has.
pub fn parse_amount(s: &str, exponent: u32) -> Result<i64, String> {
    let (whole, cents) = s.split_once('.').unwrap_or((s, ""));
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if whole.is_empty() || !digits(whole) || !digits(cents) || s.ends_with('.') {
        return Err("an amount like 19.99, without a currency sign".to_owned());
    }
    if cents.len() > exponent as usize {
        return Err(format!("at most {exponent} decimals"));
    }
    format!("{whole}{cents:0<width$}", width = exponent as usize)
        .parse()
        .map_err(|_| "the amount is too large".to_owned())
}

/// `["a", "b, c"]` → `a,"b, c"`.
#[must_use]
pub fn list(items: &[String]) -> String {
    if items.is_empty() {
        return String::new();
    }
    let line = line(items);
    line.strip_suffix('\n').unwrap_or(&line).to_owned()
}

fn parse_list(s: &str) -> Result<Vec<String>, ()> {
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .trim(csv::Trim::All)
        .from_reader(s.as_bytes());
    let Some(record) = reader.records().next() else {
        return Ok(Vec::new());
    };
    let mut seen = HashSet::new();
    Ok(record
        .map_err(|_| ())?
        .iter()
        .filter(|t| !t.is_empty() && seen.insert((*t).to_owned()))
        .map(str::to_owned)
        .collect())
}

/// `yes` or `no`.
#[must_use]
pub fn yes_no(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

/// One line of a file, with its line end.
#[must_use]
pub fn line<S: AsRef<str>>(cells: &[S]) -> String {
    let mut w = csv::Writer::from_writer(Vec::new());
    let written = w.write_record(cells.iter().map(|c| c.as_ref().as_bytes()));
    debug_assert!(written.is_ok(), "writing to memory");
    w.into_inner()
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .unwrap_or_default()
}
