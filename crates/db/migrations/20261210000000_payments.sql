-- Payments: Stripe PaymentIntents (card, Apple Pay, Google Pay). Owned by crates/payments.
CREATE TYPE payment_intent_status AS ENUM
  ('requires_payment_method', 'requires_action', 'processing', 'requires_capture', 'succeeded', 'canceled');
CREATE TYPE payment_transaction_kind AS ENUM ('authorization', 'sale', 'capture', 'void', 'refund', 'dispute');
CREATE TYPE payment_transaction_status AS ENUM ('pending', 'success', 'failure');

CREATE TABLE payment_intents (
    id               uuid PRIMARY KEY,
    shop_id          uuid NOT NULL REFERENCES shops(id) ON DELETE CASCADE,
    order_id         uuid NOT NULL,
    stripe_intent_id text NOT NULL UNIQUE,
    amount_minor     bigint NOT NULL CHECK (amount_minor > 0),
    currency         char(3) NOT NULL,
    status           payment_intent_status NOT NULL DEFAULT 'requires_payment_method',
    livemode         boolean NOT NULL,
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (shop_id, order_id) REFERENCES orders (shop_id, id) ON DELETE CASCADE,
    UNIQUE (shop_id, id)
);
CREATE INDEX payment_intents_order ON payment_intents (shop_id, order_id);
SELECT crk_enable_tenant_rls('payment_intents');

CREATE TABLE payment_transactions (
    id                uuid PRIMARY KEY,
    shop_id           uuid NOT NULL,
    payment_intent_id uuid NOT NULL,
    kind              payment_transaction_kind NOT NULL,
    status            payment_transaction_status NOT NULL,
    amount_minor      bigint NOT NULL CHECK (amount_minor >= 0),
    currency          char(3) NOT NULL,
    stripe_object_id  text NOT NULL, -- pi_/ch_/dp_ id the row was derived from
    failure_code      text,
    created_at        timestamptz NOT NULL DEFAULT now(),
    updated_at        timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (shop_id, payment_intent_id) REFERENCES payment_intents (shop_id, id) ON DELETE CASCADE,
    UNIQUE (stripe_object_id, kind) -- cumulative objects (refunds, disputes) upsert in place
);
CREATE INDEX payment_transactions_intent ON payment_transactions (payment_intent_id);
SELECT crk_enable_tenant_rls('payment_transactions');

-- Not RLS (like shop_domains): a webhook knows only the Stripe id until the tenant is resolved.
CREATE TABLE stripe_intent_routes (
    stripe_intent_id text PRIMARY KEY,
    shop_id          uuid NOT NULL REFERENCES shops(id) ON DELETE CASCADE
);

-- Not RLS: webhook idempotency, Stripe event ids are global. Stripe delivers at-least-once.
CREATE TABLE stripe_events (
    id          text PRIMARY KEY, -- evt_…
    event_type  text NOT NULL,
    received_at timestamptz NOT NULL DEFAULT now()
);
