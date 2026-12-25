//! Outbox → relay → apalis → email, against real Postgres; mail via lettre's stub transport.
//! Run: `just api-test` (needs DATABASE_URL).

use std::time::Duration;

use commercerack_core::new_id;
use commercerack_db::{MIGRATOR, tenant_tx};
use commercerack_events::{Topic, publish};
use commercerack_jobs::{NOTIFY_QUEUE, relay_once, run, setup};
use commercerack_notify::Mailer;
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

fn order() -> Value {
    serde_json::from_str(include_str!("../../notify/tests/fixtures/order.json")).expect("fixture")
}

async fn shop_with_events(pool: &PgPool, topics: &[Topic]) -> (Uuid, Vec<Uuid>) {
    let shop = new_id();
    sqlx::query("INSERT INTO shops (id, handle, name) VALUES ($1, 'mail', 'Mail Shop')")
        .bind(shop)
        .execute(pool)
        .await
        .expect("shop");
    let mut tx = tenant_tx(pool, shop).await.expect("tx");
    let mut ids = Vec::new();
    for t in topics {
        ids.push(
            publish(&mut tx, shop, *t, new_id(), &order())
                .await
                .expect("publish"),
        );
    }
    tx.commit().await.expect("commit");
    (shop, ids)
}

async fn jobs(pool: &PgPool) -> Vec<(String, String)> {
    sqlx::query_as("SELECT idempotency_key, status FROM apalis.jobs WHERE job_type = $1 ORDER BY idempotency_key")
        .bind(NOTIFY_QUEUE)
        .fetch_all(pool)
        .await
        .expect("jobs")
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn relay_enqueues_each_mail_event_once(pool: PgPool) {
    setup(&pool).await.expect("apalis setup");
    let (_, ids) = shop_with_events(
        &pool,
        &[Topic::OrderCreated, Topic::OrderCancelled, Topic::OrderPaid],
    )
    .await;
    assert_eq!(relay_once(&pool, 100).await.expect("relay"), 3);
    assert_eq!(relay_once(&pool, 100).await.expect("relay"), 0, "drained");
    let keys: Vec<String> = jobs(&pool).await.into_iter().map(|j| j.0).collect();
    let mut want = vec![ids[0].to_string(), ids[2].to_string()]; // cancelled sends no mail
    want.sort();
    assert_eq!(keys, want);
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
    let (shop, _) = shop_with_events(&pool, &[]).await;
    running_import(&pool, shop).await;
    let worker = tokio::spawn(run(
        pool.clone(),
        Mailer::stub("orders@shop.test").expect("mailer"),
        Duration::from_millis(50),
        commercerack_jobs::Sweeps::default(),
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

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn worker_sends_emails(pool: PgPool) {
    let mailer = Mailer::stub("orders@shop.test").expect("mailer");
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let worker = tokio::spawn(run(
        pool.clone(),
        mailer.clone(),
        Duration::from_millis(50),
        commercerack_jobs::Sweeps::default(),
        async move {
            let _ = stopped.await;
        },
    ));
    // events arrive while the worker is idle (woken by NOTIFY, not by startup fetch)
    tokio::time::sleep(Duration::from_millis(500)).await;
    let (_, ids) = shop_with_events(&pool, &[Topic::OrderCreated, Topic::OrderFulfilled]).await;
    let mut sent = Vec::new();
    for _ in 0..200 {
        sent = mailer.sent().await;
        if sent.len() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let _ = stop.send(());
    let _ = tokio::time::timeout(Duration::from_secs(10), worker).await;
    let dbg: Vec<(String, i32, Option<Value>)> =
        sqlx::query_as("SELECT status, attempts, last_result FROM apalis.jobs")
            .fetch_all(&pool)
            .await
            .expect("dbg");
    assert_eq!(sent.len(), 2, "both emails delivered; jobs: {dbg:?}");
    let all = sent.join("\n");
    assert!(all.contains("Mail Shop: order #1001 confirmed"), "{all}");
    assert!(
        all.contains("has shipped") && all.contains("1Z999AA10123456784"),
        "{all}"
    );
    for id in ids {
        assert!(all.contains(&format!("<{id}@commercerack>")));
    }
    let statuses: Vec<String> = jobs(&pool).await.into_iter().map(|j| j.1).collect();
    assert!(statuses.iter().all(|s| s == "Done"), "{statuses:?}");
}
