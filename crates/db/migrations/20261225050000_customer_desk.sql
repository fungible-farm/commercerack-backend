-- Customer desk (admin plan, phase 4): staff tags and notes. Shoppers read `CustomerProfile`, never these.
ALTER TABLE customers ADD COLUMN tags text[] NOT NULL DEFAULT '{}';
CREATE INDEX customers_tags ON customers USING gin (tags);

CREATE TABLE customer_notes (
    id          uuid PRIMARY KEY,
    shop_id     uuid NOT NULL,
    customer_id uuid NOT NULL,
    author      text NOT NULL,
    body        text NOT NULL CHECK (length(body) BETWEEN 1 AND 5000),
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (shop_id, customer_id) REFERENCES customers (shop_id, id) ON DELETE CASCADE
);
CREATE INDEX customer_notes_customer ON customer_notes (customer_id, id);
SELECT crk_enable_tenant_rls('customer_notes');

-- Erasing a customer also removes the copies of their orders in the outbox. Request code (crk_app) keeps
-- append-only access; the tenant policy still limits this role to `app.shop_id`.
GRANT SELECT, DELETE ON outbox_events TO crk_platform;
