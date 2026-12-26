//! commercerack-jobs: background work on Postgres.
//!
//! ```text
//! order tx ──publish──▶ outbox_events ──relay (SKIP LOCKED, crk_relay)──▶ EventBridge ─┬─▶ SQS ─▶ `mail::deliver` ─▶ SES
//!                       (ids only)                                                    ├─▶ merchant webhooks
//!                                                                                     └─▶ S3 reporting feed
//! ```
//!
//! The relay marks an event dispatched once the bus accepted it. Delivery is at-least-once: a crash between
//! the two sends it again, with the same `event_id`.
//!
//! The worker also sweeps: `expire_pending` cancels unpaid orders after `CRK_ORDER_PENDING_TTL`, and with
//! Stripe configured `commercerack_payments::sweep` cancels intents of cancelled orders and refunds
//! captures an order did not take.
//!
//! `run` loops until shutdown; `run_once` does one bounded pass of the same work and returns.

mod bus;
pub mod mail;
mod once;
mod supervise;

pub use bus::{Bus, Detail, SOURCE};
pub use once::{PassReport, run_once};

use std::future::Future;
use std::time::Duration;

use commercerack_events as events;
use commercerack_payments::sweep::{SweepReport, Sweeper};
use sqlx::PgPool;
use supervise::{Loops, repeat};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[derive(Debug, thiserror::Error)]
pub enum JobsError {
    #[error("database: {0}")]
    Db(#[from] sqlx::Error),
    #[error(transparent)]
    Domain(#[from] commercerack_core::Error),
    #[error("bus: {0} of {1} events not accepted (see log)")]
    Bus(usize, usize),
    #[error("render: {0}")]
    Render(#[from] commercerack_notify::RenderError),
    #[error("mail: {0}")]
    Mail(#[from] commercerack_notify::MailerError),
    /// More email than orders explain: stop and let someone look, rather than loop.
    #[error("mail cap: {0}")]
    MailCap(&'static str),
    #[error("encode: {0}")]
    Encode(#[from] serde_json::Error),
    #[error("worker: {0}")]
    Worker(String),
    #[error("worker pass: {0} failed (see log)")]
    Pass(String),
}

/// Send up to `limit` outbox events to the bus and mark the accepted ones. Returns how many were sent.
///
/// # Errors
/// Database failure, or the bus did not take every event; those stay in the outbox for the next pass.
pub async fn relay_once(pool: &PgPool, bus: &Bus, limit: i64) -> Result<usize, JobsError> {
    let mut tx = pool.begin().await?;
    let claimed = events::claim(&mut tx, limit).await?;
    if claimed.is_empty() {
        return Ok(0);
    }
    let accepted = bus.send(&claimed).await?;
    events::mark_dispatched(&mut tx, &accepted).await?;
    tx.commit().await?;
    match claimed.len() - accepted.len() {
        0 => Ok(accepted.len()),
        left => Err(JobsError::Bus(left, claimed.len())),
    }
}

/// Events per relay tx. The rows stay locked while the bus is called.
const RELAY_BATCH: i64 = 100;

/// Relay until `stop`: batches of `RELAY_BATCH`, sleep `idle` when the outbox is empty.
pub async fn relay_loop(pool: PgPool, bus: Bus, idle: Duration, stop: CancellationToken) {
    repeat(stop, || async {
        match relay_once(&pool, &bus, RELAY_BATCH).await {
            Ok(n) if i64::try_from(n) == Ok(RELAY_BATCH) => return Duration::ZERO,
            Ok(_) => {}
            Err(e) => tracing::error!(error = %e, "outbox relay"),
        }
        idle
    })
    .await;
}

/// `commercerack worker`: relay loop and sweeps until `shutdown`. Passes under way then finish.
///
/// # Errors
/// Bad payments configuration, or a loop that ended by itself (see `supervise`).
pub async fn run(
    pool: PgPool,
    bus: Bus,
    idle: Duration,
    sweeps: Sweeps,
    shutdown: impl Future<Output = ()>,
) -> Result<(), JobsError> {
    let sweeper = match &sweeps.payments {
        Some(cfg) => Some(
            Sweeper::new(pool.clone(), cfg)
                .map_err(|e| JobsError::Worker(format!("payments client: {e}")))?,
        ),
        None => None,
    };
    let shops = idle.max(SHOPS_SWEEP_MIN);
    let mut loops = Loops::default();
    let p = pool.clone();
    loops.start("relay", |stop| relay_loop(p, bus, idle, stop));
    let p = pool.clone();
    loops.start("sessions", |stop| {
        purge_sessions_loop(p, PURGE_SESSIONS_EVERY, stop)
    });
    let p = pool.clone();
    loops.start("imports", |stop| imports_loop(p, shops, stop));
    if sweeps.cart_ttl_days != 0 {
        let p = pool.clone();
        loops.start("carts", |stop| {
            purge_carts_loop(p, sweeps.cart_ttl_days, stop)
        });
    }
    if let Some(ttl) = sweeps.pending_ttl.filter(|t| !t.is_zero()) {
        loops.start("expiry", |stop| {
            expire_loop(pool, ttl, sweep_every(ttl), stop)
        });
    }
    if let Some(s) = sweeper {
        loops.start("payments", |stop| payments_loop(s, shops, stop));
    }
    loops.run_until(shutdown).await
}

/// Shortest period between sweeps that read every shop (payments, imports).
const SHOPS_SWEEP_MIN: Duration = Duration::from_secs(5);

/// Reconcile stale open intents with Stripe, cancel intents of cancelled orders and refund captures the
/// order did not take, until `stop`.
async fn payments_loop(s: Sweeper, every: Duration, stop: CancellationToken) {
    repeat(stop, || async {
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
        every
    })
    .await;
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

/// Periodic sweeps `run` starts besides the relay.
#[derive(Debug, Clone, Default)]
pub struct Sweeps {
    /// Reservation expiry (`CRK_ORDER_PENDING_TTL`); `None` or zero disables.
    pub pending_ttl: Option<Duration>,
    /// Delete carts untouched for this many days (`CRK_CART_TTL_DAYS`); 0 = keep them.
    pub cart_ttl_days: u32,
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

/// Run `expire_pending` every `every` until `stop`.
async fn expire_loop(pool: PgPool, ttl: Duration, every: Duration, stop: CancellationToken) {
    repeat(stop, || async {
        if let Err(e) = expire_pending(&pool, ttl).await {
            tracing::error!(error = %e, "order expiry");
        }
        every
    })
    .await;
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

/// Run `imports` every `every` until `stop`.
async fn imports_loop(pool: PgPool, every: Duration, stop: CancellationToken) {
    repeat(stop, || async {
        if let Err(e) = imports(&pool, Duration::from_mins(1)).await {
            tracing::error!(error = %e, "imports");
        }
        every
    })
    .await;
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

/// Run `purge_sessions` every `every` until `stop`.
async fn purge_sessions_loop(pool: PgPool, every: Duration, stop: CancellationToken) {
    repeat(stop, || async {
        match purge_sessions(&pool).await {
            Ok(0) => {}
            Ok(n) => tracing::info!(sessions = n, "purged expired sessions"),
            Err(e) => tracing::error!(error = %e, "session purge"),
        }
        every
    })
    .await;
}

/// Carts deleted per shop per pass (the rest wait for the next pass).
const PURGE_CARTS_BATCH: i64 = 10_000;

/// Delete old carts of every shop: they hold emails and addresses, and anyone can create them.
/// Returns how many were deleted.
///
/// # Errors
/// Database failure (that shop's batch rolls back).
pub async fn purge_carts(pool: &PgPool, days: u32) -> Result<u64, JobsError> {
    let shops: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM shops ORDER BY id")
        .fetch_all(pool)
        .await?;
    let mut n = 0;
    for shop in shops {
        let mut tx = commercerack_db::tenant_tx(pool, shop).await?;
        n += commercerack_cart::purge(&mut tx, days, PURGE_CARTS_BATCH).await?;
        tx.commit().await?;
    }
    Ok(n)
}

/// Run `purge_carts` every hour until `stop`.
async fn purge_carts_loop(pool: PgPool, days: u32, stop: CancellationToken) {
    repeat(stop, || async {
        match purge_carts(&pool, days).await {
            Ok(0) => {}
            Ok(n) => tracing::info!(carts = n, "purged old carts"),
            Err(e) => tracing::error!(error = %e, "cart purge"),
        }
        Duration::from_hours(1)
    })
    .await;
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
