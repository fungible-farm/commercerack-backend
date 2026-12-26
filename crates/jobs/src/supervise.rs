//! The worker's loops: they stop together, between two passes. A loop that ends by itself (a panic) ends the
//! worker with an error, so that the container restarts it; otherwise that work would silently stay undone.

use std::collections::HashMap;
use std::future::Future;
use std::time::Duration;

use tokio::task::{Id, JoinError, JoinSet};
use tokio_util::sync::CancellationToken;

use crate::JobsError;

/// Time the passes under way get to finish: less than the 10 s `docker stop` waits before it kills.
const DRAIN: Duration = Duration::from_secs(8);

/// Run `pass` until `stop`, sleeping for what it returns in between. `stop` ends the sleep, never a pass.
pub(crate) async fn repeat<F: Future<Output = Duration>>(
    stop: CancellationToken,
    mut pass: impl FnMut() -> F,
) {
    while !stop.is_cancelled() {
        let pause = pass().await;
        tokio::select! {
            () = stop.cancelled() => {}
            () = tokio::time::sleep(pause) => {}
        }
    }
}

#[derive(Default)]
pub(crate) struct Loops {
    stop: CancellationToken,
    tasks: JoinSet<()>,
    names: HashMap<Id, &'static str>,
}

impl Loops {
    /// Start `make(stop)`; it must end soon after `stop`.
    pub(crate) fn start<F>(&mut self, name: &'static str, make: impl FnOnce(CancellationToken) -> F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let task = self.tasks.spawn(make(self.stop.clone()));
        self.names.insert(task.id(), name);
    }

    /// Wait for `shutdown`, or for the first loop that ends before it; then stop the rest and wait for them.
    /// What has not finished after [`DRAIN`] is dropped (its transaction rolls back).
    ///
    /// # Errors
    /// `Worker`: names the loop that ended by itself.
    pub(crate) async fn run_until(
        mut self,
        shutdown: impl Future<Output = ()>,
    ) -> Result<(), JobsError> {
        let ended = tokio::select! {
            () = shutdown => None,
            Some(r) = self.tasks.join_next_with_id() => Some(self.describe(r)),
        };
        self.stop.cancel();
        let drained = tokio::time::timeout(DRAIN, async {
            while let Some(r) = self.tasks.join_next().await {
                if let Err(e) = r {
                    tracing::error!(error = %e, "worker loop failed while stopping");
                }
            }
        })
        .await;
        if drained.is_err() {
            tracing::warn!(
                loops = self.tasks.len(),
                "worker passes dropped at shutdown"
            );
        }
        ended.map_or(Ok(()), |e| Err(JobsError::Worker(e)))
    }

    fn describe(&self, r: Result<(Id, ()), JoinError>) -> String {
        let (id, why) = match r {
            Ok((id, ())) => (id, "it returned".to_owned()),
            Err(e) => (e.id(), e.to_string()),
        };
        let name = self.names.get(&id).unwrap_or(&"unknown");
        format!("the {name} loop ended: {why}")
    }
}

#[cfg(test)]
mod tests {
    use std::future::{pending, ready};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    use tokio::time::{Instant, sleep};

    use super::*;

    const HOUR: Duration = Duration::from_hours(1);

    /// A loop whose pass takes `takes` and counts itself in `done` at its end.
    fn slow(loops: &mut Loops, takes: Duration, done: &Arc<AtomicU32>) {
        let done = done.clone();
        loops.start("slow", |stop| {
            repeat(stop, move || {
                let done = done.clone();
                async move {
                    sleep(takes).await;
                    done.fetch_add(1, Ordering::Relaxed);
                    HOUR
                }
            })
        });
    }

    #[tokio::test(start_paused = true)]
    async fn shutdown_waits_for_the_pass_under_way() {
        let (mut loops, done) = (Loops::default(), Arc::new(AtomicU32::new(0)));
        slow(&mut loops, Duration::from_secs(5), &done);
        let t = Instant::now();
        let r = loops.run_until(sleep(Duration::from_secs(1))).await;
        assert!(r.is_ok());
        assert_eq!(
            done.load(Ordering::Relaxed),
            1,
            "finished, and no other began"
        );
        assert_eq!(t.elapsed().as_secs(), 5, "not the hour of sleep after it");
    }

    #[tokio::test(start_paused = true)]
    async fn a_stuck_pass_is_dropped() {
        let (mut loops, done) = (Loops::default(), Arc::new(AtomicU32::new(0)));
        slow(&mut loops, HOUR, &done);
        let t = Instant::now();
        assert!(loops.run_until(sleep(Duration::from_secs(1))).await.is_ok());
        assert_eq!(t.elapsed(), Duration::from_secs(1) + DRAIN);
        assert_eq!(done.load(Ordering::Relaxed), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn a_loop_that_ends_ends_the_worker() {
        let (mut loops, done) = (Loops::default(), Arc::new(AtomicU32::new(0)));
        slow(&mut loops, Duration::from_secs(5), &done);
        loops.start("broken", |_| async {
            sleep(Duration::from_secs(1)).await;
            panic!("bug");
        });
        let e = loops.run_until(pending()).await.expect_err("fails");
        let e = e.to_string();
        assert!(
            e.contains("the broken loop ended") && e.contains("bug"),
            "{e}"
        );
        assert_eq!(
            done.load(Ordering::Relaxed),
            1,
            "the others finish their pass"
        );

        let mut loops = Loops::default();
        loops.start("short", |_| ready(()));
        let e = loops.run_until(pending()).await.expect_err("fails");
        assert_eq!(e.to_string(), "worker: the short loop ended: it returned");
    }

    #[tokio::test(start_paused = true)]
    async fn passes_repeat_after_the_pause_they_ask_for() {
        let (mut loops, passes) = (Loops::default(), Arc::new(AtomicU32::new(0)));
        let n = passes.clone();
        loops.start("ticking", |stop| {
            repeat(stop, move || {
                n.fetch_add(1, Ordering::Relaxed);
                ready(Duration::from_secs(10))
            })
        });
        let _ = loops.run_until(sleep(Duration::from_secs(25))).await;
        assert_eq!(passes.load(Ordering::Relaxed), 3, "at 0, 10 and 20 s");
    }
}
