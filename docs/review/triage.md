# qwen4 review triage (main @ 7155b4a)

The review ran on 2026-12-25 using the pi coding agent 0.73.1 with the fleet model `qwen4-35b-a3b`, served by llama-swap at `https://shinydgx.tail66c8ec.ts.net:5172/v1`. It ran two passes over every crate in `crates/*`:

- [qwen4-ponytail.md](qwen4-ponytail.md) looked for over-engineering. Installing the `pi-ponytail` skill was blocked in the review environment, so this pass used an equivalent inline "make it boring" prompt.
- [qwen4-critical.md](qwen4-critical.md) looked for correctness and security issues. The first pass on `jobs` timed out after 30 minutes and returned nothing for `api` and `server`. Narrower re-runs of those three are in [qwen4-critical-rerun.md](qwen4-critical-rerun.md).

I checked every finding against the code by hand. Fixes were applied by qwen4 (pi `edit` tool) and reviewed diff by diff. The rules were no new features, no API or schema redesign, and no deleted or weakened tests.

## Accepted and fixed

| Commit | Area | Finding |
| --- | --- | --- |
| a4ab5b0 | db | `map_err` echoed Postgres constraint names to clients on 23505 and 23503, which leaked schema details. The message is now generic, and the constraint name is logged at debug level only. Many crates reported this. |
| 21b9aa7 | order | `record_payment` applied `Captured` and `Authorized` events to cancelled orders. A late capture marked a cancelled order as paid, and the ledger did not flag a refund. Those events are now `Rejected` on cancelled orders, so the existing `flag_refund` path runs. |
| 04b3228 | catalog | `delete_variant`: two concurrent deletes could both pass the at-least-one-variant guard. |
| 04b3228 | catalog | `add_variant`: two concurrent adds of the same option combination could both insert. Both are fixed by locking the product row with `FOR UPDATE`. |
| 04b3228 | catalog | `VariantInput.inventory_quantity` accepted negative values. It is now validated with `min = 0`. |
| (see log) | inventory | `set_available`: unchecked `available - cur` i32 overflow on staff input → `checked_sub`, 400 on overflow. |
| (see log) | order | `debit_gift_cards` redeemed in cart order under per-card `FOR UPDATE` → deadlock between checkouts sharing cards. Now redeems in gift-card id order. |
| (see log) | auth | `revoke.rs` `verify_signature`: `(now - ts).abs()` overflowed on attacker `ts` (e.g. `i64::MIN`) → `abs_diff` in u64. |
| (see log) | order | `amount_due`: `unwrap_or(Currency::USD)` silently charged an unparseable currency as USD → error propagated. |

The four fixes above were delayed while the qwen4 endpoint hung (llama-swap reported ready but completions returned 0 bytes). Once it recovered, qwen4 applied them and I reviewed each diff.

## Accepted, not yet applied

These were also accepted and are optional or lower priority:

- Ponytail cleanups, each to be confirmed with a build:
  - Remove unused dependencies.
  - Remove the duplicate doc sentence in `auth/oidc.rs`.
  - Remove the dead shipping `get_rate`.
  - Fix the stale shard comment in `.github/workflows/rust.yml`.
- **cart `mark_completed`**: add an `AND status = 'open'` guard and check rows affected. The bug is latent; the fix is cheap.

## Rejected (finding is wrong)

- **payments: "UnknownIntent commits the transaction on drop".** sqlx rolls back a `Transaction` that is dropped without a commit.
- **order preflight misses deleted variants.** `cart_lines.variant_id` is `ON DELETE CASCADE`, so the lines are removed with the variant.
- **customer list has an unbounded limit.** `customer::list` already clamps the limit to 1..=250.

## Deferred to the owner (design, API or behaviour change)

These are real concerns or plausible risks. Fixing any of them would redesign behaviour or an API, which this review was not allowed to do.

