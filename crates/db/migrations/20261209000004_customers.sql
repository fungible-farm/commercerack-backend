CREATE TABLE customers (
    id            uuid PRIMARY KEY,
    shop_id       uuid NOT NULL REFERENCES shops(id) ON DELETE CASCADE,
    email         citext NOT NULL,
    password_hash text, -- NULL: guest / not yet registered
    first_name    text NOT NULL DEFAULT '',
    last_name     text NOT NULL DEFAULT '',
    phone         text,
    accepts_marketing boolean NOT NULL DEFAULT false,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    UNIQUE (shop_id, email),
    UNIQUE (shop_id, id)
);
SELECT crk_enable_tenant_rls('customers');

CREATE TABLE customer_addresses (
    id          uuid PRIMARY KEY,
    shop_id     uuid NOT NULL,
    customer_id uuid NOT NULL,
    is_default  boolean NOT NULL DEFAULT false,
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
    FOREIGN KEY (shop_id, customer_id) REFERENCES customers (shop_id, id) ON DELETE CASCADE
);
CREATE UNIQUE INDEX customer_addresses_one_default ON customer_addresses (customer_id) WHERE is_default;
SELECT crk_enable_tenant_rls('customer_addresses');
