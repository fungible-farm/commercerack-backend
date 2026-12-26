# Verification

Each layer proves something the others cannot. Every step is a `just` recipe; CI calls the same recipes.

| layer | command | proves | does not prove |
|---|---|---|---|
| unit + fixtures | `just rust-ci` | documented cases (`tests/fixtures/*.json`) for quoting, tax, transitions, validation; fmt + clippy pedantic | behaviour between the cases |
| proptest | `just rust-ci` (runs inside `cargo test`) | invariants over generated inputs, shrunk to minimal counterexamples | anything needing a database |
| proptest state machine | same (`crates/rules/tests/financial_props.rs`) | random payment-event sequences never leave the valid state space; SUT agrees with an independent reference model | provider semantics (Stripe) |
| sqlx DB tests | `just api-test` (`#[sqlx::test] #[ignore]`, fresh DB per test) | SQL, RLS tenant isolation (also as a **non-superuser** login role), checkout locking/oversell and lock scope (`lock_timeout` probe), search + collection ordering, HTTP contract, outbox atomicity + SKIP LOCKED relay, apalis email delivery (lettre stub), Stripe via wiremock (intents, cancel, auto-refund), media upload/serve, discount usage + gift card races, unpaid-order expiry, rate limits | browser/frontend behaviour, real SMTP/S3/Stripe, multi-replica rate limits |
| cargo-mutants | `just mutants` (pure), `just mutants-diff <base> [k/n]`, `just mutants-db` (DB-bound) | the tests above actually *detect* deliberate defects (not just execute the code) | correctness of the spec itself |
| supply chain | `just audit` (CI `audit.yml`, also daily), `just workflow-policy` | no known vulnerable, unsound or yanked crate in `Cargo.lock`; actions pinned to commits, CI and base images to digests (dependabot moves them) | unknown vulnerabilities; crates that are only unmaintained are a warning |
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
| rules | `tests/financial_props.rs` | state machine (`proptest-state-machine`, 512 × ≤40 events): `0 ≤ refunded ≤ paid ≤ total`, status consistent with amounts, model == SUT |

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
judged by the e2e suite (needs `DATABASE_URL`). CI job `mutants` runs it on PRs as 10 round-robin shards
(`just mutants-diff <base> k/10 -j 2 --copy-target=true`, one job each, 90 min timeout, `mutants.out-k`
artifacts); each shard restores its own `Swatinem/rust-cache` (`key: mutants-k`) and pre-builds the workspace
tests (`cargo test --workspace --no-run`), and `--copy-target=true` hands that `target/` to the mutant build
dirs so they build incrementally. Any MISSED or TIMEOUT fails its shard. `just mutants-db` mutates the whole DB-bound sources (`order`, `cart`, `payments`) the same way; it is
slow (every mutant runs the workspace + DB suite), so pass `--shard k/n` or `-F <fn>`.

What each number covers: the `just mutants` rows are the **pure files only** (unit + proptest; no DB code). The
DB-bound code (checkout, cart, payments webhooks/ledger) is only mutated by `mutants-diff` / `mutants-db`, i.e.
by CI on PRs and by the narrow local re-runs listed below; there is no full local `mutants-db` run on record.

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

