-- Product, collection and stock screens of the admin.

-- Title and description for search engines; '' = the page falls back to the product's own.
ALTER TABLE products
    ADD COLUMN seo_title       text NOT NULL DEFAULT '' CHECK (length(seo_title) <= 255),
    ADD COLUMN seo_description text NOT NULL DEFAULT '' CHECK (length(seo_description) <= 1024);
CREATE INDEX products_shop_title ON products (shop_id, title, id);

-- Reordering images swaps positions in one statement: check uniqueness after it, not row by row.
ALTER TABLE product_media DROP CONSTRAINT product_media_product_id_position_key;
ALTER TABLE product_media ADD CONSTRAINT product_media_product_id_position_key
    UNIQUE (product_id, position) DEFERRABLE INITIALLY IMMEDIATE;

-- Who changed the stock. Admin requests set `crk.actor` for their transaction
-- (commercerack_auth::audit); NULL = checkout or the worker.
ALTER TABLE inventory_adjustments ADD COLUMN actor text;
ALTER TABLE inventory_adjustments ALTER COLUMN actor SET DEFAULT nullif(current_setting('crk.actor', true), '');
