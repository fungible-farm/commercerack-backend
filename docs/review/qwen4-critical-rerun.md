# qwen4 critical review — rerun of crates whose first pass produced no output

The first critical pass returned empty output for crates/jobs (hit the 1800 s timeout), crates/api and crates/server. These were rerun with narrower scopes. Same model, endpoint and tools as qwen4-critical.md.

## crates/jobs (src and tests) (rerun)

# Security review: `crates/jobs`

I read `crates/jobs/src/lib.rs`, both integration tests, and traced the call paths they depend on (`events::drain`, `commercerack_order::cancel`, `payments::sweep`, `notify::render`/`Mailer`, the RLS migrations, and apalis-postgres 1.2.0's `push_tasks`/`sink.sql`). Findings below; verified-clean areas listed at the end.

---

## 1. `expire_pending` — one failing order poisons the shop's whole expiry batch (head-of-line starvation)

**File:** `crates/jobs/src/lib.rs:261-292` (the `?` at :285)
**Severity:** low

**Scenario:** Per shop, `expire_pending` selects up to `EXPIRE_BATCH` (100) orders `ORDER BY o.created_at LIMIT $2` and cancels them all in **one** tenant tx. Any error from `commercerack_order::cancel` — a recurring deadlock/serialization failure under load, or one data-inconsistent order (e.g. an inconsistent committed-ledger row making `inventory::release` fail) — propagates via `?`, rolls back up to 99 successful cancellations, and aborts the remaining shops too. Because selection is `ORDER BY o.created_at`, the *same oldest* failing orders are re-picked every sweep, so the failure is permanent, not transient: that shop's expiry stops working forever. Expired unpaid orders then hold inventory, discount uses and gift-card debits indefinitely, and the sweep error-logs every cycle.

**Minimal fix:** isolate per-order failures so one bad row can neither roll back the rest nor starve the queue — commit the selection, then cancel each order in its own tx, logging and continuing on error:

```rust
for id in &ids {
    let mut tx = commercerack_db::tenant_tx(pool, shop).await?;
    match commercerack_order::cancel(&mut tx, shop, *id, &reason).await {
        Ok(_) => { tx.commit().await?; n += 1; }
        Err(e) => { tracing::error!(order = %id, shop = %shop, error = %e, "expire cancel failed"); }
    }
}
```

(`cancel` re-checks `status == 'open'` under its own `FOR UPDATE` lock, so a state change between selection and cancel is handled by the existing guard.)

---

## 2. `deliver` — a deleted shop burns 10 retries and leaves an operator-visible `Failed` job

**File:** `crates/jobs/src/lib.rs:114-124` (`fetch_one` at :120)
**Severity:** low

**Scenario:** `deliver` resolves the shop name with `fetch_one`. If the shop is deleted after its events were relayed into `apalis.jobs`, every attempt fails with `RowNotFound` → `JobsError::Db` → apalis retries `MAX_ATTEMPTS` (10) times and finally parks the job as `Failed` for operators. Shop deletion is a terminal, no-action state — `outbox_events` cascade-deletes (:9 of `20261214002100_outbox.sql`), so no *new* work exists, yet the worker keeps retrying a job that can never succeed and pages an operator about it.

**Minimal fix:** treat a missing shop as a permanent no-op:

```rust
let shop: Option<String> = sqlx::query_scalar("SELECT name FROM shops WHERE id = $1")
    .bind(e.shop_id).fetch_optional(&deps.pool).await?;
let Some(shop) = shop else {
    tracing::warn!(shop_id = %e.shop_id, event = %e.id, "shop gone, dropping notification");
    return Ok(false);
};
```

---

## 3. `relay_loop` — no backoff while a backlog of non-mail events persists

**File:** `crates/jobs/src/lib.rs:91` and `:138-147`
**Severity:** low

**Scenario:** `relay_once` returns `n` = **all** drained events, including topics that enqueue nothing (`order.cancelled`, `payment.anomaly` — `template_for` is `None`). `relay_loop` treats `Ok(100)` as "keep going without sleeping". A merchant bulk-cancelling or a reconciliation run producing ≥100 non-mail events per batch keeps the relay in a sleepless loop: each iteration opens a tx, drains, commits, and immediately repeats — continuously consuming one of the 20 pool connections shared with the API, with no fairness or backoff, degrading request latency during the burst.

**Minimal fix:** count what was actually enqueued and use that for the continue decision:

```rust
// relay_once: return the number of tasks pushed, not drained
if !tasks.is_empty() { apalis_postgres::queries::push_tasks(...).await?; }
tx.commit().await?;
Ok(tasks.len())
```

(or simply `tokio::time::sleep(idle)` unconditionally between iterations).

---

## Verified clean (checked, no issue found)

- **SQL injection:** every query in `lib.rs` is parameterized (`make_interval(secs => $1)`, `LIMIT $2`, bound UUIDs); the only `format!` use builds the internal cancellation `reason`. `events::drain` and the shop lookup are likewise bound.
- **RLS / tenant isolation:** `expire_pending` opens a `tenant_tx` (`SET LOCAL ROLE crk_app` + `app.shop_id`) per shop and all tenant tables (`orders`, `payment_intents`, `gift_card_transactions`) carry `FORCE ROW LEVEL SECURITY` with the composite tenant FKs from `20261221000000_harden_tenancy.sql`; the cross-tenant reads (`shops` list, `deliver`'s shop lookup) run as the login role, which the `shops` policy deliberately exempts (`current_user <> 'crk_app'`). `purge_sessions` correctly runs as the login role since `crk_app` is denied `sessions` entirely.
- **Outbox atomicity:** confirmed against apalis-postgres 1.2.0 source — `queries::push_tasks` is a bare `INSERT` (no own tx), so drain + enqueue commit atomically; `SKIP LOCKED` + `dispatched_at` makes concurrent relays disjoint, and the idempotency key (event id) makes a duplicate push roll back as documented.
- **Money arithmetic:** no unguarded arithmetic in this crate; the `ttl → u32 → f64` conversion is clamped (`lib.rs:264`), and the gift-card equality filter (`paid_minor = -sum(...)`) matches the negative-debit convention in `giftcard::repo::redeem` (`-take` at `giftcard/src/repo.rs:282`).
- **State machine:** the expire path (`pending`/`partially_paid` gift-card-only orders) composes correctly with `order::cancel`: full gift-card refund lands on `refunded`, `Voided` is then `Rejected` and the code falls back to the current financial status (`order/src/lib.rs` `cancel`), so orders end `cancelled`/`refunded` or `cancelled`/`voided` consistently.
- **Error leakage:** `JobsError` (which echoes raw `sqlx::Error` text) is only surfaced via the worker CLI's `anyhow` chain and `tracing` logs; grep confirms no HTTP handler or API response path constructs from it.
- **Tests:** `sweeps.rs`/`worker.rs` correctly pin the zero-TTL disable, multi-batch purge, and exactly-once mail semantics; no issues found in the test code itself.

_exit=0 elapsed=657s_

## crates/server/src/main.rs (rerun)

# Security review — `crates/server/src/main.rs` and its call paths

**Scope.** `main.rs` is a thin CLI harness; every focus area lives in the crates it wires up. I traced its call paths: `commercerack_db::{connect, tenant_tx, MIGRATOR}`, `commercerack_api::{AppState, app_with, bootstrap}`, `commercerack_jobs::run` (sweeps), the auth extractors/tokens/SSO, the order state machine, inventory allocation, gift-card/discount redemption, and the Stripe webhook. I did not read the whole repo.

**Overall.** This is a hardened codebase (multiple documented review rounds). I found no critical or high issues in the traced paths. All SQL is parameterized; the only `format!`-built SQL concatenates constant column lists inside `sqlx::AssertSqlSafe`. RLS is `FORCE`d, fail-closed on unset `app.shop_id`, with composite tenant FKs. Webhooks (Stripe, Zitadel) verify signatures; `Error::Internal` is sanitized at the HTTP boundary (`crates/core/src/error.rs:44-50`). The known `map_err` constraint-name echo is excluded per instructions.

## Findings

### 1. `--owner-password` puts the shop owner's password in the process table — **medium**
`crates/server/src/main.rs:45-46`

```rust
#[arg(long, env = "CRK_OWNER_PASSWORD", hide_env_values = true)]
owner_password: String,
```

`hide_env_values` only masks the value in `--help`/error output. When passed as a flag (`commercerack bootstrap … --owner-password hunter2`), the password lands in the process argv, which is world-readable via `ps`/`/proc/<pid>/cmdline` to every local user, and is commonly captured in shell history and CI job logs. This is the highest-privileged credential in the system (shop owner, full admin + owner-role bootstrap).

**Fix:** drop the clap flag and read the secret only from the environment, e.g. remove `owner_password` from the `Bootstrap` variant and do `let owner_password = std::env::var("CRK_OWNER_PASSWORD").context("CRK_OWNER_PASSWORD required")?;` in the `Cmd::Bootstrap` arm.

### 2. `amount_due` silently falls back to USD for an unparseable order currency — **low**
`crates/order/src/lib.rs:730`

```rust
.then(|| Money::new(total - paid, parse_currency(&cur).unwrap_or(Currency::USD)))
```

`create_intent` (`crates/payments/src/http.rs:172-190`) takes the amount and currency from `amount_due` and creates the Stripe PaymentIntent from it. If an order row's `currency` is ever corrupt or holds a code this build doesn't know, the charge proceeds in **USD** with the same minor-unit number (e.g. a 1000-unit KWD order charged as $10.00). Fail-open on money identity.

**Fix:** propagate the error — `parse_currency(&cur)?` — so a malformed order is `Invalid`/`Internal` rather than charged in the wrong currency. (The `unwrap_or` also masks the anomaly from operators.)

### 3. Write endpoints gated at `Staff`, contradicting the module's RBAC contract — **low**
`crates/api/src/admin.rs:1` vs `crates/api/src/admin.rs:685, 713, 835`

The module contract says “RBAC: reads = staff, **writes = admin**”, and `cancel_order`/`record_transaction`/`create_api_key` do require `Admin`. But `set_inventory` (:685), `adjust_inventory` (:713) and `fulfill_order` (:835) only require `Role::Staff`. A leaked *staff*-role API key (which `create_api_key` happily mints for `Role::Staff`) can therefore rewrite inventory counts (`set_available` is an absolute write) and mark orders fulfilled — both state-changing, both outside the documented privilege model. If warehouse-staff writes are intended, the contract and docs are wrong and the privilege is undocumented; either way the two should agree.

**Fix:** raise the gates to `Role::Admin` (minimal), or explicitly document/keep `Staff` writes and record the decision — but don't let code and contract disagree on who can mutate stock.

### 4. Unbounded `limit` on admin customer listing — **low**
`crates/api/src/admin.rs:761` → `crates/customer/src/lib.rs:226-236`

`order::list` clamps its page size (`crates/order/src/lib.rs:453`: `.clamp(1, 250)`), but `list_customers` passes `q.limit.unwrap_or(50)` straight through to `LIMIT $3`. `?limit=9223372036854775807` streams every customer row (PII: names, emails, addresses) of the shop in one response. Staff-authenticated and single-tenant, so impact is limited to a self-inflicted heavy read, but the inconsistency with the order endpoint is clearly unintended.

**Fix:** `.bind(q.limit.unwrap_or(50).clamp(1, 250))` at the call site (or clamp inside `customer::list`), matching `order::list`.

## Checked and found sound (no report warranted)

- **SQL injection:** every dynamic-SQL site uses `format!` over constant column lists wrapped in `AssertSqlSafe`; all user data is bound (`order/src/lib.rs:369-378`, `inventory/src/lib.rs`, `customer/src/lib.rs:232`, etc.).
- **RLS tenant isolation:** `tenant_tx` does `SET LOCAL ROLE crk_app` + local `app.shop_id` (`crates/db/src/lib.rs:21-31`); policies are `FORCE`d and fail closed on unset setting (`20261209000001_tenancy.sql`); `sessions`/`api_keys`/`oidc_revocations` are revoked from `crk_app`; composite `(shop_id, id)` FKs prevent cross-shop row references.
- **Auth/tokens:** 256-bit opaque tokens, sha256 at rest; customer sessions checked against the request's shop (`auth/src/extract.rs:229-234`); staff role re-read live per request; OIDC verification enforces issuer/audience/exp/nbf/sub with asymmetric-only algs and operator-controlled issuer allowlists (SSRF-safe); Entra provisioning never adopts rows by mutable email and protects the owner's password row; revocation webhook uses HMAC-SHA256 with a replay window.
- **Money:** `Money::checked_add/checked_mul` throughout cart pricing; state machine uses `checked_add` for captures capped at `total_minor` and rejects over-refunds (`order/src/state.rs:96-140`); gift-card `adjust` uses checked arithmetic.
- **Concurrency:** cart/order/inventory/gift-card/discount mutations all take row locks (`FOR UPDATE`, `UPDATE … RETURNING` with an in-SQL oversell guard); inventory lines are locked in variant-id order to avoid deadlocks; expiry sweep uses `SKIP LOCKED` and refuses to cancel orders with gift-card tender or intents in flight.
- **State machine:** terminal states are never overwritten; cancelled orders reject late `Captured`/`Authorized` and queue a refund instead; `order.paid` fires exactly once.
- **Error leakage:** `Error::Internal` renders as `"internal error"` to clients (`core/src/error.rs:44-50`); payment amounts always come from the order, never the client (`payments/src/http.rs:139`).

_exit=0 elapsed=531s_

## crates/api/src/{lib,extract,limit,storefront}.rs (rerun)

# Security review — `crates/api/src/{lib,extract,limit,storefront}.rs`

Scope note: I read the four target files plus only the call paths they depend on (`commercerack_db::tenant_tx`, `commercerack_auth::{token, extract}`, `commercerack_cart`/`order`/`inventory` checkout paths, `commercerack_catalog::repo::list_products`, `commercerack_customer::{register, sign_in_oidc}`). Things I verified and am **not** reporting: all storefront SQL is bound-parameterized (the `AssertSqlSafe(format!(...))` in the catalog repo only interpolates const column lists); tenant isolation is enforced by `SET LOCAL ROLE crk_app` + `app.shop_id` in every handler tx; cart/order checkout locks the cart `FOR UPDATE` and locks inventory rows in variant-id order; money uses `checked_mul`/`checked_add`; OIDC→account linking never auto-links password accounts; `login` has no user-enumeration oracle.

## Findings

### 1. `crates/api/src/limit.rs:161–184, 236–258` + `crates/api/src/storefront.rs:178–199` — shared rate-limit bucket behind a proxy → global login lockout DoS (availability)

**Severity: medium**

`ClientIp` derivation fails open. With `trusted_proxy_hops = 0` (the default, `crates/core/src/config.rs:94`) behind a reverse proxy, `forwarded()` returns `None` and every request keys on the TCP peer — the proxy's own address (`limit.rs:251–258`). The entire user base then shares one `login_ip` bucket (`rate_login_ip_per_min`, default 30). Failure scenario: an attacker sends 31 login attempts to any shop and every customer/staff login, registration, OIDC login and discount-code attempt for that shop returns 429 for the rest of the minute — indefinitely, for the cost of one request per window. The same collapse happens with `hops > 0` whenever a request arrives without a well-formed `X-Forwarded-For` (fallback to peer = proxy). Additionally, `Limits::sso` (`limit.rs:183`) reuses the *same* `login_ip` limiter as password login, so flooding `POST /storefront/api/v1/auth/oidc` — an endpoint with no other per-account protection — drains the password-login budget for the shared key too.

**Minimal fix:** make auth endpoints fail closed instead of sharing the proxy-peer bucket: in `client_ip`, if an `x-forwarded-for` header is present but `hops == 0`, return a sentinel (e.g. `ClientIp("<proxy-untrusted>")`) rather than falling back to the peer, and have `Limits::login`/`sso`/`code` reject with `Error::RateLimited` for that sentinel; give `sso` its own limiter instance instead of aliasing `login_ip`. (The `"unknown"` in-process fallback can stay for tests.)

### 2. `crates/api/src/storefront.rs:258–270` — `logout` cannot revoke IdP-token sessions; returns 204 while the credential stays valid

**Severity: medium**

The `Customer` extractor accepts a raw IdP (Zitadel) access token as an authenticated principal, not just `crk_…` sessions (`crates/auth/src/extract.rs`, `customer_from_idp_token` — documented in `oidc_login` and the auth crate: "the IdP access token itself"). But `logout` only calls `token::revoke_session`, which does `DELETE FROM sessions WHERE token_hash = $1` (`crates/auth/src/token.rs:98–105`). IdP tokens are never stored in `sessions`, so the delete matches zero rows and the handler returns `204 No Content`. Failure scenario: a customer's IdP bearer token is captured (compromised device/proxy log); the customer "logs out" via the API and believes the credential is dead, but the attacker retains full storefront access — orders, addresses, checkout — until the IdP token's natural expiry. There is no API-side way to invalidate it.

**Minimal fix:** in `logout`, when the token does not start with `crk_`, resolve the shop's verifier (`st.oidc.for_shop`), call `verify_claims`, and insert the identity into the same revocation store `commercerack_auth::revoke::ensure_not_revoked` already consults (keyed `(issuer, subject)` with the token's `iat`/expiry as the revocation horizon), so subsequent requests using it are rejected. Also return a non-204 (e.g. 422) when the credential can't be revoked, so clients aren't misled.

## Considered and dismissed

- **`extract.rs:20` `Error::invalid(e.body_text())`** — echoes the axum `JsonRejection` text (serde/type errors). These are client-caused parse messages, not server internals; no sensitive content. Not reported.
- **Guest `cart_order` / cart-id-as-capability (`storefront.rs:484–500`)** — cart ids are `Uuid::now_v7()` with ~74 CSPRNG bits; unguessable, and customer-bound carts are ownership-checked (`crates/cart/src/lib.rs:182–185`). Sound as designed.
- **Register→OIDC account takeover** — explicitly mitigated: `sign_in_oidc` only adopts *guest* rows and requires `email_verified`; password accounts are never auto-linked (`crates/customer/src/lib.rs:117–169`). Sound.
- **`lib.rs` CORS / public `/openapi.json` / `/docs`** — spec exposure is intentional for a headless API; CORS list is exact-match, no wildcard. Not security issues.
- **XFF N-th-from-right logic (`limit.rs:236–248`)** — correct given an accurately configured hop count; the misconfiguration consequence is covered by finding 1.

_exit=0 elapsed=316s_

## crates/api/src/{admin,admin_promo,admin_shipping,admin_media,bootstrap,zitadel_hook}.rs (rerun)

# Security review — `crates/api/src/{admin, admin_promo, admin_shipping, admin_media, bootstrap, zitadel_hook}.rs`

Scope notes: all admin handlers route through `crate::extract::tx` → `commercerack_db::tenant_tx` (`SET LOCAL ROLE crk_app` + `app.shop_id`), so tenant isolation depends on forced RLS and holds for every query I traced. All SQL is parameterized; the `format!`-built queries interpolate only constant column lists (`AssertSqlSafe`), and the one user-string into `LIKE` is escaped (`crates/catalog/src/repo.rs:359`). `Error::Internal` messages are centrally sanitized (`crates/core/src/error.rs:47`), media keys are traversal-safe (`object_store::Path::parse` rejects `..`), and RBAC gates (`s.require`, the `b.role > s.role` key-minting check) are ordered correctly. Money paths I checked are guarded: gift-card `adjust` uses `checked_add` + row lock (`crates/giftcard/src/repo.rs:adjust`), the payment state machine uses `checked_add`/rejects over-capture (`crates/order/src/state.rs:apply`), tax uses `i128` + `checked_add`. The issues I can substantiate are below.

---

## 1. Non-atomic shop provisioning leaves an ownerless shop — **medium**

**`crates/api/src/bootstrap.rs:26–50`**

`create_shop` commits `shops` + `shop_domains` in one tx (line 39), then inserts `staff_users` (owner) and the default location in a *second* tx (lines 40–50). If the second tx fails — e.g. the owner email violates a DB constraint, or the pool hiccups — the shop row stays committed with **no owner account and no default location**. Re-running `bootstrap` or `bootstrap --if-missing` then takes the `shop_id(...) → (id, false)` path (line 57) and reports "already exists", so the owner is never created and the shop is permanently un-loginable; every later product creation also fails with "shop has no default location" (`crates/inventory/src/lib.rs:default_location`).

**Minimal fix:** make the second tx failure compensating — on `Err` from the staff/location block, run `DELETE FROM shops WHERE id = <id>` (pool-level) before returning the error, so `ensure_shop` can cleanly recreate the shop; or have `ensure_shop` heal the partial state (create missing owner + default location) instead of returning `created = false`.

---

## 2. Unchecked `i32` subtraction in inventory cycle-count, with the negative-stock guard bypassed — **medium**

**`crates/inventory/src/lib.rs:246` (`set_available`, called from `crates/api/src/admin.rs:679` `set_inventory`)**

`set_available` computes the correction delta as plain `available - cur` (line 246). `SetInventory.available` (`admin.rs:674`) has no range validation, and `cur` can be strongly negative: for a variant with `allow_backorder`, `adjust`'s guard (`inventory/src/lib.rs:139–146`: `... OR i.allow_backorder ...`) permits `available` to be driven arbitrarily negative by order placement. Failure scenario: a backorderable variant sits at e.g. `-2_000_000_000`; an admin (or automation) cycles it to `i32::MAX` → `available - cur` overflows `i32`: panic (500) in debug builds, silent wrap in release. The wrapped negative delta then flows into `adjust` with `Reason::Correction`, which **also bypasses the `available + delta >= 0` guard** (`$5` binding, `lib.rs:164`), so any DB-side integer overflow surfaces as a 22001 → `Error::Internal` 500 with a rolled-back tx, and the panic path is an unbounded-input DoS per request.

**Minimal fix:** in `admin.rs set_inventory` (or `set_available`) reject `b.available` outside a sane range (e.g. `0..=1_000_000` via a validator) and compute the delta with `available.checked_sub(cur).ok_or_else(|| Error::invalid("available out of range"))?`.

---

## 3. Attacker-controlled timestamp overflows in the unauthenticated webhook check; replay window can be disabled — **low**

**`crates/api/src/zitadel_hook.rs:60` → `crates/auth/src/revoke.rs:93`**

`verify_signature` runs before any authentication and parses `t` from the `ZITADEL-Signature` header: `t.parse::<i64>()` accepts `-9223372036854775808`, after which `(now - ts).abs()` (revoke.rs:93) overflows `i64` — a panic on every such request in debug builds, and garbage-signed comparison semantics in release. Additionally, when `CRK_OIDC_WEBHOOK_TOLERANCE_SECS = 0` the window is skipped entirely (revoke.rs:93, `tolerance_secs > 0 &&`), so a captured, validly-signed revocation webhook is replayable **forever**; replaying an old `user.deactivated` after the user was reactivated re-revokes them (`revoke_subject` overwrites `revoked_at = now()`), a repeatable session-kill against a specific subject.

**Minimal fix:** use saturating arithmetic in `verify_signature` (`now.saturating_sub(ts)` compared against `ts.saturating_sub(now)`), and treat `tolerance_secs = 0` as "use the configured minimum window" (e.g. 300s) rather than disabling the check.

---

## 4. `admin_media` upload: orphaned object on thumbnail-write failure; `alt` validated against the wrong limit — **low**

**`crates/api/src/admin_media.rs:171–175` and `:28`/`:100`**

- The main object is written at line 171, the thumbnail at 172–175. If the thumb `put` fails, the error is mapped through `internal()` and returned **without deleting `m.key` and without any log line** — a silent storage leak that the row-insert failure path (lines 176–189) explicitly avoids. The existing `delete_product` path logs leftovers; this one doesn't.
- `alt` is capped at `ALT_CAP = 4096` bytes (lines 28, 100) while the DB column allows 512 chars. A 600-char `alt` passes the handler, pays for decode + thumbnail generation, then dies at insert with the opaque generic constraint message — input validation should happen before the expensive work.

**Minimal fix:** in the thumb-put error arm, `let _ = st.media.delete(&m.key).await;` (and log both keys like `delete_product` does); replace the `ALT_CAP` byte cap with `alt.chars().count() <= 512` validation (keep the byte cap as a memory guard only).

---

## Checked and found sound (for the record)

- **SQL injection:** none — no user data reaches any `format!`/string-built SQL; `q` in `list_products` goes through `escape_like`.
- **RLS tenancy:** every handler in all six files opens its tx via `tenant_tx(&st.pool, s.shop_id)`; the only pool-level reads (`currency()`, `shops` handle lookup in `login`) are keyed by the session's own `shop_id` or a public handle.
- **Auth/tokens:** password login has timing parity (single verify on every path), role is re-read live per request, API keys can't mint keys or exceed the caller's role, Entra link requires an explicit in-session action, and `revoke_session` only touches the presented bearer.
- **State machine:** `record_payment` locks the order `FOR UPDATE`, rejects over-capture (`checked_add` + `<= total`), rejects money-in on cancelled orders, and `Refunded` past `paid` is rejected; `record_transaction` correctly keeps the rejected-event timeline entry.
- **Concurrency:** checkout locks rows in a deterministic order (`inventory::commit` sorts by variant, `alloc` locks with `FOR UPDATE`), gift-card `redeem` is row-locked, and `usage_count` increments are a conditional single UPDATE — I found no oversell or double-spend window reachable from these admin endpoints.

_exit=0 elapsed=360s_
