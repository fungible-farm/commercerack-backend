-- Staff sessions end when nobody uses them; API keys end at a date.
-- With an idle limit, expires_at moves with use, never past ends_at. Sessions without one keep expires_at.
ALTER TABLE sessions ADD COLUMN ends_at timestamptz, ADD COLUMN idle_ttl interval;
GRANT UPDATE (expires_at) ON sessions TO crk_platform;

-- NULL: a key from before this migration, which works until it is revoked.
ALTER TABLE api_keys ADD COLUMN expires_at timestamptz;

-- The worker deletes carts nobody touched for CRK_CART_TTL_DAYS.
CREATE INDEX carts_updated ON carts (shop_id, updated_at);
