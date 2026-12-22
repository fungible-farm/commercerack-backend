-- One-off data rewrites that need Rust logic (run after the schema migrations by `commercerack`, every
-- command): a name here = done. Platform table, never crk_app.
-- Review round 4 F6: `discount_once_key_canonical` rewrites pre-`email_key` once_key values (raw email)
-- to commercerack_discount::email_key (commercerack_discount::repo::backfill_once_keys).
CREATE TABLE data_migrations (
    name    text PRIMARY KEY,
    done_at timestamptz NOT NULL DEFAULT now()
);
REVOKE ALL ON data_migrations FROM crk_app;
GRANT SELECT, INSERT ON data_migrations TO crk_platform;
