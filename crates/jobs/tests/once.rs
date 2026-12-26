//! `run_once`: one bounded worker pass against real Postgres; Stripe is wiremock. Run: `just api-test` (needs DATABASE_URL).

use std::time::Duration;

use commercerack_core::new_id;
use commercerack_db::{MIGRATOR, tenant_tx};
use commercerack_events::{Topic, publish};
use commercerack_jobs::{Bus, PassReport, Sweeps, run_once};
use commercerack_payments::Config;
use commercerack_payments::ledger::{self, NewIntent};
use serde_json::{Value, json};
use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use uuid::Uuid;
use wiremock::matchers::{method, path_regex};
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn shop(pool: &PgPool) -> Uuid {
    let shop = new_id();
    sqlx::query("INSERT INTO shops (id, handle, name) VALUES ($1, 'once', 'Once Shop')")
        .bind(shop)
        .execute(pool)
        .await
        .expect("shop");
    sqlx::query(
        "INSERT INTO locations (id, shop_id, name, is_default) VALUES ($1, $2, 'Default', true)",
    )
    .bind(new_id())
    .bind(shop)
    .execute(pool)
    .await
    .expect("location");
    shop
}

async fn emit(pool: &PgPool, shop: Uuid, topics: &[Topic]) {
    let mut tx = tenant_tx(pool, shop).await.expect("tx");
    for t in topics {
        publish(&mut tx, shop, *t, new_id()).await.expect("publish");
    }
    tx.commit().await.expect("commit");
}

/// An unpaid open order created an hour ago.
async fn stale_order(pool: &PgPool, shop: Uuid) -> Uuid {
    let order = new_id();
    sqlx::query(
        "INSERT INTO orders (id, shop_id, number, email, currency, subtotal_minor, total_minor, created_at) \
         VALUES ($1, $2, 1001, 'ada@x.test', 'USD', 1999, 1999, now() - interval '1 hour')",
    )
    .bind(order)
    .bind(shop)
    .execute(pool)
    .await
    .expect("order");
    order
}

async fn order_status(pool: &PgPool, order: Uuid) -> String {
    sqlx::query_scalar("SELECT status::text FROM orders WHERE id = $1")
        .bind(order)
        .fetch_one(pool)
        .await
        .expect("order")
}

async fn waiting(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM outbox_events WHERE dispatched_at IS NULL")
        .fetch_one(pool)
        .await
        .expect("count")
}

/// A confirmed import of one customer.
async fn running_import(pool: &PgPool, shop: Uuid) {
    sqlx::query(
        "WITH i AS (INSERT INTO imports (id, shop_id, dataset, file_name, author, status, rows, units) \
           VALUES (gen_random_uuid(), $1, 'customers', 'a.csv', 'owner', 'running', 1, 1) RETURNING id) \
         INSERT INTO import_rows (shop_id, import_id, n, line, data) \
           SELECT $1, id, 1, 2, '{\"kind\": \"customer\", \"email\": \"ada@x.test\"}' FROM i",
    )
    .bind(shop)
    .execute(pool)
    .await
    .expect("import");
}

async fn expired_session(pool: &PgPool, shop: Uuid) {
    sqlx::query(
        "INSERT INTO sessions (token_hash, shop_id, kind, subject_id, expires_at) \
         VALUES (sha256('x'::bytea), $1, 'staff', gen_random_uuid(), now() - interval '1 second')",
    )
    .bind(shop)
    .execute(pool)
    .await
    .expect("session");
}

/// A login that owns nothing: only a member of the three group roles, as production should log in.
async fn narrow_login(owner: &PgPool) {
    sqlx::query(
        "DO $$ BEGIN CREATE ROLE crk_test_worker LOGIN PASSWORD 'crk-test-worker'; \
         EXCEPTION WHEN duplicate_object OR unique_violation THEN NULL; END $$",
    )
    .execute(owner)
    .await
    .expect("role");
    sqlx::query("GRANT crk_app, crk_relay, crk_platform TO crk_test_worker")
        .execute(owner)
        .await
        .expect("grant");
}

/// One pass as a login without table rights of its own, on a pool of ONE connection (a Lambda instance), does
/// all the work and returns; the next pass finds nothing.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn one_pass_does_everything(_: PgPoolOptions, db: PgConnectOptions) {
    let one = || {
        PgPoolOptions::new()
            .max_connections(1)
            .acquire_timeout(Duration::from_secs(5))
    };
    let pool = one().connect_with(db.clone()).await.expect("pool");
    narrow_login(&pool).await;
    let login = db.username("crk_test_worker").password("crk-test-worker");
    let worker = one().connect_with(login).await.expect("worker pool");
    let shop = shop(&pool).await;
    let order = stale_order(&pool, shop).await;
    expired_session(&pool, shop).await;
    running_import(&pool, shop).await;
    emit(&pool, shop, &[Topic::OrderCreated, Topic::OrderPaid]).await;
    let sweeps = Sweeps {
        pending_ttl: Some(Duration::from_mins(30)),
        ..Sweeps::default()
    };
    let report = run_once(&worker, &Bus::Log, &sweeps).await.expect("pass");
    assert_eq!(
        report,
        PassReport {
            expired: 1,
            relayed: 3, // + order.cancelled from the expiry
            sessions: 1,
            imports: 1,
            ..PassReport::default()
        }
    );
    assert_eq!(order_status(&pool, order).await, "cancelled");
    assert_eq!(waiting(&pool).await, 0);

    let idle = run_once(&worker, &Bus::Log, &sweeps)
        .await
        .expect("idle pass");
    assert_eq!(idle, PassReport::default());
}

