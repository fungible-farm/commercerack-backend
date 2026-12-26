//! Tenant isolation: RLS must hide other shops' rows inside tenant_tx, and fail closed without a tenant.
use commercerack_core::{Error, new_id};
use commercerack_db::{MIGRATOR, map_err, tenant_tx};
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

/// Every tenant tx has its limits, they end with it, and running into one is `Busy`, not a server fault.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn tenant_transactions_have_limits(pool: PgPool) {
    const LIMITS: &str = "SELECT current_user::text, current_setting('statement_timeout'), \
        current_setting('lock_timeout'), current_setting('idle_in_transaction_session_timeout')";
    type Limits = (String, String, String, String);
    let a = shop(&pool, "shop-a").await;
    let mut tx = tenant_tx(&pool, a).await.expect("tx");
    let (role, statement, lock, idle): Limits = sqlx::query_as(LIMITS)
        .fetch_one(&mut *tx)
        .await
        .expect("in");
    assert_eq!(
        [&*role, &*statement, &*lock, &*idle],
        ["crk_app", "15s", "5s", "30s"]
    );

    // another tx that waits for a lock this one holds
    sqlx::query("SELECT 1 FROM shops FOR UPDATE")
        .execute(&mut *tx)
        .await
        .expect("lock");
    let mut other = tenant_tx(&pool, a).await.expect("tx");
    sqlx::query("SET LOCAL lock_timeout = '50ms'")
        .execute(&mut *other)
        .await
        .expect("shorter, for the test");
    let e = sqlx::query("SELECT 1 FROM shops FOR UPDATE")
        .execute(&mut *other)
        .await
        .expect_err("waits");
    assert!(matches!(map_err(e), Error::Busy));
    drop(other);

    tx.commit().await.expect("commit");
    let mut conn = pool.acquire().await.expect("conn");
    let (role, statement, ..): Limits = sqlx::query_as(LIMITS)
        .fetch_one(&mut *conn)
        .await
        .expect("after");
    assert_ne!(role, "crk_app", "gone with the tx");
    assert_eq!(statement, "0", "gone with the tx");
}

/// `login_bypasses_rls`: true for a superuser (or BYPASSRLS) login, false for a narrow login role.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn login_bypasses_rls_detects_superuser_and_narrow_roles(pool: PgPool) {
    // the test login: superuser in CI and `just test-db`, a CREATEROLE login in `just api-test-nonsuper`
    let is_super: String = sqlx::query_scalar("SELECT current_setting('is_superuser')")
        .fetch_one(&pool)
        .await
        .expect("is_superuser");
    assert_eq!(
        commercerack_db::login_bypasses_rls(&pool)
            .await
            .expect("check"),
        is_super == "on"
    );
    // SET ROLE crk_app changes current_user, never session_user: the login is what counts
    let mut tx = tenant_tx(&pool, new_id()).await.expect("tx");
    assert_eq!(
        commercerack_db::login_bypasses_rls(&mut *tx)
            .await
            .expect("check in tenant tx"),
        is_super == "on"
    );
    drop(tx);
    // roles are cluster-wide: a fresh name per run
    let suffix = new_id().simple().to_string();
    let narrow = format!("crk_narrow_{suffix}");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "CREATE ROLE {narrow} LOGIN PASSWORD 'narrow-pw'"
    )))
    .execute(&pool)
    .await
    .expect("create narrow role");
    let login_as = |role: &str| {
        pool.connect_options()
            .as_ref()
            .clone()
            .username(role)
            .password("narrow-pw")
    };
    let narrow_pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect_with(login_as(&narrow))
        .await
        .expect("connect as narrow role");
    assert!(
        !commercerack_db::login_bypasses_rls(&narrow_pool)
            .await
            .expect("check narrow"),
        "a plain LOGIN role does not bypass RLS"
    );
    narrow_pool.close().await;
    let mut dropped = vec![narrow];
    if is_super == "on" {
        // BYPASSRLS without superuser counts too (only a superuser may grant it)
        let bypass = format!("crk_bypass_{suffix}");
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "CREATE ROLE {bypass} LOGIN BYPASSRLS PASSWORD 'narrow-pw'"
        )))
        .execute(&pool)
        .await
        .expect("create bypass role");
        let bypass_pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect_with(login_as(&bypass))
            .await
            .expect("connect as bypass role");
        assert!(
            commercerack_db::login_bypasses_rls(&bypass_pool)
                .await
                .expect("check bypass")
        );
        bypass_pool.close().await;
        dropped.push(bypass);
    }
    for role in dropped {
        sqlx::query(sqlx::AssertSqlSafe(format!("DROP ROLE {role}")))
            .execute(&pool)
            .await
            .expect("drop role");
    }
}

