//! Outbox → EventBridge, and event → customer email, against real Postgres; AWS is wiremock.
//! Run: `just api-test` (needs DATABASE_URL).

use aws_sdk_eventbridge::config::{BehaviorVersion, Credentials, Region};
use base64::Engine;
use commercerack_core::new_id;
use commercerack_db::{MIGRATOR, tenant_tx};
use commercerack_events::{Topic, publish};
use commercerack_jobs::mail::{Delivery, deliver};
use commercerack_jobs::{Bus, JobsError, relay_once};
use commercerack_notify::Mailer;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;
use wiremock::matchers::{header, method};
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn shop(pool: &PgPool, handle: &str, mail_from: Option<&str>) -> Uuid {
    let id = new_id();
    sqlx::query("INSERT INTO shops (id, handle, name, mail_from) VALUES ($1, $2, 'Mail Shop', $3)")
        .bind(id)
        .bind(handle)
        .bind(mail_from)
        .execute(pool)
        .await
        .expect("shop");
    id
}

async fn order(pool: &PgPool, shop: Uuid) -> Uuid {
    let id = new_id();
    sqlx::query(
        "INSERT INTO orders (id, shop_id, number, email, currency, subtotal_minor, total_minor) \
         VALUES ($1, $2, 1001, 'ada@x.test', 'USD', 1999, 1999)",
    )
    .bind(id)
    .bind(shop)
    .execute(pool)
    .await
    .expect("order");
    id
}

async fn emit(pool: &PgPool, shop: Uuid, topic: Topic, order: Uuid) -> Uuid {
    let mut tx = tenant_tx(pool, shop).await.expect("tx");
    let id = publish(&mut tx, shop, topic, order).await.expect("publish");
    tx.commit().await.expect("commit");
    id
}

/// A parcel, and its event in the same tx, as the order desk does it.
async fn ship(pool: &PgPool, shop: Uuid, order: Uuid, tracking: &str) -> Uuid {
    let mut tx = tenant_tx(pool, shop).await.expect("tx");
    sqlx::query(
        "INSERT INTO order_events (id, shop_id, order_id, kind, data) VALUES ($1, $2, $3, 'fulfilled', $4)",
    )
    .bind(new_id())
    .bind(shop)
    .bind(order)
    .bind(json!({ "tracking": tracking }))
    .execute(&mut *tx)
    .await
    .expect("timeline");
    let id = publish(&mut tx, shop, Topic::OrderFulfilled, order)
        .await
        .expect("publish");
    tx.commit().await.expect("commit");
    id
}

macro_rules! client {
    ($sdk:ident, $server:expr) => {
        $sdk::Client::from_conf(
            $sdk::Config::builder()
                .behavior_version(BehaviorVersion::latest())
                .region(Region::new("ap-southeast-4"))
                .credentials_provider(Credentials::new("a", "b", None, None, "test"))
                .retry_config($sdk::config::retry::RetryConfig::disabled())
                .endpoint_url($server.uri())
                .http_client(aws_smithy_http_client::Builder::new().build_http())
                .build(),
        )
    };
}

// ------------------------------------------------------------------ relay

/// EventBridge stub that refuses events of `refuse`.
async fn bridge(refuse: &'static str) -> (MockServer, Bus) {
    let server = MockServer::start().await;
    Mock::given(header("x-amz-target", "AWSEvents.PutEvents"))
        .respond_with(move |r: &wiremock::Request| {
            let body: Value = r.body_json().expect("json");
            let entries = body["Entries"].as_array().expect("entries");
            assert!(entries.len() <= 10, "PutEvents limit");
            let results: Vec<Value> = entries
                .iter()
                .map(|e| {
                    if e["DetailType"] == refuse {
                        json!({"ErrorCode": "ThrottlingException", "ErrorMessage": "slow down"})
                    } else {
                        json!({"EventId": "eb"})
                    }
                })
                .collect();
            let failed = results.iter().filter(|r| r["EventId"].is_null()).count();
            ResponseTemplate::new(200)
                .set_body_json(json!({"FailedEntryCount": failed, "Entries": results}))
        })
        .mount(&server)
        .await;
    let bus = Bus::EventBridge {
        client: client!(aws_sdk_eventbridge, server),
        name: "crk-test".into(),
    };
    (server, bus)
}

