-- The outbox carries ids only (shop, topic, order): consumers load the order inside the shop's own tenant tx,
-- so no copy of a customer's data leaves the order tables. Events now go to EventBridge; the apalis queue goes.

-- Emails still queued in apalis hold copies of orders. Hand their events back to the relay, then drop the queue.
DO $$
DECLARE unsent uuid[];
BEGIN
    IF to_regclass('apalis.jobs') IS NOT NULL THEN
        EXECUTE 'SELECT array_agg(idempotency_key::uuid) FROM apalis.jobs '
             || 'WHERE job_type = ''crk.notify'' AND status NOT IN (''Done'', ''Killed'') AND attempts < max_attempts'
            INTO unsent;
        IF unsent IS NOT NULL THEN
            SET LOCAL ROLE crk_relay; -- RLS is forced on the owner too
            UPDATE outbox_events SET dispatched_at = NULL WHERE id = ANY (unsent);
            RESET ROLE;
        END IF;
        DROP SCHEMA apalis CASCADE;
    END IF;
END $$;

ALTER TABLE outbox_events DROP COLUMN payload;

-- Set by the email sender in the tx that sends, so an event delivered twice sends one email. Request code
-- still cannot touch the rest of a row.
ALTER TABLE outbox_events ADD COLUMN emailed_at timestamptz;
GRANT UPDATE (emailed_at, updated_at) ON outbox_events TO crk_app;
-- the sender counts recent emails before each one (loop guard)
CREATE INDEX outbox_events_emailed_idx ON outbox_events (shop_id, emailed_at) WHERE emailed_at IS NOT NULL;

-- Erasing a customer no longer has copies to remove here.
REVOKE SELECT, DELETE ON outbox_events FROM crk_platform;

-- Sender address of the shop's customer emails, on a domain verified for the shop's SES tenant. NULL = the
-- shop sends no email. Set by the operator (`commercerack mail-from`): crk_app has no UPDATE on it.
ALTER TABLE shops ADD COLUMN mail_from citext;
