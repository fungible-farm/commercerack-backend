-- Payments gap 2: Stripe does not order webhooks, so `charge.refunded` (or a lost dispute) can arrive before
-- the intent's capture. Passing it to a still-unpaid order gets it rejected, and the ledger row would then
-- swallow it (later deltas are taken against the stored running total). Instead the row is kept with
-- deferred_from_minor = the running total already passed on (the delta baseline); the capture webhook
-- replays every deferred row of its intent and clears the column.
ALTER TABLE payment_transactions
    ADD COLUMN deferred_from_minor bigint CHECK (deferred_from_minor >= 0);
CREATE INDEX payment_transactions_deferred ON payment_transactions (payment_intent_id)
    WHERE deferred_from_minor IS NOT NULL;
