-- Selected shipping rate on a cart. Re-validated against the address on every read; deleted rate → NULL.
ALTER TABLE carts ADD COLUMN shipping_rate_id uuid,
    ADD FOREIGN KEY (shop_id, shipping_rate_id) REFERENCES shipping_rates (shop_id, id) ON DELETE SET NULL (shipping_rate_id);
