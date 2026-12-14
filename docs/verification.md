# Verification

Each layer proves something the others cannot. Every step is a `just` recipe; CI calls the same recipes.

| layer | command | proves | does not prove |
|---|---|---|---|
| unit + fixtures | `just rust-ci` | documented cases (`tests/fixtures/*.json`) for quoting, tax, transitions, validation; fmt + clippy pedantic | behaviour between the cases |
| proptest | `just rust-ci` (runs inside `cargo test`) | invariants over generated inputs, shrunk to minimal counterexamples | anything needing a database |
| proptest state machine | same (`crates/order/tests/financial_props.rs`) | random payment-event sequences never leave the valid state space; SUT agrees with an independent reference model | provider semantics (Stripe) |
| sqlx DB tests | `just api-test` (`#[sqlx::test] #[ignore]`, fresh DB per test) | SQL, RLS tenant isolation, checkout locking/oversell, search + collection ordering, HTTP contract | browser/frontend behaviour |
| cargo-mutants | `just mutants`, `just mutants-diff base=<ref>` | the tests above actually *detect* deliberate defects (not just execute the code) | correctness of the spec itself |
| e2e harness | anycommerce frontend harness + rust-anything replay | the storefront/admin UI works against this API end to end; recorded traffic replays unchanged | internals |
| adversarial review | review-council / gauntlet style blind reviewers on each PR | spec gaps, security and design issues no test was written for | — |

## Property tests

| crate | file | properties |
|---|---|---|
| core | `tests/money_props.rs` | add/mul exact or `Err` on overflow (never wrap); add commutes, zero identity; mul = repeated add; mixed currency rejected; serde round-trip |
| tax | `tests/tax_props.rs` | half-even is nearest with ties to even; monotone in numerator; `total == Σ lines`; lines ≥ 0 and ≤ base; monotone in rate and subtotal; shipping untaxed unless flagged; negative rate → 0; overflow → `Err` |
| shipping | `tests/quote_props.rs` | exactly the winning zone's in-bounds rates are quoted; price ∈ {0, rate price} by free-over; sorted; free-over never raises price, boundary at threshold; unknown country → none |
| catalog | `tests/variant_props.rs` | `generate` is the full cartesian product, no duplicates; generated variants validate; duplicate combo/SKU, foreign value, wrong arity rejected |
| cart | `tests/pricing_props.rs` | subtotal = Σ unit × qty, order-independent, overflow → `Err`; total = subtotal + shipping + tax; mixed currency rejected |
| order | `tests/financial_props.rs` | state machine (`proptest-state-machine`, 512 × ≤40 events): `0 ≤ refunded ≤ paid ≤ total`, status consistent with amounts, model == SUT |

### Bugs found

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
| `mutants-diff` vs `claude/project-thread-s1gxl3` (83 mutants, workspace + DB tests) | 69 (+1, see below) | 0 | 13 | 1 → 0 |

Survivors killed by new tests: zero `Authorized` amount, zero/negative `Refunded` amount, duplicate `Voided`
(fixture cases), and the "multiple variants require options" message (unit test). No accepted survivors.

The one timeout (`normalize_region → "xyzzy"`) was the 20 s auto-timeout cutting off the workspace + DB suite;
re-run with `minimum_test_timeout = 120` (now in config) it is caught.

Unviable = mutant does not compile (e.g. `Ok(Default::default())` for types without `Default`); not a gap.

## Known limits

- Capture after a partial refund of a partially paid order is `Ignored` (status `partially_refunded` does not
  accept captures). Deliberate until refunds get their own table; the model encodes the same rule.
- Shipping/tax currency mismatch is only detected when shipping is taxable (callers pass one currency).
