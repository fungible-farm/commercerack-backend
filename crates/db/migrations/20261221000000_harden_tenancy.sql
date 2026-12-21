-- PR 6 review follow-ups: composite tenant FKs, narrow crk_app grants, expired-session purge index.

-- 1. Every FK between tenant tables carries shop_id (guard: db/tests/rls.rs tenant_fks_include_shop_id),
--    so a row can never reference another shop's row.
ALTER TABLE product_options ADD CONSTRAINT product_options_shop_id_id_key UNIQUE (shop_id, id);
ALTER TABLE product_option_values ADD CONSTRAINT product_option_values_shop_id_id_key UNIQUE (shop_id, id);

ALTER TABLE product_option_values
    DROP CONSTRAINT product_option_values_option_id_fkey,
    ADD CONSTRAINT product_option_values_option_fkey
        FOREIGN KEY (shop_id, option_id) REFERENCES product_options (shop_id, id) ON DELETE CASCADE;

ALTER TABLE variant_option_values
    DROP CONSTRAINT variant_option_values_variant_id_fkey,
    DROP CONSTRAINT variant_option_values_option_value_id_fkey,
    ADD CONSTRAINT variant_option_values_variant_fkey
        FOREIGN KEY (shop_id, variant_id) REFERENCES variants (shop_id, id) ON DELETE CASCADE,
    ADD CONSTRAINT variant_option_values_option_value_fkey
        FOREIGN KEY (shop_id, option_value_id) REFERENCES product_option_values (shop_id, id) ON DELETE CASCADE;

-- PG15+: SET NULL (col) keeps shop_id (NOT NULL) and only clears the snapshot's variant link.
ALTER TABLE order_lines
    DROP CONSTRAINT order_lines_variant_id_fkey,
    ADD CONSTRAINT order_lines_variant_fkey
        FOREIGN KEY (shop_id, variant_id) REFERENCES variants (shop_id, id) ON DELETE SET NULL (variant_id);

-- 2. crk_app (request code, SET LOCAL ROLE in tenant_tx) gets only what it uses on the non-RLS tables.
--    Pre-tenant access (bearer lookup, login, shop bootstrap) moves to crk_platform, which a non-owner
--    login role must also be a member of (like crk_relay). crk_app is not a member, so after
--    SET LOCAL ROLE crk_app none of it is reachable.
DO $$ BEGIN
    CREATE ROLE crk_platform NOLOGIN;
EXCEPTION WHEN duplicate_object OR unique_violation THEN NULL;
END $$;
GRANT USAGE ON SCHEMA public TO crk_platform;
GRANT SELECT, INSERT, DELETE ON sessions TO crk_platform;
GRANT SELECT, INSERT, UPDATE (last_used_at, revoked_at) ON api_keys TO crk_platform;
GRANT SELECT, INSERT ON shops, shop_domains TO crk_platform;
--    sessions / api_keys: looked up before the tenant is known → nothing for crk_app.
REVOKE ALL ON sessions, api_keys FROM crk_app;
--    shops: read its own row (currency, name) and bump order_seq at checkout.
REVOKE INSERT, UPDATE, DELETE, TRUNCATE ON shops FROM crk_app;
GRANT UPDATE (order_seq) ON shops TO crk_app;
-- 🤓 not `TO crk_app`: policy roles match members too, and the login role is a member of crk_app; with a
-- non-owner login role that policy would hide every shop from login / domain resolution. current_user is
-- crk_app only after SET ROLE, so the login role keeps seeing all shops.
ALTER TABLE shops ENABLE ROW LEVEL SECURITY;
CREATE POLICY crk_app_own_shop ON shops
    USING (current_user <> 'crk_app' OR id = nullif(current_setting('app.shop_id', true), '')::uuid);
--    shop_domains: resolved by the login role; read-only for request code.
REVOKE INSERT, UPDATE, DELETE, TRUNCATE ON shop_domains FROM crk_app;
--    stripe_events: webhook dedup is insert-only (ON CONFLICT DO NOTHING).
REVOKE UPDATE, DELETE, TRUNCATE ON stripe_events FROM crk_app;

-- 3. Expired sessions are purged by the worker (commercerack_jobs::purge_sessions).
CREATE INDEX sessions_expires ON sessions (expires_at);
