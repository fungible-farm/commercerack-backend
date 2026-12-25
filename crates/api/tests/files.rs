//! Reports and CSV files of the admin, end to end against a real Postgres (sqlx::test: a fresh DB per test).

use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use commercerack_api::bootstrap::{NewShop, create_shop};
use commercerack_api::{AppState, app};
use commercerack_core::Currency;
use commercerack_core::config::Config;
use commercerack_db::MIGRATOR;
use commercerack_rules::sheet::Dataset;
use commercerack_transfer::{export, run_due};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

const PW: &str = "owner-password-123";
const OK: StatusCode = StatusCode::OK;
const NEW: StatusCode = StatusCode::CREATED;
const BAD: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;

struct T {
    app: Router,
    pool: PgPool,
    shop: Uuid,
    token: String,
}

impl T {
    async fn new(pool: PgPool) -> Self {
        Self::with(pool, "shop-a", Currency::USD).await
    }

    async fn with(pool: PgPool, handle: &str, currency: Currency) -> Self {
        let shop = create_shop(
            &pool,
            &NewShop {
                handle,
                name: handle,
                currency,
                domain: &format!("{handle}.test"),
                owner_email: "owner@x.test",
                owner_password: PW,
            },
        )
        .await
        .expect("shop");
        let cfg = Config {
            media_store: "memory:".into(),
            ..Config::default()
        };
        let app = app(AppState::new(pool.clone(), cfg).expect("state"));
        let mut t = Self {
            app,
            pool,
            shop,
            token: String::new(),
        };
        let login = json!({"shop": handle, "email": "owner@x.test", "password": PW});
        let v = t.send(OK, "POST", "/auth/login", Some(login)).await;
        v["token"].as_str().expect("token").clone_into(&mut t.token);
        t
    }

    async fn send(&self, want: StatusCode, method: &str, path: &str, body: Option<Value>) -> Value {
        let req = Request::builder()
            .method(method)
            .uri(format!("/admin/api/v1{path}"))
            .header("authorization", format!("Bearer {}", self.token))
            .header("content-type", "application/json")
            .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
            .expect("request");
        let res = self.app.clone().oneshot(req).await.expect("response");
        let status = res.status();
        let bytes = res.into_body().collect().await.expect("body").to_bytes();
        let v = serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| json!(String::from_utf8_lossy(&bytes)));
        assert_eq!(status, want, "{method} {path}: {v}");
        v
    }

    async fn get(&self, path: &str) -> Value {
        self.send(OK, "GET", path, None).await
    }

    async fn sql(&self, sql: &'static str) {
        sqlx::raw_sql(sql).execute(&self.pool).await.expect(sql);
    }

    async fn check(&self, dataset: &str, csv: &str) -> Value {
        let body = json!({"dataset": dataset, "file_name": "a.csv", "csv": csv});
        self.send(NEW, "POST", "/imports", Some(body)).await
    }

    /// Check a file, run it to the end.
    async fn import(&self, dataset: &str, csv: &str) -> Value {
        let i = self.check(dataset, csv).await;
        for _ in 0..50 {
            let page = self.run(&i).await;
            if page["status"] == "done" {
                return page;
            }
        }
        panic!("the import does not get done: {i}");
    }

    async fn run(&self, import: &Value) -> Value {
        let path = format!("/imports/{}/run", import["id"].as_str().expect("id"));
        self.send(OK, "POST", &path, None).await
    }

    /// All pages of an export.
    async fn export(&self, dataset: &str) -> String {
        let mut csv = String::new();
        let mut path = format!("/exports/{dataset}");
        for _ in 0..100 {
            let v = self.send(OK, "POST", &path, None).await;
            csv.push_str(v["csv"].as_str().expect("csv"));
            let Some(next) = v["next"].as_str() else {
                return csv;
            };
            path = format!("/exports/{dataset}?after={next}");
        }
        panic!("the export of {dataset} does not end");
    }

    /// The number of pages and the same file, read one product, variant, customer or order at a time.
    async fn export_by_one(&self, dataset: Dataset) -> (i64, String) {
        let mut tx = commercerack_db::tenant_tx(&self.pool, self.shop)
            .await
            .expect("tx");
        let (mut csv, mut after) = (String::new(), None);
        for pages in 1..50 {
            let page = export::page(&mut tx, dataset, after, 1)
                .await
                .expect("page");
            csv.push_str(&page.csv);
            after = page.next;
            if after.is_none() {
                return (pages, csv);
            }
        }
        panic!("the export does not end");
    }

    /// An order placed at `at` (UTC): `quantity` × 10.00 tees, with the given amounts.
    async fn order(&self, number: i64, at: &str, quantity: i32, refunded: i64) -> Uuid {
        let id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO orders (id, shop_id, number, email, currency, subtotal_minor, shipping_minor, tax_minor, \
               discount_minor, total_minor, paid_minor, refunded_minor, financial_status, created_at) \
             VALUES ($1, $2, $3, 'ada@x.test', 'USD', $4 * 1000, 500, 100, 200, $4 * 1000 + 400, $4 * 1000 + 400, $5, 'paid', $6::timestamptz)",
        )
        .bind(id)
        .bind(self.shop)
        .bind(number)
        .bind(quantity)
        .bind(refunded)
        .bind(at)
        .execute(&self.pool)
        .await
        .expect("order");
        sqlx::query(
            "INSERT INTO order_lines (id, shop_id, order_id, variant_id, product_id, sku, title, variant_title, unit_price_minor, quantity, total_minor) \
             SELECT $1, $2, $3, v.id, v.product_id, 'TEE', 'Tee', 'Default', 1000, $4, $4 * 1000 \
             FROM (SELECT 1) one LEFT JOIN variants v ON v.sku = 'TEE' AND v.shop_id = $2",
        )
        .bind(Uuid::now_v7())
        .bind(self.shop)
        .bind(id)
        .bind(quantity)
        .execute(&self.pool)
        .await
        .expect("line");
        id
    }
}

