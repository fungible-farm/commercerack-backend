//! The worker's periodic sweeps (reservation expiry, Stripe reconciliation), started by `run` against
//! real Postgres; Stripe is an in-process wiremock server. Run: `just api-test` (needs DATABASE_URL).

use std::future::Future;
use std::time::Duration;

use commercerack_core::new_id;
use commercerack_db::{MIGRATOR, tenant_tx};
use commercerack_jobs::{Bus, Sweeps, payments_tick, run, run_once};
use commercerack_payments::Config;
use commercerack_payments::ledger::{self, NewIntent};
use commercerack_payments::sweep::{SweepReport, Sweeper};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;
use wiremock::matchers::{method, path_regex};
use wiremock::{Mock, MockServer, ResponseTemplate};

const PI: &str = "pi_sweep_1";

fn cfg_at(base: &str) -> Config {
    Config {
        stripe_secret_key: "sk_test_123".into(),
        stripe_publishable_key: "pk_test_123".into(),
        stripe_webhook_secret: "whsec_test".into(),
        stripe_api_base: Some(base.into()),
        ..Config::default()
    }
}

/// Stripe stub: `POST /v1/payment_intents/{id}/cancel` → a canceled intent.
async fn stripe() -> MockServer {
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
    server
}

/// A shop with one unpaid open order created an hour ago (default location for `cancel`).
async fn shop_with_order(pool: &PgPool) -> (Uuid, Uuid) {
    let (shop, order) = (new_id(), new_id());
    sqlx::query("INSERT INTO shops (id, handle, name) VALUES ($1, 'sweep', 'Sweep Shop')")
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
    sqlx::query(
        "INSERT INTO orders (id, shop_id, number, email, currency, subtotal_minor, total_minor, created_at) \
         VALUES ($1, $2, 1001, 'ada@x.test', 'USD', 1999, 1999, now() - interval '1 hour')",
    )
    .bind(order)
    .bind(shop)
    .execute(pool)
    .await
    .expect("order");
    (shop, order)
}

async fn order_status(pool: &PgPool, order: Uuid) -> String {
    sqlx::query_scalar("SELECT status::text FROM orders WHERE id = $1")
        .bind(order)
        .fetch_one(pool)
        .await
        .expect("order")
}

async fn intent_status(pool: &PgPool) -> String {
    sqlx::query_scalar("SELECT status::text FROM payment_intents WHERE stripe_intent_id = $1")
        .bind(PI)
        .fetch_one(pool)
        .await
        .expect("intent")
}

/// Run the worker with `sweeps` until `done` resolves (or 15 s pass), then stop it.
async fn with_worker<F: Future<Output = bool>>(
    pool: &PgPool,
    sweeps: Sweeps,
    mut done: impl FnMut() -> F,
) -> bool {
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let worker = tokio::spawn(run(
        pool.clone(),
        Bus::Log,
        Duration::from_millis(50),
        sweeps,
        async move {
            let _ = stopped.await;
        },
    ));
    let mut ok = false;
    for _ in 0..150 {
        if done().await {
            ok = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let _ = stop.send(());
    tokio::time::timeout(Duration::from_secs(10), worker)
        .await
        .expect("worker stops")
        .expect("join")
        .expect("worker");
    ok
}

/// `run` starts the expiry loop for a non-zero `pending_ttl` and it cancels the expired unpaid order;
/// a zero TTL disables expiry (it would otherwise cancel every unpaid order at once).
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn worker_expires_pending_orders(pool: PgPool) {
    let (_, order) = shop_with_order(&pool).await;

    let zero = Sweeps {
        pending_ttl: Some(Duration::ZERO),
        ..Sweeps::default()
    };
    let mut polls = 0;
    let ran = with_worker(&pool, zero, || {
        polls += 1;
        let pool = pool.clone();
        let stop_after = polls > 20; // ~2 s: more than one expiry period (1 s)
        async move { stop_after || order_status(&pool, order).await == "cancelled" }
    })
    .await;
    assert!(ran, "worker ran");
    assert_eq!(
        order_status(&pool, order).await,
        "open",
        "zero TTL: no expiry"
    );

    let ttl = Sweeps {
        pending_ttl: Some(Duration::from_mins(1)),
        ..Sweeps::default()
    };
    let expired = with_worker(&pool, ttl, || {
        let pool = pool.clone();
        async move { order_status(&pool, order).await == "cancelled" }
    })
    .await;
    assert!(expired, "expiry loop cancelled the hour-old unpaid order");
}

/// `payments_tick` reports only a sweep that did something; `run` with Stripe configured runs the
/// payments loop, which cancels the open intent of a cancelled order with Stripe.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn worker_sweeps_payments(pool: PgPool) {
    let server = stripe().await;
    let cfg = cfg_at(&server.uri());
    let (shop, order) = shop_with_order(&pool).await;
    ledger::insert_intent(
        &pool,
        &NewIntent {
            id: new_id(),
            shop_id: shop,
            order_id: order,
            provider: commercerack_payments::ledger::Provider::Stripe,
            stripe_intent_id: PI.into(),
            amount_minor: 1999,
            currency: "USD".into(),
            livemode: false,
        },
    )
    .await
    .expect("intent");
    let sweeper = Sweeper::new(pool.clone(), &cfg).expect("sweeper");
    assert_eq!(
        payments_tick(&sweeper).await.expect("tick"),
        None,
        "open order: idle sweep reports nothing"
    );
    assert!(server.received_requests().await.expect("rec").is_empty());

    let mut tx = tenant_tx(&pool, shop).await.expect("tx");
    commercerack_order::cancel(&mut tx, shop, order, "test")
        .await
        .expect("cancel");
    tx.commit().await.expect("commit");

    let sweeps = Sweeps {
        payments: Some(cfg.clone()),
        ..Sweeps::default()
    };
    let swept = with_worker(&pool, sweeps, || {
        let pool = pool.clone();
        async move { intent_status(&pool).await == "canceled" }
    })
    .await;
    assert!(swept, "payments loop cancelled the intent");
    let cancels = server
        .received_requests()
        .await
        .expect("rec")
        .iter()
        .filter(|r| r.url.path() == format!("/v1/payment_intents/{PI}/cancel"))
        .count();
    assert_eq!(cancels, 1);

    // a sweep that acts is reported; the next (idle) one is not
    sqlx::query(
        "UPDATE payment_intents SET status = 'requires_payment_method' WHERE stripe_intent_id = $1",
    )
    .bind(PI)
    .execute(&pool)
    .await
    .expect("reopen");
    assert_eq!(
        payments_tick(&sweeper).await.expect("tick"),
        Some(SweepReport {
            cancelled: 1,
            refunded: 0,
            staff_refunds: 0,
            reconciled: 0
        })
    );
    assert_eq!(payments_tick(&sweeper).await.expect("tick"), None);
}

/// PR 6 follow-up: expired sessions are deleted (more than one batch), live ones stay.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn expired_sessions_are_purged(pool: PgPool) {
    let shop = new_id();
    sqlx::query("INSERT INTO shops (id, handle, name) VALUES ($1, 'purge', 'Purge Shop')")
        .bind(shop)
        .execute(&pool)
        .await
        .expect("shop");
    // 2500 expired (three batches) + 2 live
    sqlx::query(
        "INSERT INTO sessions (token_hash, shop_id, kind, subject_id, expires_at) \
         SELECT sha256(i::text::bytea), $1, 'customer', gen_random_uuid(), \
                CASE WHEN i <= 2500 THEN now() - interval '1 minute' ELSE now() + interval '1 hour' END \
         FROM generate_series(1, 2502) i",
    )
    .bind(shop)
    .execute(&pool)
    .await
    .expect("sessions");
    let n = commercerack_jobs::purge_sessions(&pool)
        .await
        .expect("purge");
    assert_eq!(n, 2500);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM sessions WHERE expires_at > now()")
        .fetch_one(&pool)
        .await
        .expect("count");
    let all: i64 = sqlx::query_scalar("SELECT count(*) FROM sessions")
        .fetch_one(&pool)
        .await
        .expect("count");
    assert_eq!((left, all), (2, 2), "live sessions kept");
    assert_eq!(
        commercerack_jobs::purge_sessions(&pool)
            .await
            .expect("again"),
        0
    );
}

