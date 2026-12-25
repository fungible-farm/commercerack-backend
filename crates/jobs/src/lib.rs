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
//!
//! The worker also sweeps: `expire_pending` cancels unpaid orders after `CRK_ORDER_PENDING_TTL`, and with
//! Stripe configured `commercerack_payments::sweep` cancels intents of cancelled orders and refunds
//! captures an order did not take.
//!
//! `run` loops until shutdown; `run_once` does one bounded pass of the same work and returns.

mod once;

pub use once::{MAIL_BATCH, MailReport, PassReport, run_once};

use std::future::Future;
use std::time::Duration;

use apalis::prelude::{BoxDynError, Data, TaskBuilder, WorkerBuilder};
use apalis_postgres::{PgTask, PostgresStorage};
use commercerack_events::{self as events, OutboxEvent, Topic};
use commercerack_notify::render::template_for;
use commercerack_notify::{Mailer, Wording, render, render_with};
use commercerack_payments::sweep::{SweepReport, Sweeper};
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
    #[error("worker pass: {0} failed (see log)")]
    Pass(String),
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
    let Some(name) = template_for(topic) else {
        return Ok(false);
    };
    let mut tx = commercerack_db::tenant_tx(&deps.pool, e.shop_id).await?;
    let (shop, reply_to, subject, message): (
        String,
        Option<String>,
        Option<String>,
        Option<String>,
    ) = sqlx::query_as(
        "SELECT s.name, s.contact_email::text, t.subject, t.message FROM shops s \
             LEFT JOIN email_templates t ON t.shop_id = s.id AND t.name = $2 WHERE s.id = $1",
    )
    .bind(e.shop_id)
    .bind(name)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    let own = subject
        .zip(message)
        .map(|(subject, message)| Wording { subject, message });
    let mail = match own {
        // if the shop's own wording fails, the customer gets the built-in one rather than nothing
        Some(own) => render_with(topic, &shop, &e.payload, Some(&own)).or_else(|err| {
            tracing::warn!(shop_id = %e.shop_id, template = name, error = %err, "own email wording failed");
            render(topic, &shop, &e.payload)
        })?,
        None => render(topic, &shop, &e.payload)?,
    };
    let Some(mut mail) = mail else {
        return Ok(false);
    };
    mail.reply_to = reply_to;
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
    sweeps: Sweeps,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> Result<(), JobsError> {
    setup(&pool).await?;
    let relay = tokio::spawn(relay_loop(pool.clone(), idle));
    let sessions = tokio::spawn(purge_sessions_loop(pool.clone(), PURGE_SESSIONS_EVERY));
    let imports = tokio::spawn(imports_loop(pool.clone(), idle.max(SHOPS_SWEEP_MIN)));
    let expiry = sweeps
        .pending_ttl
        .filter(|t| !t.is_zero())
        .map(|ttl| tokio::spawn(expire_loop(pool.clone(), ttl, sweep_every(ttl))));
    let payments = match &sweeps.payments {
        Some(cfg) => {
            let s = Sweeper::new(pool.clone(), cfg)
                .map_err(|e| JobsError::Worker(format!("payments client: {e}")))?;
            Some(tokio::spawn(payments_loop(s, idle.max(SHOPS_SWEEP_MIN))))
        }
        None => None,
    };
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
    sessions.abort();
    imports.abort();
    for h in [expiry, payments].into_iter().flatten() {
        h.abort();
    }
    res
}

/// Shortest period between sweeps that read every shop (payments, imports).
const SHOPS_SWEEP_MIN: Duration = Duration::from_secs(5);

/// Reconcile stale open intents with Stripe, cancel intents of cancelled orders and refund captures the
/// order did not take, forever.
async fn payments_loop(s: Sweeper, every: Duration) {
    loop {
        match payments_tick(&s).await {
            Ok(Some(r)) => tracing::info!(
                cancelled = r.cancelled,
                refunded = r.refunded,
                reconciled = r.reconciled,
                "payments sweep"
            ),
            Ok(None) => {}
            Err(e) => tracing::error!(error = %e, "payments sweep"),
        }
        tokio::time::sleep(every).await;
    }
}

/// One payments sweep (`Sweeper::run_once`). `Some` only when it cancelled or refunded something,
/// which is what `payments_loop` logs; an idle sweep is `None` and stays quiet.
///
/// # Errors
/// Database failure (provider failures are logged by the sweeper and retried next sweep).
pub async fn payments_tick(s: &Sweeper) -> Result<Option<SweepReport>, commercerack_core::Error> {
    let r = s.run_once().await?;
    Ok((r != SweepReport::default()).then_some(r))
}

/// Periodic sweeps `run` starts besides the mail worker.
#[derive(Debug, Clone, Default)]
pub struct Sweeps {
    /// Reservation expiry (`CRK_ORDER_PENDING_TTL`); `None` or zero disables.
    pub pending_ttl: Option<Duration>,
    /// Payment reconciliation (`commercerack_payments::sweep`) when Stripe or PayPal is configured.
    pub payments: Option<commercerack_payments::Config>,
}

/// Expiry sweep period: a quarter of the TTL, between 1 s and 60 s.
#[must_use]
pub fn sweep_every(ttl: Duration) -> Duration {
    (ttl / 4).clamp(Duration::from_secs(1), Duration::from_mins(1))
}

/// Orders expired per shop per sweep (the rest wait for the next sweep).
const EXPIRE_BATCH: i64 = 100;

