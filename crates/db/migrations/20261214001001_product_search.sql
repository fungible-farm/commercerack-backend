-- Storefront search: weighted full-text over title (A), tags (B), description (C); SKU is matched by ILIKE.
-- 🤓 array_to_string is STABLE, so wrap the expression in an IMMUTABLE function (safe: text[] output is
-- locale-independent) to use it in a stored generated column + GIN index.
CREATE FUNCTION crk_product_tsv(title text, description text, tags text[]) RETURNS tsvector
    LANGUAGE sql IMMUTABLE PARALLEL SAFE
    RETURN setweight(to_tsvector('english'::regconfig, coalesce(title, '')), 'A')
        || setweight(to_tsvector('english'::regconfig, coalesce(array_to_string(tags, ' '), '')), 'B')
        || setweight(to_tsvector('english'::regconfig, coalesce(description, '')), 'C');

ALTER TABLE products
    ADD COLUMN search tsvector GENERATED ALWAYS AS (crk_product_tsv(title, description, tags)) STORED;
CREATE INDEX products_search ON products USING gin (search);

-- /products?collection= pages by (position, product_id)
CREATE INDEX collection_products_position ON collection_products (collection_id, position, product_id);
