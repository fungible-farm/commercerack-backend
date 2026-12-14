-- Review B1: a registration never adopts a guest record. One registered and at most one guest row per
-- (shop, email); guest checkouts attach to the guest row only, so registering someone's email exposes
-- none of their guest orders, now or later. Linking guest orders to an account needs a verified-email flow.
ALTER TABLE customers DROP CONSTRAINT customers_shop_id_email_key;
CREATE UNIQUE INDEX customers_registered_email ON customers (shop_id, email) WHERE password_hash IS NOT NULL;
CREATE UNIQUE INDEX customers_guest_email ON customers (shop_id, email) WHERE password_hash IS NULL;
