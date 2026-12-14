-- Review (checkout serialisation): checkout inserts the order with a unique negative placeholder number
-- from this (non-transactional, lock-free) sequence and takes the gapless per-shop number from
-- shops.order_seq as its last lock, so the shops row is no longer held while the tx waits on stock,
-- discount or gift card rows.
CREATE SEQUENCE order_number_placeholder_seq;
GRANT USAGE, SELECT ON SEQUENCE order_number_placeholder_seq TO crk_app;
