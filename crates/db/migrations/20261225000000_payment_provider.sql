-- PayPal beside Stripe: which provider owns an intent. Existing rows are Stripe's.
-- 🤓 `stripe_intent_id` / `stripe_object_id` keep their names (deployed code reads them during a rollout); for
-- provider = 'paypal' they hold the PayPal order id and the capture / refund ids.
ALTER TABLE payment_intents ADD COLUMN provider text NOT NULL DEFAULT 'stripe'
    CHECK (provider IN ('stripe', 'paypal'));
COMMENT ON COLUMN payment_intents.stripe_intent_id IS 'provider reference: Stripe pi_… or PayPal order id';
COMMENT ON COLUMN payment_transactions.stripe_object_id IS 'provider object: Stripe pi_/ch_/dp_ or PayPal capture / refund id';
COMMENT ON TABLE stripe_events IS 'webhook idempotency for every payment provider (Stripe evt_…, PayPal WH-…)';
COMMENT ON TABLE stripe_unparsed_events IS 'authentic provider webhooks that could not be parsed (Stripe, PayPal)';
