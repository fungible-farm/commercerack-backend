//! The long-running worker: relay loop and imports, against real Postgres. Run: `just api-test`.

use std::time::Duration;

use commercerack_core::new_id;
use commercerack_db::{MIGRATOR, tenant_tx};
use commercerack_events::{Topic, publish};
use commercerack_jobs::{Bus, Sweeps, run};
use sqlx::PgPool;
use uuid::Uuid;

async fn shop(pool: &PgPool) -> Uuid {
    let shop = new_id();
    sqlx::query("INSERT INTO shops (id, handle, name) VALUES ($1, 'mail', 'Mail Shop')")
        .bind(shop)
        .execute(pool)
        .await
        .expect("shop");
    shop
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

/// An import nobody drives from a browser is finished by the worker.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn worker_finishes_imports(pool: PgPool) {
    let shop = shop(&pool).await;
    running_import(&pool, shop).await;
    let worker = tokio::spawn(run(
        pool.clone(),
        Bus::Log,
        Duration::from_millis(50),
        Sweeps::default(),
        std::future::pending(),
    ));
    let mut status = String::new();
    for _ in 0..200 {
        status = sqlx::query_scalar("SELECT status FROM imports")
            .fetch_one(&pool)
            .await
            .expect("status");
        if status == "done" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    worker.abort();
    assert_eq!(status, "done");
}

/// Events that arrive while the worker is idle are relayed, and the worker stops when told to.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn worker_relays_until_shutdown(pool: PgPool) {
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let worker = tokio::spawn(run(
        pool.clone(),
        Bus::Log,
        Duration::from_millis(50),
        Sweeps::default(),
        async move {
            let _ = stopped.await;
        },
    ));
    tokio::time::sleep(Duration::from_millis(200)).await;
    let shop = shop(&pool).await;
    let mut tx = tenant_tx(&pool, shop).await.expect("tx");
    publish(&mut tx, shop, Topic::OrderCreated, new_id())
        .await
        .expect("publish");
    tx.commit().await.expect("commit");
    let mut left = 1_i64;
    for _ in 0..200 {
        left = sqlx::query_scalar("SELECT count(*) FROM outbox_events WHERE dispatched_at IS NULL")
            .fetch_one(&pool)
            .await
            .expect("count");
        if left == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(left, 0);
    assert!(!worker.is_finished(), "it keeps running");
    stop.send(()).expect("stop");
    tokio::time::timeout(Duration::from_secs(10), worker)
        .await
        .expect("stops")
        .expect("join")
        .expect("ok");
}
