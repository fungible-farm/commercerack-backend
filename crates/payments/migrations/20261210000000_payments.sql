-- Payments (Stripe PaymentIntents: card, Apple Pay, Google Pay). Ids are uuid v7, generated in Rust.
-- 🤓 moves to crates/db/migrations with shop_id REFERENCES shops(id) ON DELETE CASCADE + crk_enable_tenant_rls()
-- once commercerack-db lands (core-api thread contract); until then shop_id/order_id are plain uuids.
CREATE TYPE payment_intent_status AS ENUM
  ('requires_payment_method', 'requires_action', 'processing', 'requires_capture', 'succeeded', 'canceled');
CREATE TYPE payment_transaction_kind AS ENUM ('authorization', 'sale', 'capture', 'void', 'refund', 'dispute');
CREATE TYPE payment_transaction_status AS ENUM ('pending', 'success', 'failure');

CREATE TABLE payment_intents (
    id               uuid PRIMARY KEY,
    shop_id          uuid NOT NULL,
    order_id         uuid NOT NULL,
    stripe_intent_id text NOT NULL UNIQUE,
    amount_minor     bigint NOT NULL CHECK (amount_minor > 0),
    currency         char(3) NOT NULL,          -- ISO 4217, uppercase (core::money convention)
    status           payment_intent_status NOT NULL DEFAULT 'requires_payment_method',
    livemode         boolean NOT NULL,
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX payment_intents_order ON payment_intents (shop_id, order_id);

CREATE TABLE payment_transactions (
    id                uuid PRIMARY KEY,
    shop_id           uuid NOT NULL,
    payment_intent_id uuid NOT NULL REFERENCES payment_intents (id),
    kind              payment_transaction_kind NOT NULL,
    status            payment_transaction_status NOT NULL,
    amount_minor      bigint NOT NULL CHECK (amount_minor >= 0),
    currency          char(3) NOT NULL,
    stripe_object_id  text NOT NULL,           -- pi_/ch_/dp_ id the row was derived from
    failure_code      text,
    created_at        timestamptz NOT NULL DEFAULT now(),
    updated_at        timestamptz NOT NULL DEFAULT now(),
    UNIQUE (stripe_object_id, kind)
);
CREATE INDEX payment_transactions_intent ON payment_transactions (payment_intent_id);

-- Webhook idempotency: Stripe delivers at-least-once.
CREATE TABLE stripe_events (
    id          text PRIMARY KEY,               -- evt_…
    event_type  text NOT NULL,
    received_at timestamptz NOT NULL DEFAULT now()
);
