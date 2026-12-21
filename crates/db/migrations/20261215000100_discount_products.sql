-- Product-scoped discount codes (App4.Dog giveaway: one item free, shipping & handling charged).
-- Empty = whole cart (existing codes unchanged). Ids are checked against the shop's products on write;
-- a deleted product simply stops matching.
ALTER TABLE discount_codes ADD COLUMN product_ids uuid[] NOT NULL DEFAULT '{}';
