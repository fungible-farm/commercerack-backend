//! One bounded pass over everything `run` does forever, for hosts that bill per invocation (AWS Lambda)
//! or schedule externally (`commercerack worker --once`). Nothing polls or holds a connection between
//! passes, so a scale-to-zero Postgres can suspend.

use std::time::Duration;

use commercerack_payments::sweep::{SweepReport, Sweeper};
use sqlx::PgPool;

use crate::{
    Bus, JobsError, RELAY_BATCH, Sweeps, expire_pending, imports, payments_tick, purge_carts,
    purge_sessions, relay_once,
};

/// Batches relayed per pass (the rest waits for the next pass).
const RELAY_BATCHES: usize = 10;

/// Time for CSV imports in one pass: with the other steps it must fit a 29 s Lambda.
const IMPORTS_PER_PASS: Duration = Duration::from_secs(10);

/// What one pass did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PassReport {
    /// Stripe reconciliation before expiry (zero without Stripe).
    pub payments: SweepReport,
    /// Unpaid orders cancelled.
    pub expired: usize,
    /// Outbox events sent to the bus.
    pub relayed: usize,
    /// Expired sessions deleted.
    pub sessions: u64,
    /// Old carts deleted.
    pub carts: u64,
    /// Batches of CSV imports applied.
    pub imports: usize,
}

/// Run every sweep once: payments, unpaid-order expiry, outbox relay, session and cart purge, CSV imports.
/// Payments go first, so an order whose webhook was missed is paid instead of expired.
/// Passes may overlap: rows are claimed with `SKIP LOCKED`.
///
/// # Errors
/// `JobsError::Pass` names the steps that failed; the others still ran.
pub async fn run_once(pool: &PgPool, bus: &Bus, sweeps: &Sweeps) -> Result<PassReport, JobsError> {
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
    report.relayed = failed.keep("relay", relay(pool, bus).await);
    report.sessions = failed.keep("sessions", purge_sessions(pool).await);
    if sweeps.cart_ttl_days != 0 {
        report.carts = failed.keep("carts", purge_carts(pool, sweeps.cart_ttl_days).await);
    }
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

async fn relay(pool: &PgPool, bus: &Bus) -> Result<usize, JobsError> {
    let mut sent = 0;
    for _ in 0..RELAY_BATCHES {
        let n = relay_once(pool, bus, RELAY_BATCH).await?;
        sent += n;
        if i64::try_from(n) != Ok(RELAY_BATCH) {
            break;
        }
    }
    Ok(sent)
}
