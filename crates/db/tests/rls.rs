//! Tenant isolation: RLS must hide other shops' rows inside tenant_tx, and fail closed without a tenant.
use commercerack_core::new_id;
use commercerack_db::{MIGRATOR, tenant_tx};
use sqlx::PgPool;

async fn shop(pool: &PgPool, handle: &str) -> uuid::Uuid {
    let id = new_id();
    sqlx::query("INSERT INTO shops (id, handle, name) VALUES ($1, $2, $2)")
        .bind(id)
        .bind(handle)
        .execute(pool)
        .await
        .expect("shop");
    id
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn rls_isolates_tenants(pool: PgPool) {
    let (a, b) = (shop(&pool, "shop-a").await, shop(&pool, "shop-b").await);
    for (s, h) in [(a, "a-product"), (b, "b-product")] {
        let mut tx = tenant_tx(&pool, s).await.expect("tx");
        sqlx::query("INSERT INTO products (id, shop_id, handle, title) VALUES ($1, $2, $3, $3)")
            .bind(new_id())
            .bind(s)
            .bind(h)
            .execute(&mut *tx)
            .await
            .expect("insert");
        tx.commit().await.expect("commit");
    }
    let mut tx = tenant_tx(&pool, a).await.expect("tx");
    let handles: Vec<String> = sqlx::query_scalar("SELECT handle::text FROM products")
        .fetch_all(&mut *tx)
        .await
        .expect("select");
    assert_eq!(handles, ["a-product"]);
    // WITH CHECK: cannot write into another tenant
    let cross =
        sqlx::query("INSERT INTO products (id, shop_id, handle, title) VALUES ($1, $2, 'x', 'x')")
            .bind(new_id())
            .bind(b)
            .execute(&mut *tx)
            .await;
    assert!(cross.is_err(), "cross-tenant insert must fail");
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn rls_fails_closed_without_tenant(pool: PgPool) {
    let a = shop(&pool, "shop-a").await;
    let mut tx = tenant_tx(&pool, a).await.expect("tx");
    sqlx::query("INSERT INTO products (id, shop_id, handle, title) VALUES ($1, $2, 'p', 'p')")
        .bind(new_id())
        .bind(a)
        .execute(&mut *tx)
        .await
        .expect("insert");
    tx.commit().await.expect("commit");
    let mut tx = pool.begin().await.expect("tx");
    sqlx::query("SET LOCAL ROLE crk_app")
        .execute(&mut *tx)
        .await
        .expect("role");
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM products")
        .fetch_one(&mut *tx)
        .await
        .expect("count");
    assert_eq!(n, 0);
}

/// Every table with a shop_id column must have RLS forced (guards future migrations).
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn every_tenant_table_has_forced_rls(pool: PgPool) {
    let missing: Vec<String> = sqlx::query_scalar(
        "SELECT c.relname::text FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
         JOIN pg_attribute a ON a.attrelid = c.oid AND a.attname = 'shop_id' \
         WHERE n.nspname = 'public' AND c.relkind = 'r' \
           AND c.relname NOT IN ('shop_domains', 'sessions', 'api_keys') \
           AND NOT (c.relrowsecurity AND c.relforcerowsecurity) ORDER BY 1",
    )
    .fetch_all(&pool)
    .await
    .expect("query");
    assert!(missing.is_empty(), "tables without forced RLS: {missing:?}");
}
