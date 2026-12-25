//! Rows of `imports`, `import_rows` and `import_errors`.

use commercerack_core::money::{Currency, parse_currency};
use commercerack_core::{Error, new_id};
use commercerack_db::{DbResultExt, Tx};
use commercerack_rules::sheet::{Checked, Dataset, Record, RowError, Unit};
use uuid::Uuid;

use crate::Import;

pub async fn currency(tx: &mut Tx) -> Result<Currency, Error> {
    let code: String = sqlx::query_scalar(
        "SELECT currency FROM shops WHERE id = current_setting('app.shop_id')::uuid",
    )
    .fetch_one(&mut **tx)
    .await
    .db()?;
    parse_currency(&code)
}

/// Decimals of the shop's currency.
pub async fn exponent(tx: &mut Tx) -> Result<u32, Error> {
    Ok(currency(tx).await?.exponent().unwrap_or(0).into())
}

/// Units that name a variant, location or order the shop does not have.
pub async fn unknown(tx: &mut Tx, units: &[Unit]) -> Result<Vec<RowError>, Error> {
    let line = |u: &Unit| i32::try_from(u.line).unwrap_or(i32::MAX);
    let mut stock: (Vec<i32>, Vec<String>, Vec<String>, Vec<String>) = Default::default();
    let mut orders: (Vec<i32>, Vec<i64>) = Default::default();
    for u in units {
        match &u.record {
            Record::Stock(s) => {
                stock.0.push(line(u));
                stock.1.push(s.variant_id.clone());
                stock.2.push(s.sku.clone());
                stock.3.push(s.location.clone());
            }
            Record::Shipment(s) => {
                orders.0.push(line(u));
                orders.1.push(s.number);
            }
            Record::Product(_) | Record::Customer(_) => {}
        }
    }
    let found: Vec<(i32, String, String)> = sqlx::query_as(
        "SELECT r.line, CASE WHEN v.known THEN 'location' WHEN r.id = '' THEN 'sku' ELSE 'variant_id' END, \
                CASE WHEN v.known THEN 'no location has this name' ELSE 'no variant has this' END \
         FROM unnest($1::int[], $2::text[], $3::text[], $4::text[]) AS r(line, id, sku, location) \
         CROSS JOIN LATERAL (SELECT CASE WHEN r.id = '' THEN EXISTS (SELECT 1 FROM variants WHERE sku = r.sku) \
                                    ELSE EXISTS (SELECT 1 FROM variants WHERE id::text = r.id) END AS known) v \
         WHERE NOT v.known OR (r.location <> '' AND NOT EXISTS (SELECT 1 FROM locations WHERE lower(name) = lower(r.location))) \
         UNION ALL SELECT o.line, 'number', 'no order has this number' FROM unnest($5::int[], $6::bigint[]) AS o(line, number) \
         WHERE NOT EXISTS (SELECT 1 FROM orders WHERE orders.number = o.number)",
    )
    .bind(stock.0)
    .bind(stock.1)
    .bind(stock.2)
    .bind(stock.3)
    .bind(orders.0)
    .bind(orders.1)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    Ok(found.into_iter().map(problem).collect())
}

fn problem((line, column, message): (i32, String, String)) -> RowError {
    RowError {
        line: u32::try_from(line).unwrap_or_default(),
        column,
        message,
    }
}

pub async fn insert(
    tx: &mut Tx,
    shop_id: Uuid,
    author: &str,
    dataset: Dataset,
    file_name: &str,
    c: &Checked,
) -> Result<Uuid, Error> {
    let count = |n: usize| i32::try_from(n).map_err(|_| Error::invalid("too many rows"));
    let id = new_id();
    sqlx::query(
        "INSERT INTO imports (id, shop_id, dataset, file_name, author, rows, units, ignored) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(id)
    .bind(shop_id)
    .bind(dataset.as_str())
    .bind(file_name.chars().take(255).collect::<String>())
    .bind(author)
    .bind(count(c.rows)?)
    .bind(count(c.units.len())?)
    .bind(&c.ignored)
    .execute(&mut **tx)
    .await
    .db()?;
    let mut lines = Vec::with_capacity(c.units.len());
    let mut data = Vec::with_capacity(c.units.len());
    for u in &c.units {
        lines.push(i32::try_from(u.line).unwrap_or(i32::MAX));
        data.push(serde_json::to_value(&u.record).map_err(|e| Error::Internal(e.to_string()))?);
    }
    sqlx::query(
        "INSERT INTO import_rows (shop_id, import_id, n, line, data) \
         SELECT $1, $2, n, line, data FROM unnest($3::int[], $4::jsonb[]) WITH ORDINALITY AS r(line, data, n)",
    )
    .bind(shop_id)
    .bind(id)
    .bind(lines)
    .bind(data)
    .execute(&mut **tx)
    .await
    .db()?;
    add_errors(tx, shop_id, id, &c.errors).await?;
    Ok(id)
}

async fn add_errors(
    tx: &mut Tx,
    shop_id: Uuid,
    id: Uuid,
    errors: &[RowError],
) -> Result<(), Error> {
    sqlx::query(
        "INSERT INTO import_errors (shop_id, import_id, line, column_name, message) \
         SELECT $1, $2, * FROM unnest($3::int[], $4::text[], $5::text[])",
    )
    .bind(shop_id)
    .bind(id)
    .bind(
        errors
            .iter()
            .map(|e| i32::try_from(e.line).unwrap_or(i32::MAX))
            .collect::<Vec<_>>(),
    )
    .bind(errors.iter().map(|e| e.column.clone()).collect::<Vec<_>>())
    .bind(errors.iter().map(|e| e.message.clone()).collect::<Vec<_>>())
    .execute(&mut **tx)
    .await
    .db()?;
    Ok(())
}

const SELECT: &str = "SELECT i.*, (SELECT count(*) FROM import_errors e WHERE e.import_id = i.id) AS error_count FROM imports i";

pub async fn list(tx: &mut Tx) -> Result<Vec<Import>, Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} ORDER BY i.id DESC LIMIT 50"
    )))
    .fetch_all(&mut **tx)
    .await
    .db()
}