- `smtp://` sends without TLS.
- `--owner-password` is passed in argv.
- The staff role's write RBAC does not match for `set_inventory`, `adjust` and `fulfill`.
- Bootstrap is not atomic.
- Logout does not revoke the IdP token.
- The rate-limit bucket key is wrong behind a reverse proxy.
- Media: durable delete, a decode concurrency limit, and orphaned thumbnails.
- Ponytail refactors that would delete or weaken tests, or change config or API. These include:
  - `variants::generate` and its proptest
  - `backfill_once_keys`
  - the duration parser
  - merging `Rule` types
  - changing `unwrap_or` to `expect`
  - dropping columns
  - visibility trims
- Low-severity validation gaps:
  - tax province with surrounding whitespace
  - unbounded string lengths
  - country is not checked against ISO

## Owner decisions (2026-12-26)

- **Once-per-customer discount codes require sign-in** (password or SSO). The redemption is keyed on the customer account (`customer:<uuid>`), so editing the cart email no longer reuses a code. Guests see "sign in to use this discount code". Migration `20261226090000` rekeys past redemptions to their order's customer.
- **Shoppers see an allow-list of order events.** Storefront order responses (`/customers/me/orders`, checkout, `/carts/{id}/order`) keep only `commercerack_order::SHOPPER_EVENTS` (placed, payment, fulfilled, cancelled); operator entries such as `payment_anomaly` and `refund_required` stay on the admin API.
- **JWKS refetch runs outside the key-set lock.** A single-flight mutex serialises fetches; the `RwLock` is held only to check and swap, so tokens with a cached key keep verifying while a slow IdP answers (`slow_jwks_refetch_does_not_block_cached_keys`).
- **`X-Shop-Domain` keeps precedence over `Host`** (native clients such as Godot pick the shop by header; tokens are already shop-bound). Every response carries `Vary: x-shop-domain`, so a shared cache never serves one shop's answer to another.
- **Zitadel revocation webhook is replay-proof.** `revoked_at` is the webhook's signed `t` (capped at now) and only moves forward (`GREATEST`). Each accepted delivery is stored in `oidc_webhook_events` (migration `20261226100000`) keyed by sha256 of the signed `"<t>.<body>"`, in the same transaction as the revocation; a replay gets 204 and changes nothing. Rows outside the signature window are pruned by the handler. `CRK_OIDC_WEBHOOK_TOLERANCE_SECS=0` is refused at config load and fails closed in `verify_signature` (`replayed_zitadel_event_is_dropped`, `older_zitadel_event_never_moves_revoked_at_back`, `webhook_tolerance_defaults_to_300_and_rejects_zero`).
- **`serve`, `worker` and `lambda` refuse a login that bypasses RLS.** At start they run `commercerack_db::login_bypasses_rls` (`rolsuper OR rolbypassrls` of `session_user`) and exit naming the role, unless `CRK_ALLOW_SUPERUSER_DB=1` (then a warning). `migrate` and `bootstrap` are not checked. Dev compose sets the opt-out; CI never starts those commands, and its DB tests keep their superuser pools (`login_bypasses_rls_detects_superuser_and_narrow_roles`, `superuser_db_is_refused_unless_opted_out`).
- **The relay's outbox policy holds only as `crk_relay`** (review issue 9). Migration `20261228100000` recreates `relay_drain` with `USING`/`WITH CHECK (current_user = 'crk_relay')`, so a login that is a member of `crk_relay` but has not run `SET ROLE crk_relay` falls back to `tenant_isolation` and sees no other shop's events. The relay (`claim`, `mark_dispatched`) already sets the role; the email sender (`jobs::mail`) runs in the shop's tenant tx, so no call site changed. The same migration grants `crk_relay` to the migrating login `WITH SET TRUE` (PG16+; plain membership on PG15; nothing for a superuser) and fails naming the `GRANT` if it cannot, like `crk_app`. This also settles the deferred "`crk_relay` is not granted automatically" finding (qwen4-critical #2) and the PG16 case where a `CREATEROLE` login held `crk_relay` with ADMIN but not SET (`relay_policy_needs_set_role`).

## Verification (branch head)

These commands use a local PostgreSQL 17:

```
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
DATABASE_URL=postgres://postgres@127.0.0.1:55433/postgres cargo test --workspace -- --ignored
```

The result is EXIT 0: 219 tests passed and 0 failed. This includes the 84 DB tests, which the first run ignores and the `--ignored` run executes. The count is the same as the `main` baseline.
