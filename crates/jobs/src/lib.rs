//! commercerack-jobs: background work on Postgres.
//!
//! ```text
//! order tx ──publish──▶ outbox_events ──relay (SKIP LOCKED, crk_relay)──▶ apalis.jobs (queue crk.notify)
//!                                         same tx: drain + enqueue          └─▶ worker: render + SMTP
//! ```
//!
//! The relay enqueues with `idempotency_key = outbox event id` inside the drain tx, so an event is
//! enqueued exactly once (a crash before commit re-drains; a duplicate push would hit apalis' unique
//! key and roll back). Delivery is at-least-once: a crash after SMTP accepted but before the ack
//! re-sends; the Message-ID (`<event id@commercerack>`) lets clients and operators spot it.
//! apalis keeps its own tables + migration history in schema `apalis` (`PostgresStorage::setup`).

use std::future::Future;
use std::time::Duration;

use apalis::prelude::{BoxDynError, Data, TaskBuilder, WorkerBuilder};
use apalis_postgres::{PgTask, PostgresStorage};
use commercerack_events::{self as events, OutboxEvent, Topic};
use commercerack_notify::{Mailer, render};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

/// apalis queue (`apalis.jobs.job_type`) for customer notifications.
pub const NOTIFY_QUEUE: &str = "crk.notify";
/// Attempts before a notification job is left `Failed` for an operator.
pub const MAX_ATTEMPTS: usize = 10;

#[derive(Debug, thiserror::Error)]
pub enum JobsError {
    #[error("database: {0}")]
    Db(#[from] sqlx::Error),
    #[error(transparent)]
    Domain(#[from] commercerack_core::Error),
    #[error("queue: {0}")]
    Queue(#[from] apalis_postgres::Error),
    #[error("render: {0}")]
    Render(#[from] commercerack_notify::RenderError),
    #[error("mail: {0}")]
    Mail(#[from] commercerack_notify::MailerError),
    #[error("encode: {0}")]
    Encode(#[from] serde_json::Error),
    #[error("worker: {0}")]
    Worker(String),
}

/// Job payload: the outbox event as written.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Notify {
    pub event: OutboxEvent,
}

/// What the notify worker needs.
#[derive(Clone)]
pub struct Deps {
    pub pool: PgPool,
    pub mailer: Mailer,
}

/// Create/upgrade apalis' own schema (idempotent).
///
/// # Errors
/// Migration failure.
pub async fn setup(pool: &PgPool) -> Result<(), JobsError> {
    PostgresStorage::setup(pool).await?;
    Ok(())
}

/// Topics that become a notification job; the rest are drained and only kept as history.
#[must_use]
pub fn notifies(topic: &str) -> bool {
    Topic::parse(topic)
        .and_then(commercerack_notify::render::template_for)
        .is_some()
}

/// Drain up to `limit` outbox events and enqueue their notification jobs in the same tx.
/// Returns the number of events drained.
///
/// # Errors
/// Database failure (nothing is marked dispatched).
pub async fn relay_once(pool: &PgPool, limit: i64) -> Result<usize, JobsError> {
    let mut tx = pool.begin().await?;
    let drained = events::drain(&mut tx, limit).await?;
    let n = drained.len();
    let tasks = drained
        .into_iter()
        .filter(|e| notifies(&e.topic))
        .map(|event| {
            let key = event.id.to_string();
            Ok(TaskBuilder::new(serde_json::to_vec(&Notify { event })?)
                .idempotency_key(key)
                .max_attempts(MAX_ATTEMPTS)
                .build())
        })
        .collect::<Result<Vec<PgTask>, JobsError>>()?;
    if !tasks.is_empty() {
        apalis_postgres::queries::push_tasks(&mut *tx, NOTIFY_QUEUE, tasks).await?;
    }
    tx.commit().await?;
    Ok(n)
}

/// Render and send the email for one event. `Ok(false)`: topic sends nothing.
///
/// # Errors
/// Unknown shop, render or transport failure (the job is retried).
pub async fn deliver(deps: &Deps, e: &OutboxEvent) -> Result<bool, JobsError> {
    let Some(topic) = Topic::parse(&e.topic) else {
        return Ok(false);
    };
    let shop: String = sqlx::query_scalar("SELECT name FROM shops WHERE id = $1")
        .bind(e.shop_id)
        .fetch_one(&deps.pool)
        .await?;
    let Some(mail) = render(topic, &shop, &e.payload)? else {
        return Ok(false);
    };
    deps.mailer.send(&mail, &shop, &e.id.to_string()).await?;
    tracing::info!(event = %e.id, topic = e.topic, "notification sent");
    Ok(true)
}

async fn notify_job(job: Notify, deps: Data<Deps>) -> Result<(), BoxDynError> {
    deliver(&deps, &job.event).await.map(|_| ()).map_err(|e| {
        tracing::warn!(event = %job.event.id, error = %e, "notification failed");
        e.into()
    })
}

/// Relay forever: drain in batches of 100, sleep `idle` when the outbox is empty.
pub async fn relay_loop(pool: PgPool, idle: Duration) {
    loop {
        match relay_once(&pool, 100).await {
            Ok(100) => continue,
            Ok(_) => {}
            Err(e) => tracing::error!(error = %e, "outbox relay"),
        }
        tokio::time::sleep(idle).await;
    }
}

/// `commercerack worker`: apalis setup, relay loop + notification worker until `shutdown`.
///
/// # Errors
/// Setup or worker failure.
pub async fn run(
    pool: PgPool,
    mailer: Mailer,
    idle: Duration,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> Result<(), JobsError> {
    setup(&pool).await?;
    let relay = tokio::spawn(relay_loop(pool.clone(), idle));
    let backend = PostgresStorage::<Notify>::new(&pool)
        .with_config(
            apalis_postgres::Config::default()
                .queue(NOTIFY_QUEUE)
                .heartbeat_interval(Duration::from_secs(5)), // also the fallback wake-up
        )
        // LISTEN/NOTIFY: apalis' insert trigger wakes the worker when the relay's tx commits.
        // (`poll_with_interval` left jobs Pending for seconds in a manual smoke run; pubsub did not.)
        .with_pubsub();
    let worker = WorkerBuilder::new(format!("crk-notify-{}", Uuid::now_v7()))
        .backend(backend)
        .data(Deps { pool, mailer })
        .build(notify_job);
    let res = worker
        .run_until(async move {
            shutdown.await;
            Ok::<(), std::io::Error>(())
        })
        .await
        .map_err(|e| JobsError::Worker(e.to_string()));
    relay.abort();
    res
}
