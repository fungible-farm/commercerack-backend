//! `POST /webhooks/zitadel`: Zitadel Actions v2 event target. A revoking user event (see
//! `CRK_OIDC_REVOKE_EVENTS`) ends that user's SSO sessions in every shop at once (docs/zitadel-sso.md).

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use commercerack_core::Error;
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

pub async fn zitadel(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<StatusCode, Error> {
    let key = st.cfg.oidc_webhook_signing_key.as_bytes();
    let issuer = st.oidc.as_ref().map(|v| v.config().issuer.clone());
    let (false, Some(issuer)) = (key.is_empty(), issuer) else {
        return Err(Error::NotFound);
    };
    let sig = headers
        .get("zitadel-signature")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    if !commercerack_auth::revoke::verify_signature(
        sig,
        &body,
        key,
        chrono::Utc::now().timestamp(),
        st.cfg.oidc_webhook_tolerance_secs,
    ) {
        tracing::warn!(target: "audit", event = "oidc.webhook", outcome = "bad_signature");
        return Err(Error::Unauthorized);
    }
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
    let n = commercerack_auth::revoke::revoke_subject(
        &st.pool,
        &issuer,
        &ev.aggregate_id,
        &ev.event_type,
    )
    .await?;
    tracing::info!(target: "audit", event = "oidc.revoked", idp_event = %ev.event_type,
        idp_subject = %ev.aggregate_id, sessions_deleted = n);
    Ok(StatusCode::NO_CONTENT)
}
