-- IdP revocation (Zitadel Actions v2 event webhook, docs/zitadel-sso.md).
-- Sessions minted from an IdP login remember it, so a revoking IdP event deletes them in every shop.
ALTER TABLE sessions ADD COLUMN idp_issuer text, ADD COLUMN idp_subject text;
CREATE INDEX sessions_idp ON sessions (idp_issuer, idp_subject) WHERE idp_subject IS NOT NULL;

-- Last revocation per IdP user: direct-bearer IdP tokens with iat <= revoked_at are refused.
-- Platform table (not per shop): written by the webhook, read before the tenant tx; never crk_app.
CREATE TABLE oidc_revocations (
    issuer     text NOT NULL,
    subject    text NOT NULL,
    event_type text NOT NULL,
    revoked_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (issuer, subject)
);
REVOKE ALL ON oidc_revocations FROM crk_app;
GRANT SELECT, INSERT, UPDATE ON oidc_revocations TO crk_platform;