/// Reservation expiry: cancel open orders older than `ttl` that hold stock but took no card/wallet
/// money (only gift card tender, which `cancel` credits back) and have no PaymentIntent in flight
/// (`processing`, `requires_capture`, `succeeded`). `order::cancel` releases stock, the discount use and
/// gift card debits and emits `order.cancelled` (the payments sweep then cancels any open intent).
/// Runs per shop in a tenant tx; `SKIP LOCKED` leaves orders a checkout/webhook holds to the next sweep.
/// Returns how many orders were cancelled.
///
/// # Errors
/// Database failure (that shop's batch rolls back).
pub async fn expire_pending(pool: &PgPool, ttl: Duration) -> Result<usize, JobsError> {
    let shops: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM shops ORDER BY id")
        .fetch_all(pool)
        .await?;
    let secs = f64::from(u32::try_from(ttl.as_secs()).unwrap_or(u32::MAX));
    let reason = format!("expired: unpaid after {}s", ttl.as_secs());
    let mut n = 0;
    for shop in shops {
        let mut tx = commercerack_db::tenant_tx(pool, shop).await?;
        let ids: Vec<Uuid> = sqlx::query_scalar(
            "SELECT o.id FROM orders o \
             WHERE o.status = 'open' AND o.fulfillment_status = 'unfulfilled' \
               AND o.financial_status IN ('pending', 'partially_paid') \
               AND o.created_at < now() - make_interval(secs => $1) \
               AND o.paid_minor = coalesce((SELECT -sum(g.amount_minor) FROM gift_card_transactions g WHERE g.order_id = o.id), 0) \
               AND NOT EXISTS (SELECT 1 FROM payment_intents p WHERE p.order_id = o.id \
                               AND p.status IN ('processing', 'requires_capture', 'succeeded')) \
             ORDER BY o.created_at LIMIT $2 FOR UPDATE OF o SKIP LOCKED",
        )
        .bind(secs)
        .bind(EXPIRE_BATCH)
        .fetch_all(&mut *tx)
        .await?;
        for id in &ids {
            commercerack_order::cancel(&mut tx, shop, *id, &reason).await?;
            tracing::info!(order = %id, %shop, "expired unpaid order");
        }
        tx.commit().await?;
        n += ids.len();
    }
    Ok(n)
}

/// Run `expire_pending` every `every` until aborted.
pub async fn expire_loop(pool: PgPool, ttl: Duration, every: Duration) {
    loop {
        if let Err(e) = expire_pending(&pool, ttl).await {
            tracing::error!(error = %e, "order expiry");
        }
        tokio::time::sleep(every).await;
    }
}

/// Expired sessions deleted per statement (short row locks; the loop repeats while a batch is full).
/// 🤓 `!=` not `<`: a flipped comparison then ends the loop instead of spinning (mutants timeout).
const PURGE_BATCH: i64 = 1000;
/// How often the worker purges expired sessions.
pub const PURGE_SESSIONS_EVERY: Duration = Duration::from_mins(15);

/// Go on with confirmed CSV imports for up to `budget`; the browser that started one normally drives it.
/// Returns the number of batches applied.
///
/// # Errors
/// Database failure (batches already applied stay).
pub async fn imports(pool: &PgPool, budget: Duration) -> Result<usize, JobsError> {
    commercerack_transfer::run_due(pool, budget, commercerack_transfer::BATCH)
        .await
        .map_err(|e| JobsError::Worker(format!("imports: {e}")))
}

/// Run `imports` every `every` until aborted.
async fn imports_loop(pool: PgPool, every: Duration) {
    loop {
        if let Err(e) = imports(&pool, Duration::from_mins(1)).await {
            tracing::error!(error = %e, "imports");
        }
        tokio::time::sleep(every).await;
    }
}

/// Delete expired sessions (`lookup_session` already ignores them; this bounds table growth).
/// Runs as the login role: `sessions` is not tenant data and crk_app has no grant on it.
/// Returns how many were deleted.
///
/// # Errors
/// Database failure (batches already deleted stay deleted).
pub async fn purge_sessions(pool: &PgPool) -> Result<u64, JobsError> {
    let mut n = 0;
    loop {
        let k = sqlx::query(
            "DELETE FROM sessions WHERE token_hash IN \
             (SELECT token_hash FROM sessions WHERE expires_at <= now() LIMIT $1 FOR UPDATE SKIP LOCKED)",
        )
        .bind(PURGE_BATCH)
        .execute(pool)
        .await?
        .rows_affected();
        n += k;
        if k != u64::try_from(PURGE_BATCH).unwrap_or(u64::MAX) {
            return Ok(n);
        }
    }
}

/// Run `purge_sessions` every `every` until aborted.
pub async fn purge_sessions_loop(pool: PgPool, every: Duration) {
    loop {
        match purge_sessions(&pool).await {
            Ok(0) => {}
            Ok(n) => tracing::info!(sessions = n, "purged expired sessions"),
            Err(e) => tracing::error!(error = %e, "session purge"),
        }
        tokio::time::sleep(every).await;
    }
}

#[cfg(test)]
mod tests {
    use super::sweep_every;
    use std::time::Duration;

    #[test]
    fn sweep_period_is_a_quarter_of_ttl_within_bounds() {
        let s = Duration::from_secs;
        assert_eq!(sweep_every(s(2)), s(1));
        assert_eq!(sweep_every(s(40)), s(10));
        assert_eq!(sweep_every(s(1800)), s(60));
    }
}
