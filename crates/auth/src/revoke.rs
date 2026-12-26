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

/// Record the revocation and delete the user's IdP-derived sessions; returns sessions deleted.
pub async fn revoke_subject(
    pool: &PgPool,
    issuer: &str,
    subject: &str,
    event: &str,
) -> Result<u64, Error> {
    sqlx::query(
        "INSERT INTO oidc_revocations (issuer, subject, event_type) VALUES ($1, $2, $3) \
         ON CONFLICT (issuer, subject) DO UPDATE SET revoked_at = now(), event_type = excluded.event_type",
    )
    .bind(issuer)
    .bind(subject)
    .bind(event)
    .execute(pool)
    .await
    .db()?;
    Ok(
        sqlx::query("DELETE FROM sessions WHERE idp_issuer = $1 AND idp_subject = $2")
            .bind(issuer)
            .bind(subject)
            .execute(pool)
            .await
            .db()?
            .rows_affected(),
    )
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
/// targets; several `v1` while a signing key rotates). `tolerance_secs = 0` disables the replay window.
#[must_use]
pub fn verify_signature(
    header: &str,
    body: &[u8],
    key: &[u8],
    now: i64,
    tolerance_secs: i64,
) -> bool {
    let mut t: Option<&str> = None;
    let mut sigs = vec![];
    for part in header.split(',') {
        match part.trim().split_once('=') {
            Some(("t", v)) => t = Some(v),
            Some(("v1", v)) => sigs.push(v),
            _ => {}
        }
    }
    let Some(t) = t else { return false };
    let Ok(ts) = t.parse::<i64>() else {
        return false;
    };
    if tolerance_secs > 0 && now.abs_diff(ts) > tolerance_secs.unsigned_abs() {
        return false;
    }
    let k = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, key);
    let mut msg = Vec::with_capacity(t.len() + 1 + body.len());
    msg.extend_from_slice(t.as_bytes());
    msg.push(b'.');
    msg.extend_from_slice(body);
    sigs.iter()
        .filter_map(|s| hex::decode(s).ok())
        .any(|sig| ring::hmac::verify(&k, &msg, &sig).is_ok())
}

#[cfg(test)]
mod tests {
    use super::{is_revoked, verify_signature};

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
        assert!(verify_signature(&good, b, k, t + 10, 300));
        assert!(
            verify_signature(&good, b, k, t + 10_000, 0),
            "tolerance 0 = no replay window"
        );
        assert!(!verify_signature(&good, b, k, t + 301, 300), "too old");
        assert!(
            !verify_signature(&good, b, k, t - 301, 300),
            "too far in the future"
        );
        assert!(
            verify_signature(&good, b, k, t + 300, 300),
            "window is inclusive"
        );
        assert!(!verify_signature(&good, b"{}", k, t, 300), "body tampered");
        assert!(!verify_signature(&good, b, b"other", t, 300), "wrong key");
        let rotated = format!("t={t},v1=00ff,v1={}", sign(t, b, k));
        assert!(verify_signature(&rotated, b, k, t, 300), "any v1 may match");
        // qwen4 review: extreme timestamps must not overflow the window check
        let far = format!("t={},v1={}", i64::MIN, sign(i64::MIN, b, k));
        assert!(!verify_signature(&far, b, k, i64::MAX, 300), "i64 extremes");
        let wrong_t = format!("t={},v1={}", t + 1, sign(t, b, k));
        assert!(!verify_signature(&wrong_t, b, k, t, 300), "t is signed");
        for h in [
            "",
            "v1=ab",
            "t=x,v1=ab",
            &format!("t={t}"),
            &format!("t={t},v0={}", sign(t, b, k)),
        ] {
            assert!(!verify_signature(h, b, k, t, 300), "{h}");
        }
    }

    #[test]
    fn revoked_by_iat() {
        assert!(is_revoked(100, Some(100)), "same second: refused");
        assert!(is_revoked(100, Some(99)));
        assert!(!is_revoked(100, Some(101)), "fresh login after revocation");
        assert!(is_revoked(100, None), "no iat: refused");
    }
}
