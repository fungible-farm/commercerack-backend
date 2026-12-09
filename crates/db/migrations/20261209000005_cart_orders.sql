CREATE TABLE carts (
    id               uuid PRIMARY KEY, -- v4: the id is the guest's capability to the cart
    shop_id          uuid NOT NULL REFERENCES shops(id) ON DELETE CASCADE,
    customer_id      uuid,
    email            citext,
    currency         char(3) NOT NULL,
    shipping_address jsonb, -- Address JSON; copied into order_addresses at checkout
    status           text NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'completed')),
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (shop_id, customer_id) REFERENCES customers (shop_id, id) ON DELETE SET NULL (customer_id),
    UNIQUE (shop_id, id)
);
SELECT crk_enable_tenant_rls('carts');

CREATE TABLE cart_lines (
    shop_id    uuid NOT NULL,
    cart_id    uuid NOT NULL,
    variant_id uuid NOT NULL,
    quantity   int NOT NULL CHECK (quantity > 0 AND quantity <= 1000),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (cart_id, variant_id),
    FOREIGN KEY (shop_id, cart_id) REFERENCES carts (shop_id, id) ON DELETE CASCADE,
    FOREIGN KEY (shop_id, variant_id) REFERENCES variants (shop_id, id) ON DELETE CASCADE
);
SELECT crk_enable_tenant_rls('cart_lines');

CREATE TABLE orders (
    id                 uuid PRIMARY KEY,
    shop_id            uuid NOT NULL REFERENCES shops(id) ON DELETE CASCADE,
    number             bigint NOT NULL,
    cart_id            uuid UNIQUE, -- one order per cart: checkout is idempotent
    customer_id        uuid,
    email              citext NOT NULL,
    currency           char(3) NOT NULL,
    subtotal_minor     bigint NOT NULL CHECK (subtotal_minor >= 0),
    shipping_minor     bigint NOT NULL DEFAULT 0 CHECK (shipping_minor >= 0),
    tax_minor          bigint NOT NULL DEFAULT 0 CHECK (tax_minor >= 0),
    discount_minor     bigint NOT NULL DEFAULT 0 CHECK (discount_minor >= 0),
    total_minor        bigint NOT NULL CHECK (total_minor >= 0),
    paid_minor         bigint NOT NULL DEFAULT 0 CHECK (paid_minor >= 0),
    refunded_minor     bigint NOT NULL DEFAULT 0 CHECK (refunded_minor >= 0),
    status             text NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'closed', 'cancelled')),
    financial_status   text NOT NULL DEFAULT 'pending' CHECK (financial_status IN
                           ('pending', 'authorized', 'partially_paid', 'paid', 'partially_refunded', 'refunded', 'voided')),
    fulfillment_status text NOT NULL DEFAULT 'unfulfilled' CHECK (fulfillment_status IN
                           ('unfulfilled', 'partially_fulfilled', 'fulfilled')),
    cancelled_at       timestamptz,
    created_at         timestamptz NOT NULL DEFAULT now(),
    updated_at         timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (shop_id, customer_id) REFERENCES customers (shop_id, id) ON DELETE SET NULL (customer_id),
    UNIQUE (shop_id, number),
    UNIQUE (shop_id, id),
    CHECK (total_minor = subtotal_minor + shipping_minor + tax_minor - discount_minor)
);
CREATE INDEX orders_customer ON orders (customer_id, created_at DESC);
SELECT crk_enable_tenant_rls('orders');

-- Snapshot at checkout: later catalog edits never change a placed order.
CREATE TABLE order_lines (
    id               uuid PRIMARY KEY,
    shop_id          uuid NOT NULL,
    order_id         uuid NOT NULL,
    variant_id       uuid, -- NULL once the variant is deleted
    product_id       uuid,
    sku              text,
    title            text NOT NULL,
    variant_title    text NOT NULL,
    unit_price_minor bigint NOT NULL CHECK (unit_price_minor >= 0),
    quantity         int NOT NULL CHECK (quantity > 0),
    total_minor      bigint NOT NULL CHECK (total_minor = unit_price_minor * quantity),
    fulfilled_qty    int NOT NULL DEFAULT 0 CHECK (fulfilled_qty BETWEEN 0 AND quantity),
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (shop_id, order_id) REFERENCES orders (shop_id, id) ON DELETE CASCADE,
    FOREIGN KEY (variant_id) REFERENCES variants (id) ON DELETE SET NULL
);
CREATE INDEX order_lines_order ON order_lines (order_id);
SELECT crk_enable_tenant_rls('order_lines');

CREATE TABLE order_addresses (
    shop_id     uuid NOT NULL,
    order_id    uuid NOT NULL,
    kind        text NOT NULL CHECK (kind IN ('shipping', 'billing')),
    first_name  text NOT NULL DEFAULT '',
    last_name   text NOT NULL DEFAULT '',
    company     text NOT NULL DEFAULT '',
    line1       text NOT NULL,
    line2       text NOT NULL DEFAULT '',
    city        text NOT NULL,
    region      text NOT NULL DEFAULT '',
    postal_code text NOT NULL DEFAULT '',
    country     char(2) NOT NULL,
    phone       text NOT NULL DEFAULT '',
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (order_id, kind),
    FOREIGN KEY (shop_id, order_id) REFERENCES orders (shop_id, id) ON DELETE CASCADE
);
SELECT crk_enable_tenant_rls('order_addresses');

-- Timeline: placed, payment_*, cancelled, fulfilled… (also the outbox source later).
CREATE TABLE order_events (
    id         uuid PRIMARY KEY,
    shop_id    uuid NOT NULL,
    order_id   uuid NOT NULL,
    kind       text NOT NULL,
    data       jsonb NOT NULL DEFAULT '{}',
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (shop_id, order_id) REFERENCES orders (shop_id, id) ON DELETE CASCADE
);
CREATE INDEX order_events_order ON order_events (order_id, created_at);
SELECT crk_enable_tenant_rls('order_events');
