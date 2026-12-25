//! One bounded pass over everything `run` does forever, for hosts that bill per invocation (AWS Lambda)
//! or schedule externally (`commercerack worker --once`). Nothing polls or holds a connection between
//! passes, so a scale-to-zero Postgres can suspend.

use std::time::Duration;

use apalis::prelude::{Status, WorkerContext};
use apalis_postgres::queries::{self, ResultPayload};
use commercerack_notify::Mailer;
use commercerack_payments::sweep::{SweepReport, Sweeper};
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    Deps, JobsError, NOTIFY_QUEUE, Notify, Sweeps, deliver, expire_pending, imports, payments_tick,
    purge_sessions, relay_once, setup,
};

/// Outbox events relayed per pass (the rest wait for the next pass).
const RELAY_BATCH: i64 = 1000;
/// Emails attempted per pass, one attempt each. Bounds the pass: size the host's timeout for this many
/// SMTP round trips.
pub const MAIL_BATCH: usize = 50;
/// A job claimed by a pass that died is released once that pass was silent this long. Above lettre's
/// SMTP timeout (60 s): one slow send must not look dead.
const DEAD_AFTER: Duration = Duration::from_mins(5);

/// Time for CSV imports in one pass: with the other steps it must fit a 29 s Lambda.
const IMPORTS_PER_PASS: Duration = Duration::from_secs(10);

/// What one pass did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PassReport {
    /// Stripe reconciliation before expiry (zero without Stripe).
    pub payments: SweepReport,
    /// Unpaid orders cancelled.
    pub expired: usize,
    /// Outbox events drained.
    pub relayed: usize,
    pub mail: MailReport,
    /// Expired sessions deleted.
    pub sessions: u64,
    /// Batches of CSV imports applied.
    pub imports: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MailReport {
    pub sent: usize,
    /// Left for a later pass, up to `MAX_ATTEMPTS`.
    pub failed: usize,
}

/// Run every sweep once: payments, unpaid-order expiry, outbox relay, emails, session purge, CSV imports.
/// Payments go first, so an order whose webhook was missed is paid instead of expired.
/// Passes may overlap: rows are claimed with `SKIP LOCKED` and each job is locked to one pass.
///
/// # Errors
/// `JobsError::Pass` names the steps that failed; the others still ran. An email that could not be
/// delivered is not an error (`MailReport::failed`).
pub async fn run_once(
    pool: &PgPool,
    mailer: &Mailer,
    sweeps: &Sweeps,
) -> Result<PassReport, JobsError> {
    setup(pool).await?;
    let mut failed = Failed::default();
    let mut report = PassReport {
        payments: failed.keep("payments", payments(pool, sweeps).await),
        ..PassReport::default()
    };
    if let Some(ttl) = sweeps.pending_ttl.filter(|t| !t.is_zero()) {
        report.expired = failed.keep("expiry", expire_pending(pool, ttl).await);
    }
    if report.expired != 0 {
        // close the intents of the orders just cancelled now, not one (long) period later
        failed.keep("payments after expiry", payments(pool, sweeps).await);
    }
    report.relayed = failed.keep("relay", relay_once(pool, RELAY_BATCH).await);
    report.mail = failed.keep("mail", send_due(pool, mailer).await);
    report.sessions = failed.keep("sessions", purge_sessions(pool).await);
    // last: it takes all the time it gets, and goes on in the next pass
    report.imports = failed.keep("imports", imports(pool, IMPORTS_PER_PASS).await);
    failed.into_result().map(|()| report)
}

/// Steps of a pass that failed; a step's failure must not starve the steps after it.
#[derive(Default)]
struct Failed(Vec<&'static str>);

impl Failed {
    fn keep<T: Default>(&mut self, step: &'static str, r: Result<T, JobsError>) -> T {
        r.unwrap_or_else(|e| {
            tracing::error!(step, error = %e, "worker pass");
            self.0.push(step);
            T::default()
        })
    }

    fn into_result(self) -> Result<(), JobsError> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(JobsError::Pass(self.0.join(", ")))
        }
    }
}

async fn payments(pool: &PgPool, sweeps: &Sweeps) -> Result<SweepReport, JobsError> {
    let Some(cfg) = &sweeps.payments else {
        return Ok(SweepReport::default());
    };
    let sweeper = Sweeper::new(pool.clone(), cfg)
        .map_err(|e| JobsError::Worker(format!("payments client: {e}")))?;
    Ok(payments_tick(&sweeper).await?.unwrap_or_default())
}

/// Claim up to `MAIL_BATCH` due notification jobs and try each once.
///
/// 🤓 Not an apalis `Worker` stopped when the queue looks empty: apalis re-fetches a `Failed` job at once,
/// so a mail outage would burn all `MAX_ATTEMPTS` inside one pass. Claiming a single batch gives each job
/// one attempt per pass. The claim, lock and ack are apalis' own queries, so `run` and `run_once` can
/// share the queue.
async fn send_due(pool: &PgPool, mailer: &Mailer) -> Result<MailReport, JobsError> {
    let cfg = apalis_postgres::Config::default()
        .queue(NOTIFY_QUEUE)
        .batch_size(MAIL_BATCH);
    let me = WorkerContext::new(&format!("crk-notify-once-{}", Uuid::now_v7()));

    let mut tx = pool.begin().await?;
    queries::reenqueue_orphaned(&mut *tx, NOTIFY_QUEUE, DEAD_AFTER.as_secs()).await?;
    // registered with a dummy `last_seen`; keep_alive sets it from the database clock
    queries::register_worker(&mut *tx, NOTIFY_QUEUE, &me, &0_i64.into(), "PgStorage").await?;
    queries::keep_alive(&mut *tx, NOTIFY_QUEUE, &me).await?;
    let tasks = queries::fetch_next(&mut *tx, &cfg, &me).await?;
    tx.commit().await?;

    let deps = Deps {
        pool: pool.clone(),
        mailer: mailer.clone(),
    };
    let mut report = MailReport::default();
    for task in tasks {
        let (args, ctx) = task.take();
        let Some(task_id) = ctx.task_id().cloned() else {
            continue; // unreachable: fetch_next always sets the id
        };
        queries::keep_alive(&mut *pool.acquire().await?, NOTIFY_QUEUE, &me).await?;
        let result = attempt(&deps, &args).await;
        let status = match &result {
            Ok(()) => {
                report.sent += 1;
                Status::Done
            }
            Err(e) => {
                tracing::warn!(job = %task_id, error = %e, "notification failed");
                report.failed += 1;
                Status::Failed
            }
        };
        // acked one by one: a pass killed halfway re-sends at most the email in flight
        let ack = ResultPayload {
            task_id,
            attempt: ctx.attempt() + 1,
            status,
            result: result
                .map(|()| serde_json::Value::Null)
                .map_err(|e| e.to_string()),
        };
        queries::handle_results(&mut *pool.acquire().await?, &[&ack], me.name()).await?;
    }
    Ok(report)
}

async fn attempt(deps: &Deps, args: &[u8]) -> Result<(), JobsError> {
    let job: Notify = serde_json::from_slice(args)?;
    deliver(deps, &job.event).await?;
    Ok(())
}
