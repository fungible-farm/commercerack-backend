-- Review B3: money Stripe captured that the order did not take (order cancelled, or already paid by
-- another intent) is owed back. The webhook adds it to refund_due_minor; the worker's payments sweep
-- creates the Stripe refund (idempotency key per intent + due) and records refund_requested_minor.
ALTER TABLE payment_intents
    ADD COLUMN refund_due_minor bigint NOT NULL DEFAULT 0 CHECK (refund_due_minor >= 0),
    ADD COLUMN refund_requested_minor bigint NOT NULL DEFAULT 0
        CHECK (refund_requested_minor >= 0 AND refund_requested_minor <= refund_due_minor);
CREATE INDEX payment_intents_refund_due ON payment_intents (shop_id) WHERE refund_due_minor > refund_requested_minor;