/// `changed`, `unchanged`, `failed` of an import.
fn counts(v: &Value) -> [i64; 3] {
    ["changed", "unchanged", "failed"].map(|k| v[k].as_i64().expect(k))
}

/// `line column: message` of an import's problems.
fn problems(v: &Value) -> Vec<String> {
    v["errors"]
        .as_array()
        .expect("errors")
        .iter()
        .map(|e| {
            format!(
                "{} {}: {}",
                e["line"],
                e["column"].as_str().expect("column"),
                e["message"].as_str().expect("message")
            )
        })
        .collect()
}

const TEE: &str = "handle,title,status,sku,price\ntee,Tee,active,TEE,10.00\n";

// ------------------------------------------------------------------ reports

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn sales_are_summed_in_the_shops_time_zone(pool: PgPool) {
    let t = T::new(pool).await;
    t.sql("UPDATE shops SET timezone = 'Australia/Sydney'")
        .await; // UTC+11 in January
    t.order(1, "2026-01-31T12:59:59Z", 1, 0).await; // 23:59:59 on 31 January
    t.order(2, "2026-01-31T13:00:00Z", 2, 900).await; // midnight, 1 February
    t.order(3, "2026-02-02T12:59:59Z", 3, 0).await; // the last second of 2 February
    t.order(4, "2026-02-02T13:00:00Z", 4, 0).await; // 3 February
    let cancelled = t.order(5, "2026-02-01T00:00:00Z", 5, 0).await;
    sqlx::query("UPDATE orders SET status = 'cancelled' WHERE id = $1")
        .bind(cancelled)
        .execute(&t.pool)
        .await
        .expect("cancel");

    let r = t.get("/reports/sales?from=2026-02-01&to=2026-02-02").await;
    let row = |start: &str, items: i64, refunded: i64| {
        let n = i64::from(items > 0);
        json!({"start": start, "orders": n, "items": items, "subtotal_minor": items * 1000,
            "shipping_minor": n * 500, "tax_minor": n * 100, "discount_minor": n * 200,
            "total_minor": items * 1000 + n * 400, "refunded_minor": refunded,
            "net_minor": items * 1000 + n * 400 - refunded})
    };
    assert_eq!(
        r["rows"],
        json!([row("2026-02-01", 2, 900), row("2026-02-02", 3, 0)])
    );
    assert_eq!(
        r["total"],
        json!({"orders": 2, "items": 5, "subtotal_minor": 5000, "shipping_minor": 1000, "tax_minor": 200,
            "discount_minor": 400, "total_minor": 5800, "refunded_minor": 900, "net_minor": 4900})
    );
    assert_eq!(r["previous"]["items"], 1, "30 and 31 January");
    assert_eq!(
        (&r["timezone"], &r["currency"]),
        (&json!("Australia/Sydney"), &json!("USD"))
    );
    assert_eq!(
        r["waiting"],
        json!({"to_ship": 4, "partly_shipped": 0, "unpaid": 0, "to_capture": 0, "out_of_stock": 0})
    );
    t.sql(
        "UPDATE orders SET fulfillment_status = 'partially_fulfilled' WHERE number = 1; \
           UPDATE orders SET financial_status = 'pending' WHERE number = 2; \
           UPDATE orders SET financial_status = 'authorized' WHERE number = 3",
    )
    .await;
    assert_eq!(
        t.get("/reports/sales").await["waiting"],
        json!({"to_ship": 1, "partly_shipped": 1, "unpaid": 1, "to_capture": 1, "out_of_stock": 0})
    );

    let starts = |v: &Value| {
        v["rows"]
            .as_array()
            .expect("rows")
            .iter()
            .map(|r| {
                (
                    r["start"].as_str().expect("s").to_owned(),
                    r["items"].as_i64().expect("n"),
                )
            })
            .collect::<Vec<_>>()
    };
    let r = t
        .get("/reports/sales?from=2026-01-31&to=2026-02-03&by=month")
        .await;
    assert_eq!(
        starts(&r),
        [("2026-01-01".into(), 1), ("2026-02-01".into(), 9)]
    );
    let r = t
        .get("/reports/sales?from=2026-01-31&to=2026-02-03&by=week")
        .await;
    assert_eq!(
        starts(&r),
        [("2026-01-26".into(), 3), ("2026-02-02".into(), 7)]
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn report_ranges(pool: PgPool) {
    let t = T::new(pool).await;
    let r = t.get("/reports/sales").await;
    let rows = r["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), 30, "30 days up to today");
    assert_eq!(
        (&rows[0]["start"], &rows[29]["start"]),
        (&r["from"], &r["to"])
    );

    let week = t.get("/reports/sales?to=2026-03-07&days=7").await;
    assert_eq!(week["from"], "2026-03-01");
    let own = t.get("/reports/sales?from=2026-03-02&to=2026-03-07&days=7");
    assert_eq!(own.await["from"], "2026-03-02", "from wins");
    t.send(BAD, "GET", "/reports/sales?days=0", None).await;

    let days = |n: usize, want| {
        let t = &t;
        async move {
            let from = chrono::NaiveDate::from_ymd_opt(2026, 1, 1).expect("day");
            let to = from + chrono::Days::new(n as u64 - 1);
            t.send(
                want,
                "GET",
                &format!("/reports/sales?from={from}&to={to}"),
                None,
            )
            .await["rows"]
                .as_array()
                .map(Vec::len)
        }
    };
    assert_eq!(days(1, OK).await, Some(1));
    assert_eq!(days(400, OK).await, Some(400));
    days(401, BAD).await;
    let get = |want, q: &'static str| t.send(want, "GET", q, None);
    get(BAD, "/reports/sales?from=2026-01-02&to=2026-01-01").await;
    get(OK, "/reports/products?from=2016-01-01&to=2026-01-07").await; // 3660 days
    get(BAD, "/reports/products?from=2016-01-01&to=2026-01-08").await;
    get(OK, "/reports/stock?days=365").await;
    get(BAD, "/reports/stock?days=366").await;
    get(BAD, "/reports/stock?days=0").await;
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn products_stock_and_discounts_are_reported(pool: PgPool) {
    let t = T::new(pool).await;
    t.import(
        "products",
        &format!("{TEE}mug,Mug,active,MUG,5.00\nold,Old,archived,OLD,1.00\n"),
    )
    .await;
    t.import("stock", "sku,available\nTEE,10\nMUG,0\nOLD,7\n")
        .await;
    let now = chrono::Utc::now().to_rfc3339();
    let first = t.order(1, &now, 3, 0).await;
    t.order(2, &now, 2, 0).await;
    let back = sqlx::query(
        "WITH r AS (INSERT INTO refunds (id, shop_id, order_id, method, amount_minor, actor, status) \
           SELECT gen_random_uuid(), shop_id, id, 'manual', 1000, 'x', s FROM orders, unnest(ARRAY['succeeded', 'failed']) s WHERE id = $1 RETURNING *) \
         INSERT INTO refund_lines (shop_id, refund_id, order_line_id, quantity) \
           SELECT r.shop_id, r.id, l.id, 1 FROM r JOIN order_lines l ON l.order_id = r.order_id",
    )
    .bind(first)
    .execute(&t.pool)
    .await
    .expect("refunds");
    assert_eq!(back.rows_affected(), 2);

    let r = t.get("/reports/products").await;
    assert_eq!(r["rows"].as_array().expect("rows").len(), 1);
    let row = &r["rows"][0];
    assert_eq!(
        json!([
            row["title"],
            row["sku"],
            row["orders"],
            row["quantity"],
            row["returned"],
            row["sales_minor"]
        ]),
        json!(["Tee", "TEE", 2, 5, 1, 5000])
    );
    assert!(row["product_id"].is_string());
    assert_eq!(
        (&r["quantity"], &r["sales_minor"]),
        (&json!(5), &json!(5000))
    );

    let r = t.get("/reports/stock").await;
    let shown: Vec<Value> = r["rows"]
        .as_array()
        .expect("rows")
        .iter()
        .map(|r| {
            json!([
                r["sku"],
                r["available"],
                r["sold"],
                r["days_left"],
                r["value_minor"]
            ])
        })
        .collect();
    assert_eq!(
        shown,
        [
            json!(["TEE", 10, 5, 60, 10000]),
            json!(["MUG", 0, 0, null, 0])
        ]
    );
    assert_eq!(
        (&r["units"], &r["value_minor"]),
        (&json!(10), &json!(10000))
    );
    assert_eq!(
        t.get("/reports/sales").await["waiting"]["out_of_stock"],
        1,
        "the mug"
    );

    let code = json!({"code": "TEN", "kind": "percentage", "value": 1000});
    t.send(NEW, "POST", "/discount_codes", Some(code)).await;
    t.sql(
        "INSERT INTO discount_redemptions (id, shop_id, discount_id, order_id, amount_minor) \
           SELECT gen_random_uuid(), o.shop_id, d.id, o.id, 200 FROM orders o, discount_codes d",
    )
    .await;
    let r = t.get("/reports/discounts").await;
    assert_eq!(
        r["rows"],
        json!([{"code": "TEN", "orders": 2, "discount_minor": 400, "total_minor": 5800}])
    );
    assert_eq!(r["discount_minor"], 400);
}

// ------------------------------------------------------------------ files

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn bad_rows_are_listed_and_nothing_changes_until_confirmed(pool: PgPool) {
    let t = T::new(pool).await;
    let csv = "email,first_name,shoe\na@x.test,Ada,1\nnobody,,\nb@x.test,Bo,\na@x.test,,\n@,,\n";
    let i = t.check("customers", csv).await;
    assert_eq!(
        problems(&i),
        [
            "3 email: an email address",
            "5 email: already on line 2",
            "6 email: an email address"
        ]
    );
    assert_eq!(
        json!([
            i["status"],
            i["rows"],
            i["units"],
            i["error_count"],
            i["ignored_columns"],
            i["author"],
            i["file_name"]
        ]),
        json!(["checked", 5, 2, 3, ["shoe"], "owner@x.test", "a.csv"])
    );
    assert_eq!(t.get("/customers").await, json!([]));
    // a worker leaves it alone too
    let done = run_due(&t.pool, Duration::from_mins(1), 100).await;
    assert_eq!(done.expect("pass"), 0);
    assert_eq!(t.get("/customers").await, json!([]));

    let audited = || async {
        sqlx::query_scalar::<_, String>(
            "SELECT action FROM audit_log WHERE action LIKE '%import%' ORDER BY id",
        )
        .fetch_all(&t.pool)
        .await
        .expect("audit")
    };
    let both = ["POST /imports", "POST /imports/{id}/run"];
    let done = t.run(&i).await;
    assert_eq!(
        (&done["status"], counts(&done)),
        (&json!("done"), [2, 0, 0])
    );
    assert_eq!(audited().await, both, "who confirmed it");
    assert!(done["finished_at"].is_string());
    assert_eq!(t.get("/customers").await.as_array().expect("c").len(), 2);
    // again: nothing
    assert_eq!(counts(&t.run(&i).await), [2, 0, 0]);
    assert_eq!(t.get("/imports").await[0]["id"], i["id"]);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM import_rows")
        .fetch_one(&t.pool)
        .await
        .expect("count");
    assert_eq!(left, 0, "personal data does not stay");

    let gone = format!("/imports/{}", Uuid::now_v7());
    t.send(StatusCode::NOT_FOUND, "GET", &gone, None).await;
    t.send(StatusCode::NOT_FOUND, "POST", &format!("{gone}/run"), None)
        .await;
    assert_eq!(audited().await, both, "one entry, however often it runs");
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn files_that_cannot_be_used(pool: PgPool) {
    let t = T::new(pool).await;
    let refused = |dataset: &'static str, csv: String| {
        let body = json!({"dataset": dataset, "file_name": "a.csv", "csv": csv});
        t.send(BAD, "POST", "/imports", Some(body))
    };
    refused("stock", String::new()).await;
    refused("staff", "email\n".into()).await;
    let max = 4 * 1024 * 1024;
    let csv = |n: usize| format!("email,x\na@x.test,{}", "x".repeat(n - 17));
    let v = refused("customers", csv(max + 1)).await;
    assert!(v.to_string().contains("4 MB"), "{v}");
    assert_eq!(csv(max).len(), max);
    assert_eq!(t.check("customers", &csv(max)).await["rows"], 1);
    t.send(StatusCode::NOT_FOUND, "POST", "/exports/staff", None)
        .await;

    // names the shop does not have
    t.import("products", TEE).await;
    let i = t
        .check(
            "stock",
            "sku,variant_id,location,available\nTEE,,,1\nNO,,,1\nTEE,x,,1\nTEE,,Moon,1\n",
        )
        .await;
    assert_eq!(
        problems(&i),
        [
            "3 sku: no variant has this",
            "4 variant_id: no variant has this",
            "5 location: no location has this name"
        ]
    );
    assert_eq!(i["units"], 1);
    let i = t.check("orders", "number,tracking\n77,A\n").await;
    assert_eq!(problems(&i), ["2 number: no order has this number"]);
    let i = t.run(&i).await;
    assert_eq!((&i["status"], counts(&i)), (&json!("done"), [0, 0, 0]));
}

/// A shop with every kind of cell: exported, imported again, nothing changes, not even a timestamp.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn an_export_imported_again_changes_nothing(pool: PgPool) {
    let t = T::new(pool).await;
    let shirt = json!({
        "title": "Shirt \"Été\"", "handle": "shirt", "description": "=SUM(1)\nline two, with comma", "status": "active",
        "vendor": "-A", "product_type": "Shirts", "tags": ["b, c", "a"], "seo_title": "'=x", "seo_description": " spaced ",
        "options": [{"name": "Size", "values": ["S", "M"]}, {"name": "Colour", "values": ["Red"]}],
        "variants": [
            {"title": "Own title", "sku": "S-1", "barcode": "0012", "price_minor": 1999, "compare_at_minor": 2500, "weight_g": 200, "options": ["S", "Red"], "inventory_quantity": 4},
            {"price_minor": 5, "options": ["M", "Red"], "track_inventory": false, "allow_backorder": true}
        ]
    });
    t.send(NEW, "POST", "/products", Some(shirt)).await;
    t.import("products", &format!("{TEE}bare,Bare,draft,,0\n"))
        .await;
    t.send(NEW, "POST", "/locations", Some(json!({"name": "Shed"})))
        .await;
    t.import("stock", "sku,location,available\nTEE,,8\nTEE,Shed,-2\n")
        .await;
    let ada = json!({"email": "ada@x.test", "first_name": "=Ada", "phone": "+61 4", "accepts_marketing": true});
    let ada = t.send(NEW, "POST", "/customers", Some(ada)).await;
    let page = format!("/customers/{}", ada["id"].as_str().expect("id"));
    t.send(OK, "PATCH", &page, Some(json!({"tags": ["vip", "-x"]})))
        .await;
    // an account next to guest orders with the same email
    t.sql(
        "INSERT INTO customers (id, shop_id, email, password_hash, first_name) \
           SELECT gen_random_uuid(), shop_id, email, 'x', 'Account' FROM customers",
    )
    .await;
    let order = t.order(1, "2026-01-01T00:00:00Z", 2, 0).await;
    t.order(2, "2026-01-02T00:00:00Z", 1, 0).await;
    let line: Uuid = sqlx::query_scalar("SELECT id FROM order_lines WHERE order_id = $1")
        .bind(order)
        .fetch_one(&t.pool)
        .await
        .expect("line");
    t.sql("UPDATE order_lines SET variant_id = NULL").await; // shipping leaves the stock alone
    let ship = |tracking: &str| {
        Some(
            json!({"tracking": tracking, "carrier": "Post", "lines": [{"line_id": line, "quantity": 1}]}),
        )
    };
    let path = format!("/orders/{order}/fulfillments");
    t.send(OK, "POST", &path, ship("T1")).await;
    t.send(OK, "POST", &path, ship("T2")).await;

    let state = || async {
        let mut all = Vec::new();
        for sql in [
            "SELECT to_jsonb(p)::text FROM products p ORDER BY id",
            "SELECT to_jsonb(v)::text FROM variants v ORDER BY id",
            "SELECT to_jsonb(o)::text FROM product_options o ORDER BY id",
            "SELECT to_jsonb(i)::text FROM inventory_items i ORDER BY id",
            "SELECT to_jsonb(l)::text FROM inventory_levels l ORDER BY inventory_item_id, location_id",
            "SELECT to_jsonb(a)::text FROM inventory_adjustments a ORDER BY id",
            "SELECT to_jsonb(c)::text FROM customers c ORDER BY id",
            "SELECT to_jsonb(o)::text FROM orders o ORDER BY id",
            "SELECT to_jsonb(f)::text FROM fulfillments f ORDER BY id",
        ] {
            let rows: Vec<String> = sqlx::query_scalar(sql).fetch_all(&t.pool).await.expect(sql);
            assert!(!rows.is_empty(), "{sql}");
            all.extend(rows);
        }
        all
    };
    let before = state().await;
    for (dataset, units) in [
        (Dataset::Products, 3),
        (Dataset::Stock, 4),
        (Dataset::Customers, 1),
        (Dataset::Orders, 2),
    ] {
        let (pages, paged) = t.export_by_one(dataset).await;
        let name = json!(dataset);
        let dataset = name.as_str().expect("name");
        let csv = t.export(dataset).await;
        assert_eq!(paged, csv);
        assert!(pages >= units, "{dataset}: {pages} pages");
        let i = t.import(dataset, &csv).await;
        assert_eq!(problems(&i), [] as [&str; 0], "{csv}");
        assert_eq!(counts(&i), [0, units, 0], "{csv}");
    }
    assert_eq!(state().await, before);
    let csv = t.export("customers").await;
    assert_eq!(csv.lines().count(), 2, "one row per email: {csv}");
    assert!(csv.contains(",Account,"), "{csv}");
    let csv = t.export("orders").await;
    let first = "1,2026-01-01T00:00:00Z,open,paid,fulfilled,ada@x.test,,,2,USD,20.00,2.00,5.00,1.00,24.00,24.00,0.00,\"T1, T2\",\"Post, Post\"";
    assert_eq!(csv.lines().nth(1), Some(first));
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn products_are_added_and_changed(pool: PgPool) {
    let t = T::new(pool).await;
    let i = t
        .import(
            "products",
            "handle,title,status,tags,option1_name,option1_value,sku,price,compare_at_price,weight_g,barcode,track_inventory,allow_backorder\n\
             tea,Tea,active,\"hot,green\",Size,S,T-S,5.00,6.00,100,b1,no,yes\n\
             tea,,,,,M,T-M,7.50,,,,,\n",
        )
        .await;
    assert_eq!(counts(&i), [1, 0, 0]);
    let tea = |v: &Value| v["items"][0].clone();
    let p = tea(&t.get("/products").await);
    assert_eq!(
        json!([
            p["title"],
            p["status"],
            p["tags"],
            p["options"][0]["name"],
            p["options"][0]["values"]
        ]),
        json!(["Tea", "active", ["hot", "green"], "Size", ["S", "M"]])
    );
    let variants = |p: &Value| -> Vec<Value> {
        p["variants"]
            .as_array()
            .expect("v")
            .iter()
            .map(|v| {
                json!([
                    v["title"],
                    v["sku"],
                    v["price"]["amount_minor"],
                    v["compare_at_price"]["amount_minor"],
                    v["weight_g"],
                    v["barcode"]
                ])
            })
            .collect()
    };
    assert_eq!(
        variants(&p),
        [
            json!(["S", "T-S", 500, 600, 100, "b1"]),
            json!(["M", "T-M", 750, null, 0, null])
        ]
    );
    assert_eq!(p["variants"][0]["available"], Value::Null, "not tracked");
    assert_eq!(p["variants"][1]["available"], 0);

    // only what the file has: a price by SKU, a new title, one more size
    let i = t
        .import("products", "handle,sku,price\ntea,T-M,8.00\n")
        .await;
    assert_eq!(counts(&i), [1, 0, 0]);
    let i = t.import("products", "handle,title\ntea,Tea 2\n").await;
    assert_eq!(
        (counts(&i), problems(&i).len()),
        ([0, 0, 1], 1),
        "which variant?"
    );
    let i = t
        .import(
            "products",
            "handle,title,vendor,product_type,seo_title,seo_description,description,status,option1_name,option1_value,sku,price,compare_at_price,barcode\n\
             tea,Tea 2,V,Drinks,ST,SD,D,draft,size,L,T-L,9.00,,\ntea,,,,,,,,,S,T-S,5.00,,\n",
        )
        .await;
    assert_eq!(counts(&i), [1, 0, 0]);
    let p = tea(&t.get("/products").await);
    assert_eq!(
        variants(&p),
        [
            json!(["S", "T-S", 500, null, 100, null]),
            json!(["M", "T-M", 800, null, 0, null]),
            json!(["L", "T-L", 900, null, 0, null])
        ]
    );
    assert_eq!(p["options"][0]["values"], json!(["S", "M", "L"]));
    assert_eq!(
        json!([
            p["title"],
            p["vendor"],
            p["product_type"],
            p["seo_title"],
            p["seo_description"],
            p["description"],
            p["status"],
            p["tags"]
        ]),
        json!([
            "Tea 2",
            "V",
            "Drinks",
            "ST",
            "SD",
            "D",
            "draft",
            ["hot", "green"]
        ])
    );

    // what cannot be saved is named; the rest goes on
    let i = t
        .import(
            "products",
            "handle,title,option1_name,option1_value,sku,price\n\
             tea,Tea 2,Colour,Red,T-R,1\nmug,Mug,,,T-S,1\ncup,Cup,,,CUP,1\n",
        )
        .await;
    assert_eq!(counts(&i), [1, 0, 2]);
    assert_eq!(
        problems(&i),
        [
            "2 : the product has other options; change them on its page first",
            "3 : another product has this SKU"
        ]
    );
    let i = t.import("products", "handle,title\nnew,New\n").await;
    assert_eq!(problems(&i), ["2 : line 2: a new variant needs a price"]);
    let i = t.import("products", "handle,price\nnew,1\n").await;
    assert_eq!(problems(&i), ["2 : a new product needs a title"]);
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn stock_customers_and_shipments_are_applied(pool: PgPool) {
    let t = T::new(pool).await;
    t.import("products", &format!("{TEE}mug,Mug,active,MUG,5.00\n"))
        .await;
    t.sql("UPDATE inventory_items i SET tracked = false FROM variants v WHERE v.id = i.variant_id AND v.sku = 'MUG'")
        .await;
    let i = t.import("stock", "sku,available\nTEE,5\nMUG,1\n").await;
    assert_eq!(counts(&i), [1, 0, 1]);
    assert_eq!(
        problems(&i),
        ["3 : the stock of this variant is not tracked"]
    );
    let variant: String = sqlx::query_scalar("SELECT id::text FROM variants WHERE sku = 'TEE'")
        .fetch_one(&t.pool)
        .await
        .expect("variant");
    let view = t.get(&format!("/variants/{variant}/inventory")).await;
    let history = &view["history"];
    assert_eq!(
        json!([
            history[0]["available_delta"],
            history[0]["actor"],
            history[0]["reference"]
        ]),
        json!([5, "owner@x.test", "import"])
    );
    let i = t
        .import("stock", &format!("variant_id,available\n{variant},6\n"))
        .await;
    assert_eq!(counts(&i), [1, 0, 0]);

    let i = t
        .import(
            "customers",
            "email,first_name,phone,accepts_marketing,tags\nada@x.test, Ada ,1,yes,\"VIP,new\"\nbo@x.test,,,,\n",
        )
        .await;
    assert_eq!(counts(&i), [2, 0, 0]);
    let i = t
        .import(
            "customers",
            "email,last_name,phone\nada@x.test,L,\nbo@x.test,,\n",
        )
        .await;
    assert_eq!(counts(&i), [1, 1, 0]);
    let c = &t.get("/customers?q=ada").await[0];
    assert_eq!(
        json!([
            c["first_name"],
            c["last_name"],
            c["phone"],
            c["accepts_marketing"],
            c["tags"]
        ]),
        json!(["Ada", "L", null, true, ["new", "vip"]])
    );

    t.sql("UPDATE inventory_levels SET committed = 9").await;
    let sent = t.order(1, "2026-01-01T00:00:00Z", 1, 0).await;
    let dropped = t.order(2, "2026-01-01T00:00:00Z", 1, 0).await;
    t.send(
        OK,
        "POST",
        &format!("/orders/{dropped}/cancel"),
        Some(json!({"reason": "x"})),
    )
    .await;
    t.order(3, "2026-01-01T00:00:00Z", 1, 0).await;
    let i = t
        .import(
            "orders",
            "number,tracking,carrier\n1,AB,Post\n2,CD,Post\n3,,Post\n",
        )
        .await;
    assert_eq!(counts(&i), [1, 1, 1]);
    assert_eq!(problems(&i)[0].split(':').next(), Some("3 "));
    let o = t.get(&format!("/orders/{sent}")).await;
    assert_eq!(o["fulfillment_status"], "fulfilled");
    let sent = &o["fulfillments"][0];
    assert_eq!(
        json!([sent["tracking"], sent["carrier"]]),
        json!(["AB", "Post"])
    );
    let i = t.import("orders", "number,tracking\n1,AB\n").await;
    assert_eq!(counts(&i), [0, 1, 0]);
    let i = t.import("orders", "number,tracking\n1,XY\n").await;
    assert_eq!(
        problems(&i),
        ["2 : already shipped with another tracking number"]
    );
}

/// Passes that stop after a batch, or die inside one, lose and repeat nothing. `CRK_IMPORT_ROWS=10000` for
/// the size of the acceptance test.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn an_import_survives_passes_that_stop(pool: PgPool) {
    let rows: i64 = std::env::var("CRK_IMPORT_ROWS").map_or(700, |n| n.parse().expect("number"));
    let t = T::new(pool).await;
    let mut csv = "email,first_name\n".to_owned();
    for n in 0..rows {
        std::fmt::Write::write_fmt(&mut csv, format_args!("c{n}@x.test,N{n}\n")).expect("write");
    }
    let i = t.check("customers", &csv).await;
    let id: Uuid = i["id"].as_str().expect("id").parse().expect("uuid");
    let first = t.run(&i).await;
    assert_eq!(
        (&first["status"], counts(&first)),
        (&json!("running"), [100, 0, 0])
    );

    // dies inside a batch: its transaction never commits
    let mut tx = commercerack_db::tenant_tx(&t.pool, t.shop)
        .await
        .expect("tx");
    assert!(
        commercerack_transfer::step(&mut tx, t.shop, id, 100)
            .await
            .expect("step")
    );
    // meanwhile a second pass finds it taken
    let busy = t.run(&i).await;
    assert_eq!(counts(&busy), [100, 0, 0]);
    drop(tx);

    // out of time at once, then a pass that finishes
    let pass = |budget| run_due(&t.pool, budget, 100);
    // far more than it takes, and still an end if a pass never gets done
    let ample = Duration::from_secs(30 + rows.unsigned_abs() / 50);
    assert_eq!(pass(Duration::ZERO).await.expect("pass"), 0);
    let batches = usize::try_from((rows - 100) / 100).expect("n");
    assert_eq!(pass(ample).await.expect("pass"), batches);
    assert_eq!(pass(ample).await.expect("pass"), 0);

    let done = t.run(&i).await;
    assert_eq!(
        (&done["status"], counts(&done)),
        (&json!("done"), [rows, 0, 0])
    );
    let (n, distinct): (i64, i64) =
        sqlx::query_as("SELECT count(*), count(DISTINCT email) FROM customers")
            .fetch_one(&t.pool)
            .await
            .expect("count");
    assert_eq!((n, distinct), (rows, rows));

    let csv = t.export("customers").await;
    assert_eq!(i64::try_from(csv.lines().count()).expect("n"), rows + 1);
    assert_eq!(csv.matches("email,first_name").count(), 1);
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn files_belong_to_one_shop_and_do_not_outlive_their_use(pool: PgPool) {
    let t = T::new(pool.clone()).await;
    let other = T::with(pool, "shop-b", Currency::JPY).await;
    let i = t.check("customers", "email\nada@x.test\nbo@x.test\n").await;
    let path = format!("/imports/{}", i["id"].as_str().expect("id"));
    other.send(StatusCode::NOT_FOUND, "GET", &path, None).await;
    assert_eq!(other.get("/imports").await, json!([]));
    // no decimals in yen
    let v = other.check("products", TEE).await;
    assert_eq!(problems(&v), ["2 price: at most 0 decimals"]);

    // erasing a customer also takes them out of a waiting file
    let ada = json!({"email": "ada@x.test"});
    let ada = t.send(NEW, "POST", "/customers", Some(ada)).await;
    let page = format!("/customers/{}", ada["id"].as_str().expect("id"));
    t.send(StatusCode::NO_CONTENT, "DELETE", &page, None).await;
    let left = || async {
        sqlx::query_scalar::<_, String>("SELECT data->>'email' FROM import_rows ORDER BY n")
            .fetch_all(&t.pool)
            .await
            .expect("rows")
    };
    assert_eq!(left().await, ["bo@x.test"]);

    // unconfirmed for a day
    let pass = || run_due(&t.pool, Duration::from_mins(1), 100);
    t.sql("UPDATE imports SET created_at = now() - interval '23 hours'")
        .await;
    pass().await.expect("pass");
    assert_eq!(left().await.len(), 1);
    t.sql("UPDATE imports SET created_at = now() - interval '25 hours'")
        .await;
    pass().await.expect("pass");
    assert_eq!(left().await.len(), 0);
    assert_eq!(t.get("/imports").await, json!([]));
}
