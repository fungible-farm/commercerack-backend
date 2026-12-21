-- External IdP logins (Zitadel OIDC, docs/zitadel-sso.md). One IdP user (issuer, subject) maps to one
-- customer PER SHOP: the same Zitadel account is a separate customer in shop.app4.dog and sh0p.app4.dog,
-- so shops stay isolated (RLS) while the login itself is shared.
CREATE TABLE customer_identities (
    shop_id     uuid NOT NULL REFERENCES shops(id) ON DELETE CASCADE,
    issuer      text NOT NULL,
    subject     text NOT NULL,
    customer_id uuid NOT NULL,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (shop_id, issuer, subject),
    FOREIGN KEY (shop_id, customer_id) REFERENCES customers (shop_id, id) ON DELETE CASCADE
);
CREATE INDEX customer_identities_customer ON customer_identities (customer_id);
SELECT crk_enable_tenant_rls('customer_identities');
