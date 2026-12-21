# Review log

Adversarial review findings → independent verification → regression test → fix commit.
Each regression test was written first and seen failing against the unfixed code (the failure is quoted),
then the fix made it pass. DB tests are `#[sqlx::test] #[ignore]` (`just api-test`).

## 2026-12-14: review-council + code-gauntlet on PR 8 (reviewed head `83c0e06`)

Reports: `review-council.md` (council) and `code-gauntlet.md` (gauntlet), base `origin/master` at review time.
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
`.github/workflows/review.yml` (dispatch-only since round 3; runs only if the `ANTHROPIC_API_KEY`
secret exists): `41af79b`. Not run locally.

Residual (from the reviews, not changed here): ~~`crk_app` has DML on the non-RLS global tables (`sessions`,
`api_keys`, `shops`, `stripe_events`)~~ (fixed 2026-12-21, migration `20261221000000_harden_tenancy.sql`); media decode allows 512 MiB per upload with no concurrency cap;
once-per-customer discounts are keyed on the typed email; rate limits are per process.

## 2026-12-14: round 2 (reviewed head `7e9291c`)

Report: `reviews/round-2.md` (single-context review with lanes; no independent challenger). Backend findings
only; F7/F8 (anycommerce) are out of scope here. The F2 deployment half (storefront nginx
`X-Forwarded-For $remote_addr`, demo `CRK_TRUSTED_PROXY_HOPS=1`) belongs to anycommerce.

| # | finding (severity) | verified how | regression test (failed first with) | fix commit |
|---|---|---|---|---|
| 0 | CI `rust` job fails on clippy 0.1.100 (`unused_async_trait_impl` at `limit.rs:70`; also `assert!(….is_empty())` in the outbox test) | **Confirmed**: `cargo +stable clippy --workspace --all-targets -D warnings` (rustc 1.100.1) | the lint itself | `3614aef` fix(clippy): `std::future::ready` in the `ClientIp` extractor; `assert_eq!(…, vec![])` |
| F1 | Auto-refund of an over-payment comes back as `charge.refunded` and refunds the paid order (Medium) | **Confirmed** with the review's reproduction | `payments::capture_on_cancelled_or_paid_order_is_refunded`, extended: `charge.refunded` for `pi_second` (`("refunded",1999,1999)`, expected `("paid",1999,0)`), plus replays and a genuine `pi_first` refund | `911c1fa` fix(payments): refunds of an intent up to `refund_due_minor` count as `auto_refunded_minor` (timeline `auto_refund_settled`) and never reach `record_payment`; anything beyond still does. Migration `20261214003300` |
| F2 | Rate-limit client IP spoofable (leftmost XFF) or global (proxy IP) (Medium) | **Confirmed** by code (`limit.rs` took `split(',').next()`) | `api::limit::tests::client_ip_is_nth_forwarded_entry_from_the_right`, `…counts_entries_across_repeated_headers` (did not compile: `client_ip` took a bool) | `ad6c3cc` fix(api)!: `CRK_TRUSTED_PROXY_HOPS` (default 0) = N-th XFF entry from the right, else socket peer. `CRK_TRUST_FORWARDED_FOR` **removed**: the server refuses to start while it is set (greenfield; failing loudly beats silently changing which IP is keyed). Config table in `docs/api.md` |
| F3 | Per-account limit bypassed with leading whitespace (Low) | **Confirmed** with the review's reproduction | `api::account_limit_key_normalises_email_like_login` (right password after 3 attempts with `"  ada@…"`, `"\tADA@…"` → 200, expected 429) | `489ea94` fix(api): one `commercerack_core::normalize_email` (trim + case-fold) for customer/staff login lookups and the limiter key; `Limits::login(ip, scope, email)` builds the key |
| F4 | Third parties can lock an account out; IPv6 keyed per /128; O(n) `retain_recent` on every call above 10k keys (Low) | **Confirmed** by code and test | `api::third_party_cannot_lock_out_account_and_ipv6_keyed_by_64` (4th attacker IP → 429, owner locked out); unit `known_pair_skips_account_cap…`, `ipv6_is_keyed_by_64…`, `limiter_forgets_idle_keys_once_per_interval`, `known_pairs_expire_and_are_bounded` | `5c9a8a3` fix(api): budget per (account, client IP); a per-account cap across clients (`CRK_RATE_LOGIN_ACCOUNT_GLOBAL_PER_MIN`, 100) that client IPs with a successful login in the last 30 days skip (≤100k remembered pairs); IPv6 keyed by /64; limiters drop idle keys once a minute (`retain_recent` + `shrink_to_fit`) |
| F5 | Review workflow: unpinned third-party code with the API key in env; agent may run PR code (Low) | **Confirmed** by reading `review.yml` / `justfile` | `scripts/check_review_workflow.py` (`just workflow-policy`, now in the rust CI job) failed with 15 violations on the old workflow; mutations of the new one (unpinned npm, cargo in the agent tools, key on a `just` step, unpinned gauntlet, missing same-repo check, persisted credentials) are caught | `298e4f3` ci(review): gate = label `review` + same-repo PR + trusted author association + sender write/maintain/admin; `checks` builds/tests without secrets; key only on the `claude` step, which runs no repository code with read-only agent tools; actions by sha, claude-code by version, skill/plugin by sha; `permissions: {}`/`contents: read`; reports checked for the key before upload; justfile `base` passed as env (quote-safe) |