/// `CRK_ORDER_PENDING_TTL=0` disables expiry here too (it would otherwise cancel every unpaid order).
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn zero_ttl_expires_nothing(pool: PgPool) {
    let shop = shop(&pool).await;
    let order = stale_order(&pool, shop).await;
    let sweeps = Sweeps {
        pending_ttl: Some(Duration::ZERO),
        ..Sweeps::default()
    };
    let report = run_once(&pool, &Bus::Log, &sweeps).await.expect("pass");
    assert_eq!(report.expired, 0);
    assert_eq!(order_status(&pool, order).await, "open");
}

/// A pass relays more than one batch.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn a_pass_relays_several_batches(pool: PgPool) {
    let shop = shop(&pool).await;
    emit(&pool, shop, &[Topic::OrderCreated; 201]).await;
    let report = run_once(&pool, &Bus::Log, &Sweeps::default())
        .await
        .expect("pass");
    assert_eq!((report.relayed, waiting(&pool).await), (201, 0));
}

/// A failing step is reported by name and does not starve the others.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn a_failing_step_does_not_stop_the_rest(pool: PgPool) {
    let shop = shop(&pool).await;
    expired_session(&pool, shop).await;
    emit(&pool, shop, &[Topic::OrderCreated]).await;
    sqlx::query("ALTER TABLE orders RENAME COLUMN paid_minor TO paid_minor_gone")
        .execute(&pool)
        .await
        .expect("break expiry");
    let sweeps = Sweeps {
        pending_ttl: Some(Duration::from_mins(30)),
        ..Sweeps::default()
    };
    let e = run_once(&pool, &Bus::Log, &sweeps)
        .await
        .expect_err("fails");
    assert_eq!(e.to_string(), "worker pass: expiry failed (see log)");
    assert_eq!(waiting(&pool).await, 0, "still relayed");
    let sessions: i64 = sqlx::query_scalar("SELECT count(*) FROM sessions")
        .fetch_one(&pool)
        .await
        .expect("count");
    assert_eq!(sessions, 0, "sessions still purged");
}

async fn intent(pool: &PgPool, shop: Uuid, order: Uuid, id: &str) {
    ledger::insert_intent(
        pool,
        &NewIntent {
            id: new_id(),
            shop_id: shop,
            order_id: order,
            provider: commercerack_payments::ledger::Provider::Stripe,
            stripe_intent_id: id.into(),
            amount_minor: 1999,
            currency: "USD".into(),
            livemode: false,
        },
    )
    .await
    .expect("intent");
}

/// The pass that expires an order also closes its Stripe intent, so a payment form left open cannot take
/// money until the next pass. A later pass reports what the payments sweep did.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn expiry_closes_the_intent_in_the_same_pass(pool: PgPool) {
    let server = MockServer::start().await;
    let fixture: Value = serde_json::from_str(include_str!(
        "../../payments/tests/fixtures/objects/payment_intent.json"
    ))
    .expect("fixture");
    Mock::given(method("POST"))
        .and(path_regex(r"^/v1/payment_intents/[^/]+/cancel$"))
        .respond_with(move |req: &wiremock::Request| {
            let mut o = fixture.clone();
            o["id"] = json!(req.url.path().split('/').nth(3).unwrap_or_default());
            o["status"] = json!("canceled");
            ResponseTemplate::new(200).set_body_json(o)
        })
        .mount(&server)
        .await;
    let shop = shop(&pool).await;
    let order = stale_order(&pool, shop).await;
    intent(&pool, shop, order, "pi_once_1").await;
    let sweeps = Sweeps {
        pending_ttl: Some(Duration::from_mins(30)),
        payments: Some(Config {
            stripe_secret_key: "sk_test_123".into(),
            stripe_api_base: Some(server.uri()),
            ..Config::default()
        }),
        ..Sweeps::default()
    };
    let report = run_once(&pool, &Bus::Log, &sweeps).await.expect("pass");
    assert_eq!((report.expired, report.payments.cancelled), (1, 0));
    let status: String = sqlx::query_scalar("SELECT status::text FROM payment_intents")
        .fetch_one(&pool)
        .await
        .expect("intent");
    assert_eq!(status, "canceled");

    sqlx::query("UPDATE payment_intents SET status = 'requires_payment_method'")
        .execute(&pool)
        .await
        .expect("reopen");
    let report = run_once(&pool, &Bus::Log, &sweeps).await.expect("pass");
    assert_eq!((report.expired, report.payments.cancelled), (0, 1));
}
