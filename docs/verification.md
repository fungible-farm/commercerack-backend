# Verification

Each layer proves something the others cannot. Every step is a `just` recipe; CI calls the same recipes.

| layer | command | proves | does not prove |
|---|---|---|---|
| unit + fixtures | `just rust-ci` | documented cases (`tests/fixtures/*.json`) for quoting, tax, transitions, validation; fmt + clippy pedantic | behaviour between the cases |
| proptest | `just rust-ci` (runs inside `cargo test`) | invariants over generated inputs, shrunk to minimal counterexamples | anything needing a database |
| proptest state machine | same (`crates/order/tests/financial_props.rs`) | random payment-event sequences never leave the valid state space; SUT agrees with an independent reference model | provider semantics (Stripe) |
| sqlx DB tests | `just api-test` (`#[sqlx::test] #[ignore]`, fresh DB per test) | SQL, RLS tenant isolation (also as a **non-superuser** login role), checkout locking/oversell and lock scope (`lock_timeout` probe), search + collection ordering, HTTP contract, outbox atomicity + SKIP LOCKED relay, apalis email delivery (lettre stub), Stripe via wiremock (intents, cancel, auto-refund), media upload/serve, discount usage + gift card races, unpaid-order expiry, rate limits | browser/frontend behaviour, real SMTP/S3/Stripe, multi-replica rate limits |
| cargo-mutants | `just mutants`, `just mutants-diff base=<ref>` | the tests above actually *detect* deliberate defects (not just execute the code) | correctness of the spec itself |
| e2e harness | anycommerce frontend harness + rust-anything replay | the storefront/admin UI works against this API end to end; recorded traffic replays unchanged | internals |
| adversarial review | `just review-council`, `just gauntlet` (Claude Code headless → `reviews/`); CI `review.yml` (review-council only) on `workflow_dispatch` from the default branch with a PR number, when `ANTHROPIC_API_KEY` is set; the gauntlet (needs Bash) runs locally only. Findings → test → fix: `docs/review-log.md` | spec gaps, security and design issues no test was written for | — |

## Property tests

| crate | file | properties |
|---|---|---|
| core | `tests/money_props.rs` | add/mul exact or `Err` on overflow (never wrap); add commutes, zero identity; mul = repeated add; mixed currency rejected; serde round-trip |
| tax | `tests/tax_props.rs` | half-even is nearest with ties to even; monotone in numerator; `total == Σ lines`; lines ≥ 0 and ≤ base; monotone in rate and subtotal; shipping untaxed unless flagged; negative rate → 0; overflow → `Err` |
| shipping | `tests/quote_props.rs` | exactly the winning zone's in-bounds rates are quoted; price ∈ {0, rate price} by free-over; sorted; free-over never raises price, boundary at threshold; unknown country → none |
| catalog | `tests/variant_props.rs` | `generate` is the full cartesian product, no duplicates; generated variants validate; duplicate combo/SKU, foreign value, wrong arity rejected |
| cart | `tests/pricing_props.rs` | subtotal = Σ unit × qty, order-independent, overflow → `Err`; total = (subtotal − discount) + shipping + tax; due = total − gift cards; discount ∉ [0, subtotal] or tender ∉ [0, total] rejected; mixed currency rejected |
| discount | `tests/rules.rs` | percentage = ⌊subtotal × bps / 10000⌋, fixed = min(value, subtotal), 0 ≤ amount ≤ subtotal, monotone in subtotal; window `[starts_at, ends_at)` and `used < limit` gate exactly |
| giftcard | `tests/props.rs` | `allocate`: Σ taken = min(due, Σ balances), each ≤ its balance, greedy in order; `normalize` idempotent, hash ignores case/dashes/spaces |
| media | `tests/media.rs` | magic-byte prefix ⇒ `sniff` kind for any tail; declared ≠ actual ⇒ `Mismatch`; size boundary; `fit` ≤ box, never upscales, long side hits the box, aspect within 1 px |
| notify | `tests/render.rs` | `format_money` lossless (digits = |amount|, sign, exponent-many decimals) for 0/2/3-exponent currencies |
| order | `tests/financial_props.rs` | state machine (`proptest-state-machine`, 512 × ≤40 events): `0 ≤ refunded ≤ paid ≤ total`, status consistent with amounts, model == SUT |

### Bugs found

