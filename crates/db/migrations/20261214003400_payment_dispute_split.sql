-- Review round 3 R3-1: a lost dispute pulls money back from the charge, but only the part of an intent
-- that was applied to the order (captured minus refund_due_minor) is the order's to lose.
-- order_reversed_minor: refunds and lost disputes of this intent already passed to the order
--   (a later dispute is capped at captured - refund_due - order_reversed).
-- dispute_unapplied_minor: lost-dispute money beyond that cap (a ledger anomaly: timeline +
--   `payment.anomaly` outbox event). It also lowers what the payments sweep still refunds, because the
--   bank has already returned that money (refund_due - dispute_unapplied).
ALTER TABLE payment_intents
    ADD COLUMN order_reversed_minor bigint NOT NULL DEFAULT 0 CHECK (order_reversed_minor >= 0),
    ADD COLUMN dispute_unapplied_minor bigint NOT NULL DEFAULT 0 CHECK (dispute_unapplied_minor >= 0);
DROP INDEX payment_intents_refund_due;
CREATE INDEX payment_intents_refund_due ON payment_intents (shop_id)
    WHERE refund_due_minor - dispute_unapplied_minor > refund_requested_minor;