/// The worker purges expired sessions on its own (no sweep config needed).
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn worker_purges_expired_sessions(pool: PgPool) {
    let shop = new_id();
    sqlx::query("INSERT INTO shops (id, handle, name) VALUES ($1, 'purgew', 'Purge W')")
        .bind(shop)
        .execute(&pool)
        .await
        .expect("shop");
    sqlx::query(
        "INSERT INTO sessions (token_hash, shop_id, kind, subject_id, expires_at) \
         VALUES (sha256('x'::bytea), $1, 'staff', gen_random_uuid(), now() - interval '1 second')",
    )
    .bind(shop)
    .execute(&pool)
    .await
    .expect("session");
    let p = pool.clone();
    let purged = with_worker(&pool, Sweeps::default(), || {
        let p = p.clone();
        async move {
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM sessions")
                .fetch_one(&p)
                .await
                .expect("count")
                == 0
        }
    })
    .await;
    assert!(purged, "worker purges expired sessions");
}

/// Carts changed 100 and 80 days ago; returns the newer one.
async fn two_carts(pool: &PgPool, shop: Uuid) -> Uuid {
    let kept = Uuid::new_v4();
    for (id, days) in [(Uuid::new_v4(), 100), (kept, 80)] {
        sqlx::query(
            "INSERT INTO carts (id, shop_id, email, currency, updated_at) \
             VALUES ($1, $2, 'ada@x.test', 'USD', now() - $3 * interval '1 day')",
        )
        .bind(id)
        .bind(shop)
        .bind(days)
        .execute(pool)
        .await
        .expect("cart");
    }
    kept
}

async fn carts(pool: &PgPool) -> Vec<Uuid> {
    sqlx::query_scalar("SELECT id FROM carts")
        .fetch_all(pool)
        .await
        .expect("carts")
}

/// `run` deletes old carts, and none with a limit of 0; so does one pass.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn old_carts_are_deleted(pool: PgPool) {
    let (shop, _) = shop_with_order(&pool).await;
    let kept = two_carts(&pool, shop).await;
    let limit = |cart_ttl_days| Sweeps {
        cart_ttl_days,
        ..Sweeps::default()
    };
    let off = run_once(&pool, &Bus::Log, &limit(0)).await.expect("pass");
    assert_eq!((off.carts, carts(&pool).await.len()), (0, 2));
    let mut polls = 0;
    with_worker(&pool, limit(0), || {
        polls += 1;
        async move { polls > 5 }
    })
    .await;
    assert_eq!(carts(&pool).await.len(), 2, "0 keeps them");

    let one = run_once(&pool, &Bus::Log, &limit(90)).await.expect("pass");
    assert_eq!((one.carts, carts(&pool).await), (1, vec![kept]));
    let gone = with_worker(&pool, limit(70), || {
        let pool = pool.clone();
        async move { carts(&pool).await.is_empty() }
    })
    .await;
    assert!(gone, "the worker's loop deletes too");
}
