-- Stripe PaymentIntents (cards, Apple Pay, Google Pay) for crates/payments.
-- Separate `payments` schema: keeps tests/db/schema_test.sh parity checks (public schema == schema.sql) intact.
-- 🤓 ORDERS.PAID_TXN is varchar(20); Stripe ids (pi_…, ~27 chars) do not fit, so intents live here.
CREATE SCHEMA IF NOT EXISTS payments;

CREATE TABLE payments.stripe_intents (
    intent_id  text PRIMARY KEY,
    mid        bigint NOT NULL,
    orderid    varchar(30) NOT NULL,
    amount     bigint NOT NULL,            -- minor units (cents)
    currency   char(3) NOT NULL,
    status     char(3) NOT NULL DEFAULT '', -- last ZPAY code applied from this intent
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX stripe_intents_order ON payments.stripe_intents (mid, orderid);

-- Webhook de-duplication: Stripe delivers at-least-once.
CREATE TABLE payments.stripe_events (
    event_id    text PRIMARY KEY,
    event_type  text NOT NULL,
    received_at timestamptz NOT NULL DEFAULT now()
);