Third run (CI `mutants` on 83c0e06, `mutants-diff` vs `claude/project-thread-s1gxl3`, workspace + DB tests, one
unsharded job): **21 MISSED**, all in DB-bound code the pure run never mutates (caught/unviable totals are in that
run's CI artifact, not copied here). Re-located on 70f82d9 and handled:

| survivor(s) | resolution |
|---|---|
| `payments::status` `order_event` arms (authorization success, auth/sale/capture failure, void), `is_cumulative → true`, `upper → ""`, `from_event` dispute arm + `DisputeStatus::Lost` arm | pure unit tests: every kind/status → `PaymentEvent`, cumulative kinds, disputes and refunds parsed from signed fixture events (status by outcome, currency uppercased) |
| `payments::Config::manual_capture` (3) | unit test (`manual` only, case-sensitive); also `from_env` (Jail env test) |
| `ledger::apply_event` `changed \|= prev != …` (2), guard `s == x.status && !cumulative` (2) | DB test `same_state_under_new_event_id_is_stale`: a re-sent capture is `stale` with no order event, a ledger-only refund is `updated` |
| `ledger::order_intents → Ok(vec![])` | DB test `authorized_intent_blocks_a_second_intent` |
| `cart::applied_gift_cards` `&& → \|\|`, `order` gift card filter `> → >=` | DB test `stale_cart_items_are_rechecked`: a card disabled after it was applied covers 0 and is not redeemed |
| `cart::remove_discount` `== → !=` | same test: remove by code (any case) 200, unknown / already removed 404 |
| `order::preflight` `inactive > 0 → <` | same test: product archived after it was added → 422 |
| `order::cancel` `credited > 0 → >=` | `cancel_gives_discount_use_back` asserts no `payment` timeline entry without gift card tender |
| `order::debit_gift_cards` `t > 0 → >=` | equivalent: `redeem` of a positive amount takes > 0 or fails (an emptied card is not `usable` → 409). The redundant `if` was removed; `gift_card_spent_during_checkout_covers_less` pins both cases (partially spent → covers less, emptied → 409, nothing debited) |

Verification (local, narrow, `--in-place`, DB tests included): `payments` status/config/ledger (`apply_event`,
`order_intents`) — 62 mutants: 54 caught, 7 unviable, 1 missed (`Config::from_env`, then killed by the Jail
test: `config.rs` re-run 4/4 caught); `order`/`cart` functions above (`debit_gift_cards`, `preflight`, `cancel`,
`applied_gift_cards`, `remove_discount`, API suite) — 23 mutants: 21 caught, 2 unviable, 0 missed. The first
`order`/`cart` pass had 13 TIMEOUTs: the race test polled for a lock waiter without a bound, so a mutant that never
reached the lock hung it; the poll is now capped at 30 s and the re-run caught all 13. No `#[mutants::skip]` or
new excludes were needed. Diff-wide: CI after this change (not re-run locally in full).

Fourth run (CI `mutants` on 7e9291c, same base): 14 MISSED. The 8 in `order`/`payments` were the third run's
survivors already killed above (re-checked at HEAD, see below). The 6 in `crates/jobs` (background loops `run`
spawns, never exercised by a test) and their resolution:

| survivor(s) | resolution |
|---|---|
| `run` `.filter(\|t\| !t.is_zero())` delete `!`, `expire_loop → ()` | DB test `jobs/tests/sweeps.rs::worker_expires_pending_orders`: `run` with a zero TTL leaves an hour-old unpaid order open; with a 60 s TTL the loop cancels it |
| `payments_loop → ()` | DB test `worker_sweeps_payments`: `run` with Stripe configured (wiremock) cancels the open intent of a cancelled order (`POST /v1/payment_intents/{id}/cancel`, intent `canceled`) |
| `payments_loop` guard `r != SweepReport::default()` → true/false, `!=`→`==` (logging only) | the guard moved into `payments_tick` (one sweep, `Some(report)` only when it cancelled/refunded, which the loop logs); same test: idle sweep `None`, acting sweep `Some{cancelled: 1}`, next idle `None` |

Verification (local, `--in-place --test-workspace=true`, DB tests included): `crates/jobs/src/lib.rs` whole file —
24 mutants: 23 caught, 1 unviable, 0 missed. HEAD re-check of the other 8 (`-F` over `debit_gift_cards`,
`preflight`, `manual_capture`, `apply_event`, `upper`, `from_event`; 39 mutants incl. all 8 listed): 37 caught,
2 unviable, 0 missed.

Fifth run (CI `mutants` on 3d433af, 6 shards): 4 MISSED in `payments` (the `jobs` ones were already killed in
d761600); shards 1/6 and 3/6 hit the 60 min job timeout, so their remaining mutants were untested (hence 10
shards, 90 min, cached pre-build above).

| survivor(s) | resolution |
|---|---|
| `ledger::settle_auto_refund` `ours > 0 → >=`, `amount - ours → +`; `settle_dispute` `excess > 0 → >=` | the cap split (`min`, remainder, "only positive parts act") is now one pure `split_at_cap(amount, cap) -> (Option, Option)` used by both; `>=` was observable only as a zero-amount write + timeline note, now each part is `None` unless positive. Unit boundaries (`cap` 0, = amount, > amount, 1/1, 1/0) + proptest (parts sum to amount, head ≤ cap, tail iff amount > cap) |
| `Sweeper::refund` `due - requested → +` | `Owed::outstanding()` + unit test (1000 − 300 = 700) |

Verification (local, `--in-place`, `--test-package` payments + jobs, DB tests included): `crates/payments/src/
{ledger,sweep}.rs` whole files — 70 mutants: 63 caught, 7 unviable, 0 missed, 0 timeout.

Survivors killed by new tests (first run): zero `Authorized` amount, zero/negative `Refunded` amount, duplicate `Voided`
(fixture cases), and the "multiple variants require options" message (unit test). No accepted survivors.

The one timeout (`normalize_region → "xyzzy"`) was the 20 s auto-timeout cutting off the workspace + DB suite;
re-run with `minimum_test_timeout = 120` (now in config) it is caught.

Unviable = mutant does not compile (e.g. `Ok(Default::default())` for types without `Default`); not a gap.

## Known limits

- Capture after a partial refund of a partially paid order is `Ignored` (status `partially_refunded` does not
  accept captures). Deliberate until refunds get their own table; the model encodes the same rule.
- Shipping/tax currency mismatch is only detected when shipping is taxable (callers pass one currency).