pub async fn get(tx: &mut Tx, id: Uuid) -> Result<Import, Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT} WHERE i.id = $1")))
        .bind(id)
        .fetch_optional(&mut **tx)
        .await
        .db()?
        .ok_or(Error::NotFound)
}

pub async fn errors(tx: &mut Tx, id: Uuid, limit: i64) -> Result<Vec<RowError>, Error> {
    let rows: Vec<(i32, String, String)> = sqlx::query_as(
        "SELECT line, column_name, message FROM import_errors WHERE import_id = $1 ORDER BY line, id LIMIT $2",
    )
    .bind(id)
    .bind(limit)
    .fetch_all(&mut **tx)
    .await
    .db()?;
    Ok(rows.into_iter().map(problem).collect())
}

/// Hold a running import until the transaction ends; its author.
pub async fn claim(tx: &mut Tx, id: Uuid) -> Result<Option<String>, Error> {
    sqlx::query_scalar(
        "SELECT author FROM imports WHERE id = $1 AND status = 'running' FOR UPDATE SKIP LOCKED",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .db()
}

pub async fn next(
    tx: &mut Tx,
    id: Uuid,
    limit: i64,
) -> Result<Vec<(i32, i32, serde_json::Value)>, Error> {
    sqlx::query_as("SELECT n, line, data FROM import_rows WHERE import_id = $1 ORDER BY n LIMIT $2")
        .bind(id)
        .bind(limit)
        .fetch_all(&mut **tx)
        .await
        .db()
}

/// What a batch did.
#[derive(Debug, Default)]
pub struct Done {
    /// `import_rows.n` of its last unit.
    pub last: Option<i32>,
    pub changed: i32,
    pub unchanged: i32,
    /// One per unit that failed.
    pub errors: Vec<RowError>,
}

/// Drop the batch's units, count them, and finish the import when none are left.
pub async fn advance(tx: &mut Tx, shop_id: Uuid, id: Uuid, d: &Done) -> Result<(), Error> {
    add_errors(tx, shop_id, id, &d.errors).await?;
    sqlx::query("DELETE FROM import_rows WHERE import_id = $1 AND n <= $2")
        .bind(id)
        .bind(d.last)
        .execute(&mut **tx)
        .await
        .db()?;
    let left = "EXISTS (SELECT 1 FROM import_rows WHERE import_id = $1)";
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE imports SET changed = changed + $2, unchanged = unchanged + $3, failed = failed + $4, \
           status = CASE WHEN {left} THEN status ELSE 'done' END, \
           finished_at = CASE WHEN {left} THEN NULL ELSE now() END WHERE id = $1"
    )))
    .bind(id)
    .bind(d.changed)
    .bind(d.unchanged)
    .bind(i32::try_from(d.errors.len()).unwrap_or(i32::MAX))
    .execute(&mut **tx)
    .await
    .db()?;
    Ok(())
}

/// Drop files nobody confirmed within a day; the imports still running, oldest first.
pub async fn prune(tx: &mut Tx) -> Result<Vec<Uuid>, Error> {
    sqlx::query(
        "DELETE FROM imports WHERE status = 'checked' AND created_at < now() - interval '1 day'",
    )
    .execute(&mut **tx)
    .await
    .db()?;
    sqlx::query_scalar("SELECT id FROM imports WHERE status = 'running' ORDER BY id")
        .fetch_all(&mut **tx)
        .await
        .db()
}
