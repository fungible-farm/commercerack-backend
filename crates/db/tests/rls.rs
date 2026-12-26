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

/// PR 6 follow-up: an FK between two tenant tables must carry `shop_id` on both sides, so a row can
/// never point at another shop's row (RLS hides it but would not stop the reference).
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn tenant_fks_include_shop_id(pool: PgPool) {
    let bad: Vec<String> = sqlx::query_scalar(
        "SELECT c.conrelid::regclass::text || '.' || c.conname::text FROM pg_constraint c \
         JOIN pg_attribute ls ON ls.attrelid = c.conrelid AND ls.attname = 'shop_id' \
         JOIN pg_attribute rs ON rs.attrelid = c.confrelid AND rs.attname = 'shop_id' \
         WHERE c.contype = 'f' AND c.connamespace = 'public'::regnamespace \
           AND NOT (ls.attnum = ANY (c.conkey) AND rs.attnum = ANY (c.confkey)) ORDER BY 1",
    )
    .fetch_all(&pool)
    .await
    .expect("query");
    assert!(bad.is_empty(), "tenant FKs without shop_id: {bad:?}");
}

/// PR 6 follow-up: request code (crk_app) cannot read or write sessions / API keys (looked up by the
/// login role before the tenant is known), sees only its own shop and may only bump `order_seq`.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn crk_app_grants_are_narrow(pool: PgPool) {
    let (a, b) = (shop(&pool, "shop-a").await, shop(&pool, "shop-b").await);
    for (sql, what) in [
        ("SELECT count(*) FROM sessions", "read sessions"),
        ("DELETE FROM sessions", "delete sessions"),
        ("SELECT count(*) FROM api_keys", "read api_keys"),
        ("UPDATE api_keys SET revoked_at = now()", "revoke api keys"),
        ("UPDATE shops SET currency = 'EUR'", "change the currency"),
        ("UPDATE shops SET handle = 'x'", "change the handle"),
        (
            "INSERT INTO shop_domains (domain, shop_id) VALUES ('x.test', gen_random_uuid())",
            "claim a domain for another shop",
        ),
        ("DELETE FROM shops", "delete shops"),
        (
            "INSERT INTO shops (id, handle, name) VALUES (gen_random_uuid(), 'zz', 'z')",
            "create shops",
        ),
        ("DELETE FROM stripe_events", "delete stripe_events"),
        ("UPDATE audit_log SET action = 'x'", "rewrite the audit log"),
        ("DELETE FROM audit_log", "delete the audit log"),
        (
            "SELECT count(*) FROM oidc_revocations",
            "read oidc_revocations",
        ),
        (
            "INSERT INTO oidc_revocations (issuer, subject, event_type) VALUES ('i', 's', 'e')",
            "write oidc_revocations",
        ),
        (
            "SELECT count(*) FROM oidc_webhook_events",
            "read oidc_webhook_events",
        ),
        (
            "DELETE FROM oidc_webhook_events",
            "delete oidc_webhook_events",
        ),
        (
            "UPDATE shop_domains SET is_primary = false",
            "edit shop_domains",
        ),
        (
            "SELECT count(*) FROM stripe_unparsed_events",
            "read stripe_unparsed_events",
        ),
        (
            "INSERT INTO data_migrations (name) VALUES ('x')",
            "write data_migrations",
        ),
    ] {
        let mut tx = tenant_tx(&pool, a).await.expect("tx");
        let r = sqlx::query(sql).execute(&mut *tx).await;
        let denied =
            matches!(&r, Err(sqlx::Error::Database(e)) if e.code().as_deref() == Some("42501"));
        assert!(denied, "crk_app may not {what}: {r:?}");
    }
    let mut tx = tenant_tx(&pool, a).await.expect("tx");
    let ids: Vec<uuid::Uuid> = sqlx::query_scalar("SELECT id FROM shops")
        .fetch_all(&mut *tx)
        .await
        .expect("shops");
    assert_eq!(ids, [a], "only its own shop is visible");
    let n = sqlx::query("UPDATE shops SET order_seq = order_seq + 1 WHERE id = ANY($1)")
        .bind([a, b])
        .execute(&mut *tx)
        .await
        .expect("order_seq")
        .rows_affected();
    assert_eq!(n, 1, "bumps only its own order_seq");
    // shop settings (admin): its own row
    let n = sqlx::query("UPDATE shops SET name = 'x' WHERE id = ANY($1)")
        .bind([a, b])
        .execute(&mut *tx)
        .await
        .expect("name")
        .rows_affected();
    assert_eq!(n, 1, "renames only itself");
}
