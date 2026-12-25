-- audit_log gets its writer (commercerack_auth::audit). Append-only for request code; newest-first paging.
REVOKE UPDATE, DELETE, TRUNCATE ON audit_log FROM crk_app;
CREATE INDEX audit_log_shop ON audit_log (shop_id, id DESC);
