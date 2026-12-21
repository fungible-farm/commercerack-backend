-- Per-shop customer SSO issuer (docs/zitadel-sso.md). No row → the deployment default (CRK_OIDC_ISSUER).
-- The issuer must be one the operator allows (CRK_OIDC_ISSUERS); checked by the API on write and use.
CREATE TABLE shop_identity_providers (
    shop_id    uuid PRIMARY KEY REFERENCES shops(id) ON DELETE CASCADE,
    issuer     text NOT NULL,
    audiences  text[] NOT NULL CHECK (cardinality(audiences) > 0),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);
SELECT crk_enable_tenant_rls('shop_identity_providers');