- **Gift card race** (design bug caught by `discounts_and_gift_cards`): the first draft failed the second of two
  concurrent checkouts sharing a card whenever its cart preview was read before the first commit, but let it
  through (covering less) when read after, so the result depended on timing. Now always: debit what is left
  under the row lock, never overspend, remainder stays due (asserted for both orderings).
- **Discount race status** (same test, flaky 409 vs 422): a code that lost its last use before the loser's tx
  read the cart failed preflight with 422, after it with 409. Checkout now reports both as 409.
- **apalis idle wake-up**: with `poll_with_interval`, jobs enqueued while the worker was idle stayed `Pending`
  for seconds in a manual smoke run (`commercerack serve` + `worker`, file transport); switched to LISTEN/NOTIFY
  (`with_pubsub`), and `worker_sends_emails` publishes only after the worker is idle.
- **sqlx offline**: apalis-postgres' compile-time queries tried to reach `DATABASE_URL` during `just api-test`
  builds (schema `apalis` absent) → `SQLX_OFFLINE=true` forced in `.cargo/config.toml`.

- **Adversarial review of PR 8** (`docs/review-log.md`): guest-email account takeover, unpaid orders holding
  stock, cancel not reaching Stripe, zero-total orders stuck `pending`, staff auth broken for non-superuser DB
  logins (superuser test pools bypass RLS: now a test runs as a non-superuser), admin login timing oracle, no
  login/code throttling, checkouts queueing on the `shops` row, discount use not given back on cancel. Each has a
  regression test that failed before its fix.

- **Over-capture** (`order::state::apply`): `Captured{1203}` on a total-1 order stored `paid > total` with status `paid`.
  Now `Rejected` (recorded for operators, state unchanged). Regression: fixture cases
  "over-capture rejected", "capture beyond remaining balance rejected" + committed `.proptest-regressions`.

## Mutation testing

Config: `.cargo/mutants.toml`. `just mutants` mutates the pure files (money, address, shipping quote, tax,
order state, catalog variants, cart pricing) against unit + proptest tests. `just mutants-diff` mutates the
lines a PR changes and runs the whole workspace **including the ignored DB tests**, so DB-bound functions are
judged by the e2e suite (needs `DATABASE_URL`). CI job `mutants` runs it on PRs and uploads `mutants.out`.

Results (2026-12-14):

| run | caught | missed | unviable | timeout |
|---|---|---|---|---|
| `just mutants` (127 mutants) | 115 | 0 | 12 | 0 |
| `just mutants` after payments/outbox/media/discounts (288 mutants; + discount, giftcard, media sniff/image_ops, notify format/render) | 238 | 0 | 50 | 0 |
| `just mutants` after review fixes (292 mutants; + `core::duration`) | 242 | 0 | 50 | 0 |
| `mutants-diff` vs `claude/project-thread-s1gxl3` (83 mutants, workspace + DB tests) | 69 (+1, see below) | 0 | 13 | 1 → 0 |

Second run (2026-12-14, PR 8): 7 survivors in `media::dimensions` (an explicit `w == 0 || h == 0 || w > MAX_DIM …`
guard) were equivalent mutants: the decoder `Limits` already reject oversize sides before allocation. The guard
was removed and the inclusive boundary pinned by a test (`MAX_DIM` accepted, `MAX_DIM + 1` rejected, both axes).
`mutants-diff` for this PR's DB-bound code (cart/order/discount/giftcard repos, jobs, API) is left to the CI
`mutants` job (hundreds of workspace + DB runs; not run locally).

Survivors killed by new tests (first run): zero `Authorized` amount, zero/negative `Refunded` amount, duplicate `Voided`
(fixture cases), and the "multiple variants require options" message (unit test). No accepted survivors.

The one timeout (`normalize_region → "xyzzy"`) was the 20 s auto-timeout cutting off the workspace + DB suite;
re-run with `minimum_test_timeout = 120` (now in config) it is caught.

Unviable = mutant does not compile (e.g. `Ok(Default::default())` for types without `Default`); not a gap.

## Known limits

- Capture after a partial refund of a partially paid order is `Ignored` (status `partially_refunded` does not
  accept captures). Deliberate until refunds get their own table; the model encodes the same rule.
- Shipping/tax currency mismatch is only detected when shipping is taxable (callers pass one currency).
