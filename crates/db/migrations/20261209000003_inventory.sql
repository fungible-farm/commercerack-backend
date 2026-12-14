CREATE TABLE locations (
    id         uuid PRIMARY KEY,
    shop_id    uuid NOT NULL REFERENCES shops(id) ON DELETE CASCADE,
    name       text NOT NULL CHECK (name <> ''),
    is_default boolean NOT NULL DEFAULT false,
    active     boolean NOT NULL DEFAULT true,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (shop_id, id)
);
CREATE UNIQUE INDEX locations_one_default ON locations (shop_id) WHERE is_default;
SELECT crk_enable_tenant_rls('locations');

-- One per variant: whether stock is tracked and whether overselling is allowed.
CREATE TABLE inventory_items (
    id              uuid PRIMARY KEY,
    shop_id         uuid NOT NULL,
    variant_id      uuid NOT NULL UNIQUE,
    tracked         boolean NOT NULL DEFAULT true,
    allow_backorder boolean NOT NULL DEFAULT false,
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (shop_id, variant_id) REFERENCES variants (shop_id, id) ON DELETE CASCADE,
    UNIQUE (shop_id, id)
);
SELECT crk_enable_tenant_rls('inventory_items');

-- available: sellable now; committed: sold on open orders, not yet fulfilled.
CREATE TABLE inventory_levels (
    shop_id           uuid NOT NULL,
    inventory_item_id uuid NOT NULL,
    location_id       uuid NOT NULL,
    available         int NOT NULL DEFAULT 0,
    committed         int NOT NULL DEFAULT 0 CHECK (committed >= 0),
    incoming          int NOT NULL DEFAULT 0 CHECK (incoming >= 0),
    created_at        timestamptz NOT NULL DEFAULT now(),
    updated_at        timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (inventory_item_id, location_id),
    FOREIGN KEY (shop_id, inventory_item_id) REFERENCES inventory_items (shop_id, id) ON DELETE CASCADE,
    FOREIGN KEY (shop_id, location_id) REFERENCES locations (shop_id, id) ON DELETE CASCADE
);
SELECT crk_enable_tenant_rls('inventory_levels');

-- Append-only ledger; every change to available/committed writes one row.
CREATE TABLE inventory_adjustments (
    id                uuid PRIMARY KEY,
    shop_id           uuid NOT NULL REFERENCES shops(id) ON DELETE CASCADE,
    inventory_item_id uuid NOT NULL,
    location_id       uuid NOT NULL,
    available_delta   int NOT NULL,
    committed_delta   int NOT NULL DEFAULT 0,
    reason            text NOT NULL CHECK (reason IN ('received', 'correction', 'order_placed', 'order_cancelled', 'fulfilled', 'restock')),
    reference         text,
    created_at        timestamptz NOT NULL DEFAULT now(),
    updated_at        timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX inventory_adjustments_item ON inventory_adjustments (inventory_item_id, created_at);
SELECT crk_enable_tenant_rls('inventory_adjustments');
CREATE FUNCTION crk_append_only() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN RAISE EXCEPTION '% is append-only', TG_TABLE_NAME; END $$;
CREATE TRIGGER append_only BEFORE UPDATE OR DELETE ON inventory_adjustments
    FOR EACH ROW EXECUTE FUNCTION crk_append_only();