Not changed (residual): under `pull_request` the workflow file comes from the PR branch, so a write-access
collaborator can still change it (no worse than any workflow). During a sustained distributed attack on one
account (≥ global / per-IP quota addresses) a login from a never-used address is refused until it stops.
Limits stay per process. From the review's residual list, also not addressed here: the payments sweep retries a
permanently failing Stripe call every sweep, and one shop's DB error aborts that sweep pass for later shops.

Verification at the last fix commit: `cargo +stable clippy --workspace --all-targets -- -D warnings` (1.100.1) clean;
`just rust-ci` 91 passed; `just api-test` 41 passed (PG); `just workflow-policy` clean; `just mutants` 294 mutants,
244 caught, 50 unviable, 0 missed (now including `core/src/email.rs`).

## 2026-12-14: round 3 (reviewed head `2b8e42d`)

Report: `reviews/round-3.md` (single-context adversarial verification of the round-2 fixes). R3-4 (anycommerce)
is out of scope here.

| # | finding (severity) | verified how | regression test (failed first with) | fix commit |
|---|---|---|---|---|
| R3-1 | A lost dispute on the over-payment intent refunds the paid order (`(Dispute, Failure)` → `Refunded` bypassed `settle_auto_refund`) (Low–Medium) | **Confirmed** with the review's reproduction | `payments::capture_on_cancelled_or_paid_order_is_refunded`, extended: lost 1499 dispute on `pi_second` after the legit 500 refund of `pi_first` (`order_event` `Refunded{1499}`, expected none); `payments::lost_dispute_only_reverses_what_the_order_took` (dispute before the sweep: order `refunded`, expected `paid`; sweep must not refund; cap after a partial refund; replays) | `0002cc5` fix(payments): `settle_dispute` passes the order at most captured − `refund_due_minor` − `order_reversed_minor` of that intent; the excess goes to `dispute_unapplied_minor`, timeline `payment_anomaly` and outbox `payment.anomaly` (no email), and lowers what the sweep still refunds (the bank returned it). Migration `20261214003400` |
| R3-2 | Registrations fill the known-pair map; once full (100k) no new staff pair is remembered for 30 days, restoring the F4 owner lockout; O(n) `retain` per login when full (Low–Medium) | **Confirmed** by code (`Known::insert` refused new keys when full; `register` called `login_succeeded`) | `api::limit::tests::customer_churn_cannot_switch_off_staff_known_pairs`, `known_pairs_expire_and_evict_least_recently_used` (did not compile: no separate stores / LRU) | `fe0f09d` fix(api): `hashlink::LruCache` stores evict the least recently used pair; staff (10k) and customer (100k) pairs are separate; registrations no longer mark a pair known |
| R3-3 | `review.yml`: the key step could read `/proc/self/environ` via `git diff --no-index`, run PR code via the prefix-matched `python3 <scripts>/` rule, and loaded the PR's `.claude/settings.json` hooks / `CLAUDE.md`; exact-match leak check (Medium) | **Confirmed** by reading (not runtime-verified, as in the review) | `scripts/check_review_workflow.py` rewritten: the round-2 workflow now fails with 30 violations; `scripts/test_review_ci.py` (snapshot drops symlinks/hardlinks/agent config, leak check catches fragments and encodings, 11 policy mutations caught) | `6c9c255` ci(review): `workflow_dispatch` only, job runs only on the default branch and checks the dispatcher's permission; checks out the base only; PR diff + head tarball fetched via the API as data, extracted by `review_snapshot.py` (regular files only, no `.claude/`, `.mcp.json`, `CLAUDE*.md`, read-only); `claude -p` in that directory with `--setting-sources user --strict-mcp-config`, tools Read/Grep/Glob/Task/Skill, no Bash/Write/web; report = stdout; `review_leak_check.py` (key, reversed, any 8 characters of the secret part, base64/hex) gates the upload. code-gauntlet needs Bash, so it is local-only (`just gauntlet`). `just workflow-policy` enforces this and runs the script tests; actionlint clean |

