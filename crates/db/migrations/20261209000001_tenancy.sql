-- Tenancy + platform helpers. Greenfield schema (port-map §5); legacy 152 tables are NOT ported.
CREATE EXTENSION IF NOT EXISTS citext;

-- 🤓 crk_app: unprivileged role the API assumes per request (SET LOCAL ROLE) so RLS applies even when
-- the login user owns the tables. Roles are cluster-global → guard for re-runs (sqlx::test makes many DBs).
-- Concurrent migrations (parallel sqlx::test DBs) can race on CREATE ROLE → swallow the duplicate.
-- The login role MUST be a member of crk_app (SET ROLE is superuser-or-member only). Deploy options:
--   a) login role has CREATEROLE: this migration creates + grants everything, or
--   b) infra pre-creates it:  CREATE ROLE crk_app NOLOGIN; GRANT crk_app TO <login role>;
DO $$ BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'crk_app') THEN
        CREATE ROLE crk_app NOLOGIN;
    END IF;
EXCEPTION WHEN duplicate_object OR unique_violation THEN NULL;
END $$;
DO $$ BEGIN
    IF NOT pg_has_role(current_user, 'crk_app', 'SET') THEN  -- PG16+: CREATEROLE creator gets ADMIN but SET FALSE
        EXECUTE format('GRANT crk_app TO %I WITH SET TRUE', current_user);
    END IF;
EXCEPTION WHEN insufficient_privilege THEN
    RAISE EXCEPTION 'login role % must be a member of crk_app (GRANT crk_app TO %)', current_user, current_user;
END $$;
GRANT USAGE ON SCHEMA public TO crk_app;
ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO crk_app;
ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT USAGE, SELECT ON SEQUENCES TO crk_app;

CREATE FUNCTION crk_touch_updated_at() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN NEW.updated_at := now(); RETURN NEW; END $$;

-- Tenant table: RLS forced, row visible iff shop_id = app.shop_id (set by commercerack_db::tenant_tx).
-- Unset app.shop_id → NULL → no rows (fail closed).
CREATE FUNCTION crk_enable_tenant_rls(t regclass) RETURNS void LANGUAGE plpgsql AS $$
BEGIN
    EXECUTE format('ALTER TABLE %s ENABLE ROW LEVEL SECURITY', t);
    EXECUTE format('ALTER TABLE %s FORCE ROW LEVEL SECURITY', t);
    EXECUTE format($p$CREATE POLICY tenant_isolation ON %s
        USING (shop_id = nullif(current_setting('app.shop_id', true), '')::uuid)
        WITH CHECK (shop_id = nullif(current_setting('app.shop_id', true), '')::uuid)$p$, t);
    EXECUTE format('CREATE TRIGGER touch BEFORE UPDATE ON %s FOR EACH ROW EXECUTE FUNCTION crk_touch_updated_at()', t);
END $$;

CREATE TABLE shops (
    id           uuid PRIMARY KEY,
    handle       citext NOT NULL UNIQUE CHECK (handle ~ '^[a-z0-9][a-z0-9-]{1,62}$'),
    name         text NOT NULL,
    currency     char(3) NOT NULL DEFAULT 'USD',
    order_seq    bigint NOT NULL DEFAULT 1000, -- last issued human order number
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now()
);
CREATE TRIGGER touch BEFORE UPDATE ON shops FOR EACH ROW EXECUTE FUNCTION crk_touch_updated_at();

-- Not RLS: resolved before the tenant is known (Host / X-Shop-Domain → shop).
CREATE TABLE shop_domains (
    domain     citext PRIMARY KEY,
    shop_id    uuid NOT NULL REFERENCES shops(id) ON DELETE CASCADE,
    is_primary boolean NOT NULL DEFAULT false,
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX shop_domains_shop ON shop_domains (shop_id);

CREATE TABLE staff_users (
    id            uuid PRIMARY KEY,
    shop_id       uuid NOT NULL REFERENCES shops(id) ON DELETE CASCADE,
    email         citext NOT NULL,
    password_hash text NOT NULL,
    role          text NOT NULL CHECK (role IN ('owner', 'admin', 'staff')),
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    UNIQUE (shop_id, email)
);
SELECT crk_enable_tenant_rls('staff_users');

-- Opaque bearer tokens; only sha256(token) is stored. Not RLS: looked up by hash to find the tenant.
CREATE TABLE sessions (
    token_hash  bytea PRIMARY KEY,
    shop_id     uuid NOT NULL REFERENCES shops(id) ON DELETE CASCADE,
    kind        text NOT NULL CHECK (kind IN ('staff', 'customer')),
    subject_id  uuid NOT NULL,
    expires_at  timestamptz NOT NULL,
    created_at  timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX sessions_subject ON sessions (subject_id);

-- Admin API keys (server-to-server). Same hashing as sessions; scoped to a role.
CREATE TABLE api_keys (
    token_hash   bytea PRIMARY KEY,
    id           uuid NOT NULL UNIQUE,
    shop_id      uuid NOT NULL REFERENCES shops(id) ON DELETE CASCADE,
    name         text NOT NULL,
    role         text NOT NULL CHECK (role IN ('admin', 'staff')),
    last_used_at timestamptz,
    revoked_at   timestamptz,
    created_at   timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE audit_log (
    id         uuid PRIMARY KEY,
    shop_id    uuid NOT NULL REFERENCES shops(id) ON DELETE CASCADE,
    actor      text NOT NULL,
    action     text NOT NULL,
    subject    text NOT NULL,
    data       jsonb NOT NULL DEFAULT '{}',
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);
SELECT crk_enable_tenant_rls('audit_log');
