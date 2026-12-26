//! Outbox against real Postgres: tx atomicity, RLS, cross-tenant relay, SKIP LOCKED.
//! Run: `just api-test` (needs DATABASE_URL).

use commercerack_core::new_id;
use commercerack_db::{MIGRATOR, tenant_tx};
use commercerack_events::{OutboxEvent, Topic, claim, for_aggregate, mark_dispatched, publish};
use sqlx::PgPool;
use uuid::Uuid;

async fn shop(pool: &PgPool, handle: &str) -> Uuid {
    let id = new_id();
    sqlx::query("INSERT INTO shops (id, handle, name) VALUES ($1, $2, $2)")
        .bind(id)
        .bind(handle)
        .execute(pool)
        .await
        .expect("shop");
    id
}

async fn emit(pool: &PgPool, shop: Uuid, agg: Uuid, commit: bool) {
    let mut tx = tenant_tx(pool, shop).await.expect("tx");
    publish(&mut tx, shop, Topic::OrderCreated, agg)
        .await
        .expect("publish");
    if commit {
        tx.commit().await.expect("commit");
    } else {
        tx.rollback().await.expect("rollback");
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn publish_is_transactional_and_tenant_scoped(pool: PgPool) {
    let (a, b) = (shop(&pool, "aa").await, shop(&pool, "bb").await);
    let agg = new_id();
    emit(&pool, a, agg, false).await;
    emit(&pool, a, agg, true).await;
    emit(&pool, b, agg, true).await;
    let mut tx = tenant_tx(&pool, a).await.expect("tx");
    let mine = for_aggregate(&mut tx, agg).await.expect("list");
    assert_eq!(mine.len(), 1, "rolled-back event absent; shop b hidden");
    assert_eq!(mine[0].shop_id, a);
    assert_eq!(mine[0].topic, "order.created");
    // request code cannot forge another tenant's event or rewrite history
    let forged = publish(&mut tx, b, Topic::OrderPaid, agg).await;
    assert!(forged.is_err(), "RLS WITH CHECK rejects foreign shop_id");
    drop(tx);
    let mut tx = tenant_tx(&pool, a).await.expect("tx");
    let upd = sqlx::query("UPDATE outbox_events SET dispatched_at = now()")
        .execute(&mut *tx)
        .await;
    assert!(upd.is_err(), "crk_app has no UPDATE on the outbox");
}

/// Claim and mark, as the relay does when every event was accepted.
async fn drain(tx: &mut commercerack_db::Tx, limit: i64) -> Vec<OutboxEvent> {
    let rows = claim(tx, limit).await.expect("claim");
    let ids: Vec<Uuid> = rows.iter().map(|e| e.id).collect();
    mark_dispatched(tx, &ids).await.expect("mark");
    rows
}

/// The table has no room for customer data: a new column must be argued for here.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn rows_hold_ids_only(pool: PgPool) {
    let columns: Vec<String> = sqlx::query_scalar(
        "SELECT column_name::text FROM information_schema.columns \
         WHERE table_schema = 'public' AND table_name = 'outbox_events' ORDER BY 1",
    )
    .fetch_all(&pool)
    .await
    .expect("columns");
    assert_eq!(
        columns,
        [
            "aggregate_id",
            "created_at",
            "dispatched_at",
            "emailed_at",
            "id",
            "shop_id",
            "topic",
            "updated_at"
        ]
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn drain_is_cross_tenant_once_and_skip_locked(pool: PgPool) {
    let (a, b) = (shop(&pool, "aa").await, shop(&pool, "bb").await);
    for s in [a, b, a] {
        emit(&pool, s, new_id(), true).await;
    }
    // two relays at once: disjoint batches
    let mut t1 = pool.begin().await.expect("t1");
    let mut t2 = pool.begin().await.expect("t2");
    let x = drain(&mut t1, 2).await;
    let y = drain(&mut t2, 2).await;
    assert_eq!((x.len(), y.len()), (2, 1));
    assert!(x.iter().all(|e| y.iter().all(|f| f.id != e.id)));
    assert!(x[0].id < x[1].id, "oldest first");
    // a rolled-back drain re-delivers
    t2.rollback().await.expect("rb");
    t1.commit().await.expect("c");
    let mut t3 = pool.begin().await.expect("t3");
    let again = drain(&mut t3, 10).await;
    assert_eq!(
        again.iter().map(|e| e.id).collect::<Vec<_>>(),
        y.iter().map(|e| e.id).collect::<Vec<_>>()
    );
    let shops: std::collections::HashSet<Uuid> =
        x.iter().chain(&again).map(|e| e.shop_id).collect();
    assert_eq!(shops.len(), 2, "relay sees every tenant");
    t3.commit().await.expect("c3");
    let mut t4 = pool.begin().await.expect("t4");
    assert_eq!(drain(&mut t4, 10).await, vec![]);
}