async fn entries(server: &MockServer) -> Vec<Value> {
    let mut all = vec![];
    for r in server.received_requests().await.expect("requests") {
        let body: Value = r.body_json().expect("json");
        all.extend(body["Entries"].as_array().expect("entries").clone());
    }
    all
}

/// The event on the bus is exactly ids, topic and time: no customer data, whatever the order holds.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn events_on_the_bus_hold_ids_only(pool: PgPool) {
    let shop = shop(&pool, "aa", None).await;
    let order = order(&pool, shop).await;
    let id = emit(&pool, shop, Topic::OrderPaid, order).await;
    let (server, bus) = bridge("").await;
    assert_eq!(relay_once(&pool, &bus, 100).await.expect("relay"), 1);
    assert_eq!(relay_once(&pool, &bus, 100).await.expect("idle"), 0);

    let sent = entries(&server).await;
    assert_eq!(sent.len(), 1, "sent once");
    assert_eq!(sent[0]["EventBusName"], "crk-test");
    assert_eq!(sent[0]["Source"], "commercerack");
    assert_eq!(sent[0]["DetailType"], "order.paid");
    let mut detail: Value =
        serde_json::from_str(sent[0]["Detail"].as_str().expect("detail")).expect("json");
    let at = detail
        .as_object_mut()
        .expect("object")
        .remove("occurred_at");
    assert!(at.is_some_and(|t| t.is_string()));
    assert_eq!(
        detail,
        json!({"event_id": id, "shop_id": shop, "topic": "order.paid", "order_id": order})
    );
}

/// More than one call; an event the bus refuses stays in the outbox, the others do not go out twice.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn refused_events_stay_in_the_outbox(pool: PgPool) {
    let shop = shop(&pool, "aa", None).await;
    let order = order(&pool, shop).await;
    for _ in 0..12 {
        emit(&pool, shop, Topic::OrderCreated, order).await;
    }
    let refused = emit(&pool, shop, Topic::OrderCancelled, order).await;
    let (_server, bus) = bridge("order.cancelled").await;
    let e = relay_once(&pool, &bus, 100).await.expect_err("one refused");
    assert!(matches!(e, JobsError::Bus(1, 13)), "{e}");

    let (server, bus) = bridge("").await;
    assert_eq!(relay_once(&pool, &bus, 100).await.expect("retry"), 1);
    let sent = entries(&server).await;
    assert_eq!(sent.len(), 1);
    assert!(
        sent[0]["Detail"]
            .as_str()
            .expect("detail")
            .contains(&refused.to_string())
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn a_bus_that_is_down_loses_nothing(pool: PgPool) {
    let shop = shop(&pool, "aa", None).await;
    let order = order(&pool, shop).await;
    emit(&pool, shop, Topic::OrderCreated, order).await;
    let down = MockServer::start().await; // 404 to everything
    let bus = Bus::EventBridge {
        client: client!(aws_sdk_eventbridge, down),
        name: "crk-test".into(),
    };
    let e = relay_once(&pool, &bus, 100).await.expect_err("down");
    assert!(matches!(e, JobsError::Bus(1, 1)), "{e}");
    assert_eq!(relay_once(&pool, &Bus::Log, 100).await.expect("later"), 1);
}

// ------------------------------------------------------------------ mail

async fn ses(status: u16) -> (MockServer, Mailer) {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(status).set_body_json(json!({"MessageId": "ses-1"})))
        .mount(&server)
        .await;
    let mailer = Mailer::new(client!(aws_sdk_sesv2, server));
    (server, mailer)
}

/// (tenant, message) of every email SES was asked to send.
async fn mails(server: &MockServer) -> Vec<(String, String)> {
    let b64 = base64::engine::general_purpose::STANDARD;
    server
        .received_requests()
        .await
        .expect("requests")
        .iter()
        .map(|r| {
            let body: Value = r.body_json().expect("json");
            let raw = body["Content"]["Raw"]["Data"].as_str().expect("raw");
            let raw = String::from_utf8(b64.decode(raw).expect("base64")).expect("utf8");
            let tenant = body["TenantName"].as_str().expect("tenant").to_owned();
            (tenant, raw)
        })
        .collect()
}

