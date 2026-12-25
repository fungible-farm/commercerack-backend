-- Shop settings kept by the admin: time zone, contact address, own wording of the customer emails, domains.
ALTER TABLE shops
    ADD COLUMN timezone text NOT NULL DEFAULT 'UTC', -- IANA name; the API checks it against pg_timezone_names
    ADD COLUMN contact_email citext;                 -- Reply-To of customer emails
GRANT UPDATE (name, timezone, contact_email) ON shops TO crk_app; -- own row only (policy crk_app_own_shop)

-- Request code manages its own shop's domains. The login role still resolves every shop's.
-- Same reasoning as crk_app_own_shop on shops: current_user is crk_app only after SET ROLE.
GRANT INSERT, DELETE ON shop_domains TO crk_app;
ALTER TABLE shop_domains ENABLE ROW LEVEL SECURITY;
CREATE POLICY crk_app_own_domains ON shop_domains
    USING (current_user <> 'crk_app' OR shop_id = nullif(current_setting('app.shop_id', true), '')::uuid);

-- The shop's own subject and message for a customer email; no row = the built-in wording.
CREATE TABLE email_templates (
    shop_id    uuid NOT NULL REFERENCES shops(id) ON DELETE CASCADE,
    name       text NOT NULL CHECK (name IN ('order_confirmation', 'payment_received', 'shipped')),
    subject    text NOT NULL CHECK (length(subject) BETWEEN 1 AND 300),
    message    text NOT NULL CHECK (length(message) BETWEEN 1 AND 10000),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (shop_id, name)
);
SELECT crk_enable_tenant_rls('email_templates');
