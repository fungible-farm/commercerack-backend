//! `POST /webhooks/zitadel`: Zitadel Actions v2 event target. A revoking user event (see
//! `CRK_OIDC_REVOKE_EVENTS`) ends that user's SSO sessions in every shop at once (docs/zitadel-sso.md).

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use commercerack_core::Error;
use secrecy::ExposeSecret;
use serde::Deserialize;

use crate::AppState;

/// The fields used from an Actions v2 event body (the rest, incl. `event_payload`, is ignored).
#[derive(Deserialize)]
struct ZitadelEvent {
    event_type: String,
    #[serde(rename = "aggregateType")]
    aggregate_type: String,
    /// For `user.*` events: the user id = the `sub` of that user's tokens.
    #[serde(rename = "aggregateID")]
    aggregate_id: String,
}

/// `(issuer, signing key)`: the default issuer's key plus `CRK_OIDC_WEBHOOK_KEYS` (allowed issuers only).
fn webhook_keys(st: &AppState) -> Vec<(String, String)> {
    let mut keys: Vec<(String, String)> = st
        .cfg
        .oidc_webhook_keys
        .expose_secret()
        .split(',')
        .filter_map(|p| p.trim().rsplit_once('|'))
        .filter(|(i, k)| !k.is_empty() && st.oidc.is_allowed(i))
        .map(|(i, k)| (i.to_owned(), k.to_owned()))
        .collect();
    if let Some(d) = st.oidc.default_verifier()
        && !st.cfg.oidc_webhook_signing_key.expose_secret().is_empty()
    {
        keys.push((
            d.config().issuer.clone(),
            st.cfg.oidc_webhook_signing_key.expose_secret().to_owned(),
        ));
    }
    keys
}

pub async fn zitadel(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<StatusCode, Error> {
    let keys = webhook_keys(&st);
    if keys.is_empty() {
        return Err(Error::NotFound);
    }
    let sig = headers
        .get("zitadel-signature")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    let now = chrono::Utc::now().timestamp();
    // one target (and signing key) per issuer: the key that verifies names the issuer
    let tolerance = st.cfg.oidc_webhook_tolerance_secs;
    let Some((issuer, signed_at)) = keys.into_iter().find_map(|(issuer, key)| {
        commercerack_auth::revoke::verify_signature(sig, &body, key.as_bytes(), now, tolerance)
            .map(|t| (issuer, t))
    }) else {
        tracing::warn!(target: "audit", event = "oidc.webhook", outcome = "bad_signature");
        return Err(Error::Unauthorized);
    };
    let ev: ZitadelEvent =
        serde_json::from_slice(&body).map_err(|e| Error::invalid(e.to_string()))?;
    let revoking = ev.aggregate_type == "user"
        && st
            .cfg
            .oidc_revoke_events
            .split(',')
            .any(|e| e.trim() == ev.event_type);
    if !revoking {
        return Ok(StatusCode::NO_CONTENT); // subscribed to more than we act on: acknowledge, ignore
    }
    let signed = commercerack_auth::revoke::SignedEvent {
        issuer: &issuer,
        subject: &ev.aggregate_id,
        event_type: &ev.event_type,
        signed_at,
        body: &body,
    };
    let Some(n) = commercerack_auth::revoke::revoke_subject(&st.pool, &signed, tolerance).await?
    else {
        // already applied: a replayed delivery is acknowledged and changes nothing
        tracing::warn!(target: "audit", event = "oidc.webhook", outcome = "replay",
            idp_event = %ev.event_type, idp_subject = %ev.aggregate_id);
        return Ok(StatusCode::NO_CONTENT);
    };
    tracing::info!(target: "audit", event = "oidc.revoked", idp_event = %ev.event_type,
        idp_subject = %ev.aggregate_id, sessions_deleted = n);
    Ok(StatusCode::NO_CONTENT)
}
