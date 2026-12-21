//! Review round 4 F6: once-per-customer redemptions written before `email_key` (raw typed email) are
//! rewritten to the canonical key, so an alias of an inbox that already redeemed cannot redeem again.
//! Run: `just api-test` (needs DATABASE_URL).

use commercerack_db::{MIGRATOR, tenant_tx};
use sqlx::PgPool;
use uuid::Uuid;

async fn exec(pool: &PgPool, sql: &'static str, ids: &[Uuid]) {
    let mut q = sqlx::query(sql);
    for i in ids {
        q = q.bind(*i);
    }
    q.execute(pool).await.expect(sql);
}

/// shop + once-per-customer code + one order per legacy redemption `(order, raw once_key)`.
async fn legacy(pool: &PgPool, keys: &[&str]) -> (Uuid, Uuid) {
    let (shop, code, customer) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    exec(
        pool,
        "INSERT INTO shops (id, handle, name) VALUES ($1, 'shop-b', 'b')",
        &[shop],
    )
    .await;
    exec(
        pool,
        "INSERT INTO discount_codes (id, shop_id, code, kind, value, once_per_customer) VALUES ($1, $2, 'ONCE', 'fixed', 100, true)",
        &[code, shop],
    )
    .await;
    exec(
        pool,
        "INSERT INTO customers (id, shop_id, email) VALUES ($1, $2, 'x@y.test')",
        &[customer, shop],
    )
    .await;
    for (n, k) in keys.iter().enumerate() {
        let (cart, order) = (Uuid::now_v7(), Uuid::now_v7());
        exec(
            pool,
            "INSERT INTO carts (id, shop_id, email, currency, status) VALUES ($1, $2, 'x@y.test', 'USD', 'completed')",
            &[cart, shop],
        )
        .await;
        sqlx::query(
            "INSERT INTO orders (id, shop_id, number, cart_id, customer_id, email, currency, subtotal_minor, total_minor) \
             VALUES ($1, $2, $3, $4, $5, 'x@y.test', 'USD', 100, 100)",
        )
        .bind(order)
        .bind(shop)
        .bind(1001 + i64::try_from(n).expect("n"))
        .bind(cart)
        .bind(customer)
        .execute(pool)
        .await
        .expect("order");
        sqlx::query(
            "INSERT INTO discount_redemptions (id, shop_id, discount_id, order_id, once_key, amount_minor) VALUES ($1, $2, $3, $4, $5, 100)",
        )
        .bind(Uuid::now_v7())
        .bind(shop)
        .bind(code)
        .bind(order)
        .bind(*k)
        .execute(pool)
        .await
        .expect("redemption");
    }
    (shop, code)
}

async fn used_by(pool: &PgPool, shop: Uuid, code: Uuid, email: &str) -> bool {
    let mut tx = tenant_tx(pool, shop).await.expect("tx");
    commercerack_discount::repo::used_by(&mut tx, code, email)
        .await
        .expect("used_by")
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn legacy_once_keys_are_canonicalised(pool: PgPool) {
    let (shop, code) = legacy(
        &pool,
        &[
            "A.B+promo@gmail.com",
            "ab@googlemail.com",
            "Rex+x@Example.com",
        ],
    )
    .await;
    assert!(
        !used_by(&pool, shop, code, "ab@gmail.com").await,
        "before: the raw key hides the redemption"
    );
    let n = commercerack_discount::repo::backfill_once_keys(&pool)
        .await
        .expect("backfill");
    assert_eq!(
        n, 2,
        "first alias + rex rewritten; the duplicate alias keeps its raw key"
    );
    for alias in [
        "ab@gmail.com",
        "a.b@gmail.com",
        "AB+again@googlemail.com",
        "rex@example.com",
    ] {
        assert!(used_by(&pool, shop, code, alias).await, "{alias}");
    }
    let keys: Vec<String> = sqlx::query_scalar(
        "SELECT once_key::text FROM discount_redemptions ORDER BY created_at, id",
    )
    .fetch_all(&pool)
    .await
    .expect("keys");
    assert_eq!(
        keys,
        ["ab@gmail.com", "ab@googlemail.com", "rex@example.com"]
    );
    assert_eq!(
        commercerack_discount::repo::backfill_once_keys(&pool)
            .await
            .expect("again"),
        0,
        "runs once"
    );
}
