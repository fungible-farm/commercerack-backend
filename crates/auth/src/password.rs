//! argon2id (RustCrypto defaults: m=19MiB, t=2, p=1 — OWASP baseline).
//! Request handlers use [`hash_async`] / [`verify_async`]: Argon2 runs on tokio's blocking pool (never
//! on an async worker), at most one job per CPU at a time (each also holds ~19 MiB).

use std::num::NonZeroUsize;
use std::sync::{Arc, LazyLock};

use argon2::Argon2;
use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use commercerack_core::Error;
use tokio::sync::Semaphore;

pub const MIN_LEN: usize = 10;
/// Cap input so an unauthenticated caller can't make Argon2 chew arbitrarily large bodies.
pub const MAX_LEN: usize = 128;

/// PHC string, e.g. `$argon2id$v=19$m=19456,t=2,p=1$…`.
pub fn hash(password: &str) -> Result<String, Error> {
    if password.chars().count() < MIN_LEN {
        return Err(Error::invalid(format!(
            "password must be at least {MIN_LEN} characters"
        )));
    }
    if password.chars().count() > MAX_LEN {
        return Err(Error::invalid(format!(
            "password must be at most {MAX_LEN} characters"
        )));
    }
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| Error::Internal(e.to_string()))
}

/// `false` for wrong password or malformed hash. `None` hash still burns one verify (timing parity).
#[must_use]
pub fn verify(password: &str, phc: Option<&str>) -> bool {
    // 🤓 fixed dummy hash so unknown-email logins cost the same as wrong-password logins
    const DUMMY: &str = "$argon2id$v=19$m=19456,t=2,p=1$c29tZXNhbHRzb21lc2FsdA$Q9c3DWo2r5dVdB3E2t4u+WqXGJ3FnpBJ0x1Yd7OgEJw";
    if password.len() > MAX_LEN * 4 {
        return false; // > MAX_LEN chars can never have been hashed; skip the Argon2 cost
    }
    let target = phc.unwrap_or(DUMMY);
    let ok = PasswordHash::new(target).is_ok_and(|h| {
        Argon2::default()
            .verify_password(password.as_bytes(), &h)
            .is_ok()
    });
    ok && phc.is_some()
}

/// 🤓 bounds Argon2 memory + CPU: the blocking pool alone would run up to 512 jobs (~10 GiB) at once.
static SLOTS: LazyLock<Arc<Semaphore>> = LazyLock::new(|| {
    let n = std::thread::available_parallelism().map_or(4, NonZeroUsize::get);
    Arc::new(Semaphore::new(n))
});

/// The job holds its slot itself: a request that is dropped cannot stop it, so must not free the slot.
async fn off_runtime<T: Send + 'static>(
    slots: &Arc<Semaphore>,
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Error> {
    let slot = Arc::clone(slots)
        .acquire_owned()
        .await
        .map_err(|e| Error::Internal(e.to_string()))?;
    tokio::task::spawn_blocking(move || {
        let _slot = slot;
        f()
    })
    .await
    .map_err(|e| Error::Internal(e.to_string()))
}

/// [`hash`] on the blocking pool.
pub async fn hash_async(password: &str) -> Result<String, Error> {
    let p = password.to_owned();
    off_runtime(&SLOTS, move || hash(&p)).await?
}

/// [`verify`] on the blocking pool; a failed worker counts as a mismatch (fail closed).
pub async fn verify_async(password: &str, phc: Option<&str>) -> bool {
    let (p, h) = (password.to_owned(), phc.map(str::to_owned));
    off_runtime(&SLOTS, move || verify(&p, h.as_deref()))
        .await
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// PR 6 follow-up: Argon2 must not stall the async worker. On a single-threaded runtime a ticker
    /// task only runs while the login awaits; an inline verify would leave it at 0.
    #[tokio::test(flavor = "current_thread")]
    async fn async_variants_run_off_the_runtime_thread() {
        let h = super::hash_async("correct horse battery")
            .await
            .expect("hash");
        let ticks = Arc::new(AtomicU32::new(0));
        let t = Arc::clone(&ticks);
        let ticker = tokio::spawn(async move {
            loop {
                t.fetch_add(1, Ordering::Relaxed);
                tokio::task::yield_now().await;
            }
        });
        assert!(super::verify_async("correct horse battery", Some(&h)).await);
        assert!(
            ticks.load(Ordering::Relaxed) > 0,
            "runtime thread was blocked"
        );
        let before = ticks.load(Ordering::Relaxed);
        assert!(!super::verify_async("wrong password!!", Some(&h)).await);
        assert!(!super::verify_async("correct horse battery", None).await);
        assert!(super::hash_async("short").await.is_err());
        assert!(ticks.load(Ordering::Relaxed) > before);
        ticker.abort();
    }

    #[tokio::test]
    async fn a_dropped_request_keeps_its_slot_until_the_job_ends() {
        let slots = Arc::new(tokio::sync::Semaphore::new(1));
        let (started, has_started) = tokio::sync::oneshot::channel();
        let (end, ended) = std::sync::mpsc::channel::<()>();
        let (s, wait) = (Arc::clone(&slots), std::time::Duration::from_secs(10));
        let request = tokio::spawn(async move {
            super::off_runtime(&s, move || {
                let _ = started.send(());
                ended.recv_timeout(wait).expect("released by the test");
            })
            .await
        });
        has_started.await.expect("job runs");
        request.abort();
        assert!(request.await.expect_err("dropped").is_cancelled());
        assert_eq!(slots.available_permits(), 0, "the job still runs");
        end.send(()).expect("job waits");
        let free = tokio::time::timeout(wait, slots.acquire()).await;
        assert!(free.expect("freed when the job ended").is_ok());
    }

    #[test]
    fn roundtrip_and_reject() {
        let h = super::hash("correct horse battery").expect("hash");
        assert!(h.starts_with("$argon2id$"));
        assert!(super::verify("correct horse battery", Some(&h)));
        assert!(!super::verify("wrong password!!", Some(&h)));
        assert!(!super::verify("correct horse battery", None));
        assert!(super::hash("short").is_err());
        assert!(super::hash(&"x".repeat(super::MAX_LEN + 1)).is_err());
        assert!(!super::verify(
            &"x".repeat(super::MAX_LEN * 4 + 1),
            Some(&h)
        ));
    }
}
