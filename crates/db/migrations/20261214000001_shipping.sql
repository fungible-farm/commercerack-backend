-- Shipping zones + rates (commercerack-shipping). Quoting rules live in crates/shipping/src/lib.rs.
CREATE TABLE shipping_zones (
    id         uuid PRIMARY KEY,
    shop_id    uuid NOT NULL REFERENCES shops(id) ON DELETE CASCADE,
    name       text NOT NULL CHECK (name <> ''),
    countries  text[] NOT NULL CHECK (cardinality(countries) > 0), -- ISO 3166-1 alpha-2, uppercase
    provinces  text[] NOT NULL DEFAULT '{}',                       -- empty = whole country
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (shop_id, name),
    UNIQUE (shop_id, id)
);
SELECT crk_enable_tenant_rls('shipping_zones');

CREATE TABLE shipping_rates (
    id              uuid PRIMARY KEY,
    shop_id         uuid NOT NULL,
    zone_id         uuid NOT NULL,
    name            text NOT NULL CHECK (name <> ''),
    kind            text NOT NULL CHECK (kind IN ('flat', 'weight', 'price')),
    min_value       bigint NOT NULL DEFAULT 0 CHECK (min_value >= 0), -- grams (weight) | minor units (price)
    max_value       bigint CHECK (max_value > min_value),             -- exclusive; NULL = unbounded
    price_minor     bigint NOT NULL CHECK (price_minor >= 0),
    free_over_minor bigint CHECK (free_over_minor >= 0),
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (shop_id, zone_id) REFERENCES shipping_zones (shop_id, id) ON DELETE CASCADE,
    UNIQUE (shop_id, id)
);
CREATE INDEX shipping_rates_zone ON shipping_rates (zone_id);
SELECT crk_enable_tenant_rls('shipping_rates');
