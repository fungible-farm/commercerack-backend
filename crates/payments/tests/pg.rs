//! PgStore against real Postgres with `migrations/` applied. Needs DATABASE_URL.

use commercerack_payments::status::{IntentStatus, Transition, Txn, TxnKind, TxnStatus};
use commercerack_payments::store::{Applied, NewIntent, PaymentStore, PgStore};
use uuid::Uuid;

fn txn(kind: TxnKind, status: TxnStatus, amount: i64, obj: &str) -> Txn {
    Txn {
        kind,
        status,
        amount_minor: amount,
        currency: "USD".into(),
        stripe_object_id: obj.into(),
        failure_code: None,
    }
}

#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn pg_store_roundtrip() {
    let url = std::env::var("DATABASE_URL").expect("DATABASE_URL");
    let pool = sqlx::PgPool::connect(&url).await.expect("connect");
    let store = PgStore::new(pool.clone());
    store.migrate().await.expect("migrate");

    let (shop, order) = (Uuid::now_v7(), Uuid::now_v7());
    let pi = format!("pi_pg_{}", Uuid::now_v7().simple());
    let new = NewIntent {
        id: Uuid::now_v7(),
        shop_id: shop,
        order_id: order,
        stripe_intent_id: pi.clone(),
        amount_minor: 1999,
        currency: "USD".into(),
        livemode: false,
    };
    store.insert_intent(new.clone()).await.expect("insert");
    store.insert_intent(new).await.expect("replay is a no-op");
    assert_eq!(
        store.order_intents(shop, order).await.expect("q"),
        vec![IntentStatus::RequiresPaymentMethod]
    );

    let ev = |n: u32| format!("evt_{pi}_{n}");
    let paid = Transition {
        stripe_intent_id: pi.clone(),
        status: Some(IntentStatus::Succeeded),
        txn: Some(txn(TxnKind::Sale, TxnStatus::Success, 1999, &pi)),
    };
    assert_eq!(
        store
            .apply(&ev(1), "payment_intent.succeeded", &paid)
            .await
            .expect("a"),
        Applied::Updated
    );
    assert_eq!(
        store
            .apply(&ev(1), "payment_intent.succeeded", &paid)
            .await
            .expect("a"),
        Applied::Duplicate
    );
    let late = Transition {
        stripe_intent_id: pi.clone(),
        status: Some(IntentStatus::Processing),
        txn: None,
    };
    assert_eq!(
        store
            .apply(&ev(2), "payment_intent.processing", &late)
            .await
            .expect("a"),
        Applied::Stale
    );
    let other = Transition {
        stripe_intent_id: "pi_unknown".into(),
        status: Some(IntentStatus::Succeeded),
        txn: None,
    };
    assert_eq!(
        store
            .apply(&ev(3), "payment_intent.succeeded", &other)
            .await
            .expect("a"),
        Applied::UnknownIntent
    );

    let ch = format!("ch_{pi}");
    for (n, amt) in [(4, 500), (5, 1999)] {
        let r = Transition {
            stripe_intent_id: pi.clone(),
            status: None,
            txn: Some(txn(TxnKind::Refund, TxnStatus::Success, amt, &ch)),
        };
        assert_eq!(
            store.apply(&ev(n), "charge.refunded", &r).await.expect("a"),
            Applied::Updated
        );
    }

    assert_eq!(
        store.order_intents(shop, order).await.expect("q"),
        vec![IntentStatus::Succeeded]
    );
    let rows: Vec<(TxnKind, i64)> = sqlx::query_as(
        "SELECT t.kind, t.amount_minor FROM payment_transactions t JOIN payment_intents i ON i.id = t.payment_intent_id \
         WHERE i.stripe_intent_id = $1 ORDER BY t.kind",
    )
    .bind(&pi)
    .fetch_all(&pool)
    .await
    .expect("rows");
    assert_eq!(
        rows,
        vec![(TxnKind::Sale, 1999), (TxnKind::Refund, 1999)],
        "refund upserted, not duplicated"
    );
}
