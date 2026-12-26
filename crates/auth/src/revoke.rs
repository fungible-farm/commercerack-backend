//! IdP-driven revocation (Zitadel Actions v2 event webhook, docs/zitadel-sso.md).
//!
//! On a revoking event for an IdP user (deactivated, locked, removed, tokens revoked, signed out):
//! - every `crk_` session minted from that IdP login (`sessions.idp_*`, any shop) is deleted at once;
//! - `oidc_revocations` records the time, so IdP access tokens used directly as bearer and issued at or
//!   before it are refused until they expire (a fresh login after reactivation has a later `iat`).
//!
//! Platform tables (pre-tenant, like `sessions`): never reachable by `crk_app`.

use chrono::{DateTime, Utc};
use commercerack_core::Error;
use commercerack_db::DbResultExt;
use sqlx::PgPool;

/// Slack on top of the signature window before a delivery's replay record is pruned (clock skew
/// between this process and Postgres).
const PRUNE_MARGIN_SECS: i64 = 60;

/// One verified revoking webhook delivery.
pub struct SignedEvent<'a> {
    /// The issuer whose signing key verified the delivery.
    pub issuer: &'a str,
    /// The IdP user (`sub`).
    pub subject: &'a str,
    pub event_type: &'a str,
    /// The signed `t=` of `ZITADEL-Signature` (unix seconds), as returned by [`verify_signature`].
    pub signed_at: i64,
    /// The raw signed body.
    pub body: &'a [u8],
}

/// Replay identity of a delivery: sha256 of the exact HMAC-signed message `"<t>.<body>"`. Independent
/// of the header's shape (extra or reordered `v1=` still verify), distinct for every genuine delivery.
#[must_use]
pub fn delivery_id(signed_at: i64, body: &[u8]) -> Vec<u8> {
    let mut d = ring::digest::Context::new(&ring::digest::SHA256);
    d.update(format!("{signed_at}.").as_bytes());
    d.update(body);
    d.finish().as_ref().to_vec()
}

/// Record the revocation and delete the user's IdP-derived sessions, in one transaction; returns the
/// sessions deleted, or `None` for a delivery already seen (a replay: nothing changes).
///
/// `revoked_at` is the signed time (capped at now), and only ever moves forward. Replay records whose
/// signed time is outside `window_secs` (the signature tolerance) are pruned on the way: the signature
/// check refuses those deliveries anyway.
pub async fn revoke_subject(
    pool: &PgPool,
    ev: &SignedEvent<'_>,
    window_secs: i64,
) -> Result<Option<u64>, Error> {
    let mut tx = pool.begin().await.db()?;
    sqlx::query(
        "DELETE FROM oidc_webhook_events WHERE signed_at < now() - $1::float8 * interval '1 second'",
    )
    .bind(window_secs.saturating_add(PRUNE_MARGIN_SECS))
    .execute(&mut *tx)
    .await
    .db()?;
    let fresh = sqlx::query(
        "INSERT INTO oidc_webhook_events (issuer, id, signed_at) VALUES ($1, $2, to_timestamp($3::float8)) \
         ON CONFLICT DO NOTHING",
    )
    .bind(ev.issuer)
    .bind(delivery_id(ev.signed_at, ev.body))
    .bind(ev.signed_at)
    .execute(&mut *tx)
    .await
    .db()?
    .rows_affected()
        == 1;
    if !fresh {
        tx.commit().await.db()?;
        return Ok(None);
    }
    sqlx::query(
        "INSERT INTO oidc_revocations AS r (issuer, subject, event_type, revoked_at) \
         VALUES ($1, $2, $3, LEAST(to_timestamp($4::float8), now())) \
         ON CONFLICT (issuer, subject) DO UPDATE SET \
           event_type = CASE WHEN excluded.revoked_at >= r.revoked_at THEN excluded.event_type ELSE r.event_type END, \
           revoked_at = GREATEST(r.revoked_at, excluded.revoked_at)",
    )
    .bind(ev.issuer)
    .bind(ev.subject)
    .bind(ev.event_type)
    .bind(ev.signed_at)
    .execute(&mut *tx)
    .await
    .db()?;
    let n = sqlx::query("DELETE FROM sessions WHERE idp_issuer = $1 AND idp_subject = $2")
        .bind(ev.issuer)
        .bind(ev.subject)
        .execute(&mut *tx)
        .await
        .db()?
        .rows_affected();
    tx.commit().await.db()?;
    Ok(Some(n))
}

/// `Unauthorized` when the IdP revoked this user at or after the token's `iat` (no `iat` + any
/// revocation → refused).
pub async fn ensure_not_revoked(
    pool: &PgPool,
    issuer: &str,
    subject: &str,
    issued_at: Option<i64>,
) -> Result<(), Error> {
    let at: Option<DateTime<Utc>> = sqlx::query_scalar(
        "SELECT revoked_at FROM oidc_revocations WHERE issuer = $1 AND subject = $2",
    )
    .bind(issuer)
    .bind(subject)
    .fetch_optional(pool)
    .await
    .db()?;
    if at.is_some_and(|r| is_revoked(r.timestamp(), issued_at)) {
        Err(Error::Unauthorized)
    } else {
        Ok(())
    }
}

