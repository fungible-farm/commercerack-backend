-- Review round 2 F1: Stripe reports the auto-refunds the payments sweep issues (refund_due_minor) back
-- as `charge.refunded`. Up to refund_due_minor, refunds of an intent are ours, not the order's: the
-- webhook counts them here and does not pass them to the order (a paid order must stay paid).
ALTER TABLE payment_intents
    ADD COLUMN auto_refunded_minor bigint NOT NULL DEFAULT 0
        CHECK (auto_refunded_minor >= 0 AND auto_refunded_minor <= refund_due_minor);
