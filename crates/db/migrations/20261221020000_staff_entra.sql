-- Staff SSO via Microsoft Entra ID (docs/entra-admin.md). Entra-provisioned staff have no password.
ALTER TABLE staff_users ALTER COLUMN password_hash DROP NOT NULL;
ALTER TABLE staff_users ADD CONSTRAINT staff_users_shop_id_id_key UNIQUE (shop_id, id); -- composite tenant FK target

-- Entra principal (issuer pins the tenant, subject = object id `oid`) → this shop's staff user.
CREATE TABLE staff_identities (
    shop_id       uuid NOT NULL REFERENCES shops(id) ON DELETE CASCADE,
    issuer        text NOT NULL,
    subject       text NOT NULL,
    staff_user_id uuid NOT NULL,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (shop_id, issuer, subject),
    FOREIGN KEY (shop_id, staff_user_id) REFERENCES staff_users (shop_id, id) ON DELETE CASCADE
);
CREATE INDEX staff_identities_staff ON staff_identities (staff_user_id);
SELECT crk_enable_tenant_rls('staff_identities');
