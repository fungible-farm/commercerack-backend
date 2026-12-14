-- Transactional outbox: domain events written in the same tx as the state change (commercerack-events).
-- The relay (commercerack-jobs) drains it across tenants as crk_relay: a role whose only policy is on
-- this table, so cross-tenant reads stay impossible for request code (crk_app).
DO $$ BEGIN
    CREATE ROLE crk_relay NOLOGIN;
EXCEPTION WHEN duplicate_object OR unique_violation THEN NULL;
END $$;
GRANT USAGE ON SCHEMA public TO crk_relay;

CREATE TABLE outbox_events (
    id            uuid PRIMARY KEY,               -- v7: time-ordered → dispatch order
    shop_id       uuid NOT NULL REFERENCES shops(id) ON DELETE CASCADE,
    topic         text NOT NULL CHECK (topic ~ '^[a-z_]+\.[a-z_]+$'),
    aggregate_id  uuid NOT NULL,
    payload       jsonb NOT NULL,
    dispatched_at timestamptz,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    UNIQUE (shop_id, id)
);
CREATE INDEX outbox_pending ON outbox_events (id) WHERE dispatched_at IS NULL;
CREATE INDEX outbox_aggregate ON outbox_events (shop_id, aggregate_id, id);
SELECT crk_enable_tenant_rls('outbox_events');
REVOKE UPDATE, DELETE ON outbox_events FROM crk_app; -- append-only for request code
GRANT SELECT, UPDATE (dispatched_at, updated_at) ON outbox_events TO crk_relay;
CREATE POLICY relay_drain ON outbox_events FOR ALL TO crk_relay USING (true) WITH CHECK (true);
