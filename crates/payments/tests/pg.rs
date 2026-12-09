//! PgStore against real Postgres with `/migrations` applied. Needs DATABASE_URL (fresh DB).

use commercerack_payments::status::Zps;
use commercerack_payments::store::{Applied, OrderRef, PaymentStore, PgStore};

#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn pg_store_roundtrip() {
    let url = std::env::var("DATABASE_URL").expect("DATABASE_URL");
    let pool = sqlx::PgPool::connect(&url).await.expect("connect");
    let store = PgStore::new(pool.clone());
    store.migrate().await.expect("migrate");

    let o = OrderRef {
        mid: 42,
        orderid: format!("T-{}", std::process::id()),
    };
    sqlx::query("INSERT INTO orders (mid, orderid, order_total, order_bill_email, yaml) VALUES ($1, $2, 19.99, 'a@b.c', '')")
        .bind(o.mid)
        .bind(&o.orderid)
        .execute(&pool)
        .await
        .expect("insert order");

    let q = store.quote(&o).await.expect("quote").expect("some");
    assert_eq!(q.amount_minor, 1999);
    assert_eq!(q.email.as_deref(), Some("a@b.c"));
    assert_eq!(q.payment_status, "");

    let pi = format!("pi_pg_{}", std::process::id());
    store.link_intent(&o, &pi, 1999, "usd").await.expect("link");
    let ev = |n: u32| format!("evt_pg_{}_{n}", std::process::id());

    assert_eq!(
        store
            .apply_event(&ev(1), "payment_intent.succeeded", &pi, Zps::PAID_INSTANT)
            .await
            .expect("a"),
        Applied::Updated
    );
    assert_eq!(
        store
            .apply_event(&ev(1), "payment_intent.succeeded", &pi, Zps::PAID_INSTANT)
            .await
            .expect("a"),
        Applied::Duplicate
    );
    assert_eq!(
        store
            .apply_event(
                &ev(2),
                "payment_intent.processing",
                &pi,
                Zps::PENDING_CLEARANCE
            )
            .await
            .expect("a"),
        Applied::Stale
    );
    assert_eq!(
        store
            .apply_event(
                &ev(3),
                "payment_intent.succeeded",
                "pi_unknown",
                Zps::PAID_INSTANT
            )
            .await
            .expect("a"),
        Applied::UnknownIntent
    );

    let (status, paid_gmt): (String, i64) = sqlx::query_as(
        "SELECT order_payment_status::text, paid_gmt FROM orders WHERE mid = $1 AND orderid = $2",
    )
    .bind(o.mid)
    .bind(&o.orderid)
    .fetch_one(&pool)
    .await
    .expect("row");
    assert_eq!(status, "001");
    assert!(paid_gmt > 0);

    assert_eq!(
        store
            .apply_event(&ev(4), "charge.refunded", &pi, Zps::REFUNDED)
            .await
            .expect("a"),
        Applied::Updated
    );
    let q = store.quote(&o).await.expect("quote").expect("some");
    assert_eq!(q.payment_status, "303");
}
