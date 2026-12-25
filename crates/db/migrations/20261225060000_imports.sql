-- CSV imports (admin plan, phase 5). A checked file waits as `import_rows` until staff confirm it. Each batch
-- applies its rows, deletes them and moves the counters in one transaction, so a pass that dies loses and
-- repeats nothing.
CREATE TABLE imports (
    id          uuid PRIMARY KEY,
    shop_id     uuid NOT NULL REFERENCES shops(id) ON DELETE CASCADE,
    dataset     text NOT NULL CHECK (dataset IN ('products', 'stock', 'customers', 'orders')),
    file_name   text NOT NULL,
    author      text NOT NULL,
    status      text NOT NULL DEFAULT 'checked' CHECK (status IN ('checked', 'running', 'done')),
    rows        int NOT NULL,           -- in the file, with those that have a problem
    units       int NOT NULL,           -- to apply: rows, or products
    changed     int NOT NULL DEFAULT 0,
    unchanged   int NOT NULL DEFAULT 0,
    failed      int NOT NULL DEFAULT 0,
    ignored     text[] NOT NULL DEFAULT '{}',
    finished_at timestamptz,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    UNIQUE (shop_id, id),
    CHECK (changed + unchanged + failed <= units)
);
CREATE INDEX imports_unfinished ON imports (shop_id, id) WHERE status <> 'done';
SELECT crk_enable_tenant_rls('imports');

-- 🚩 Holds personal data of customers: gone once applied, erased or a day after an unconfirmed upload.
CREATE TABLE import_rows (
    shop_id    uuid NOT NULL,
    import_id  uuid NOT NULL,
    n          int NOT NULL,
    line       int NOT NULL,
    data       jsonb NOT NULL,
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (import_id, n),
    FOREIGN KEY (shop_id, import_id) REFERENCES imports (shop_id, id) ON DELETE CASCADE
);
SELECT crk_enable_tenant_rls('import_rows');

CREATE TABLE import_errors (
    id          bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    shop_id     uuid NOT NULL,
    import_id   uuid NOT NULL,
    line        int NOT NULL,
    column_name text NOT NULL,
    message     text NOT NULL,          -- never the cell itself
    updated_at  timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (shop_id, import_id) REFERENCES imports (shop_id, id) ON DELETE CASCADE
);
CREATE INDEX import_errors_import ON import_errors (import_id, line, id);
SELECT crk_enable_tenant_rls('import_errors');