Not changed (residual): the round-3 F1 residual (the sweep retries a refund Stripe rejects after a dashboard refund
of the over-payment intent) stays. Known pairs are still per process and lost on restart. The local
`just review-council` / `just gauntlet` recipes keep their broader tools (they run on the developer's machine, on
their own checkout). The `rust` CI job still runs the PR's code without secrets.

Verification at the last fix commit: `just rust-ci` 92 passed; `just api-test` 42 passed (PG); `just workflow-policy`
clean (policy + 8 script tests); actionlint 1.7 clean on `review.yml`/`rust.yml`; `just mutants` 294 mutants, 244
caught, 50 unviable, 0 missed.

## 2026-12-21: round 4, post-signoff (reviewed head `c823dd6`)

Report: `/mnt/project-files/reviews/round-4-post-signoff.md` (single-context review with lanes, one critic round;
no independent subagents). Verdict there: MERGE-WITH-FIXES. Every finding was re-verified from the code
before the fix. A regression test was written first and run against the unfixed code. "Did not compile" means
the test needed an API the fix adds.

| # | finding (severity) | verified how | regression test (failed first with) | fix commit |
|---|---|---|---|---|
| F1 | Entra SSO adopts a password staff row by `preferred_username` and writes its role. Role removal 403s before any reset, so the password login keeps Owner. A Staff-only principal with the owner's name demotes the owner (Medium) | **Confirmed** by code (`ON CONFLICT (shop_id, email) DO UPDATE`, `decide` before `sign_in_staff`) and by test | `api::entra password_rows_are_not_adopted_by_sign_in_name` (Entra login 200, want 403), `explicit_link_then_role_loss_demotes` and `owner_link_is_never_demoted_by_sso` (link route 404) | `7b8ad3a` fix(auth)!: rows found only by `oid`. A first sign-in provisions a new passwordless row; a name already taken → 403 `link_required`. `POST /admin/api/v1/auth/entra/link` (own password session + Entra token) makes the row Entra-only (password cleared, role from Entra). Entra denial of a linked row → demoted to staff, password cleared, sessions deleted (`admin.entra.demoted`). The shop owner's password row is never demoted or cleared by SSO |
| F2 | An authentic but unparseable Stripe webhook was acked and dropped, and there was no reconciler: customer charged, order expires (Medium) | **Confirmed** by code (`BadParse` → 200; `sweep.rs` had no intent re-fetch) | `payments::signed_but_unparseable_event_is_kept_and_retried` (was 200), `sweep_reconciles_open_intent_with_stripe`, `sweep_rechecks_open_intents_sparingly` (did not compile: no `SweepReport::reconciled` / table) | `5d4b27c` fix(payments): raw event kept in `stripe_unparsed_events` (platform table). Ledger types → 500 so Stripe retries; others acked. The sweep fetches open intents 10 min–7 days old (≤ every 15 min, ≤ 100/shop/pass) and applies changes via `ledger::apply_event` (`reconcile:<pi>:<Status>`). The late real webhook is a no-op. `4980422` adds the `is_ledger_event` unit test (mutant) |
| F3 | JWKS keys cached for the process lifetime: a key the IdP removed stays trusted until restart (Low/Medium) | **Confirmed** by code (refetch only on an unknown `kid`) | `auth::oidc removed_jwks_key_is_dropped_after_max_age` (did not compile: no `with_jwks_max_age`) | `472d857` fix(auth): 1 h max age, after which the set is refetched and replaced (not merged). A failed refetch of a stale set fails closed (throttled). Discovery stays cached (it holds only the issuer and URLs, which are pinned) |
| F4 | `address_key` dropped non-ASCII: non-Latin streets in one postcode shared a key; homoglyphs changed the key (Low) | **Confirmed**: `東京都港区芝公園4-2-8` → `JP\|1050011\|` | `discount::rules address_key_is_unicode_aware` (did not compile: `String` key, and the old key merged both Tokyo houses); `api::giveaway_toy_free_shipping_charged` extended | `64968e1` fix(discount): NFKC + full case fold (`caseless`) + UTS 39 skeleton for non-ASCII (`unicode-security`), Unicode alphanumerics kept. ASCII keys are unchanged (fixture). No line1 left → `None`, and apply/redeem refuse with `AddressRequired` |
| F5 | The direct IdP bearer path had no limiter and called userinfo on every request for unlinkable tokens (Low) | **Confirmed** by code (`customer_from_idp_token` → `v.verify(t)` each time) | `auth::oidc userinfo_answers_are_cached_briefly` (did not compile: no `with_userinfo_ttl`), lib `userinfo_cache_expires_and_is_bounded` | `bfc8425` fix(auth): userinfo answers cached 60 s (profile per subject, a 401 per token; errors not cached; ≤ 10k entries). This bounds IdP calls to one per user per minute. **Not done:** a per-IP limiter on the extractor. The cache removes the amplification, and the remaining cost is a local signature check |
| F6 | Once-per-customer keys changed format with no backfill: legacy raw-email rows let an alias redeem again (Low) | **Confirmed** by test (before the backfill `used_by("ab@gmail.com")` is false against `A.B+promo@gmail.com`) | `discount::backfill legacy_once_keys_are_canonicalised` (did not compile: no `backfill_once_keys`) | `b9be345` fix(discount): `repo::backfill_once_keys` rewrites `once_key` to `email_key` per shop under an advisory lock and skips collisions. It runs once (`data_migrations`, migration `20261221060000`) after the schema migrations in every `commercerack` command. `once_per_address` keys are not backfilled: they arrived in this unmerged PR, so no deployment holds them |
| F7 | Godot CI downloads the engine without a checksum (Low) | **Confirmed** (`godot.yml`) | `scripts/test_workflow_downloads.py` (in `just workflow-policy`) failed on `godot.yml` | `90a0d8e` ci(godot): SHA-512 `fd52bb4b…c2a45a` from the release `SHA512-SUMS.txt`, also checked against a downloaded copy, verified with `sha512sum -c` |
| nit | `check_products` bound a second parameter that the query does not use | Confirmed | none (behaviour unchanged; covered by the giveaway e2e) | `2552035` |

