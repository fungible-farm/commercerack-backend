-- Zitadel revocation webhook replay guard (docs/zitadel-sso.md). One row per accepted signed delivery:
-- id = sha256("<t>.<body>"), the exact HMAC-signed message, so a replay (even with a reshaped
-- ZITADEL-Signature header) is acknowledged and dropped. Rows whose signed t is older than the
-- signature window (plus margin) are pruned by the webhook itself: the signature check rejects them.
-- Platform table (not per shop), like oidc_revocations: written by the webhook; never crk_app.
CREATE TABLE oidc_webhook_events (
    issuer    text NOT NULL,
    id        bytea NOT NULL,
    signed_at timestamptz NOT NULL,
    seen_at   timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (issuer, id)
);
CREATE INDEX oidc_webhook_events_signed_at ON oidc_webhook_events (signed_at);
REVOKE ALL ON oidc_webhook_events FROM crk_app;
GRANT SELECT, INSERT, DELETE ON oidc_webhook_events TO crk_platform;
