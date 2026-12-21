-- Destination tax rates (commercerack-tax). Country-wide (province NULL) + province rates stack.
CREATE TABLE tax_rates (
    id               uuid PRIMARY KEY,
    shop_id          uuid NOT NULL REFERENCES shops(id) ON DELETE CASCADE,
    country          char(2) NOT NULL CHECK (country ~ '^[A-Z]{2}$'),
    province         text CHECK (province <> ''),
    rate_bps         int NOT NULL CHECK (rate_bps BETWEEN 0 AND 10000),
    name             text NOT NULL CHECK (name <> ''),
    shipping_taxable boolean NOT NULL DEFAULT false,
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    UNIQUE NULLS NOT DISTINCT (shop_id, country, province),
    UNIQUE (shop_id, id)
);
SELECT crk_enable_tenant_rls('tax_rates');
