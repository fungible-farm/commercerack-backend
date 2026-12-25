-- Order desk (admin plan, phase 1): staff tags and notes, shipments per line.
-- 🤓 tags and notes are staff-only: shoppers read `Order` (lines, events), never these.
ALTER TABLE orders ADD COLUMN tags text[] NOT NULL DEFAULT '{}';
CREATE INDEX orders_tags ON orders USING gin (tags);

ALTER TABLE order_lines ADD CONSTRAINT order_lines_shop_id_id_key UNIQUE (shop_id, id); -- target of tenant FKs

CREATE TABLE order_notes (
    id         uuid PRIMARY KEY,
    shop_id    uuid NOT NULL,
    order_id   uuid NOT NULL,
    author     text NOT NULL,
    body       text NOT NULL CHECK (length(body) BETWEEN 1 AND 5000),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (shop_id, order_id) REFERENCES orders (shop_id, id) ON DELETE CASCADE
);
CREATE INDEX order_notes_order ON order_notes (order_id, id);
SELECT crk_enable_tenant_rls('order_notes');

-- One row per shipment. Orders shipped before this migration have none; their lines' fulfilled_qty is right.
CREATE TABLE fulfillments (
    id         uuid PRIMARY KEY, -- chosen by the caller: a repeated request ships once
    shop_id    uuid NOT NULL,
    order_id   uuid NOT NULL,
    tracking   text,
    carrier    text,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (shop_id, order_id) REFERENCES orders (shop_id, id) ON DELETE CASCADE,
    UNIQUE (shop_id, id)
);
CREATE INDEX fulfillments_order ON fulfillments (order_id, id);
SELECT crk_enable_tenant_rls('fulfillments');

CREATE TABLE fulfillment_lines (
    shop_id        uuid NOT NULL,
    fulfillment_id uuid NOT NULL,
    order_line_id  uuid NOT NULL,
    quantity       int NOT NULL CHECK (quantity > 0),
    updated_at     timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (fulfillment_id, order_line_id),
    FOREIGN KEY (shop_id, order_line_id) REFERENCES order_lines (shop_id, id) ON DELETE CASCADE,
    FOREIGN KEY (shop_id, fulfillment_id) REFERENCES fulfillments (shop_id, id) ON DELETE CASCADE
);
SELECT crk_enable_tenant_rls('fulfillment_lines');

-- Refunds staff start. The row is committed as `pending` before the provider is called, so a lost answer is
-- retried with the same idempotency key (derived from `id`) instead of paying twice.
CREATE TABLE refunds (
    id                uuid PRIMARY KEY, -- chosen by the caller: a repeated request refunds once
    shop_id           uuid NOT NULL,
    order_id          uuid NOT NULL,
    method            text NOT NULL CHECK (method IN ('original', 'gift_card', 'manual')),
    payment_intent_id uuid,
    amount_minor      bigint NOT NULL CHECK (amount_minor > 0),
    reason            text NOT NULL DEFAULT '',
    status            text NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'succeeded', 'failed')),
    provider_ref      text,
    error             text,
    actor             text NOT NULL,
    created_at        timestamptz NOT NULL DEFAULT now(),
    updated_at        timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (shop_id, order_id) REFERENCES orders (shop_id, id) ON DELETE CASCADE,
    FOREIGN KEY (shop_id, payment_intent_id) REFERENCES payment_intents (shop_id, id) ON DELETE CASCADE,
    CHECK ((method = 'original') = (payment_intent_id IS NOT NULL)),
    UNIQUE (shop_id, id)
);
CREATE INDEX refunds_order ON refunds (order_id, id);
CREATE INDEX refunds_pending ON refunds (shop_id) WHERE status = 'pending';
SELECT crk_enable_tenant_rls('refunds');

-- Returned items that go back into stock once the refund succeeds.
CREATE TABLE refund_lines (
    shop_id       uuid NOT NULL,
    refund_id     uuid NOT NULL,
    order_line_id uuid NOT NULL,
    quantity      int NOT NULL CHECK (quantity > 0),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (refund_id, order_line_id),
    FOREIGN KEY (shop_id, order_line_id) REFERENCES order_lines (shop_id, id) ON DELETE CASCADE,
    FOREIGN KEY (shop_id, refund_id) REFERENCES refunds (shop_id, id) ON DELETE CASCADE
);
SELECT crk_enable_tenant_rls('refund_lines');
