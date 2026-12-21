-- Review round 4 (docs/review-log.md).

-- F2: authentic Stripe events the SDK cannot parse are kept verbatim for reconciliation (platform table,
-- written by the webhook before any tenant is known; never crk_app).
CREATE TABLE stripe_unparsed_events (
    id            text PRIMARY KEY,
    event_type    text NOT NULL,
    payload       jsonb NOT NULL,
    error         text NOT NULL,
    attempts      integer NOT NULL DEFAULT 1,
    first_seen_at timestamptz NOT NULL DEFAULT now(),
    last_seen_at  timestamptz NOT NULL DEFAULT now()
);
REVOKE ALL ON stripe_unparsed_events FROM crk_app;
GRANT SELECT, INSERT, UPDATE ON stripe_unparsed_events TO crk_platform;

-- F2: the payments sweep re-fetches open intents from Stripe (missed webhooks); last check time.
ALTER TABLE payment_intents ADD COLUMN reconciled_at timestamptz;
CREATE INDEX payment_intents_open ON payment_intents (created_at)
    WHERE status NOT IN ('succeeded', 'canceled');