fn sent() -> Delivery {
    Delivery::Sent("ses-1".into())
}

fn skipped(d: &Delivery) -> bool {
    matches!(d, Delivery::Skipped(_))
}

/// An event delivered twice sends one email, also when both deliveries run at once.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn one_event_is_one_email(pool: PgPool) {
    let shop = shop(&pool, "aa", Some("orders@a.test")).await;
    let order = order(&pool, shop).await;
    let event = emit(&pool, shop, Topic::EmailConfirmation, order).await;
    let (server, mailer) = ses(200).await;
    let (x, y) = tokio::join!(
        deliver(&pool, &mailer, shop, event),
        deliver(&pool, &mailer, shop, event)
    );
    let both = [x.expect("x"), y.expect("y")];
    assert_eq!(both.iter().filter(|d| **d == sent()).count(), 1, "{both:?}");
    assert_eq!(both.iter().filter(|d| skipped(d)).count(), 1, "{both:?}");
    let mails = mails(&server).await;
    assert_eq!(mails.len(), 1);
    assert_eq!(mails[0].0, format!("crk-{shop}"));
    assert!(mails[0].1.contains("To: ada@x.test"), "{}", mails[0].1);
    assert!(mails[0].1.contains("<orders@a.test>"), "{}", mails[0].1);
    for header in [
        "Auto-Submitted: auto-generated",
        "X-Auto-Response-Suppress: All",
    ] {
        assert!(mails[0].1.contains(header), "{}", mails[0].1);
    }
}

/// SES down: the error reaches the queue, and the retry sends.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn a_failed_email_can_be_retried(pool: PgPool) {
    let shop = shop(&pool, "aa", Some("orders@a.test")).await;
    let order = order(&pool, shop).await;
    let event = emit(&pool, shop, Topic::OrderPaid, order).await;
    let (_down, mailer) = ses(500).await;
    let e = deliver(&pool, &mailer, shop, event).await;
    assert!(matches!(e, Err(JobsError::Mail(_))), "{e:?}");
    let (_server, mailer) = ses(200).await;
    let retry = deliver(&pool, &mailer, shop, event).await.expect("retry");
    assert_eq!(retry, sent());
}

/// What must not send, does not: and none of it is an error, which would only be retried.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn nothing_is_sent_without_a_reason(pool: PgPool) {
    let (a, b) = (
        shop(&pool, "aa", Some("orders@a.test")).await,
        shop(&pool, "bb", None).await,
    );
    let (of_a, of_b) = (order(&pool, a).await, order(&pool, b).await);
    let created = emit(&pool, a, Topic::EmailConfirmation, of_a).await;
    let cancelled = emit(&pool, a, Topic::OrderCancelled, of_a).await;
    let no_sender = emit(&pool, b, Topic::EmailConfirmation, of_b).await;
    let (server, mailer) = ses(200).await;
    for (shop, event, why) in [
        (b, created, "an event of another shop"),
        (a, new_id(), "an invented event"),
        (a, cancelled, "a topic without email"),
        (b, no_sender, "a shop without sender"),
    ] {
        let d = deliver(&pool, &mailer, shop, event).await.expect(why);
        assert!(skipped(&d), "{why}: {d:?}");
    }
    for (email, why) in [
        (commercerack_customer::erase::ERASED_EMAIL, "erased"),
        ("Orders@A.test", "the shop itself"),
    ] {
        sqlx::query("UPDATE orders SET email = $1")
            .bind(email)
            .execute(&pool)
            .await
            .expect("email");
        let d = deliver(&pool, &mailer, a, created).await.expect(why);
        assert!(skipped(&d), "{why}: {d:?}");
    }
    assert_eq!(mails(&server).await, vec![]);
}

/// Two parcels, both emails sent after the second one left: each has its own tracking number.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn a_late_email_names_its_own_parcel(pool: PgPool) {
    let shop = shop(&pool, "aa", Some("orders@a.test")).await;
    let order = order(&pool, shop).await;
    let first = ship(&pool, shop, order, "TRACK-ONE").await;
    let second = ship(&pool, shop, order, "TRACK-TWO").await;
    let (server, mailer) = ses(200).await;
    for event in [first, second] {
        let d = deliver(&pool, &mailer, shop, event).await.expect("send");
        assert_eq!(d, sent());
    }
    let mails = mails(&server).await;
    assert!(mails[0].1.contains("TRACK-ONE"), "{}", mails[0].1);
    assert!(mails[1].1.contains("TRACK-TWO"), "{}", mails[1].1);
    assert!(!mails[0].1.contains("TRACK-TWO"));
}

