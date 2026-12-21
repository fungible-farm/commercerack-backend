-- Discount codes (commercerack-discount) and gift cards (commercerack-giftcard).

CREATE TABLE discount_codes (
    id                 uuid PRIMARY KEY,
    shop_id            uuid NOT NULL REFERENCES shops(id) ON DELETE CASCADE,
    code               citext NOT NULL CHECK (code ~ '^[A-Za-z0-9_-]{1,64}$'),
    kind               text NOT NULL CHECK (kind IN ('percentage', 'fixed')),
    -- percentage: basis points (1..10000); fixed: minor units of the shop currency
    value              bigint NOT NULL CHECK (value > 0 AND (kind = 'fixed' OR value <= 10000)),
    min_subtotal_minor bigint NOT NULL DEFAULT 0 CHECK (min_subtotal_minor >= 0),
    usage_limit        integer CHECK (usage_limit > 0),
    usage_count        integer NOT NULL DEFAULT 0 CHECK (usage_count >= 0 AND (usage_limit IS NULL OR usage_count <= usage_limit)),
    once_per_customer  boolean NOT NULL DEFAULT false,
    starts_at          timestamptz,
    ends_at            timestamptz CHECK (ends_at IS NULL OR starts_at IS NULL OR ends_at > starts_at),
    active             boolean NOT NULL DEFAULT true,
    created_at         timestamptz NOT NULL DEFAULT now(),
    updated_at         timestamptz NOT NULL DEFAULT now(),
    UNIQUE (shop_id, code),
    UNIQUE (shop_id, id)
);
SELECT crk_enable_tenant_rls('discount_codes');

-- One row per order that used a code. once_key = customer email when the code is once-per-customer
-- (NULL otherwise; NULLs never collide), so the unique index enforces it under concurrency.
CREATE TABLE discount_redemptions (
    id          uuid PRIMARY KEY,
    shop_id     uuid NOT NULL REFERENCES shops(id) ON DELETE CASCADE,
    discount_id uuid NOT NULL,
    order_id    uuid NOT NULL,
    once_key    citext,
    amount_minor bigint NOT NULL CHECK (amount_minor >= 0),
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    UNIQUE (discount_id, order_id),
    UNIQUE (discount_id, once_key),
    FOREIGN KEY (shop_id, discount_id) REFERENCES discount_codes (shop_id, id) ON DELETE CASCADE,
    FOREIGN KEY (shop_id, order_id) REFERENCES orders (shop_id, id) ON DELETE CASCADE
);
SELECT crk_enable_tenant_rls('discount_redemptions');

ALTER TABLE carts ADD COLUMN discount_code_id uuid,
    ADD FOREIGN KEY (shop_id, discount_code_id) REFERENCES discount_codes (shop_id, id) ON DELETE SET NULL (discount_code_id);

-- Gift cards: the code is shown once at issue; only sha256(normalized code) is stored.
CREATE TABLE gift_cards (
    id            uuid PRIMARY KEY,
    shop_id       uuid NOT NULL REFERENCES shops(id) ON DELETE CASCADE,
    code_hash     bytea NOT NULL,
    last4         text NOT NULL,
    currency      char(3) NOT NULL,
    initial_minor bigint NOT NULL CHECK (initial_minor > 0),
    balance_minor bigint NOT NULL CHECK (balance_minor >= 0),
    expires_at    timestamptz,
    active        boolean NOT NULL DEFAULT true,
    note          text NOT NULL DEFAULT '',
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    UNIQUE (shop_id, code_hash),
    UNIQUE (shop_id, id)
);
SELECT crk_enable_tenant_rls('gift_cards');

-- Append-only ledger; gift_cards.balance_minor = initial + Σ amount (kept in the same tx).
CREATE TABLE gift_card_transactions (
    id           uuid PRIMARY KEY,
    shop_id      uuid NOT NULL REFERENCES shops(id) ON DELETE CASCADE,
    gift_card_id uuid NOT NULL,
    order_id     uuid,
    kind         text NOT NULL CHECK (kind IN ('redeem', 'refund', 'adjust')),
    amount_minor bigint NOT NULL CHECK (amount_minor <> 0), -- negative = debit
    note         text NOT NULL DEFAULT '',
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (shop_id, gift_card_id) REFERENCES gift_cards (shop_id, id) ON DELETE CASCADE,
    FOREIGN KEY (shop_id, order_id) REFERENCES orders (shop_id, id) ON DELETE SET NULL (order_id)
);
CREATE INDEX gift_card_transactions_card ON gift_card_transactions (gift_card_id, id);
CREATE INDEX gift_card_transactions_order ON gift_card_transactions (order_id) WHERE order_id IS NOT NULL;
SELECT crk_enable_tenant_rls('gift_card_transactions');

CREATE TABLE cart_gift_cards (
    shop_id      uuid NOT NULL,
    cart_id      uuid NOT NULL,
    gift_card_id uuid NOT NULL,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (cart_id, gift_card_id),
    FOREIGN KEY (shop_id, cart_id) REFERENCES carts (shop_id, id) ON DELETE CASCADE,
    FOREIGN KEY (shop_id, gift_card_id) REFERENCES gift_cards (shop_id, id) ON DELETE CASCADE
);
SELECT crk_enable_tenant_rls('cart_gift_cards');
