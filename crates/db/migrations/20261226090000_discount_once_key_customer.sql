-- Owner decision 2026-12-26 (docs/review/triage.md): once-per-customer codes need a signed-in customer and
-- are keyed on the account (`customer:<uuid>`, commercerack_discount::customer_key), not the cart email.
-- Rekey every past redemption to its order's customer row. Guest orders have one too (ensure_guest), and a
-- guest row is adopted when that email first signs in by SSO with a verified email, so an earlier guest use still counts.
UPDATE discount_redemptions r SET once_key = 'customer:' || o.customer_id::text
  FROM orders o
 WHERE o.id = r.order_id AND o.customer_id IS NOT NULL AND r.once_key IS NOT NULL
   AND NOT EXISTS (SELECT 1 FROM discount_redemptions x
                    WHERE x.discount_id = r.discount_id AND x.once_key = ('customer:' || o.customer_id::text)::citext);