Refuted: none of the seven. Disputed items D1–D3 (an Entra role applies to every shop; IdP access tokens are not
shop-bound; `email_verified` trust is per issuer) are design decisions waiting for owner confirmation. They are
unchanged here.

Verification at the last commit of this round: `just rust-ci` (fmt, clippy pedantic `-D warnings`, 138 tests) ok; `just api-test`
83 DB tests ok (PG 16, superuser); `just sso-test` 32 ok; `just workflow-policy` ok (10 script tests);
`commercerack migrate` smoke on an empty DB records the backfill marker. Narrow `cargo mutants --in-diff` of
the round-4 diff (DB-bound files with `--include-ignored`): 69 mutants, 58 caught, 11 unviable, **0 missed**.
That count is after `4980422` killed the single survivor. Non-superuser (`crk_login`, member of
`crk_app`/`crk_platform`/`crk_relay`): `api::entra` 6/6 (helpers now use the tenant tx), `sso_issuers` 2/2 and
`db`/`jobs` pass. Some older suites fail in their own setup when run as a non-superuser: the payments setup and
`sso::verified_email_adopts_guest_never_password_account` insert through the raw pool under forced RLS, and 5
`api` tests read tenant tables directly or `GRANT` a role. That is unrelated to round 4. Not run:
`godot-sso-test` (no Godot binary here).