/// The shop's own wording and contact address are used; wording that no longer works is not sent.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn own_wording_is_used_or_the_built_in_one(pool: PgPool) {
    let shop = shop(&pool, "aa", Some("orders@a.test")).await;
    let order = order(&pool, shop).await;
    for (name, message) in [
        ("order_confirmation", "Cheers {{ order.number }}!"),
        ("payment_received", "{{ order.gone }}"),
    ] {
        sqlx::query("INSERT INTO email_templates (shop_id, name, subject, message) VALUES ($1, $2, 'Own', $3)")
            .bind(shop)
            .bind(name)
            .bind(message)
            .execute(&pool)
            .await
            .expect("wording");
    }
    sqlx::query("UPDATE shops SET contact_email = 'help@a.test'")
        .execute(&pool)
        .await
        .expect("contact");
    let (server, mailer) = ses(200).await;
    for topic in [Topic::EmailConfirmation, Topic::OrderPaid] {
        let event = emit(&pool, shop, topic, order).await;
        let d = deliver(&pool, &mailer, shop, event).await.expect("send");
        assert_eq!(d, sent());
    }
    let mails = mails(&server).await;
    assert!(mails[0].1.contains("Subject: Own") && mails[0].1.contains("Cheers 1001!"));
    assert!(
        mails[1]
            .1
            .contains("Subject: Mail Shop: payment received for order #1001"),
        "{}",
        mails[1].1
    );
    assert!(mails.iter().all(|m| m.1.contains("Reply-To: help@a.test")));
}

// ------------------------------------------------------------------ migration

