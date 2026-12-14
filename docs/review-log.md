# Review log

Adversarial review findings → independent verification → regression test → fix commit.
Each regression test was written first and seen failing against the unfixed code (the failure is quoted),
then the fix made it pass. DB tests are `#[sqlx::test] #[ignore]` (`just api-test`).

## 2026-12-14: review-council + code-gauntlet on PR 8 (reviewed head `83c0e06`)

Reports: `review-council.md` (council) and `code-gauntlet.md` (gauntlet), base `origin/master` `89969e0`.
Backend only; the frontend findings (anycommerce) are out of scope here.

| # | finding (source, severity) | verified how | regression test (failed first with) | fix commit |
|---|---|---|---|---|
| 1 | Registering a guest's email adopts the guest customer and exposes its orders (council BLOCK, gauntlet B1) | **Confirmed**: `register` upserted `password_hash` onto the guest row; `ensure_guest` attached later guest orders to it | `api::register_over_guest_email_does_not_expose_orders` (registration returned the guest's customer id) | `abf1dab` fix(customer)!: guest and registered customers are separate rows (partial unique indexes); login and `ensure_guest` only match their kind. Claiming guest orders needs a verified-email flow (not built; orders stay reachable through the cart-id capability) |
| 2 | Unpaid orders hold committed stock forever (council FIX) | **Confirmed**: nothing expires `pending` orders (no sweeper in jobs/order) | `api::unpaid_orders_expire_and_release_holds` (sweep cancelled 0 of 1 stale orders) | `c1ec995` feat(jobs): worker expiry sweep, `CRK_ORDER_PENDING_TTL` (default 30m) releases stock, discount use, gift card debits; skips orders with card money or an intent in flight |
| 3 | Cancel leaves the Stripe PaymentIntent payable; a later capture is kept, no refund; false comment on `cancel` (council FIX, gauntlet B3) | **Confirmed** by code: no consumer of `order.cancelled` in jobs/payments; `Captured` on `voided` → `Rejected`, only logged. Also found: `Captured` on an already-`paid` order → `Ignored` (over-payment by a second intent), same money-kept outcome | `payments::cancelled_order_cancels_open_intent` (0 intents cancelled), `payments::capture_on_cancelled_or_paid_order_is_refunded` (no `refund_required` on the timeline) | `f1fe3af` fix(payments): webhook flags captures the order did not take (`refund_due_minor` + `refund_required` timeline entry); worker payments sweep cancels open intents of cancelled orders and creates the refund once; comment corrected |
| 4 | Zero-total orders stay `pending` forever (council FIX) | **Confirmed**: `Captured{0}` rejected, `amount_due` filters `> 0` | `api::zero_total_order_is_paid_at_checkout` (`financial_status` `pending`) | `410234e` fix(order): zero total → `paid` at checkout + `order.paid` |
| 5 | Staff role read outside the tenant tx on a forced-RLS table → 401 for non-superuser logins (gauntlet B2) | **Confirmed**: reproduced with a non-superuser member of `crk_app`/`crk_relay` | `api::non_superuser_login_role_serves_admin_and_checkout` (`GET /admin/api/v1/shop` → 401) | `7f28749` fix(auth): role read in `tenant_tx` |
| 6 | Admin login timing oracle (gauntlet B4) | **Confirmed**: wrong password on a real email ran argon2 twice, unknown email once | `api::admin::tests::staff_login_verifies_exactly_once` (2 verify calls) | `e2e36a6` fix(api): exactly one verify on every path |
| 7 | No login throttling (council SUGGEST); gift card code guessing (council/gauntlet K7, documented gap) | **Confirmed** absent. (78-bit gift card codes make guessing impractical, but login guessing and argon2 CPU floods were open) | `api::login_and_code_guessing_is_rate_limited` (right password after 3 failures → 200, not 429); `api::limit::tests::*` | `641f7c5` feat(api): governor limits per IP + per account, codes per IP, 429 `rate_limited` |
| 8 | Every checkout serialises on the `shops` row (council SUGGEST) | **Confirmed**: with checkout A blocked on a stock row, checkout B (other product, other email) hit `lock_timeout` on the shops row | `api::checkout_does_not_serialise_on_shop_row` (B: `canceling statement due to lock timeout`) | `500de15` perf(order): insert with a placeholder number from a lock-free sequence, take the gapless number as the last lock. Not done: per-shop Postgres sequences (gaps on rollback; DDL per shop). Remaining: same-email anonymous checkouts serialise on their guest row |
| 9 | Cancel does not give discount usage back (gauntlet K6, documented left-over) | **Confirmed** (documented behaviour; owner asked to change it) | `api::cancel_gives_discount_use_back` (`usage_count` stayed 1) | `f1439cc` fix(order,discount): `discount::repo::release_order` in `cancel` |
| 10 | `commercerack bootstrap --if-missing` (owner request, demo) | n/a (feature) | `api::bootstrap_if_missing_is_idempotent` (second run: `Conflict("shops_handle_key")`) + CLI smoke (twice → same id, exit 0) | `0104b0a` feat(server) |

Refuted: none of the ten. The reviews' own knocked-down candidates (multi-location commit, empty webhook secret,
media path traversal, HTML injection in emails, customer-login timing, …) were not re-opened.

Tooling: `just review-council` / `just gauntlet` (Claude Code headless, reports → `reviews/`) and
`.github/workflows/review.yml` (manual dispatch or PR label `review`; runs only if the `ANTHROPIC_API_KEY`
secret exists): `41af79b`. Not run locally.

Residual (from the reviews, not changed here): `crk_app` has DML on the non-RLS global tables (`sessions`,
`api_keys`, `shops`, `stripe_events`); media decode allows 512 MiB per upload with no concurrency cap;
once-per-customer discounts are keyed on the typed email; rate limits are per process.