fn is_revoked(revoked_at: i64, issued_at: Option<i64>) -> bool {
    issued_at.is_none_or(|iat| iat <= revoked_at)
}

/// Verify a `ZITADEL-Signature: t=<unix>,v1=<hex hmac-sha256("<t>.<body>")>[,v1=…]` header (Actions v2
/// targets; several `v1` while a signing key rotates); returns the signed `t` when valid. `t` must be
/// within `tolerance_secs` of `now`; a tolerance of 0 or less refuses everything (fail closed: config
/// load already rejects it).
#[must_use]
pub fn verify_signature(
    header: &str,
    body: &[u8],
    key: &[u8],
    now: i64,
    tolerance_secs: i64,
) -> Option<i64> {
    let mut t: Option<&str> = None;
    let mut sigs = vec![];
    for part in header.split(',') {
        match part.trim().split_once('=') {
            Some(("t", v)) => t = Some(v),
            Some(("v1", v)) => sigs.push(v),
            _ => {}
        }
    }
    let t = t?;
    let ts = t.parse::<i64>().ok()?;
    if tolerance_secs <= 0 || now.abs_diff(ts) > tolerance_secs.unsigned_abs() {
        return None;
    }
    let k = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, key);
    let mut msg = Vec::with_capacity(t.len() + 1 + body.len());
    msg.extend_from_slice(t.as_bytes());
    msg.push(b'.');
    msg.extend_from_slice(body);
    sigs.iter()
        .filter_map(|s| hex::decode(s).ok())
        .any(|sig| ring::hmac::verify(&k, &msg, &sig).is_ok())
        .then_some(ts)
}

#[cfg(test)]
mod tests {
    use super::{delivery_id, is_revoked, verify_signature};

    fn v(header: &str, body: &[u8], key: &[u8], now: i64, tolerance_secs: i64) -> bool {
        verify_signature(header, body, key, now, tolerance_secs).is_some()
    }

    fn sign(t: i64, body: &[u8], key: &[u8]) -> String {
        let k = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, key);
        let mut m = format!("{t}.").into_bytes();
        m.extend_from_slice(body);
        hex::encode(ring::hmac::sign(&k, &m).as_ref())
    }

    #[test]
    fn signature() {
        let (b, k, t) = (
            br#"{"event_type":"user.locked"}"#.as_slice(),
            b"sk".as_slice(),
            1_700_000_000,
        );
        let good = format!("t={t},v1={}", sign(t, b, k));
        assert!(v(&good, b, k, t + 10, 300));
        assert_eq!(
            verify_signature(&good, b, k, t + 10, 300),
            Some(t),
            "returns the signed t"
        );
        for tol in [0, -1] {
            assert!(!v(&good, b, k, t, tol), "no replay window: fail closed");
        }
        assert!(!v(&good, b, k, t + 301, 300), "too old");
        assert!(!v(&good, b, k, t - 301, 300), "too far in the future");
        assert!(v(&good, b, k, t + 300, 300), "window is inclusive");
        assert!(!v(&good, b"{}", k, t, 300), "body tampered");
        assert!(!v(&good, b, b"other", t, 300), "wrong key");
        let rotated = format!("t={t},v1=00ff,v1={}", sign(t, b, k));
        assert!(v(&rotated, b, k, t, 300), "any v1 may match");
        // qwen4 review: extreme timestamps must not overflow the window check
        let far = format!("t={},v1={}", i64::MIN, sign(i64::MIN, b, k));
        assert!(!v(&far, b, k, i64::MAX, 300), "i64 extremes");
        let wrong_t = format!("t={},v1={}", t + 1, sign(t, b, k));
        assert!(!v(&wrong_t, b, k, t, 300), "t is signed");
        for h in [
            "",
            "v1=ab",
            "t=x,v1=ab",
            &format!("t={t}"),
            &format!("t={t},v0={}", sign(t, b, k)),
        ] {
            assert!(!v(h, b, k, t, 300), "{h}");
        }
    }

    #[test]
    fn delivery_identity_is_the_signed_message() {
        let id = delivery_id(1, b"{}");
        assert_eq!(id.len(), 32);
        assert_eq!(id, delivery_id(1, b"{}"));
        assert_ne!(id, delivery_id(2, b"{}"), "another delivery");
        assert_ne!(id, delivery_id(1, b"{ }"), "another body");
    }

    #[test]
    fn revoked_by_iat() {
        assert!(is_revoked(100, Some(100)), "same second: refused");
        assert!(is_revoked(100, Some(99)));
        assert!(!is_revoked(100, Some(101)), "fresh login after revocation");
        assert!(is_revoked(100, None), "no iat: refused");
    }
}