/// Emails that waited in the old queue go back to the outbox; the queue and its order copies are gone.
#[sqlx::test(migrations = false)]
#[ignore = "needs DATABASE_URL"]
async fn the_old_mail_queue_is_handed_over(pool: PgPool) {
    const IDS_ONLY: i64 = 20_261_227_000_000;
    let mut before = sqlx::migrate::Migrator::DEFAULT;
    before.migrations = MIGRATOR
        .iter()
        .filter(|m| m.version < IDS_ONLY)
        .cloned()
        .collect::<Vec<_>>()
        .into();
    before.run(&pool).await.expect("before");
    let shop = new_id();
    sqlx::query("INSERT INTO shops (id, handle, name) VALUES ($1, 'old', 'Old')")
        .bind(shop)
        .execute(&pool)
        .await
        .expect("shop");
    for sql in [
        "CREATE SCHEMA apalis",
        "CREATE TABLE apalis.jobs (job_type text, idempotency_key text, status text, attempts int, max_attempts int)",
    ] {
        sqlx::query(sql).execute(&pool).await.expect("queue");
    }
    let mut unsent = vec![];
    for (status, attempts, waits) in [
        ("Pending", 0, true),
        ("Queued", 1, true),
        ("Failed", 3, true),
        ("Failed", 10, false),
        ("Done", 1, false),
    ] {
        let id = new_id();
        sqlx::query(
            "INSERT INTO outbox_events (id, shop_id, topic, aggregate_id, payload, dispatched_at) \
             VALUES ($1, $2, 'order.created', $1, '{\"email\": \"ada@x.test\"}', now())",
        )
        .bind(id)
        .bind(shop)
        .execute(&pool)
        .await
        .expect("event");
        sqlx::query("INSERT INTO apalis.jobs VALUES ('crk.notify', $1, $2, $3, 10)")
            .bind(id.to_string())
            .bind(status)
            .bind(attempts)
            .execute(&pool)
            .await
            .expect("job");
        if waits {
            unsent.push(id);
        }
    }
    MIGRATOR.run(&pool).await.expect("after");
    let waiting: Vec<Uuid> =
        sqlx::query_scalar("SELECT id FROM outbox_events WHERE dispatched_at IS NULL ORDER BY id")
            .fetch_all(&pool)
            .await
            .expect("waiting");
    assert_eq!(waiting, unsent);
    let queue: Option<String> = sqlx::query_scalar("SELECT to_regnamespace('apalis')::text")
        .fetch_one(&pool)
        .await
        .expect("schema");
    assert_eq!(queue, None);
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL (Postgres 16+)"]
async fn the_relay_works_with_its_own_role_only(pool: PgPool) {
    let s = shop(&pool, "aa", None).await;
    let o = order(&pool, s).await;
    emit(&pool, s, Topic::OrderPaid, o).await;
    // the login (superuser here) could still read the row; crk_relay no longer can
    sqlx::query("REVOKE ALL ON outbox_events FROM crk_relay")
        .execute(&pool)
        .await
        .expect("revoke");
    assert!(relay_once(&pool, &Bus::Log, 10).await.is_err());
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL (Postgres 16+)"]
async fn the_relay_empties_the_outbox_then_rests(pool: PgPool) {
    use std::time::Duration;
    let waiting = async || -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM outbox_events WHERE dispatched_at IS NULL")
            .fetch_one(&pool)
            .await
            .expect("count")
    };
    let s = shop(&pool, "aa", None).await;
    let o = order(&pool, s).await;
    for _ in 0..101 {
        emit(&pool, s, Topic::EmailConfirmation, o).await; // one more than a batch
    }
    let hour = Duration::from_secs(3600);
    let relay = tokio::spawn(commercerack_jobs::relay_loop(
        pool.clone(),
        Bus::Log,
        hour,
        tokio_util::sync::CancellationToken::new(),
    ));
    tokio::time::timeout(Duration::from_secs(15), async {
        while waiting().await > 0 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("a full batch is followed by the next one at once");
    emit(&pool, s, Topic::OrderPaid, o).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(
        waiting().await,
        1,
        "less than a full batch: sleep, do not poll"
    );
    relay.abort();
}

/// Emails already sent, `age` ago, for an order.
async fn sent_before(pool: &PgPool, shop: Uuid, order: Uuid, n: i64, age: &str) {
    sqlx::query(
        "INSERT INTO outbox_events (id, shop_id, topic, aggregate_id, dispatched_at, emailed_at) \
         SELECT gen_random_uuid(), $1, 'email.shipped', $2, now(), now() - $4::interval \
         FROM generate_series(1, $3)",
    )
    .bind(shop)
    .bind(order)
    .bind(n)
    .bind(age)
    .execute(pool)
    .await
    .expect("sent before");
}

/// A bug that keeps creating events cannot flood a customer, or everyone.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs DATABASE_URL"]
async fn a_loop_runs_into_the_caps(pool: PgPool) {
    use commercerack_jobs::mail::{CAP_PER_ORDER_DAY, CAP_PER_SHOP_HOUR};
    let (server, mailer) = ses(200).await;
    let a = shop(&pool, "aa", Some("orders@a.test")).await;
    let o = order(&pool, a).await;
    sent_before(&pool, a, o, CAP_PER_ORDER_DAY, "25 hours").await;
    sent_before(&pool, a, o, CAP_PER_ORDER_DAY - 1, "2 hours").await;
    for allowed in [true, false] {
        let e = emit(&pool, a, Topic::ResendShipped, o).await;
        let d = deliver(&pool, &mailer, a, e).await;
        assert_eq!(d.is_ok(), allowed, "one order: {d:?}");
        assert_eq!(matches!(d, Err(JobsError::MailCap(_))), !allowed);
    }
    let b = shop(&pool, "bb", Some("orders@b.test")).await;
    let o = order(&pool, b).await;
    sent_before(&pool, b, new_id(), CAP_PER_SHOP_HOUR, "61 minutes").await;
    sent_before(&pool, b, new_id(), CAP_PER_SHOP_HOUR - 1, "1 minute").await;
    for allowed in [true, false] {
        let e = emit(&pool, b, Topic::ResendShipped, o).await;
        let d = deliver(&pool, &mailer, b, e).await;
        assert_eq!(d.is_ok(), allowed, "one shop: {d:?}");
        assert_eq!(matches!(d, Err(JobsError::MailCap(_))), !allowed);
    }
    assert_eq!(mails(&server).await.len(), 2);
}
