CREATE TABLE products (
    id           uuid PRIMARY KEY,
    shop_id      uuid NOT NULL REFERENCES shops(id) ON DELETE CASCADE,
    handle       citext NOT NULL CHECK (handle ~ '^[a-z0-9][a-z0-9-]*$'),
    title        text NOT NULL CHECK (title <> ''),
    description  text NOT NULL DEFAULT '',
    status       text NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'active', 'archived')),
    vendor       text NOT NULL DEFAULT '',
    product_type text NOT NULL DEFAULT '',
    tags         text[] NOT NULL DEFAULT '{}',
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    UNIQUE (shop_id, handle),
    UNIQUE (shop_id, id) -- composite FK target: children cannot cross tenants
);
CREATE INDEX products_shop_status ON products (shop_id, status, id);
SELECT crk_enable_tenant_rls('products');

CREATE TABLE product_options (
    id         uuid PRIMARY KEY,
    shop_id    uuid NOT NULL,
    product_id uuid NOT NULL,
    name       text NOT NULL CHECK (name <> ''),
    position   int NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (shop_id, product_id) REFERENCES products (shop_id, id) ON DELETE CASCADE,
    UNIQUE (product_id, name),
    UNIQUE (product_id, position)
);
SELECT crk_enable_tenant_rls('product_options');

CREATE TABLE product_option_values (
    id         uuid PRIMARY KEY,
    shop_id    uuid NOT NULL REFERENCES shops(id) ON DELETE CASCADE,
    option_id  uuid NOT NULL REFERENCES product_options(id) ON DELETE CASCADE,
    value      text NOT NULL CHECK (value <> ''),
    position   int NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (option_id, value)
);
SELECT crk_enable_tenant_rls('product_option_values');

CREATE TABLE variants (
    id               uuid PRIMARY KEY,
    shop_id          uuid NOT NULL,
    product_id       uuid NOT NULL,
    title            text NOT NULL, -- "Red / L", or "Default"
    sku              text,
    barcode          text,
    price_minor      bigint NOT NULL CHECK (price_minor >= 0),
    compare_at_minor bigint CHECK (compare_at_minor >= 0),
    weight_g         int NOT NULL DEFAULT 0 CHECK (weight_g >= 0),
    position         int NOT NULL,
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (shop_id, product_id) REFERENCES products (shop_id, id) ON DELETE CASCADE,
    UNIQUE (shop_id, id)
);
CREATE UNIQUE INDEX variants_shop_sku ON variants (shop_id, sku) WHERE sku IS NOT NULL;
CREATE INDEX variants_product ON variants (product_id, position);
SELECT crk_enable_tenant_rls('variants');

CREATE TABLE variant_option_values (
    shop_id         uuid NOT NULL REFERENCES shops(id) ON DELETE CASCADE,
    variant_id      uuid NOT NULL REFERENCES variants(id) ON DELETE CASCADE,
    option_value_id uuid NOT NULL REFERENCES product_option_values(id) ON DELETE CASCADE,
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (variant_id, option_value_id)
);
SELECT crk_enable_tenant_rls('variant_option_values');

CREATE TABLE collections (
    id          uuid PRIMARY KEY,
    shop_id     uuid NOT NULL REFERENCES shops(id) ON DELETE CASCADE,
    handle      citext NOT NULL CHECK (handle ~ '^[a-z0-9][a-z0-9-]*$'),
    title       text NOT NULL CHECK (title <> ''),
    description text NOT NULL DEFAULT '',
    published   boolean NOT NULL DEFAULT false,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    UNIQUE (shop_id, handle),
    UNIQUE (shop_id, id)
);
SELECT crk_enable_tenant_rls('collections');

CREATE TABLE collection_products (
    shop_id       uuid NOT NULL,
    collection_id uuid NOT NULL,
    product_id    uuid NOT NULL,
    position      int NOT NULL,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (collection_id, product_id),
    FOREIGN KEY (shop_id, collection_id) REFERENCES collections (shop_id, id) ON DELETE CASCADE,
    FOREIGN KEY (shop_id, product_id) REFERENCES products (shop_id, id) ON DELETE CASCADE
);
SELECT crk_enable_tenant_rls('collection_products');