/// Review issue 9: the relay's cross-tenant outbox policy holds only while acting as crk_relay. Policy roles
/// match members too, so a login that is a member of crk_relay (as production's is) must see no other shop's
/// events until it runs `SET ROLE crk_relay`.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn relay_policy_needs_set_role(pool: PgPool) {
    let (a, b) = (shop(&pool, "shop-a").await, shop(&pool, "shop-b").await);
    for s in [a, b] {
        let mut tx = tenant_tx(&pool, s).await.expect("tx");
        sqlx::query(
            "INSERT INTO outbox_events (id, shop_id, topic, aggregate_id) \
             VALUES ($1, $2, 'order.created', $1)",
        )
        .bind(new_id())
        .bind(s)
        .execute(&mut *tx)
        .await
        .expect("event");
        tx.commit().await.expect("commit");
    }
    // roles are cluster-wide: a fresh name per run
    let login = format!("crk_relay_member_{}", new_id().simple());
    for sql in [
        format!("CREATE ROLE {login} LOGIN PASSWORD 'relay-pw'"),
        format!("GRANT crk_relay TO {login}"),
        format!("GRANT SELECT ON outbox_events TO {login}"),
    ] {
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .execute(&pool)
            .await
            .expect("set up login role");
    }
    let member = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect_with(
            pool.connect_options()
                .as_ref()
                .clone()
                .username(&login)
                .password("relay-pw"),
        )
        .await
        .expect("connect as crk_relay member");

    let count = "SELECT count(*) FROM outbox_events";
    let mut tx = member.begin().await.expect("tx");
    let n: i64 = sqlx::query_scalar(count)
        .fetch_one(&mut *tx)
        .await
        .expect("plain count");
    assert_eq!(n, 0, "membership alone must not apply the relay policy");
    let n = sqlx::query("UPDATE outbox_events SET dispatched_at = now()")
        .execute(&mut *tx)
        .await
        .expect("plain update")
        .rows_affected();
    assert_eq!(n, 0, "membership alone must not mark any shop's events");
    sqlx::query("SELECT set_config('app.shop_id', $1, true)")
        .bind(a.to_string())
        .execute(&mut *tx)
        .await
        .expect("tenant");
    let shops: Vec<uuid::Uuid> = sqlx::query_scalar("SELECT shop_id FROM outbox_events")
        .fetch_all(&mut *tx)
        .await
        .expect("tenant select");
    assert_eq!(shops, [a], "with a tenant set, only that shop's events");
    sqlx::query("SET LOCAL ROLE crk_relay")
        .execute(&mut *tx)
        .await
        .expect("set role crk_relay");
    let n: i64 = sqlx::query_scalar(count)
        .fetch_one(&mut *tx)
        .await
        .expect("relay count");
    assert_eq!(n, 2, "as crk_relay, every shop's events");
    drop(tx);
    member.close().await;

    for sql in [
        format!("REVOKE SELECT ON outbox_events FROM {login}"),
        format!("DROP ROLE {login}"),
    ] {
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .execute(&pool)
            .await
            .expect("drop login role");
    }
}
