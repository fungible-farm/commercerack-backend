-- Giveaway abuse limits (docs/app4dog-giveaway.md):
-- once_key now holds the canonical email (commercerack_discount::email_key: +tag, Gmail dots, case), and
-- once_per_address codes record address_key (country|postcode|street line) with its own unique index,
-- so concurrent checkouts with alias emails or the same address cannot both redeem.
ALTER TABLE discount_codes ADD COLUMN once_per_address boolean NOT NULL DEFAULT false;
ALTER TABLE discount_redemptions ADD COLUMN address_key text;
CREATE UNIQUE INDEX discount_redemptions_address_key ON discount_redemptions (discount_id, address_key);
