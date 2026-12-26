# qwen4 critical review (raw output)

Model: shinydgx/qwen4-35b-a3b via https://shinydgx.tail66c8ec.ts.net:5172/v1 (llama-swap), driven by pi 0.73.1 `pi -p --no-session --tools read,grep,find,ls`. Reviewed tree: 7155b4a. Unedited model output follows; triage is in triage.md.

## crates/core

# Security review — `crates/core` (commercerack-core)

**Scope actually present:** `crates/core` contains only shared primitives — `src/{lib,money,error,address,config,duration,email,id}.rs` and `tests/money_props.rs`. It has **no SQL, no migrations, no RLS/tenant code, no auth/token code, and no inventory/order logic**; those live in `crates/{db,auth,inventory,order,cart,...}`. I read every file in the crate and traced the call paths into the other crates for the core functions that are security-relevant (`Error` → HTTP mapping, `normalize_email` → login/rate-limiting, `Money`, config TTLs). Findings below are everything I could point to; the areas you listed that don't exist in this crate are addressed in the last section.

---

## Findings

### 1. `normalize_email` (Rust Unicode folding) and Postgres `citext` (account identity) are not the same equivalence relation — per-account rate-limit bucket collision

- **Where:** `crates/core/src/email.rs:6-8` (`email.trim().to_lowercase()`), with call paths `crates/customer/src/lib.rs:89-90` (login matches `email = $1::citext` with the normalized value bound), `crates/api/src/limit.rs:194` (per-account limiter key = `normalize_email(email)`), `crates/api/src/storefront.rs:152,186` (`st.limits.login(&ip, &scope, &b.email)`), limits defined in `crates/core/src/config.rs:38-42`.
- **Severity:** low (availability / limiter correctness, not auth bypass).
- **Scenario:** The doc comment at `email.rs:3-4` asserts "Logins compare this against the stored `citext` email", i.e. that Rust's normalizer and Postgres's case-fold produce the same account identity. They don't, by construction: `to_lowercase()` folds the **full Unicode** case map, while `citext` folds per its implementation/locale (effectively ASCII-only). Two registered accounts whose emails differ only by a non-ASCII case mapping — e.g. Kelvin sign `K` (U+212A) vs ASCII `k`, or `ẞ` (U+1E9E) vs `ß` — are **distinct** to `citext` (each logs in separately) but collapse to **one** rate-limit key at `limit.rs:194`. An attacker who controls one of the two accounts can then exhaust the shared `rate_login_account_global_per_min` bucket (default 100/min, `config.rs:92`) and lock the victim out of logging in (`429` for the account+IP pair) — a targeted DoS. Note the dangerous reverse direction is *not* possible: `citext`-equal ⇒ ASCII-fold-equal ⇒ Rust-fold-equal, so a brute-force **bypass** of the per-account limiter can't be constructed from this mismatch.
- **Fix (minimal):** make the two normalizations provably identical for the login path — e.g. in the storefront/admin login handlers reject non-ASCII emails before matching (`if !b.email.is_ascii() { return Err(Error::Unauthorized) }` after the limiter check, which already keys on the raw input), or compute the account key in the database (`SELECT lower($1)` inside the same tx as authentication) and use that as the limiter key. At minimum, fix the doc comment and add a test pinning the relationship.

### 2. `Error` HTTP mapping masks only `Internal`; `Conflict`/`Invalid` are passed through verbatim, and the DB error mapper leaks constraint names into them

- **Where:** contract at `crates/core/src/error.rs:44-53` (only `Error::Internal(_)` is replaced with `"internal error"`; `Invalid`/`Conflict` `to_string()` go to the client); violating call path at `crates/db/src/lib.rs:43-47`: `23505 → Error::conflict(d.constraint()...)`, `23503 → Error::invalid(format!("reference: {}", d.constraint()...))`.
- **Severity:** low (schema disclosure).
- **Scenario:** Postgres constraint names embed table and column names (e.g. `customers_shop_id_email_key`, `cart_lines_cart_id_fkey`). Any unique/FK violation that isn't swallowed by an `ON CONFLICT` clause returns these names in the JSON `message` to the client. The comment at `db/src/lib.rs:46` ("never echo d.message(): it carries table/column/constraint names") shows the intent, but `d.constraint()` carries exactly the same information. Reachable by any authenticated staff actor today (e.g. duplicate variant SKU on `POST /admin/.../variants`); the unauthenticated `POST /customers` register path is *not* affected because `customer/src/lib.rs:78-82` converts the conflict to a fixed string.
- **Fix (minimal):** in `crates/db/src/lib.rs:43-47`, replace `d.constraint()` in the client-visible message with a constant (`Error::conflict("already exists")`, `Error::invalid("invalid reference")`) and `tracing::warn!(constraint = %d.constraint(), ...)` the detail server-side.

### 3. `session_ttl_hours` / `entra_session_ttl_hours` are unbounded `i64` with no validation at config load

- **Where:** `crates/core/src/config.rs:15,72` (fields), `config.rs:117-124` (`Config::load` extracts via figment with no post-validation); consumed at `crates/auth/src/token.rs:77`: `Utc::now() + Duration::hours(ttl_hours)`.
- **Severity:** low (misconfiguration-driven availability; operator-controlled only).
- **Scenario:** `CRK_SESSION_TTL_HOURS` accepts any `i64`. Values above ≈2.5×10¹⁴ make `chrono::Duration::hours` overflow → **panic** inside `insert_session`, so every register/login/Entra sign-in fails (handler task aborts). Negative values create already-expired sessions (fail-closed, harmless but silently disables auth).
- **Fix (minimal):** in `Config::load`, after `.extract()`, validate `1 <= session_ttl_hours <= 24*365*10` (and same for `entra_session_ttl_hours`), returning a `figment::Error` otherwise — same pattern already used for the removed `CRK_TRUST_FORWARDED_FOR` at `config.rs:112-118`.

### 4. `Money` has no non-negativity invariant and is `Deserialize` with unbounded `i64`

- **Where:** `crates/core/src/money.rs:11-17` (public `amount_minor: i64`, derived `Deserialize`, no range constraint), `money.rs:24-28` (`new` accepts negatives), `money.rs:43-48` (`checked_mul` accepts negative `qty`); type is advertised in the public OpenAPI schema (`crates/api/src/lib.rs:118`, `api/tests/api.rs:746`).
- **Severity:** low (hardening; **no reachable exploit found today**).
- **Scenario:** I traced every external boundary that feeds money: catalog validates `price_minor`/`compare_at_minor` `range(min = 0)` (`crates/catalog/src/model.rs:94-100,159-165`), gift cards reject `initial_minor <= 0` (`crates/giftcard/src/repo.rs:111-113`), cart quantities are `1..=1000` / `0..=1000` (`crates/cart/src/lib.rs:105-113`) and line totals use `checked_mul` (`cart/src/lib.rs:241`), and tax rejects negative subtotals (`crates/tax/src/lib.rs:159` test). So negatives can't currently reach a total. But core enforces nothing: the next endpoint that derives a request DTO from `Money` (or binds a client `i64` straight into `Money::new`, as `giftcard/src/repo.rs:81` does) silently inherits negative line items — negative discounts/credits are the classic e-commerce payout bug. Overflow itself is handled correctly (checked add/mul + proptests in `tests/money_props.rs`).
- **Fix (minimal):** add `Money::from_minor(amount: i64, c: Currency) -> Result<Money, Error>` rejecting `amount < 0` (and a `checked_mul_qty(qty: u32)` for quantities), route the DB/handler constructors through it, and keep `new` private or document it as "trusted internal values only".

### 5. `Address.country` is only length-checked; the ISO validation exists but isn't wired into address save paths

- **Where:** `crates/core/src/address.rs:26-27` (`#[validate(length(equal = 2))]` — accepts `"ZZ"`, `"1A"`); `normalize_country` (`address.rs:34-41`) is only called from tax/shipping **rate configuration** (`crates/tax/src/repo.rs:33`, `crates/shipping/src/repo.rs:33`), never when a customer saves an address (`crates/customer/src/lib.rs:271` calls only `a.validate()`).
- **Severity:** low (data integrity; no direct exploit).
- **Scenario:** A customer can persist addresses with non-existent country codes. Downstream this fails soft rather than loud: shipping quotes match no rate and tax computes zero lines for `"1A"` (`crates/tax/src/lib.rs:82-95`), so checkout for such an address simply finds no method — but any future logic that treats "no matching rate/rule" as "free/no tax" would tax- and shipping-exempt garbage countries.
- **Fix (minimal):** in `customer/src/lib.rs:add_address` (and the cart/checkout address paths), run `normalize_country(&a.country)?` and store the result, instead of relying on `length(equal = 2)` alone.

---

## Checked and clean (within `crates/core` and its traced call paths)

- **Money overflow:** `checked_add`/`checked_mul` are correct and property-tested (`money.rs:34-48`, `tests/money_props.rs`); currency-mismatch guard present; exponent comes from `iso_currency` (JPY=0, KWD=3) — no f64 anywhere.
- **Internal error leakage:** the `IntoResponse` impl correctly redacts `Error::Internal` and logs it server-side (`error.rs:44-46`); `db::map_err` deliberately avoids `d.message()`; validator errors echoed as `Invalid` contain only client's own input.
- **`duration.rs`:** overflow-checked; the `u64::MAX` value its test blesses is clamped downstream (`crates/jobs/src/lib.rs:265`, `u32::try_from(...).unwrap_or(u32::MAX)`).
- **`id.rs`:** UUID v7, no security relevance. **`config.rs`:** `CRK_TRUST_FORWARDED_FOR` is hard-rejected (`config.rs:112-118`); rate-limit defaults are non-zero.
- **Session tokens (call path, `crates/auth/src/token.rs`):** 256-bit CSPRNG tokens, only SHA-256 digests stored, lookup by exact hash + `expires_at > now()` — no timing-compare or expiry issue on the paths I traced.
- **Gift-card/cart money boundaries:** validated as listed in finding 4.

## Explicitly out of this crate's scope

RLS tenant isolation, `set_config('app.shop_id', ..., true)` pooling behavior, `SECURITY DEFINER` usage, SQL injection surface, inventory oversell/row locks, and order/cart state machines are **not implemented in `crates/core`**. For orientation only: `crates/db/src/lib.rs:20-30` (`tenant_tx`) scopes tenants with `SET LOCAL ROLE crk_app` + transaction-local `set_config`, which is the pooled-connection-safe pattern — but a full review of the RLS policies (migrations in `crates/db/migrations`), `crates/inventory`, `crates/order`, and `crates/cart` would need to be scoped as separate reviews. Say the word and I'll do them.

_exit=0 elapsed=612s_

## crates/db

# Security review — `crates/db` (commercerack e-commerce backend)

Scope: every file under `crates/db` (`src/lib.rs`, `build.rs`, all 27 migrations, `tests/rls.rs`). Other crates were read only to confirm call paths (`auth`, `order`, `inventory`, `discount`, `giftcard`, `cart`, `payments`, `jobs`, `events`, `api`, `core`, CI config).

Overall this is a carefully hardened codebase: all SQL is parameterized (dynamic SQL is `format!` over constants only), there are **no `SECURITY DEFINER` functions anywhere** in the migration set, tenant policies fail closed (`nullif(current_setting(...),'')::uuid`), `tenant_tx` uses transaction-local `SET LOCAL ROLE` + `set_config(..., true)` so nothing leaks across pooled connections, and checkout/inventory/gift-card/discount paths take row locks in a consistent order. The findings below are what I could actually point to.

---

## Findings

### 1. Blanket `ALTER DEFAULT PRIVILEGES` grants `crk_app` DML on every future table — fail-open for platform tables

**File:** `crates/db/migrations/20261209000001_tenancy.sql:24-25`
**Severity:** Medium

```sql
ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO crk_app;
```

**Failure scenario:** This applies to *every* table the migration role later creates in `public` — including non-tenant "platform" tables, which by design have no RLS and no `shop_id`. The migration history shows this is a live footgun, not theory: every platform table added since has needed an explicit `REVOKE ALL ... FROM crk_app` (`20261221000000_harden_tenancy.sql:40` for `sessions`/`api_keys`, `20261221030000_oidc_revocation.sql:15`, `20261221050000_review_round4.sql:14`, `20261221060000_data_migrations.sql:9`). One future migration that adds, say, a webhook-endpoints or integration-credentials table and forgets the `REVOKE` silently gives every tenant's request code (`crk_app`, via `tenant_tx`) full read/write on it — no tenant filter, no RLS — and nothing fails. The guard test `every_tenant_table_has_forced_rls` (`crates/db/tests/rls.rs:75-80`) cannot catch it: it only inspects tables that *have* a `shop_id` column, which is exactly the class of table that gets missed.

**Minimal fix:** Grant per table instead of by default — inside `crk_enable_tenant_rls()` add
`EXECUTE format('GRANT SELECT, INSERT, UPDATE, DELETE ON %s TO crk_app', t);` and delete lines 24-25 (keep/adjust the sequence grant explicitly per sequence). Add a guard test asserting `crk_app` has zero privileges (`has_table_privilege('crk_app', …)`) on every `public` table that does not have forced RLS.

---

### 2. Nothing enforces that the DB login role is non-superuser / non-`BYPASSRLS`; the non-superuser test path is not wired into CI

**Files:** `crates/db/src/lib.rs:14-16` (`connect`), `crates/db/migrations/20261209000001_tenancy.sql:10-22` (validates `crk_app` membership but not role attributes)
**Severity:** Medium

**Failure scenario:** The entire isolation model for *direct pool queries* (everything that runs before a tenant is known: `shop_by_domain` in `crates/auth/src/extract.rs:139`, session/API-key lookup in `crates/auth/src/token.rs:110,146`, `purge_sessions`/relay in `crates/jobs/src/lib.rs:89`, and any future stray pool call on a tenant table) depends on the login role being subject to RLS. `FORCE ROW LEVEL SECURITY` (`20261209000001_tenancy.sql:35`) does **not** bind superusers or `BYPASSRLS` roles, and `tenant_tx`'s `SET LOCAL ROLE crk_app` only restores enforcement inside the transaction — the doc comment at `db/src/lib.rs:19` is true for `tenant_tx` but says nothing about pool-level queries. If an operator points `DATABASE_URL` at a superuser account (extremely common with `postgres://postgres@…` — which is exactly the CI URL in `.github/workflows/rust.yml:23`), every non-`tenant_tx` path silently bypasses RLS, and one future forgotten `tenant_tx` becomes a cross-tenant read/write with green tests. The repo *knows* this ("RLS/SET ROLE/grant paths a superuser would mask", `justfile:43`) and even wrote `just api-test-nonsuper`, but that recipe appears in **no** workflow — CI runs only `just rust-ci` + `just api-test` as superuser.

**Minimal fix:** Two small guards:
1. In the tenancy migration (next to the existing `crk_app` membership check) or at the top of `connect()`:
   ```sql
   DO $$ BEGIN
     IF current_setting('is_superuser') = 'on'
        OR EXISTS (SELECT 1 FROM pg_roles WHERE rolname = current_user AND rolbypassrls) THEN
       RAISE EXCEPTION 'login role % must not be superuser/BYPASSRLS', current_user;
     END IF; END $$;
   ```
2. Add a CI step running `just api-test-nonsuper` (`.github/workflows/rust.yml`).

---

### 3. `map_err` leaks Postgres constraint names into client-visible error bodies

**File:** `crates/db/src/lib.rs:39,41`
**Severity:** Low

```rust
Some("23505") => Error::conflict(d.constraint().unwrap_or("unique").to_owned()),
Some("23503") => Error::invalid(format!("reference: {}", d.constraint().unwrap_or("fk"))),
```

**Failure scenario:** Unlike `Error::Internal`, the `Conflict`/`Invalid` variants are serialized verbatim to clients (`crates/core/src/error.rs:44-52` sanitizes only `Internal`). So an unauthenticated storefront or admin caller can learn internal schema by provoking constraint violations: duplicate SKU → `…variants_shop_sku`; registration on an taken email → the partial-index constraint name; FK violations → names like `order_lines_variant_fkey`, `discount_redemptions_address_key`. This hands an attacker a free map of table/constraint layout (useful for timing giveaway-redemption logic, confirming which uniqueness rules exist). The comment at `lib.rs:43` shows awareness for `d.message()` but the constraint name is the same class of internal detail.

**Minimal fix:** Return fixed client messages and log the detail:
```rust
Some("23505") => { tracing::debug!(constraint = ?d.constraint(), "unique violation"); Error::conflict("already exists".to_owned()) }
Some("23503") => { tracing::debug!(constraint = ?d.constraint(), "fk violation"); Error::invalid("invalid reference".to_owned()) }
```
(`discount/src/repo.rs:347-356` already special-cases its own constraint before falling through to `map_err`, so behavior there is preserved.)

---

## Checked and found sound (no issue to report)

- **SQL injection:** every statement is parameterized; `AssertSqlSafe`/`format!` only compose constant column lists; migration-time `format()` uses `%I`/regclass on constants.
- **`app.shop_id` / role leakage across pooled connections:** `SET LOCAL ROLE` + `set_config(…, true)` are transaction-scoped (`db/src/lib.rs:22-28`); rollback-on-drop resets both; unset `app.shop_id` yields NULL → zero rows (tested, `tests/rls.rs:52-72`).
- **RLS coverage:** composite tenant FKs (`harden_tenancy`), `FORCE ROW LEVEL SECURITY`, cross-tenant insert rejected, guard tests for RLS + FK shape (`tests/rls.rs:75-114`), `crk_app` grant-narrowing tested (`tests/rls.rs:119-165`).
- **Auth/tokens:** 256-bit random bearer tokens, only sha256 stored, expiry enforced in the lookup query (`token.rs:110`), staff role re-read per request; argon2id (m=19 MiB, t=2, p=1) with dummy-hash timing parity and bounded input (`password.rs`); OIDC verifies signature (asymmetric algs only), `iss`/`aud`/`exp`/`nbf`, JWKS rotation with max-age, discovery issuer pinning, IdP-revocation gating (`oidc.rs`, `revoke.rs`); Stripe webhook signature-verified, tenant taken from signed metadata.
- **Money:** integer minor units everywhere, `CHECK` constraints on all money columns, `checked_add`/`saturating` in Rust, half-even rounding in tax (`tax/src/lib.rs:47-52`), over-capture rejected in the financial FSM (`order/src/state.rs`), `orders` total-consistency CHECK.
- **Inventory concurrency:** levels mutated only via guard-in-the-`UPDATE` (`inventory/src/lib.rs:150-166`), `FOR UPDATE` level locks in deterministic order, variant-sorted commits, gift cards row-locked, cart row-locked, discount usage bump is a conditional atomic `UPDATE` with unique-index backstops — no oversell path found. (`inventory_levels.available` has no `CHECK (>= 0)` unlike its siblings, but negative is intentional for backorder and every write goes through the guarded `adjust()`.)
- **State machines:** cart `open→completed` under row lock with `orders.cart_id UNIQUE` idempotency; cancel/fulfil/`record_payment` all `SELECT … FOR UPDATE` first; expired-order sweep uses `SKIP LOCKED`.
- **Error leakage:** `Error::Internal` (incl. raw sqlx messages) is scrubbed to `"internal error"` at the HTTP boundary (`core/src/error.rs:44-50`) and logged server-side.

_exit=0 elapsed=624s_

## crates/auth

# Security review — `crates/auth` (commercerack-auth)

Scope read in full: `src/{lib,token,password,oidc,entra,revoke,extract}.rs`, `tests/oidc.rs`, test fixtures; migrations `crates/db/migrations/*` and call paths in `crates/api` (`admin.rs`, `storefront.rs`, `zitadel_hook.rs`, `extract.rs`, `lib.rs`), `crates/customer/src/lib.rs`, `crates/db/src/lib.rs`, `crates/core/src/error.rs`, `crates/core/src/config.rs` — only to confirm call paths.

Note on scope: crates/auth contains no money arithmetic, inventory, or order/cart state machines (those live in `cart`/`order`/`inventory`/`payments`), so those focus areas have no surface here. Everything below is pointable to code.

---

## Findings

### 1. Blocking HTTP (JWKS + discovery) executed while holding the global `keys` write lock — `crates/auth/src/oidc.rs:294-315`
**Severity: medium**

`key()` takes `self.keys.write().await` (line 298) and then performs up to two sequential network calls — `self.meta().await?` (discovery, line 304) and the JWKS GET (lines 305-311), each with `HTTP_TIMEOUT = 10s` (line 33) — all inside the write guard. The refetch throttle (`keys.attempted`, line 303) only protects *new* cache misses: requests that evaluated `cached()` under the read lock a microsecond before `attempted` was set have already returned `Ok(None)` and are now parked on `write().await` (line 298).

**Failure scenario:** Zitadel/Entra stalls or goes unreachable during a key rotation (or after `JWKS_MAX_AGE` expiry, when *every* request is a cache miss). Under load, a steady stream of requests slips through the gap between the read-lock release and the write-lock acquisition; each then blocks on the lock for up to ~20s (discovery + JWKS), accumulating tokio tasks and holding client connections — an availability hit on the entire OIDC-authenticated storefront path, triggered by an IdP stall the attacker can also induce by sending tokens with unknown `kid`s (one refetch window per 30s).

**Fix:** fetch outside the lock. Read `meta`, clone the `jwks_uri`, do the HTTP fetch with no lock held, then acquire the write lock, re-check `recently_attempted`/`is_fresh`, and swap `keys.set`/`keys.fetched`. (Alternatively, a single-flight refresh task via `tokio::sync::OnceCell`/`watch` that publishes the new set.)

---

### 2. Tenant selection from a client-controlled header that overrides `Host` — `crates/auth/src/extract.rs:131-146`
**Severity: low**

`host()` prefers `x-shop-domain` over `Host` (lines 133-136) for every `Shop` resolution. The header is set by the client and wins.

**Failure scenario:** any unauthenticated client can operate on *any* tenant's anonymous surface (catalog reads, cart creation, guest checkout, OIDC-linking via `MaybeCustomer`) regardless of the domain it connected to. If the deployment treats domain binding as a boundary — per-domain DNS/TLS, a CDN cache keyed on `Host`, domain-scoped rate limits or WAF rules — the header silently decouples the app's tenant from the routed domain: the CDN serves/keys `Host: a.example` while the API mutates shop B's data (cross-tenant cache/log confusion, and bypass of any domain-conditional controls). Authenticated data is *not* exposed this way (customer sessions are shop-checked at `extract.rs:264-270`; admin handlers use `Staff.shop_id` from the session), which is why this is low rather than high.

**Fix:** honor `X-Shop-Domain` only when an explicit config flag (e.g. dev/single-host mode) is enabled; in production resolve the tenant from `Host` only, or reject requests where the header disagrees with the connection's server name.

---

### 3. Revocation webhook replay refreshes `revoked_at` to `now()`; no event/jti dedup — `crates/auth/src/revoke.rs:16-40`, `crates/api/src/zitadel_hook.rs:46-90`
**Severity: low**

`revoke_subject` upserts `revoked_at = now()` (revoke.rs:23-26) on every accepted event. Signature verification (`verify_signature`, revoke.rs:73-107) checks a timestamp window (default `oidc_webhook_tolerance_secs = 300`, `core/src/config.rs:100`) but nothing dedups the signed payload, and the config explicitly allows disabling the window entirely (`0 = off`, config.rs:60-61).

**Failure scenario:** an attacker who captures one legitimately signed webhook payload (server logs, an internal proxy, a misconfigured mirror) can replay it within the window — or forever if tolerance is 0 — and each replay bumps `revoked_at` to the current time. Because `ensure_not_revoked` refuses tokens with `iat <= revoked_at` (revoke.rs:63-68), the replayed event revokes *all* of that user's freshly minted sessions/tokens up to the replay moment: a targeted user is repeatedly locked out of SSO despite being reactivated at the IdP.

**Fix:** make the handler idempotent per event: store the signature (or a Zitadel event id) and `INSERT ... ON CONFLICT DO NOTHING` before acting; and set `revoked_at` from the signed timestamp `t` rather than `now()` (monotonic: `GREATEST(revoked_at, excluded.revoked_at)`).

---

### 4. Race: IdP revocation webhook vs. session creation leaves a post-revocation session alive — `crates/api/src/storefront.rs:231-252`, `crates/auth/src/revoke.rs:31-38`
**Severity: low**

`oidc_login` checks `ensure_not_revoked` (storefront.rs:231) and then inserts the session with `create_idp_session` (storefront.rs:242) as a separate, later pool operation. The webhook's `DELETE FROM sessions WHERE idp_issuer = $1 AND idp_subject = $2` (revoke.rs:32-36) only removes sessions that already exist.

**Failure scenario:** a user is deactivated at the IdP at the same moment they complete `/auth/oidc`. Order of events: `ensure_not_revoked` passes → webhook fires and deletes "all sessions" (finds none) → `oidc_login` inserts the new `crk_` session. The revoked user keeps full storefront access (orders, addresses, gift cards) until the session TTL expires, with no further revocation path except another IdP event.

**Fix:** after `create_idp_session`, re-run the revocation check and `revoke_session` if it now fails (or create the session *before* the check inside one logical unit, deleting on failure). Cheap and closes the window.

---

### 5. Unbounded `Registry` verifier cache keyed by shop-supplied `audiences` — `crates/auth/src/oidc.rs:493-517`, `crates/api/src/admin.rs:93-128`
**Severity: low**

`Registry::get` inserts a new `Verifier` per distinct `(issuer, audiences)` and never evicts (oidc.rs:515). `put_identity_provider` (admin.rs:93-128, Owner role) accepts an unbounded `audiences` array — no count or length limits — and *warms* the cache with `st.oidc.get(...)` (admin.rs:106-109) before persisting.

**Failure scenario:** a shop owner (or a compromised admin session/API key) repeatedly PUTs `/identity-provider` with a fresh random audience string each time. Each call grows the process-resident cache: one `Verifier` per entry, each holding a JWKS set plus a userinfo cache of up to 10,000 profile entries (oidc.rs:34-37). Unbounded memory growth from an authenticated tenant-level principal; also unbounded JWKS refetch targets.

**Fix:** bound it: cap `audiences` count/length at write time (e.g. ≤ 8 entries, ≤ 128 chars each), and make `Registry.cache` bounded (LRU, or at most one verifier per allowed issuer with audiences validated inside it).

---

## Checked and sound (no issue found)

- **SQL injection:** every query in the crate is a bound-parameter `sqlx::query*`; the only `format!`-built SQL on an auth path (`customer::get`, customer/src/lib.rs:199-207) interpolates the compile-time `COLS` constant, never input.
- **RLS / `app.shop_id` leakage across pooled connections:** `tenant_tx` (db/src/lib.rs:20-30) uses `SET LOCAL ROLE crk_app` + `set_config('app.shop_id', $1, true)` — both transaction-local, so nothing persists on a pooled connection; the tenant policy (`nullif(...,'')::uuid`) fails closed when unset. Tenant tables use `FORCE ROW LEVEL SECURITY` (tenancy migration), and composite `(shop_id, id)` tenant FKs (harden_tenancy migration) prevent cross-shop references. `staff_identities`/`shop_identity_providers` lookups in `entra.rs`/`oidc.rs` all run inside the shop's tenant tx.
- **Token handling:** 256-bit random tokens, SHA-256 at rest, DB lookup by hash (equality on a hash is not a timing oracle); `expires_at > now()` enforced in SQL (token.rs:105-110); customer sessions are shop-matched against the request tenant (extract.rs:264-270); admin RBAC re-reads the role live per request (extract.rs:201-215); API keys cannot carry `owner` (token.rs:118-120).
- **Passwords:** argon2id m=19MiB/t=2/p=1 (OWASP baseline), length bounds, dummy-hash verify for unknown emails (password.rs:38-53), off-runtime with a bounded semaphore, fail-closed on worker failure.
- **OIDC verification:** asymmetric-only algorithm allowlist (no HS256 confusion, oidc.rs:39-47), `iss`/`aud`/`exp`/`nbf`/`sub` required, discovery issuer pinned to config, issuer allowlist blocks shop-driven SSRF (oidc.rs:460-476), userinfo `sub` match enforced, JWKS replaced (not merged) with max-age + throttled rotation refetch, revocation honored by `iat` including the no-`iat` fail-closed case.
- **Entra state machine:** principals found only by stable `oid`; no adoption by mutable `upn`/`preferred_username` (conflict → `link_required` 403, admin.rs:274-278); shop-owner password row guarded from SSO role/password changes (`not_shop_owner!`, entra.rs:151-155); demotion ends sessions; API keys blocked from `/auth/entra/link` (admin.rs:315-317).
- **Error leakage:** `Error::Internal(_)` is rendered as a generic `"internal error"` with details logged server-side only (core/src/error.rs:44-50); upstream IdP errors are mapped to opaque `Internal`/`Unauthorized` (oidc.rs:166-169).

_exit=0 elapsed=685s_

## crates/catalog

# Security review — `crates/catalog` (commercerack e-commerce backend)

Scope read in full: `crates/catalog/{Cargo.toml, src/lib.rs, src/model.rs, src/repo.rs, src/variants.rs, tests/variant_props.rs, tests/fixtures/variant_validation.json}`, plus the catalog-related migrations in `crates/db/migrations` and the call paths in `crates/db`, `crates/core`, `crates/inventory`, `crates/api/src/{admin.rs, admin_media.rs, storefront.rs, extract.rs}`.

## Verified-clean areas (no findings)

- **SQL injection**: every `format!`/`AssertSqlSafe` in `repo.rs` embeds only compile-time constants (`PRODUCT_COLS`, `COLL_COLS`, `LEVEL_SELECT`). All user input (search `q`, handle, cursor, LIKE text) is bound as a parameter; `escape_like` (`repo.rs:398`) correctly escapes `%`, `_`, `\` for `ILIKE`. No injection found.
- **RLS / tenant isolation**: `tenant_tx` (`crates/db/src/lib.rs:22-31`) uses `SET LOCAL ROLE crk_app` + `set_config('app.shop_id', $1, true)` — both transaction-scoped, so nothing leaks across pooled connections; policies are `FORCE`d and fail closed when `app.shop_id` is unset; every catalog FK carries `shop_id` (composite tenant FKs, `20261221000000_harden_tenancy.sql`), so cross-tenant row references are impossible. Every catalog repo fn is reached only via `tenant_tx`.
- **SECURITY DEFINER**: none of the platform functions (`crk_enable_tenant_rls`, `crk_touch_updated_at`, `crk_append_only`, `crk_product_tsv`) are `SECURITY DEFINER`.
- **Storefront visibility**: `list_products(storefront=true)` forces `status='active'` and published-only collections; `get_active_by_handle` filters `status='active'`. Draft/archived/unpublished data is not reachable.
- **Money**: catalog only constructs `Money` from validated `i64` minor units (`range(min = 0)` on prices); `Money` uses checked arithmetic and never `f64`.
- **Internal error leakage (generic path)**: `Error::Internal` is scrubbed to `"internal error"` at the HTTP boundary (`crates/core/src/error.rs:47-52`). One leak remains — see finding 5.
- **Variant state machine**: `variants::validate` + fixture/proptest coverage is solid (arity, foreign values, duplicate combos/SKUs, option-name case-folding).

---

## Findings

### 1. `delete_variant` — "at least one variant" invariant is lost under concurrency — **Medium**

`crates/catalog/src/repo.rs:247-266` (count at :254, delete at :261)

The check-then-delete is not atomic: a plain `SELECT count(*)` takes no locks, so under READ COMMITTED two concurrent `DELETE /admin/api/v1/variants/{id}` requests for the two variants of the same product both read `count = 2`, both pass the guard, and both delete — leaving the product with **zero variants**. Knock-on effect: `order_lines.variant_id` is `ON DELETE SET NULL` (`20261221000000_harden_tenancy.sql:22-25`), so in-flight orders referencing the deleted variants become unfulfillable with a null variant.

**Fix**: serialize per product before counting, e.g. lock the parent row first:

```rust
// after resolving product_id
sqlx::query("SELECT 1 FROM products WHERE id = $1 FOR UPDATE")
    .bind(product_id).fetch_optional(&mut **tx).await.db()?;
// then the count + delete
```

(the blocking tx re-reads `count` after the first commits and correctly rejects). Same pattern already used deliberately in `add_media` (`repo.rs:517`).

### 2. `add_variant` — duplicate combinations and duplicate positions under concurrency — **Medium**

`crates/catalog/src/repo.rs:169-217` (position computed at :214)

Uniqueness of the option-value combination and of `position` are enforced only in application memory (`variants::validate` over `p.variants`, read by a non-locking `get_product` at :176). The DB has no constraint for either: `variant_option_values` is only `PRIMARY KEY (variant_id, option_value_id)`, and `variants` has no `UNIQUE (product_id, position)`. Two concurrent `POST /admin/api/v1/products/{id}/variants` with the same `options` both validate against the pre-insert snapshot and both insert — producing two variants with the same combination *and* the same `position`. Cart/checkout and admin UI then can't disambiguate the variant (e.g. a price patch may be applied to the "wrong" duplicate), and `delete_variant`/position ordering become non-deterministic.

**Fix**: acquire the same product-row lock used by `add_media` at the start of `add_variant`:

```rust
sqlx::query("SELECT 1 FROM products WHERE id = $1 FOR UPDATE")
    .bind(product_id).fetch_optional(&mut **tx).await.db()?
    .ok_or(Error::NotFound)?;
```

Then re-derive `p.variants` inside the lock. Defense in depth: add `UNIQUE (product_id, position)` to `variants` in a new migration.

### 3. Collection keyset pagination silently dies if the cursor product leaves the collection — **Medium** (correctness/availability)

`crates/catalog/src/repo.rs:357-362`

When `after` is set with `collection`, the cursor position comes from the scalar subquery `(SELECT cp.position … WHERE cp.product_id = $1 AND c.handle = $4)`. If the product the client paginated from has since been removed from the collection (or deleted), the subquery returns `NULL`, the row-value comparison `(m.position, p.id) > (NULL, $1)` evaluates to `NULL`, the `WHERE` filters out **every** row, and the storefront returns an empty page with `products_next: null` — pagination terminates early and the rest of the collection is invisible. On `/storefront/api/v1/collections/{handle}` this is a public, unauthenticated data-visibility bug triggered by ordinary admin activity mid-browse.

**Fix**: resolve the cursor position in Rust before the query and pass it as a parameter, falling back to "start of collection" semantics when it's gone:

```rust
let after_pos: Option<i32> = /* SELECT position … for (after, collection) */;
// compare against (coalesce($pos, -1), $after) or omit the tuple filter when None
```

### 4. `inventory_quantity` accepts negative initial stock — **Low**

`crates/catalog/src/model.rs:104-106`

`VariantInput.inventory_quantity: i32` has `#[serde(default)]` but **no** `#[validate(range(min = 0))]`, unlike `price_minor`/`weight_g`. Path: `create_product`/`add_variant` → `insert_variant` (`repo.rs:160-166`) → `inventory::create_item` (`crates/inventory/src/lib.rs:110-133`) → `adjust`, whose guard (`lib.rs:143-149`) explicitly permits a negative delta when `i.allow_backorder OR NOT i.tracked`. So a request with `"inventory_quantity": -100000, "track_inventory": true, "allow_backorder": true` commits a level starting at −100000, and the ledger records a bogus `received -100000` row. If the flags are later flipped to tracked/no-backorder, `alloc::allocate` (`crates/inventory/src/alloc.rs`) refuses every order for that variant — a self-inflicted oversell/DoS with a corrupted audit trail.

**Fix**:

```rust
#[serde(default)]
#[validate(range(min = 0))]
pub inventory_quantity: i32,
```

### 5. Postgres constraint names leaked to API clients — **Low**

`crates/db/src/lib.rs:38-44`

`map_err` maps unique violations to `Error::conflict(d.constraint()…)` and FK violations to `Error::invalid(format!("reference: {}", …))`. Unlike `Internal`, these are rendered verbatim to clients (`crates/core/src/error.rs:36-45` only scrubs `Internal`). `DELETE /variants/{id}` or a colliding `handle` therefore returns strings like `conflict: variants_shop_sku` / `invalid: reference: collection_products_product_fkey` on both admin **and** public storefront endpoints, disclosing internal schema names and constraint layout (enumeration aid). The file even carries a `🚩 never echo d.message()` comment for the 23514 case — the same logic applies to the constraint name.

**Fix**: return a fixed message (`Error::conflict("already exists")`, `Error::invalid("invalid reference")`) and `tracing::warn!(constraint = %d.constraint(), …)` the detail server-side.

### 6. Unbounded admin input on product creation (storage/tx amplification) — **Low**

`crates/catalog/src/model.rs:125` (`description`, no max), `:133` (`tags: Vec<String>`, no count/length cap), `:84` (`OptionInput.values`, no count cap), `:93`/`:158` (`barcode`, no length cap)

`ProductInput` validates counts for `options` (≤3) and `variants` (≤100) but not the contents of `tags`, `description`, per-option `values`, or `barcode`. `create_product` then issues **one INSERT per option value** (`repo.rs:88-95`) and per variant (`repo.rs:102-124`) inside a single tenant tx: an admin session (or a leaked staff-scoped request with a valid admin token) can post ~100k values per option or a multi-MB description, multiplying row count and tx duration (DB load affecting *other tenants* on the shared pool). Mitigated by auth (admin-only), hence Low.

**Fix**: add caps, e.g. `#[validate(length(min = 1, max = 64))]` per tag, `#[validate(length(max = 100_000))]` on `description`, `#[validate(length(max = 1000))]` on `values` and `barcode`.

### 7. `inventory_adjustments` has no foreign keys at all — orphan audit rows after catalog deletes — **Low**

`crates/db/migrations/20261209000003_inventory.sql:45-56`

Every other tenant table has composite tenant FKs (and `harden_tenancy.sql` claims the invariant "every FK between tenant tables carries shop_id"), but `inventory_adjustments.inventory_item_id` / `location_id` have **no FK**. Consequences for catalog flows: `delete_product`/`delete_variant` cascade-delete `inventory_items`/`inventory_levels` while the append-only ledger keeps orphan rows (the `crk_append_only` trigger forbids cleanup), and `inventory::history` (`crates/inventory/src/lib.rs:236-247`) joins through `inventory_items`, so the history of deleted variants silently vanishes from the admin audit view — the exact records you'd want after a destructive change. There is also no referential guarantee that a ledger row's `shop_id` matches the item's shop.

**Fix**: add composite FKs in a new migration, e.g.

```sql
ALTER TABLE inventory_adjustments
  ADD CONSTRAINT inventory_adjustments_item_fkey
  FOREIGN KEY (shop_id, inventory_item_id) REFERENCES inventory_items (shop_id, id),
  ADD CONSTRAINT inventory_adjustments_loc_fkey
  FOREIGN KEY (shop_id, location_id) REFERENCES locations (shop_id, id);
```

(then decide explicitly whether variant deletion should archive ledger rows or be blocked when history exists).

---

### Summary

| # | Location | Severity | Issue |
|---|----------|----------|-------|
| 1 | `catalog/src/repo.rs:247` | Medium | last-variant guard races → product with 0 variants |
| 2 | `catalog/src/repo.rs:169` | Medium | concurrent `add_variant` → duplicate combos/positions |
| 3 | `catalog/src/repo.rs:357` | Medium | collection keyset page dies when cursor leaves collection |
| 4 | `catalog/src/model.rs:106` | Low | negative `inventory_quantity` accepted (backorder/untracked) |
| 5 | `db/src/lib.rs:38` | Low | constraint names echoed to clients on 409/422 |
| 6 | `catalog/src/model.rs:125,133,84` | Low | unbounded tags/description/values → tx amplification |
| 7 | `migrations/…inventory.sql:45` | Low | ledger FK-less → orphaned audit rows on product delete |

No critical/high issues found: tenant isolation, SQL parameterization, storefront visibility filters, and money handling held up under review; the notable defects are concurrency races around variant lifecycle and pagination robustness.

_exit=0 elapsed=383s_

## crates/inventory

# Security review — `crates/inventory`

**Scope read:** `crates/inventory/{Cargo.toml, src/lib.rs, src/alloc.rs}` (the crate has no `tests/` dir), `crates/db/migrations/20261209000003_inventory.sql`, `20261209000001_tenancy.sql`, `20261221000000_harden_tenancy.sql`, `crates/db/src/lib.rs`, `crates/core/src/error.rs`, plus call-path confirmation in `crates/api/src/admin.rs`, `crates/api/src/bootstrap.rs`, `crates/order/src/lib.rs`, `crates/cart/src/lib.rs`, `crates/catalog/src/{repo.rs,model.rs}`.

## Findings

### 1. Low — Divergent row-lock order between checkout and cancel/fulfill → deadlock → 500 on checkout path
**`crates/inventory/src/lib.rs:384` vs `crates/inventory/src/lib.rs:410`**

`allocation()` locks an item's levels with `ORDER BY loc.is_default DESC, l.available DESC, l.location_id FOR UPDATE` (lib.rs:380–384), while `give_back()` (used by `release`/`fulfill`) adjusts locations one row at a time in `ORDER BY loc.is_default DESC NULLS LAST, a.location_id` order (lib.rs:404–410). The two orders are not the same:

- `available DESC` makes the lock order data-dependent: two concurrent checkouts of the same multi-location item can enumerate/lock the rows in opposite orders if a committed receipt/correction changed `available` between their two `SELECT`s.
- For two non-default locations `B`, `C`, checkout orders by `available` while `give_back` orders by random UUID `location_id`, so a cancel/fulfill running concurrently with a checkout on the same item is a classic ABBA lock request.

Failure scenario: customer checkout and a staff cancel/fulfill (or two checkouts) touch the same item's levels at two non-default locations in opposite orders. Postgres deadlock detection aborts one tx with `40P01`, which `map_err` (`crates/db/src/lib.rs:50–52`) maps to `Error::Internal` → HTTP 500 on a customer checkout, with no retry hint. No corruption (the tx rolls back), but it's a live availability flaw on the hot checkout path.

**Fix:** make the lock order deterministic and identical everywhere — drop `l.available DESC` from the locking query (lock in `ORDER BY loc.is_default DESC, l.location_id`, then compute `alloc::allocate` from the locked rows' values, or do a separate `FOR UPDATE` pass ordered only by `location_id`). Optionally map `40P01` to a retryable `Error::Conflict`.

### 2. Low — Unchecked `i32` subtraction in `set_available`
**`crates/inventory/src/lib.rs:246` (`available - cur`)**

`available` comes straight from staff input (`SetInventory.available: i32`, `crates/api/src/admin.rs:674`, no bounds) and `cur` can be negative (the `Correction` reason deliberately bypasses the `available + delta >= 0` guard in `adjust`, lib.rs:156). `available - cur` can overflow `i32`: in debug builds this panics (500 + aborted request); in release it wraps, and the wrapped delta then makes Postgres raise `22003` (int overflow), which surfaces as a confusing 422 "value rejected by database constraints" instead of a clear input error.

**Fix:** `let delta = available.checked_sub(cur).ok_or_else(|| Error::invalid("available out of range"))?;` (or compute in `i64` and range-check against `i32`).

### 3. Low — SQL constraint/table names leaked to clients on inventory write failures
**`crates/db/src/lib.rs:41–46` + `crates/core/src/error.rs:47–52`**

`map_err` maps `23505` → `Error::conflict(d.constraint())` and `23503` → `Error::invalid(format!("reference: {}", d.constraint()))`. Unlike `Internal`, `Conflict`/`Invalid` messages are rendered verbatim to clients (`error.rs:50–52`). These are reachable from inventory writes — e.g. `create_item` (lib.rs:113–124, `inventory_items_variant_id_key` / variant FK) and `ensure_level` (lib.rs:262–268, `inventory_levels_*_fkey`) — so a client can read back internal constraint/table names. `Error::Internal` is correctly redacted; these two codes are not.

**Fix:** return generic messages for `23505`/`23503` (e.g. `"conflict"` / `"invalid reference"`), logging `d.constraint()` server-side.

### 4. Low — `inventory_adjustments` has no FKs to `inventory_items` / `locations`
**`crates/db/migrations/20261209000003_inventory.sql:45–56`**

Every other tenant table got composite `(shop_id, …)` FKs in `20261221000000_harden_tenancy.sql`, but the ledger only FKs `shop_id → shops`. `inventory_item_id`/`location_id` are bare uuids: deleting a variant cascades away the item/level while ledger rows referencing it survive (orphan rows), and nothing in the schema enforces that ledger rows point at same-shop items/locations — isolation today rests entirely on the preceding `UPDATE … FROM` + RLS in `adjust` rather than on the schema.

**Fix:** add `FOREIGN KEY (shop_id, inventory_item_id) REFERENCES inventory_items (shop_id, id)` and `FOREIGN KEY (shop_id, location_id) REFERENCES locations (shop_id, id)` (the append-only trigger only blocks UPDATE/DELETE, so cascade semantics need care — `ON DELETE RESTRICT` or a nullable link is fine).

### 5. Low — No validation of `inventory_quantity` on the variant-creation path
**`crates/catalog/src/model.rs:106` → `crates/inventory/src/lib.rs:107–140`**

`VariantInput.inventory_quantity: i32` has no bounds/checks; `create_item` feeds it to `adjust` (lib.rs:135), whose guard rejects negatives with `Error::conflict("insufficient inventory")`. So creating a product/variant with `inventory_quantity: -5` fails with a misleading 409 about inventory, after the variant row was inserted (rolled back, but the error is opaque to the merchant API client).

**Fix:** validate `inventory_quantity >= 0` (and an upper sane bound) in the catalog input validation before calling `create_item`, returning `Error::invalid`.

## Verified clean (checked, no issue found)

- **SQL injection:** every statement is parameterized; the only `format!`/`AssertSqlSafe` usages (lib.rs:191–193) wrap compile-time constants (`LEVEL_SELECT`). No string interpolation of user input anywhere.
- **Tenant isolation / pool leakage:** `tenant_tx` (`crates/db/src/lib.rs:19–28`) uses `SET LOCAL ROLE crk_app` and `set_config('app.shop_id', $1, true)` — both transaction-local, so pooled connections are clean after commit/rollback. All inventory tables use `ENABLE + FORCE ROW LEVEL SECURITY` with a fail-closed `nullif(...,'')::uuid` policy; unset `app.shop_id` matches zero rows. Cross-shop writes are additionally blocked by composite `(shop_id, …)` FKs on `inventory_items`/`inventory_levels`.
- **SECURITY DEFINER:** no function in the inventory/tenancy migrations is `SECURITY DEFINER` (Postgres default is INVOKER), and none performs tenant data access; `crk_append_only` correctly blocks ledger UPDATE/DELETE.
- **Oversell:** the guard lives inside the `UPDATE … WHERE` of `adjust` (lib.rs:154–156), evaluated under the row locks taken by `allocation`'s `FOR UPDATE` in the same tx; `commit`/`give_back` process lines sorted by variant id (lib.rs:339–353), so concurrent checkouts serialize correctly and `available` cannot go negative for tracked, non-backorder items.
- **Order state machine:** `order::cancel`/`order::fulfill` (`crates/order/src/lib.rs:585–663`) take `FOR UPDATE` on the order row first and reject illegal transitions, so `release`/`fulfill` run at most once per order and the ledger-replay in `give_back` (`HAVING sum(committed_delta) > 0`, lib.rs:404–410) cannot double-return stock.
- **Error leakage:** `Error::Internal` is redacted to `"internal error"` in the HTTP layer (`crates/core/src/error.rs:46–50`); the only leak vector is finding 3 above.
- **Auth/tokens/password hashing:** not in this crate; sessions/API keys are stored as sha256 hashes looked up by hash (`20261209000001_tenancy.sql:78–98`) and are unreachable to `crk_app` after `REVOKE` in `20261221000000_harden_tenancy.sql` — no inventory-side exposure found.

_exit=0 elapsed=567s_

## crates/customer

# Security review: `crates/customer` (commercerack-customer)

**Scope reviewed:** `crates/customer/src/lib.rs` (the crate is a single module; it has no `tests/` or migrations of its own). To confirm call paths and tenant handling I read `crates/db/src/lib.rs`, `crates/db/migrations/2026120900000{1,4}_*.sql`, `20261214003000_customers_guest_split.sql`, `20261221000000_harden_tenancy.sql`, `20261221010000_customer_identities.sql`, `crates/auth/src/{password,token,extract,oidc,revoke}.rs`, `crates/core/src/{error,address,email}.rs`, and the call sites in `crates/api/src/{storefront,admin,lib}.rs` and `crates/order/src/lib.rs`.

## What checks out (no findings)

- **SQL injection:** every `format!`/`AssertSqlSafe` in the crate interpolates only the constant `COLS` (`lib.rs:55`); everything else is bind parameters. Clean.
- **Tenant isolation:** all customer functions run inside `commercerack_db::tenant_tx` (`SET LOCAL ROLE crk_app` + `set_config('app.shop_id', …, true)`), both transaction-local — no `app.shop_id`/role leakage across pooled connections; RLS is `FORCE`d and fails closed on unset `app.shop_id`. `customer_identities` and `customer_addresses` lookups are shop-scoped by RLS, and the composite FKs (`(shop_id, customer_id)`) prevent cross-shop row references even if a policy regressed.
- **Auth/token handling (customer path):** argon2id at OWASP baseline (m=19 MiB, t=2, p=1), fixed dummy hash for unknown emails (timing parity), oversized passwords rejected before hashing (`password.rs:34-36`); sessions are 256-bit random tokens stored as SHA-256 with `expires_at > now()` enforced in SQL (`token.rs:107`); `MaybeCustomer` binds the token's shop to the request's shop (`extract.rs:238-243`). OIDC verifies signature (asymmetric algs only), `iss`, `aud`, `exp`, `nbf`, and `sub` (`oidc.rs:verify_claims`).
- **Guest/registered split** (`20261214003000_customers_guest_split.sql`) plus the `register`/`ensure_guest` partial-index `ON CONFLICT` targets match the partial unique indexes exactly — no cross-adoption path found.
- **Money arithmetic, inventory concurrency, order state machine:** none of these live in this crate (verified by reading all of `lib.rs`); no findings possible here.

## Findings

### 1. Low — Postgres constraint/index names are echoed to unauthenticated clients
`crates/db/src/lib.rs:41-48` (`map_err`), surfacing through customer endpoints.

`Error::conflict(d.constraint()…)` / `Error::invalid("reference: {constraint}")` are serialized verbatim by `Error::IntoResponse` (only `Internal` is scrubbed, `crates/core/src/error.rs:47-49`). Scenario: two concurrent `POST /customers/me/addresses` both default → 23505 → client receives `"conflict: customer_addresses_one_default"`; an FK violation reveals `customer_addresses_customer_id_fkey`. This hands an attacker a schema/index-name map (useful for further probing) on endpoints reachable with just a customer session or, for `register`, no session at all.

**Fix:** in `map_err`, return fixed messages for 23505/23503 (`Error::conflict("conflict")`, `Error::invalid("invalid reference")`) and `tracing::warn!` the constraint name server-side, as is already done for `Internal`.

### 2. Low — `add_address` default-address logic is check-then-act without a lock
`crates/customer/src/lib.rs:301-320`

`has_any` (line 301), the demote `UPDATE` (line 311), and the insert (line 314) are not serialized against a concurrent `add_address` for the same customer. Two concurrent first-address or `make_default=true` inserts → both compute `is_default = true`; the partial unique index `customer_addresses_one_default` (`20261209000004_customers.sql:31`) makes this **fail closed** (second gets a 409 — which also leaks the index name, see #1), but the shopper gets a spurious error and a silently non-defaulted address on retry races.

**Fix:** serialize per customer at the top of `add_address`:
```sql
SELECT id FROM customers WHERE id = $1 FOR UPDATE
```
(or derive `is_default` inside the INSERT: `$4 OR NOT EXISTS (SELECT 1 FROM customer_addresses WHERE customer_id = $2)`), then demote + insert as today.

### 3. Low — deleting a default address leaves the customer with no default, and nothing re-promotes one
`crates/customer/src/lib.rs:308` and `341-350`

`add_address` only auto-defaults when the customer has **zero** addresses (`!has_any`). After `DELETE /customers/me/addresses/{id}` removes the default of, say, three addresses, no address is ever default again unless the shopper explicitly passes `is_default=true`. Downstream checkout code that assumes a default address exists will treat it as missing.

**Fix:** in `delete_address`, when the deleted row was default and other rows remain, promote the oldest remaining one in the same tx:
```sql
UPDATE customer_addresses SET is_default = true
WHERE customer_id = $1 AND id = (SELECT id FROM customer_addresses
  WHERE customer_id = $1 ORDER BY id LIMIT 1 FOR UPDATE /* skip locked semantics via CTE */)
```

### 4. Low — unbounded, unvalidated profile fields
`crates/customer/src/lib.rs:40-45` (`ProfilePatch` has no `#[validate]` attributes at all) and `lib.rs:209-213` (`update` never calls `.validate()`; `storefront.rs:281-291` doesn't either). Also `Address` (`crates/core/src/address.rs`) bounds only `line1`, `city`, `country`; `first_name`, `last_name`, `company`, `line2`, `region`, `postal_code`, `phone` are unbounded.

A customer can store multi-megabyte strings (bounded only by axum's default 2 MB JSON limit — no `DefaultBodyLimit` is set on the storefront router; only `admin_media.rs:34` sets one) into `text` columns with no length cap, which then flow into order snapshots and any HTML/notification rendering downstream.

**Fix:** add `#[validate(length(min = 1, max = 128))]`-style bounds to the free-text fields and call `p.validate()` in `update` (mirroring `register`/`add_address`); optionally cap names/phone at the DB with `CHECK (length(...) <= n)`.

### 5. Low — guest/SSO paths persist unvalidated emails
`crates/customer/src/lib.rs:104-112` (`ensure_guest` performs no email validation or length cap) and `lib.rs:152-158` (`sign_in_oidc` passes the IdP email through after only `.trim()`/non-empty filtering, `oidc.rs:verify`).

`Register` validates email (`#[validate(email)]`, `lib.rs:29-30`) and the cart path validates via `CartPatch` (`crates/cart/src/lib.rs:118`), but the OIDC path trusts whatever the IdP (or a misconfigured userinfo response) returns: an arbitrarily long or malformed string becomes a `citext` customer email and, via `ensure_guest`, a customer row + identity link. The IdP email is also never format-checked before it is used as the account key that later "adopts" guest orders.

**Fix:** in `sign_in_oidc` (or `ensure_guest`), run the same check as `Register`:
```rust
#[derive(validator::Validate)] struct E { #[validate(email(length(max = 254)))] email: String }
```
and reject with `Error::invalid` before inserting.

### 6. Low — address `country` is upper-cased but never validated against ISO 3166-1
`crates/customer/src/lib.rs:318` (`upper($13)`) vs `crates/core/src/address.rs:normalize_country`.

`Address`'s validator only enforces `length(equal = 2)` (`address.rs:26-27`), so `"ZZ"`, `"00"`, `"1A"` are accepted and stored by `add_address`, while the codebase already ships `normalize_country` (trim + upper + existence check) that this path bypasses. Downstream shipping-rate quoting keyed on real country codes will then fail or silently misquote.

**Fix:** `let country = normalize_country(&a.country).map_err(|e| e)?;` and bind `country` instead of `upper($13)` (it already returns the upper-cased, validated value).

### 7. Low (documented trade-off, flagging for completeness) — `register` is an email-existence oracle
`crates/customer/src/lib.rs:64-77`: a 409 `"email already registered"` for already-registered emails lets an unauthenticated caller enumerate registered addresses, one request per guess. The doc comment shows this was a deliberate decision, and `limits.login(&ip, …)` (`storefront.rs:154`) throttles per-IP — but distributed attackers can rotate IPs, and each guess still burns one argon2 hash server-side (`lib.rs:66`, before the conflict check).

**Fix (if you want to close it):** always `DO NOTHING` + attempt a session-activation email instead of returning a distinct 409; at minimum move the `ON CONFLICT` check before `hash_async` so rejected registrations are cheap, and broaden rate limiting to a per-shop bucket.

---

**Summary:** no critical or high findings in this crate. The tenant model (forced RLS + `SET LOCAL ROLE` + transaction-local `set_config`) is correctly implemented, the OIDC/password auth stack is solid, and the guest/registered split closes the account-adoption hole cleanly. The issues above are information leaks, race-condition UX failures (all fail closed at the DB layer), and input-validation gaps.

_exit=0 elapsed=345s_

## crates/cart

# Security review — `crates/cart` (commercerack-cart)

**Scope read:** `crates/cart/{Cargo.toml, src/lib.rs, src/pricing.rs, tests/pricing_props.rs}` (the crate has no migrations of its own; cart tables live in `crates/db/migrations/20261209000005_cart_orders.sql`, `20261214002300_discounts_gift_cards.sql`, `20261214003000`/`20261220000100` add columns). Call paths confirmed in `crates/order/src/lib.rs` (checkout), `crates/giftcard/src/{lib.rs,repo.rs}`, `crates/inventory/src/lib.rs`, `crates/discount/src/{lib.rs,repo.rs}`, `crates/tax/src/repo.rs`, `crates/customer/src/lib.rs`, `crates/api/src/storefront.rs`, `crates/api/src/extract.rs`, `crates/db/src/lib.rs`, and the tenancy/catalog/customers migrations.

## Verified sound (no findings)

- **SQL injection:** every cart query is parameterized; the only dynamic SQL is `format!` over compile-time constant column lists (`giftcard::repo::for_cart`, `order::ORDER_COLS`) wrapped in `AssertSqlSafe`.
- **Tenant isolation / pooling:** all cart access goes through `commercerack_db::tenant_tx` (`crates/db/src/lib.rs:20-30`) which uses `SET LOCAL ROLE crk_app` + `set_config('app.shop_id', $1, true)` — both transaction-local, so nothing leaks across pooled connections; policies are `FORCE`d and fail closed on unset `app.shop_id` (`20261209000001_tenancy.sql:32-40`). `carts`, `cart_lines`, `cart_gift_cards` are all RLS'd, and composite `(shop_id, …)` FKs (`harden_tenancy`) make cross-shop row references impossible. `row()`'s customer-binding check (`crates/cart/src/lib.rs:179-184`) plus RLS correctly hides other customers' carts; guest carts are v4-UUID capabilities by design.
- **SECURITY DEFINER:** none in the migration set.
- **Money arithmetic:** `pricing.rs` uses `checked_add`/`checked_mul` with currency checks and range guards on discount/tender; `build` uses `checked_mul` for line totals (`lib.rs:241`); DB `CHECK`s keep prices/quantities non-negative (`catalog.sql:52`, `cart_orders.sql:20`).
- **Inventory concurrency:** cart qty is capped 1..=1000 at the API and by `cart_lines` CHECK; checkout draws stock via `inventory::commit` with `FOR UPDATE OF l` level locks, a deterministic variant-id lock order, and an `available + delta >= 0` guard (`inventory/src/lib.rs` `adjust`). No oversell path found.
- **Gift-card tender:** preview amounts are recomputed under `giftcard::repo::redeem`'s row lock with `min(want, balance)`; a concurrently drained card yields a smaller `taken` (rest stays `amount_due`) or a 409 rollback — no overspend.
- **Cart state machine:** mutating endpoints lock via `open_row` (`FOR UPDATE` + `status = 'open'`); checkout is idempotent per cart (`orders.cart_id` unique + locked read).

## Findings

### 1. Once-per-customer discount limits are keyed on a client-controlled cart email — **medium**

**Where:** `crates/cart/src/lib.rs:354-356` (`applied_discount` checks `discount::repo::used_by(tx, d.id, e)` with `e = r.email`, passed at `lib.rs:261`); `crates/cart/src/lib.rs:514-527` (`update` lets the shopper overwrite `carts.email` with any valid email via `CartPatch.email`, `lib.rs:117-119`); `crates/order/src/lib.rs:128-131,166-172` (checkout records the `once_key` redemption with that same cart email).

**Failure scenario:** A code with `once_per_customer = true` is only enforced against `carts.email`, which the shopper freely edits. Shopper redeems `WELCOME10` with `alice@x.com` → `PATCH /carts/{id} {"email": "bob@x.com"}` (or creates a second guest cart) → the code applies again, unlimited times up to the global `usage_limit`. For signed-in customers it also means the order email (receipts, `ensure_guest`-free binding) can differ from the authenticated account's email, so the redemption identity is not tied to the authenticated principal at all.

**Minimal fix:** For the eligibility check and redemption, resolve the identity from the DB instead of the cart row: when `r.customer_id.is_some()`, use `SELECT email FROM customers WHERE id = $1` (the query already exists at `lib.rs:146-152`) — or better, key `discount_redemptions.once_key` on `customer_id` when present. Ignore `carts.email` for `once_per_customer` decisions.

### 2. Guest checkout with a registered email → 23505 leaks constraint name and becomes a registration-enumeration oracle — **medium** (customer crate, on the cart/checkout path)

**Where:** `crates/customer/src/lib.rs:104-115` (`ensure_guest` uses `ON CONFLICT (shop_id, email) WHERE password_hash IS NULL DO UPDATE …`, but `customers` also carries a **full** `UNIQUE (shop_id, email)` — `crates/db/migrations/20261209000004_customers.sql:13`); `crates/db/src/lib.rs:34` (`map_err` turns 23505 into `Error::conflict(d.constraint()…)`); reached from anonymous `POST /carts/{id}/checkout` via `crates/order/src/lib.rs:139`.

**Failure scenario:** The partial-index conflict target does not cover the full unique index, so inserting an email that belongs to a *registered* customer (`password_hash IS NOT NULL`) raises 23505 on `customers_shop_id_email_key`, which `map_err` echoes to the client. An unauthenticated attacker can therefore (a) confirm whether any email is registered (409 `"conflict: customers_shop_id_email_key"` vs 201) — a user-enumeration oracle on the public storefront — and (b) learn internal schema/constraint names. The same collision breaks OIDC sign-in when the IdP email matches a local guest-less account (`crates/customer/src/lib.rs:151`).

**Minimal fix:** In `ensure_guest`, catch `23505` on `customers` explicitly (as `discount::repo::redeem` already does for its own table) and return a generic `Error::conflict("email already registered; sign in or use another email")` without the constraint name. (If the enumeration oracle itself must go, pre-check existence and return the same generic error shape for both registered and other failures.)

### 3. Cart shipping address accepts arbitrary 2-char "country" codes — **low**

**Where:** `crates/cart/src/lib.rs:117-127` (`CartPatch.shipping_address` validated with `#[validate(nested)]` only; `Address` enforces just `length(equal = 2)` — `crates/core/src/address.rs:26-27`); `update` stores the raw JSON (`lib.rs:519-527`). `normalize_country` (`core/src/address.rs:34-41`, trim + upper + ISO-3166 existence check) is applied only in tax/shipping *rate configuration* (`tax/src/repo.rs:33`, `shipping/src/repo.rs:33`), never on the cart path.

**Failure scenario:** A shopper sets `country: "1A"` (or `"ZZ"`). It passes validation and is stored in `carts.shipping_address`; tax lookup (`tax/src/repo.rs:82` `upper($1)`) matches no real rate so tax silently computes 0, and shipping zone matching dead-ends at checkout with a confusing 422 — or, in a shop with no zone/rate coverage, a bogus destination just skips tax. The order snapshot (`order/src/lib.rs:387` `upper($11)`) then persists garbage destination data.

**Minimal fix:** In `cart::update`, when `p.shipping_address` is `Some`, run `normalize_country(&a.country)?` (and `normalize_region`) and store the normalized address, instead of binding the client JSON verbatim.

### 4. `mark_completed` is an unguarded public state transition — **low**

**Where:** `crates/cart/src/lib.rs:620-626`: `UPDATE carts SET status = 'completed' WHERE id = $1` — no `status = 'open'` guard, no caller check inside the function.

**Failure scenario:** Safe today only because the sole caller (`order/src/lib.rs:178`) holds the `FOR UPDATE` cart lock taken by `get_for_checkout` after verifying `status = 'open'`. Any future caller (e.g. a retry job, admin action) can flip a cart to `completed` unconditionally; the checkout idempotency path then hits `"cart closed without order"` 409 (`order/src/lib.rs:113-121`) and the shopper's cart is permanently unusable.

**Minimal fix:** `UPDATE carts SET status = 'completed' WHERE id = $1 AND status = 'open'`, check `rows_affected()` and return `Error::conflict` on 0.

### 5. `add_line` silently truncates quantity at `MAX_QTY` — **low**

**Where:** `crates/cart/src/lib.rs:433-438`: `ON CONFLICT … DO UPDATE SET quantity = least(cart_lines.quantity + EXCLUDED.quantity, $5)`.

**Failure scenario:** A request with a valid per-request quantity (1..=1000, `lib.rs:105-113`) whose aggregate would exceed 1000 succeeds with HTTP 200 but stores a smaller quantity than asked; clients that reconcile against their own counter see drift, and a client that assumes "quantity was set" overpays/underpays nothing but gets an unexplained cart. `set_quantity`, by contrast, sets absolutely. The inconsistency is a validation-correctness gap, not just UX.

**Minimal fix:** Reject instead of truncating: replace the upsert with `… DO UPDATE SET quantity = cart_lines.quantity + EXCLUDED.quantity` plus a CHECK, or compute current+new and return `Error::invalid("cart line quantity exceeds 1000")` when it would exceed `MAX_QTY`.

## Notes on things I checked and deliberately did not report

- `set_config`/role leakage, RLS policy regressions, `SECURITY DEFINER`: none found (see "Verified sound").
- Timing-safe compare: `may_pay` (`order/src/lib.rs`) uses `==` on UUIDs; not a practical remote timing oracle. Session tokens are 256-bit random, stored only as sha256, validated with `kind` + `expires_at > now()` in SQL (`auth/src/token.rs:117-120`) — fine for the cart gate.
- `discount::amount` percentage math uses `i128` and floors (merchant-safe direction); gift-card allocation can never exceed tender; checkout `taken ≤ total` by construction.
- `Error::Internal` is masked to `"internal error"` at the HTTP boundary (`core/src/error.rs:46-49`); the only detail leak on the cart path is finding 2's constraint name.

_exit=0 elapsed=520s_

## crates/order

# Security review — `crates/order`

Scope read: `crates/order/Cargo.toml`, `src/lib.rs`, `src/state.rs`, `tests/financial_props.rs`, `tests/fixtures/financial_transitions.json` (the crate has no migrations of its own; its tables live in `crates/db/migrations/20261209000005_cart_orders.sql`, `20261214003200_order_number_placeholder.sql`, etc.). Call paths confirmed in `crates/db`, `crates/cart`, `crates/inventory`, `crates/giftcard`, `crates/discount`, `crates/events`, `crates/auth`, `crates/api`, `crates/payments`, `crates/jobs`.

## What checked out clean (no issue found)

- **SQL injection**: every statement is bound-parameterized; the only `format!` interpolation is static column lists wrapped in `sqlx::AssertSqlSafe` (`lib.rs:100-101`, `lib.rs:428-433`, `lib.rs:440-446`). `OrderQuery.status`/`financial_status` are bound values, and `limit` is clamped to 1..250 (`lib.rs:450`).
- **RLS tenant isolation**: all order tables have `FORCE ROW LEVEL SECURITY` with `shop_id = nullif(current_setting('app.shop_id',''), '')::uuid` (`20261209000001_tenancy.sql:31-40`), and `tenant_tx` uses `SET LOCAL ROLE crk_app` + `set_config(..., is_local = true)` (`crates/db/src/lib.rs:22-31`) — both are transaction-scoped, so nothing leaks across pooled connections; unset tenant fails closed (tested in `crates/db/tests/rls.rs`). Every `order::` entry point I traced is called inside `tenant_tx` (storefront routes, admin routes, `payments::ledger::apply_event`, `jobs::expire_pending`). Cross-tenant writes are blocked by composite-FK guards (`20261221000000_harden_tenancy.sql`) and RLS `WITH CHECK`.
- **SECURITY DEFINER**: none anywhere in the migrations.
- **Money arithmetic**: `state::apply` uses `checked_add` for captures and rejects `paid > total` / `refunded > paid`; `saturating_add` on refunds cannot wrap past the guard (`state.rs:88-140`), and the proptest suite covers overflow edges. `amount_due`'s `total - paid` cannot overflow i64 and is filtered `> 0` (`lib.rs:719-733`). DB CHECK constraints back the invariants.
- **Inventory concurrency**: `checkout` locks the cart row `FOR UPDATE` (`cart/src/lib.rs:167-173`), commits stock via row-locked `UPDATE ... RETURNING` in variant-id order (`inventory/src/lib.rs:246-266`), takes the per-shop order number as the *last* lock via a negative placeholder + `shops.order_seq` bump (`lib.rs:145-152, 186-200`), so `UNIQUE (shop_id, number)` holds under concurrency. Cancel/fulfill are serialized by `FOR UPDATE` on the order row (`lib.rs:549-556`) and gated on `status`/`fulfillment_status`.
- **Order state machine**: transitions, idempotency (cart lock + `cart_id UNIQUE`), zero-total settle, gift-card tender debit/refund, and discount redemption release are consistent; rejected events are timeline-annotated without mutating state.
- **Auth/token handling** (adjacent to the payer path): opaque 256-bit tokens stored as sha256, compared by PK lookup (no string compare), expiry enforced in SQL (`auth/src/token.rs:110-118`); argon2id m=19 MiB/t=2/p=1 with a dummy-hash timing path (`auth/src/password.rs`).
- **Error leakage**: `Error::Internal` is sanitized to `"internal error"` at the HTTP boundary (`core/src/error.rs:36-45`).

## Issues

### 1. Internal operator annotations are served to customers — **Medium**
`crates/order/src/lib.rs:485` (`hydrate`) loads **every** `order_events` row into `Order.events`, and `Order` is serialized as-is to storefront callers: `GET /customers/me/orders` (`crates/api/src/storefront.rs:345`) and `GET /carts/{id}/order` (`crates/api/src/storefront.rs:~536-547`). The payments crate writes operator-only annotations into the same timeline via `order::annotate` (`lib.rs:397`, doc: "for operators"): `payment_anomaly` with dispute-excess amounts (`crates/payments/src/ledger.rs:375-382`), `refund_required` (`ledger.rs:475-481`), `auto_refund`/`auto_refund_settled` (`ledger.rs:329-335`, `crates/payments/src/sweep.rs:233-239`).
**Scenario**: a customer whose order has a chargeback/dispute sees internal entries (`kind: "payment_anomaly"`, Stripe `pi_…` references, excess amounts, "refund_required" flags) in their order timeline — leaking the shop's dispute posture and payment infrastructure identifiers to an unprivileged party.
**Fix**: mark internal events and filter them from customer-facing projections — e.g. add a `visibility` column (or an internal-kind allowlist) to `order_events`, keep the unfiltered query for `get` on admin routes, and filter in `hydrate` (or add `Order::public_view()`) for `list`/storefront responses.

### 2. `record_payment` ignores the order lifecycle `status` — **Medium**
`crates/order/src/lib.rs:736-741`: `let (_, _, fin) = lock(tx, id).await?;` — the `status` column (`open|closed|cancelled`) is read and discarded; only `financial_status` gates transitions.
**Scenario**: an admin (or `jobs::expire_pending`) cancels an order that was partially card-paid: `cancel` credits gift cards and tries `Voided`, which the state machine rejects from `partially_paid`/`partially_refunded` (`state.rs:104-110`), so the order stays `cancelled` + financially payable. A late or second capture from the provider then hits `record_payment` with financial state `partially_paid` → `Applied` → the **cancelled** order flips to `paid`, fires `OrderPaid` (customer gets a paid receipt for a cancelled order), and because the outcome is `Applied`, `pass_to_order` skips `flag_refund` (`crates/payments/src/ledger.rs:216-222`) — the money is neither refunded nor flagged. The doc comment on `cancel` ("a capture that still arrives is flagged by the webhook and refunded") only holds when the financial state rejects the capture (e.g. `voided`).
**Fix**: in `record_payment`, keep the `status` from `lock()` and, when it is `cancelled` (or `closed`), map `Captured`/`Authorized` to `Outcome::Rejected` and write a `payment_anomaly` annotation (forcing the payments-side refund flag) instead of applying the transition.

### 3. DB constraint names echoed to clients — **Low**
`crates/db/src/lib.rs:39-42`: `map_err` puts `d.constraint()` into the client-visible message for 23505 (409) and 23503 (422) — e.g. `orders_cart_id_key`, `discount_redemptions_address_key`, `order_addresses_pkey`. The file explicitly flags `d.message` but not the constraint name; both are schema internals. Every `order` endpoint reaches this through `.db()?`.
**Scenario**: a 409 body from checkout/checkout-replay reveals exact constraint/index names, aiding schema fingerprinting.
**Fix**: return a fixed message per code (`"conflict: duplicate value"`, `"invalid: reference"`) or map known constraint names to friendly strings explicitly.

### 4. `preflight` misses deleted products/variants, allowing unfulfillable checkouts — **Low**
`crates/order/src/lib.rs:280-288`: the availability check is an inner `JOIN` (`cart_lines → variants → products`), so a line whose product or variant was deleted simply drops out of the count and passes preflight. `inventory::commit` then skips lines with no inventory item (`crates/inventory/src/lib.rs:229-244`, `Err(NotFound) => skip`), so the order is placed with a line that has no stock commitment, `variant_id` nulled by the `ON DELETE SET NULL` FK (`20261221000000_harden_tenancy.sql`), and can never be fulfilled or cleanly restocked on cancel (`give_back` finds no ledger rows).
**Scenario**: shopper adds a variant; merchant deletes the product; shopper checks out — order charges the customer for a line that silently bypasses stock control and fulfillment.
**Fix**: count lines that are *not* backed by an active product, e.g. `SELECT count(*) FROM cart_lines l LEFT JOIN variants v ON v.id = l.variant_id LEFT JOIN products p ON p.id = v.product_id WHERE l.cart_id = $1 AND (p.id IS NULL OR p.status <> 'active')`.

### 5. Unbounded `cancel.reason` / `fulfill.tracking` written to the timeline — **Low**
`crates/order/src/lib.rs:585` (`cancel`, `reason` embedded at `:640-644`) and `:614` (`fulfill`, `tracking` at `:630-633`): both are arbitrary-length strings from staff/API-key callers stored verbatim in `order_events.data` (jsonb) with no length cap — unlike every other operator input path (`giftcard` caps `note` at 500 chars, `discount` validates lengths). Since `hydrate` returns the full timeline (and issue 1 shows it reaches customers), a compromised/buggy staff client can inflate a customer-visible timeline without bound.
**Fix**: validate lengths (e.g. `reason`/`tracking` ≤ 500 chars, truncating or `Error::invalid`) before writing the event.

## Notes (checked, judged not reportable)

- `amount_due` (`lib.rs:719`) reads without `FOR UPDATE` and `create_intent` drops the tx before the Stripe call (`crates/payments/src/http.rs:164-176`); the race is mitigated by the Stripe idempotency key (`crk-{order}-{amount}-{currency}`) and webhook-side reconciliation — no concrete double-charge path found.
- `may_pay`'s `==` comparisons on the guest cart capability are UUID equality, not a secret-compare timing concern; the capability is a v4 UUID.
- Sequential per-shop order numbers are standard e-commerce enumeration exposure, not an auth bypass.

_exit=0 elapsed=471s_

## crates/discount

# Security review: `crates/discount`

Scope reviewed: `crates/discount/{Cargo.toml, src/lib.rs, src/repo.rs, tests/*}`, the discount migrations (`crates/db/migrations/20261214002300_discounts_gift_cards.sql`, `20261215000100_discount_products.sql`, `20261220000100_discount_once_per_address.sql`, `20261221060000_data_migrations.sql`), the tenancy machinery (`crates/db/migrations/20261209000001_tenancy.sql`, `crates/db/src/lib.rs`), and the discount call paths in `crates/cart/src/lib.rs`, `crates/order/src/lib.rs`, `crates/api/src/admin_promo.rs`, `crates/api/src/extract.rs`, `crates/server/src/main.rs`.

## Findings

### 1. Once-per-customer limit is keyed on the shopper-supplied cart email — trivially bypassable
**Severity: Medium**
**Where:** `crates/discount/src/repo.rs:341` (`once.then(|| crate::email_key(email))`), `crates/cart/src/lib.rs:514–523` (shopper PATCH sets `carts.email` unverified), `crates/cart/src/lib.rs:355–356` (pre-check uses the same email), `crates/order/src/lib.rs:166–174` (checkout passes `c.email` into `redeem`).

**Failure scenario:** `once_per_customer` is enforced by `UNIQUE (discount_id, once_key)` where `once_key = email_key(cart email)`. The cart email is attacker-controlled for guest carts (`PATCH /carts/{id}` sets it with no verification, and `order::checkout` only requires *an* email). A shopper who redeemed a giveaway code with `a@x.com` creates a fresh cart, sets `email: b@x.com`, and redeems again — repeating indefinitely. The only remaining cap is `usage_limit`, so an unlimited giveaway code (the documented "one unit free" pattern) can be drained by a single actor. The `once_per_address` limit is the only real containment, and it fails open when `address_key` normalizes to distinct keys (different streets) or returns `None` → refused, which is handled; but a *different* address each time defeats it too.

**Minimal fix:** key on authenticated identity when present. `orders`/`carts` already carry `customer_id` (`crates/db/migrations/20261209000005_cart_orders.sql:29–58`); add `customer_id uuid` to `discount_redemptions`, bind it in `redeem` from the order, and add `UNIQUE (discount_id, customer_id) WHERE customer_id IS NOT NULL` (store `once_key` only for true guests). Alternatively, require a verified email (OIDC-linked customer, `customer_identities`) before a once-per-customer code may be applied at `crates/cart/src/lib.rs:355`.

---

### 2. `redeem` rejection path can return 404 or a wrong reason to the shopper
**Severity: Low**
**Where:** `crates/discount/src/repo.rs:322–327`.

**Failure scenario:** When the conditional `UPDATE` matches no row, the code re-reads the row (`get`) and re-derives the reason with `crate::amount(&d.rule(), i64::MAX, Utc::now())`. Two concrete failures:
- An admin deletes/deactivates the code concurrently (or it never existed for this tenant): `get` returns `Error::NotFound`, so checkout answers **404 "not found"** instead of the documented 409 shopper-facing conflict — inconsistent state-machine behavior for a race the function is explicitly designed to serialize.
- Clock skew between the app (`Utc::now()`) and Postgres (`now()`, the transaction timestamp) at an `ends_at` boundary: the SQL gate rejects, but `amount()` still returns `Ok`, so `.err()` is `None` and the shopper is told **"usage limit reached"** when the real reason is expiry.

**Minimal fix:** don't re-derive from a second read. In the `None` branch, do one `SELECT ... WHERE id = $1` of the gate columns and compute the reason from that same snapshot (including a `code not found` → `Error::conflict("discount code is not available")` case instead of `NotFound`), or simply return a generic `Error::conflict("discount code is no longer available")`.

---

### 3. Postgres constraint/index names leak to API clients on unique/FK violations
**Severity: Low**
**Where:** `crates/db/src/lib.rs:39` and `:41` (`Error::conflict(d.constraint()…)`, `Error::invalid(format!("reference: {}", …))`), reached from discount admin CRUD via `.db()?` at `crates/discount/src/repo.rs:224` (`create`) and `:250` (`update`).

**Failure scenario:** An admin POSTs a code that collides with `UNIQUE (shop_id, code)`; the 409 body is `"conflict: discount_codes_shop_id_code_key"` — the real index name. FK errors expose constraint names the same way. This is internal schema disclosure to clients (and staff are not necessarily trusted with DDL names). Note the contrast: `redeem` handles its 23505 correctly (`crates/discount/src/repo.rs:348–355` maps to shopper-safe reasons), and `crates/core/src/error.rs:46–52` sanitizes `Internal` — this path is the one gap.

**Minimal fix:** in `create`/`update`, catch `23505` on the code-unique constraint and return `Error::conflict("code already exists")` (and 23503 → `Error::invalid("unknown product")`-style domain messages), instead of letting `map_err` stringify the constraint.

---

### 4. `DiscountInput.code` is not validated against the DB charset
**Severity: Low**
**Where:** `crates/discount/src/repo.rs:56–58` (only `length(min = 1, max = 64)`), vs. the DB CHECK `code ~ '^[A-Za-z0-9_-]{1,64}$'` at `crates/db/migrations/20261214002300_discounts_gift_cards.sql:6`.

**Failure scenario:** A code containing spaces, dots, or non-ASCII (e.g. `"SUMMER 20%"`, `"café"`) passes application validation and `normalize()` (ASCII-uppercase only), then fails the DB CHECK, surfacing as the generic 422 `"value rejected by database constraints"`. Not an injection or isolation hole (the DB regex is the real backstop and all queries are bound parameters), but the validation contract is split and the error is unactionable for the admin UI.

**Minimal fix:** add the charset check where the length check is, e.g. `#[validate(regex(code, "^[A-Za-z0-9_-]{1,64}$"))]` on `crates/discount/src/repo.rs:57` (or an explicit match in `check()` at `:130`).

---

## Verified clean (no issue found)

- **SQL injection:** every query is a bound parameter; the only interpolated SQL (`COLS`, `crates/discount/src/repo.rs:104`) is a compile-time `const` wrapped in `AssertSqlSafe`. `find`/`used_by` bind via `$n::citext`, no string concat of user input anywhere in the crate.
- **RLS / pooled-connection tenant isolation:** `crk_enable_tenant_rls` (`crates/db/migrations/20261209000001_tenancy.sql:32–40`) uses `ENABLE + FORCE ROW LEVEL SECURITY` with `shop_id = nullif(current_setting('app.shop_id', true), '')::uuid` — unset `app.shop_id` yields NULL and matches zero rows (fail closed). `tenant_tx` (`crates/db/src/lib.rs:20–29`) uses `SET LOCAL ROLE crk_app` and `set_config(..., true)`, both transaction-local, so neither the role nor `app.shop_id` leaks across pooled connections. All discount repo entry points are reached through `tenant_tx` (admin via `crates/api/src/extract.rs:24–27`, storefront via `storefront.rs`, backfill via `repo.rs:405`). No `SECURITY DEFINER` functions exist in the discount path; `crk_enable_tenant_rls`/`crk_touch_updated_at` are invoker-rights. Cross-tenant writes are additionally blocked by composite FKs (`FOREIGN KEY (shop_id, discount_id) REFERENCES discount_codes (shop_id, id)`, migration `20261214002300:37`).
- **Usage-limit oversell:** `redeem`'s conditional `UPDATE … WHERE usage_count < usage_limit` row-locks the code row (EPQ re-evaluation after lock wait), and once-per-customer/address are backed by unique indexes (`20261214002300:36`, `20261220000100:7`); a collision rolls back the whole checkout tx, so `usage_count` is never incremented by a failed checkout. `release_order` (`repo.rs:362–380`) is idempotent and guarded by `usage_count > 0`.
- **Money arithmetic:** `amount` (`crates/discount/src/lib.rs:129–152`) does the percentage multiply in `i128` (no overflow even at `i64::MAX` subtotal), floors, and clamps the result into `[0, subtotal]`; `eligible_subtotal` saturates; DB enforces `amount_minor >= 0` and `total = subtotal + shipping + tax − discount` (`20261209000005_cart_orders.sql:40,55`). Checkout re-prices in the same tx as `redeem` (`order/src/lib.rs:105` → `cart::get_for_checkout` → `applied_discount`), so the recorded amount and the atomic gate agree.
- **Backfill (`backfill_once_keys`, `repo.rs:388–441`):** runs per shop under `tenant_tx`, advisory-locked, idempotent, marker-gated via `data_migrations`; its direct-pool queries touch only non-RLS tables (`shops`, `data_migrations`). Collision-skipped rows remain covered by the existing canonical row.
- **Auth/token handling, password hashing:** not present in this crate — sessions/API keys are opaque sha256-hashed bearer tokens in `commercerack-auth`/tenancy schema and are outside the discount call path; nothing in `crates/discount` compares signatures or hashes.
- **Error leakage otherwise:** `Error::Internal` is replaced by `"internal error"` at the HTTP boundary (`crates/core/src/error.rs:46–52`); `redeem` maps 23505 to fixed shopper-safe strings (`repo.rs:348–355`).

_exit=0 elapsed=310s_

## crates/giftcard

# Security review — `crates/giftcard`

Scope read in full: `crates/giftcard/{Cargo.toml, src/lib.rs, src/repo.rs, tests/props.rs}`, migration `crates/db/migrations/20261214002300_discounts_gift_cards.sql`, plus call-path confirmation in `crates/cart/src/lib.rs`, `crates/order/src/lib.rs`, `crates/api/src/admin_promo.rs`, `crates/api/src/extract.rs`, `crates/db/src/lib.rs`, `crates/db/migrations/20261209000001_tenancy.sql`, `crates/core/{error.rs, money.rs, id.rs}`.

## Verified clean (checked, no finding)

- **SQL injection**: every `format!`/`AssertSqlSafe` interpolates only compile-time constants (`COLS`, the literal `" FOR UPDATE"` in `repo.rs:143-146`); all user data is bind-parameterized.
- **RLS tenant isolation**: all four tables are `FORCE ROW LEVEL SECURITY` with `shop_id = nullif(current_setting('app.shop_id', true), '')::uuid` (`20261209000001_tenancy.sql:32-41`); unset `app.shop_id` → no rows (fail closed). Every gift-card entry point runs inside `tenant_tx` (`crates/db/src/lib.rs:20-30`) which does `SET LOCAL ROLE crk_app` + `set_config(..., true)` — **transaction-local**, so no `app.shop_id` leakage across pooled connections. No `SECURITY DEFINER` functions exist anywhere in the migrations.
- **Oversell**: `redeem` (`repo.rs:271-286`) takes `FOR UPDATE` on the card row, re-checks `usable()` under the lock, and takes `min(want, balance)`; `CHECK (balance_minor >= 0)` backstops. Concurrent checkouts cannot overdraw.
- **Money**: `adjust` uses `checked_add` + negative rejection (`repo.rs:238-244`); `allocate` is proptest-covered (`tests/props.rs`); overflow on `balance_minor + amount` hits PG 22003, mapped to a generic invalid.
- **Code secrecy**: codes are ~78 bits (16 × log2 30) from ChaCha `ThreadRng`, shown once, stored as sha256; lookup is a hash-equality index probe — no timing oracle, no `==` compare to make constant-time. `last4` is the only code fragment ever persisted/exposed.
- **State machine**: `order::cancel` locks the order `FOR UPDATE` before `refund_order` (`crates/order/src/lib.rs:550-556, 586`); checkout is idempotent per cart (`crates/order/src/lib.rs:106-124`); currency mismatch is rejected at attach (`crates/cart/src/lib.rs:601-603`) and at snapshot (`crates/cart/src/lib.rs:390`).
- **Error leakage**: `Error::Internal` messages are masked to `"internal error"` at the HTTP boundary (`crates/core/src/error.rs:44-50`). (One exception — finding 5 below.)
- Auth/token handling (sessions, api_keys, password hashing) lives outside this crate and is not on the gift-card call path; not reviewed here.

## Findings

### 1. Deadlock → 500 on concurrent checkouts sharing gift cards (lock-order inversion)
**Severity: medium**
**Where:** `crates/order/src/lib.rs:234-236` (debit loop), `crates/giftcard/src/repo.rs:326-340` (`for_cart` order), `crates/db/migrations/20261214002300_discounts_gift_cards.sql:82-91` (`cart_gift_cards` allows a card on many carts), `crates/db/src/lib.rs:47` (deadlock mapping).

`debit_gift_cards` redeems cards in cart-attachment order (`ORDER BY cg.created_at`). Nothing prevents the same card from being attached to two carts (`PRIMARY KEY (cart_id, gift_card_id)` only dedupes per cart). Two shoppers who both attach cards {X, Y} in opposite orders: checkout A locks X then wants Y; B locks Y then wants X → Postgres raises `40P01`, which falls through `map_err`'s `_` arm into `Error::Internal` → HTTP 500, not a retryable conflict. No oversell, but spurious hard failures on the money path, and an attacker who controls two carts can deliberately deadlock a victim's checkout.

**Fix:** make lock acquisition order canonical — in `debit_gift_cards`, collect ids, sort ascending (`cards.iter().filter(...).filter_map(|g| ...).for_each` over a `BTreeSet<Uuid>` or `sort_unstable_by_key(|g| g.id)`), or lock all cards in one `SELECT {COLS} FROM gift_cards WHERE id = ANY($1) ORDER BY id FOR UPDATE`. Additionally map `40P01`/`40001` in `map_err` to `Error::conflict("deadlock, retry")`.

### 2. `refund_order` reads the refundable amount before locking; no DB-level idempotency guard
**Severity: low** (latent — safe today only because of a caller invariant)
**Where:** `crates/giftcard/src/repo.rs:288-306`; schema `crates/db/migrations/20261214002300_discounts_gift_cards.sql:65-80` (no uniqueness on refunds).

The `net` aggregate (line 289-297) runs **before** `row(tx, card_id, true)` (line 301). Under READ COMMITTED, a second transaction that does not hold the order row lock reads the same stale `owed`, then both serialize on the card lock and both insert a `refund` ledger row and credit the balance twice — `CHECK (balance_minor >= 0)` does not stop an over-*credit*. Today the only caller is `order::cancel`, which holds the order `FOR UPDATE` lock (`crates/order/src/lib.rs:586`), so concurrent cancels are serialized; but `refund_order` is a public repo function whose correctness silently depends on that external invariant.

**Fix:** re-run the per-card net aggregation *after* acquiring the row lock, or add a partial unique index `CREATE UNIQUE INDEX ... ON gift_card_transactions (order_id, gift_card_id) WHERE kind = 'refund'` so a second refund fails the tx instead of double-crediting.

### 3. `issue` accepts past `expires_at` and unbounded `initial_minor`
**Severity: low**
**Where:** `crates/giftcard/src/repo.rs:106-129` (only `initial_minor <= 0` and note length are validated); migration line 53 (`initial_minor > 0` only).

An admin can issue a card that expires before it is shown (dead product visible to the customer), or with `initial_minor = i64::MAX`. The latter later overflows on any credit adjust (`balance_minor + amount` → PG 22003), surfacing as the opaque `"value rejected by database constraints"` with no hint of the real cause.

**Fix:** in `issue`, reject `Some(e) if e <= Utc::now()` and cap `initial_minor` at a sane bound (e.g. `1_000_000_000`, or derive per-currency exponent limit).

### 4. `AdjustInput.note` is unbounded (inconsistent with `issue`'s 500-char cap)
**Severity: low**
**Where:** `crates/giftcard/src/repo.rs:52-56` (no validation) vs `crates/giftcard/src/repo.rs:115-117`; the note flows unvalidated into the ledger at `repo.rs:234-252`.

`issue` enforces ≤ 500 chars; `adjust` does not, so an admin (or a compromised admin token) can write megabyte-scale `note` values into the append-only ledger — unbounded storage growth on a table that is never truncated.

**Fix:** extract the check into a shared `fn check_note(&str) -> Result<(), Error>` and call it in `adjust` (and ideally add a DB `CHECK (char_length(note) <= 500)` on both tables).

### 5. Postgres constraint names leak to clients via error messages
**Severity: low**
**Where:** `crates/db/src/lib.rs:39-42` (`Error::conflict(d.constraint()...)`, `Error::invalid(format!("reference: {}", ...))`) combined with `crates/core/src/error.rs:31-50`, which serializes `Conflict`/`Invalid` messages verbatim (only `Internal` is masked). Gift-card reach: duplicate code hash on issue → `409 {"message": "unique: gift_cards_shop_id_code_hash_key"}`; an FK rejection in `attach`/`detach` → `422` leaking `cart_gift_cards_shop_id_gift_card_id_fkey` to a storefront customer. The crate's own comment at `crates/db/src/lib.rs:43` flags message leakage as a 🚩 but the constraint name has the same problem.

**Fix:** don't echo raw constraint names — return fixed messages ("code already in use", "invalid reference"), or keep a private allowlist mapping constraint → friendly text for logging only.

## Notes (not findings)

- `generate_code` (`src/lib.rs:17-25`) uses `rand::rng()` (ChaCha CSPRNG, OS-seeded). Fine at 78 bits; if you want zero ambiguity for a secret, `rand::rngs::OsRng` is a one-line swap.
- `list` (`repo.rs:129-135`) is unpaginated; admin-only, so not reported, but worth a `LIMIT`/cursor before shops accumulate large card volumes.

_exit=0 elapsed=371s_

## crates/payments

# Security review — `crates/payments`

Scope read in full: `src/{lib,amount,config,http,ledger,status,sweep}.rs`, `tests/http.rs`, all payment-related migrations (`20261214002000_payments.sql`, `…003100/003300/003400`, `20261220000000`, `20261221000000_harden_tenancy.sql`, `20261221050000_review_round4.sql`), plus the call paths in `commercerack_db` (`tenant_tx`), `commercerack_order` (`authorize_payer`, `amount_due`, `record_payment`, `state::apply`), `commercerack_auth` (`MaybeCustomer`, `token`), and `commercerack_core::Error`.

## Verified clean (no findings)

- **SQL injection**: every query in the crate is parameterized (`$n` + `.bind`); the only `format!`-into-SQL is `crk_enable_tenant_rls` in a migration, fed a `regclass` literal. No string interpolation of request/event data anywhere.
- **RLS / pooled-connection leakage**: `tenant_tx` (`crates/db/src/lib.rs:20-30`) uses `SET LOCAL ROLE crk_app` + `set_config('app.shop_id', $1, true)` — both transaction-local, so nothing persists on a pooled connection; unset `app.shop_id` is `NULL` → policy matches no rows (fail closed). All webhook writes go through `tenant_tx`, and the "intent must exist under this tenant" check (`ledger.rs:119-128`) is enforced by RLS, not by the `metadata.shop_id` value alone (test `unknown_intent_and_unrelated_events_are_ignored` confirms cross-shop metadata can't reach another tenant's intent).
- **SECURITY DEFINER**: no such functions exist; `crk_enable_tenant_rls`/`crk_touch_updated_at` are plain `plpgsql`.
- **Webhook signature**: `Webhook::construct_event` (`http.rs:298`) does HMAC-SHA256 with constant-time compare and timestamp tolerance; forged payloads are never stored (asserted in `signed_but_unparseable_event_is_kept_and_retried`).
- **Error leakage**: `Error::Internal(_)` is rendered as `"internal error"` (`crates/core/src/error.rs:44-52`); Stripe errors are wrapped but never echoed. `config.rs` Debug redacts secrets; `GET /config` exposes only the publishable key.
- **Money arithmetic**: `state::apply` uses `checked_add` + cap against `total_minor` (over-capture → `Rejected`), `saturating_add` + `> paid` guard on refunds; DB `CHECK (amount_minor > 0 / >= 0)`; `split_at_cap` is proptest-covered. `order_event` deltas are filtered `> 0`.
- **State machine**: terminal states can't be overwritten (`IntentStatus::can_transition`), cumulative-total regression guarded (`is_regression`), out-of-order refunds deferred and replayed (`defer`/`replay_deferred`), all covered by tests I read.
- **Auth**: `MaybeCustomer` binds session shop to request shop; `lookup_session` checks `expires_at > now()`; tokens are 32 random bytes compared via SHA-256 PK lookup (no timing-sensitive compare needed). Password hashing lives in the auth crate, out of this scope.
- **Inventory concurrency**: not touched by this crate (orders are already placed); payments serializes money events via `FOR UPDATE` on the intent row (`ledger.rs:121`) plus the order-row lock in `record_payment`. No oversell path here.

## Findings

### 1. HIGH — Auto-refund sweep races a lost dispute → the customer is paid twice
`crates/payments/src/sweep.rs:95-97` (read), `sweep.rs:200-240` (refund)

The `owed` snapshot (`refund_due_minor - dispute_unapplied_minor`) is read, the tx is dropped (`sweep.rs:104`), and only *then* is the Stripe refund created (`sweep.rs:210-214`). A `charge.dispute.closed` (lost) webhook landing in that window increments `dispute_unapplied_minor` (`ledger.rs:363-370`) *after* the sweep already decided the money was still refundable.

**Scenario**: order paid by intent A; stray intent B captures 1999 → order rejects → `refund_due_minor = 1999`. Sweep reads `owed = 1999`. Before the Stripe call, the shopper disputes B and loses: `settle_dispute` computes `room = captured(1999) − refund_due(1999) = 0`, books `dispute_unapplied_minor = 1999` — the bank has already returned the money. The sweep, working from its stale snapshot, still calls `CreateRefund` for 1999. The customer receives the funds twice and the shop eats both. The test `lost_dispute_only_reverses_what_the_order_took` only covers the *sequential* ordering, not this race.

**Fix (minimal)**: reserve before calling Stripe. In a tenant tx, atomically `UPDATE payment_intents SET refund_requested_minor = refund_due_minor - dispute_unapplied_minor WHERE id = $1 AND refund_requested_minor < refund_due_minor - dispute_unapplied_minor RETURNING …`, commit, then call Stripe with the reserved amount; on Stripe failure, decrement `refund_requested_minor` back (compensating update) or let the next sweep retry the same idempotency key. The `FOR UPDATE` row lock plus the reserved amount closes the window.

### 2. HIGH — `UnknownIntent` consumes the webhook event instead of rolling back; an orphaned intent can never pay its order
`crates/payments/src/ledger.rs:126-128`

```rust
let Some((intent_id, order_id, current)) = row else {
    return Ok(EventResult::only(Applied::UnknownIntent)); // rollback: event not recorded
};
```

The comment says "rollback", but the code returns `Ok` and lets the `Tx` drop — sqlx **commits** on drop. So the `stripe_events` dedup row is permanently recorded for an event that was never applied.

**Scenario**: `create_intent` creates the Stripe PaymentIntent (`http.rs:196-204`) and only afterwards writes the local row (`http.rs:210`). If `insert_intent` fails (DB blip, or the process dies in between), the intent exists at Stripe but never in `payment_intents`. Every subsequent signed webhook for it (`payment_intent.succeeded`, `charge.refunded`, …) hits `UnknownIntent` and is *consumed*. The sweep reconciler only scans rows in `payment_intents` (`sweep.rs:124-129`), so it never sees this intent either. Result: the customer is charged, the order stays `pending` forever, and no refund is ever flagged — money silently kept with no anomaly trail. (The same consumption happens for any webhook that races ahead of `insert_intent`'s commit.)

**Fix (minimal)**: two parts. (a) Make the code match the comment: `tx.rollback().await.db()?;` before returning `UnknownIntent`, so Stripe retries the event for up to 3 days. (b) Better, heal the orphan: when `shop_id`/`order_id` are present in the event/PI metadata (they always are — set at `http.rs:190-193`, and disputes resolve metadata via the PI retrieve at `http.rs:274-283`), insert the missing `payment_intents` row from that metadata instead of discarding the event. At minimum, log `UnknownIntent` at `error` level so operators see the gap.

### 3. LOW — Reconcile uses a deterministic synthetic event id; a repeat status is permanently swallowed
`crates/payments/src/sweep.rs:153` (`format!("reconcile:{pi}:{status}")`)

Reconcile events are deduped in `stripe_events` like real webhooks. If a local status oscillates back to a value previously reconciled (e.g. `processing` → webhook `requires_payment_method` after an async debit failure → Stripe retry brings it back to `processing`), the event id `reconcile:<pi>:Processing` already exists, `apply_event` returns `Applied::Duplicate` (`ledger.rs:113-117`) and the status transition is silently skipped. The intent can sit locally stale beyond the 7-day reconcile window.

**Fix**: make the synthetic id unique per attempt, e.g. `reconcile:{pi}:{status}:{now_nanos}` (reconcile is already guarded by the `t.status != local` filter and the intent-row lock, so it doesn't need event dedup), or pass a flag to `apply_event` to skip the `stripe_events` insert for reconciliations.

### 4. LOW — One failing shop aborts the whole sweep
`crates/payments/src/sweep.rs:86, 106-113`

`self.reconcile(shop).await?` and `ledger::apply_event`'s `?` propagate out of `run_once`. A single shop with a persistently failing webhook application (e.g. a constraint violation from a malformed ledger row) stops reconciliation, cancellation, **and auto-refunds for every shop after it** on that run, indefinitely — captured money on cancelled orders goes un-refunded.

**Fix**: per-shop error isolation: wrap each shop's work, `tracing::error!` and `continue` on failure (optionally record the failing shop id for alerting), returning `Ok(r)` at the end.

### 5. LOW — Currency unit refusal list is a hardcoded snapshot of Stripe behaviour
`crates/payments/src/amount.rs:14` (`UNSUPPORTED`), `amount.rs:22-31`

The guard rejects 7 named currencies and anything `Currency::from_str` doesn't know, but accepts every other code Stripe knows. If Stripe adds a currency whose `amount` unit differs from the ISO minor unit (or reclassifies one), orders in that currency are charged at the wrong factor (×10/×100/÷10) with no error. The module docs call this an owner decision, so this is a residual-risk note rather than a bug today.

**Fix**: keep the deny-list but add a CI/integration check that round-trips a known amount for every currency the shop actually enables, or restrict checkout to an explicit *allow*-list of currencies the shop supports.

### 6. LOW — `stripe_unparsed_events` retains full webhook payloads (PII) with no retention policy
`crates/payments/src/http.rs:243-262`, `crates/db/migrations/20261221050000_review_round4.sql:5-14`

Authentic-but-unparseable events are stored verbatim (including customer email, payment-method ids, card details Stripe chose to include) in a non-RLS platform table, keyed by event id, with only `attempts`/`last_seen_at` bookkeeping and no purge. This is an unbounded PII store outside the tenant deletion story (`ON DELETE CASCADE` doesn't apply — the table has no `shop_id`).

**Fix**: add a retention sweep (e.g. delete rows with `last_seen_at < now() - interval '30 days'` in the existing jobs worker), or redact `data.object` to the fields the ledger consumes before storing.

## Notes on things I checked but deliberately did not report

- `create_intent`'s check-then-Stripe-call gap (`http.rs:162-210`) is not exploitable for double-charging: the deterministic idempotency key `crk-{order}-{amount}-{code}` (`http.rs:194`) makes concurrent creates replay the same Stripe intent, and `insert_intent` dedups on `stripe_intent_id`; over-capture is additionally rejected by the order state machine and refunded by the sweep.
- `settle_auto_refund`'s `open` cannot go negative given the migration `CHECK (auto_refunded_minor <= refund_due_minor)` and cap-bounded increments.
- The webhook handler doesn't compare `event.livemode` with `payment_intents.livemode`; with a single configured webhook secret per deployment, cross-mode delivery is not reachable (test/live secrets differ), so I did not count it as a finding.

_exit=0 elapsed=355s_

## crates/shipping

# Security review — `crates/shipping`

Scope read in full: `src/lib.rs`, `src/repo.rs`, `Cargo.toml`, `tests/quote_props.rs`, `tests/fixtures/`, and both shipping migrations (`20261214000001_shipping.sql`, `20261214000003_cart_shipping_rate.sql`). Cross-checked call paths only where needed: `crates/db` (tenant_tx, map_err, tenancy migration), `crates/api/src/admin_shipping.rs`, `crates/api/src/extract.rs`, `crates/auth` (token/extract/password), `crates/cart/src/lib.rs` (quote/patch/checkout path), `crates/order/src/lib.rs` (checkout gate).

Bottom line: **no critical or high findings I can point to.** The crate is small, all SQL is parameterized, quoting is pure, and the tenant story is RLS-based and fail-closed. What follows are the real, code-pointable weaknesses, ordered by severity.

---

## Findings

### 1. Tenant scoping exists *only* as an RLS policy — no `shop_id` predicate in any shipping SQL; ids are UUIDv7 (partially guessable)
**Severity: medium**
**Where:** `crates/shipping/src/repo.rs:131` (`list_zones`), `:158` (`update_zone`), `:178` (`list_rates`), `:188` (`get_rate`), `:222` (`update_rate`), `:246` (`delete`), `:258` (`any_rates`).

Every read/write statement is `WHERE id = $1` with zero `shop_id` predicate:

```rust
"UPDATE shipping_zones SET name = $2, ... WHERE id = $1 RETURNING ..."
"DELETE FROM {table} WHERE id = $1"
```

Isolation depends 100% on `tenant_tx` doing `SET LOCAL ROLE crk_app` + `set_config('app.shop_id', …, true)` plus the policy `shop_id = nullif(current_setting('app.shop_id', true), '')::uuid` (`crates/db/migrations/20261209000001_tenancy.sql:32-40`). That mechanism is correct *today* (transaction-local GUC, `FORCE ROW LEVEL SECURITY`, fail-closed on unset GUC — I verified there is no leakage path across pooled connections, and no `BYPASSRLS`/superuser escape in `tenant_tx`).

The failure scenario is one refactor away: any future caller that passes a non-tenant transaction (a backfill job, an ops `psql` run as the login role, a migration-time helper, or someone dropping the `SET LOCAL ROLE` line) silently gets **all tenants'** zones/rates — reads, updates, and deletes — because no statement in this crate would notice. This is aggravated by `new_id()` being `Uuid::now_v7()` (`crates/core/src/id.rs:7-10`): ids are time-ordered, so the random portion is not the full entropy barrier you'd get from v4; a targeted write against another tenant's row becomes a timestamp-range search rather than a 122-bit guess.

**Minimal fix:** thread `shop_id` through and filter explicitly, keeping RLS as defense-in-depth:

```rust
"UPDATE shipping_zones SET name = $2, ... WHERE id = $1 AND shop_id = $6 ..."
"DELETE FROM shipping_zones WHERE id = $1 AND shop_id = $2"
```

(and `list_zones(tx, shop_id)`, etc.). This also turns cross-tenant ids into plain `NotFound` at the statement level instead of relying on a session GUC.

---

### 2. Province codes are never validated — a typo silently makes a zone unmatchable and blocks checkout
**Severity: low** (input validation gap; admin-inflicted availability failure)
**Where:** `crates/shipping/src/repo.rs:31-35` — `ZoneInput::normalized` runs provinces through `normalize_region`, which only trims and uppercases (`crates/core/src/address.rs:45-48`).

Failure scenario: an admin creates a province-scoped zone with `"Hawaii"` instead of `"HI"`. `quote` (`src/lib.rs:89-99`) then: (a) never matches the province zone, and (b) because province-matching zones exist, falls back to `pick(false)` which only accepts zones with **empty** `provinces` — so if the shop has no country-wide zone, every customer addressed to that province gets `GET /carts/{id}/shipping_rates` → `[]`, and checkout fails at `crates/order/src/lib.rs:273-278` with "no shipping rates for this address". There is no warning anywhere; the misconfiguration is invisible until customers can't check out.

**Minimal fix:** in `ZoneInput::normalized`, validate each province against a known ISO 3166-2 subdivision list (or at minimum a per-country allowed set) and return `Error::invalid("unknown province …")`. Also dedupe `countries`/`provinces` while you're there.

---

### 3. No length bounds on admin-supplied strings/arrays; no global request body limit
**Severity: low**
**Where:** `crates/shipping/src/repo.rs:22-44` (`name` only checked non-empty; `countries`/`provinces` unbounded), `:62-73` (same for `RateInput::name`). The `Body` extractor (`crates/api/src/extract.rs:12-21`) applies no size limit, and `DefaultBodyLimit` is set only for media routes (`crates/api/src/admin_media.rs:34`).

Failure scenario: an authenticated shop admin (or anything holding an admin API key) can `POST /admin/api/v1/shipping_zones` with a ~2 MB `name` or a 100k-element `countries` array; it passes all validation and DB checks (`CHECK (name <> '')`, `cardinality(countries) > 0`), is stored, and is echoed back on every `list_zones`/quote-adjacent read — cheap storage amplification and downstream payload bloat.

**Minimal fix:** in `normalized()`/`check()`: `if name.chars().count() > 64 { invalid }`, cap `countries.len() <= 10` / `provinces.len() <= 200`; and add `.layer(DefaultBodyLimit::max(...))` to the admin router in `crates/api/src/admin_shipping.rs::routes`.

---

### 4. Postgres constraint names leak to API clients on the shipping write paths
**Severity: low** (information disclosure)
**Where:** `crates/db/src/lib.rs:38-47` (`map_err`), reached via `create_rate`/`update_rate` (`crates/shipping/src/repo.rs:198-236`) and `create_zone`/`update_zone`.

Failure scenario: `POST /admin/api/v1/shipping_rates` with a `zone_id` from another shop hits FK 23503 → client receives `{"message":"reference: shipping_rates_shop_id_zone_id_fkey"}`; a duplicate zone name hits 23505 → `"conflict: shipping_zones_shop_id_name"`. Internal schema naming is echoed to an API client. (I checked this is *not* a cross-tenant oracle: a foreign zone produces the same FK error as a nonexistent one, and RLS hides the row either way.) Note the file's own comment 🚩 says "never echo d.message()" — the constraint name is a smaller but same-class leak.

**Minimal fix:** drop the constraint name: `Some("23505") => Error::conflict("already exists".into())`, `Some("23503") => Error::invalid("invalid reference".into())`.

---

## Verified clean (checked, no finding)

- **SQL injection:** every user value is bound (`$n`); the only `format!` interpolation is `const` column lists and two `&'static str` table literals (`repo.rs:244-247`). No injection path.
- **RLS / pooled connections:** `set_config('app.shop_id', $1, true)` and `SET LOCAL ROLE crk_app` are both transaction-local (`crates/db/src/lib.rs:22-30`); unset GUC → `NULL::uuid` → policy fails closed. `crk_app` grants are asserted narrow in `crates/db/tests/rls.rs`. No `SECURITY DEFINER` functions exist in any migration (grepped).
- **Cross-tenant FKs:** `shipping_rates` FK is composite `(shop_id, zone_id) → shipping_zones(shop_id, id)` and `carts.shipping_rate_id → shipping_rates(shop_id, id) ON DELETE SET NULL` — a rate can't be pointed at another tenant's zone even if RLS failed (enforced by the generic test at `rls.rs:90-105`).
- **Money:** quoting does no arithmetic (`lib.rs:126-133` just selects `0` or `price_minor`); all cart-side sums use `Money::checked_add/checked_mul` (`crates/core/src/money.rs`). `RateInput::check` rejects negatives and `max <= min`, matching DB `CHECK`s. No overflow or rounding path in this crate. One semantic note (not a bug — it's documented in `pricing.rs:2`): tier thresholds and `free_over_minor` are evaluated on the *post-discount* subtotal.
- **Stale-price TOCTOU:** the selected rate is re-quoted live from the DB on every cart read/patch/checkout (`crates/cart/src/lib.rs:295-320, 481-497`); checkout persists the freshly quoted amount, and a deleted rate nulls out via the FK. No window where an old price is charged.
- **Auth on these endpoints:** writes gate on `s.require(Role::Admin)`, reads on `Staff` (`admin_shipping.rs`); tokens are 256-bit random, stored only as SHA-256, matched by DB equality (timing-safe), expiry checked in SQL (`auth/src/token.rs`); passwords use argon2id m=19 MiB/t=2/p=1 with a dummy-hash verify for unknown users and length caps (`auth/src/password.rs`). One observation outside this crate: API keys have no expiry (`lookup_api_key` checks only `revoked_at`) — deliberate, but worth a policy decision.
- **Internal error leakage:** `Error::Internal` is masked to `"internal error"` at the HTTP boundary (`crates/core/src/error.rs:47-51`), so `repo.rs`'s `Error::Internal(format!("bad rate kind …"))` never reaches clients.
- **Zone precedence logic:** province-specific-wins and empty-province fallback (`lib.rs:89-99`) match the documented rules and the proptest/fixture suites; no quote-ordering or boundary off-by-one found.

_exit=0 elapsed=313s_

## crates/tax

# Security review — `crates/tax` (commercerack-tax)

Reviewed: `crates/tax/src/lib.rs`, `crates/tax/src/repo.rs`, `crates/tax/tests/tax_props.rs`, `crates/tax/tests/fixtures/tax_cases.json`, plus the call path (`crates/api/src/admin_shipping.rs`, `crates/api/src/extract.rs`, `crates/cart/src/lib.rs:296–326`) and tenancy infra (`crates/db/src/lib.rs`, `crates/db/migrations/20261209000001_tenancy.sql`, `20261214000002_tax.sql`, `20261221000000_harden_tenancy.sql`, `crates/db/tests/rls.rs`).

## What I verified as sound (not reported as findings)

- **SQL injection**: all values are bind parameters; the only `format!` interpolation is the static `COLS` const (`repo.rs:44`), wrapped in `AssertSqlSafe`. No user-controlled SQL text anywhere.
- **RLS tenant isolation**: `tax_rates` has `ENABLE + FORCE ROW LEVEL SECURITY` (`20261209000001_tenancy.sql:33–38`, `20261214000002_tax.sql:12`); policy fails closed when `app.shop_id` is unset. `tenant_tx` (`crates/db/src/lib.rs:22–32`) sets the tenant with `set_config(..., true)` (transaction-local → no leakage across pooled connections) and does `SET LOCAL ROLE crk_app` inside the tx (no owner-bypass; `SET LOCAL` reverts at tx end). Cross-tenant `update`/`delete` by id match 0 rows → `NotFound`. `create` binds a caller-supplied `shop_id` but the `WITH CHECK` policy rejects foreign tenants. `db/tests/rls.rs:78–96` guards future migrations.
- **Money arithmetic**: `base * rate_bps` in `i128` (max ≈ 9.2×10²², no overflow), `i64::try_from` guarded (`lib.rs:93–94`), `Money::checked_add` for base and totals, negative inputs rejected (`lib.rs:71–73`). `round_half_even` is correct for `num ≥ 0, den > 0` and property-tested (`tests/tax_props.rs:39–61`).
- **Auth context**: `shop_id` used by the tax endpoints comes from the session/API-key lookup (`crates/auth/src/extract.rs:88–93, 198–231`), not request input; writes require `Role::Admin`.
- **Error leakage (major paths)**: `Error::Internal` is replaced with `"internal error"` at the HTTP boundary (`crates/core/src/error.rs:33–38`).

## Findings

### 1. `compute` never checks `shipping.currency == subtotal.currency` up front — Low
**`crates/tax/src/lib.rs:74, 86`**

`compute` takes `subtotal.currency` as the sole output currency and validates only signs (`lib.rs:71–73`). The currency match is enforced *incidentally* by `subtotal.checked_add(shipping)?`, which only runs when at least one `shipping_taxable` rate applies (`lib.rs:85–87`). Failure scenario: a future caller (or a refactor of `cart::ship_and_tax`, `crates/cart/src/lib.rs:296–326`) passes shipping in a different currency; for a destination with no shipping-taxable rate configured, the mismatch passes silently and checkout proceeds with a tax total denominated in `subtotal.currency` while a foreign-currency shipping figure was conceptually in play; for other destinations the same input hard-errors mid-checkout (`"currency mismatch"`), an availability failure attributed to the wrong subsystem. Today the only caller (`cart`) passes `base.currency` consistently, so this is latent, not exploitable — but the guard belongs in `compute`, the crate's public contract.

**Fix**: at the top of `compute`, alongside the sign check:
```rust
if shipping.currency != subtotal.currency {
    return Err(Error::invalid("shipping currency mismatch"));
}
```

### 2. Whitespace-only `province` is silently converted to a country-wide rate — Low (money-correctness footgun)
**`crates/tax/src/repo.rs:35–37`**

`normalized()` does `province.map(normalize_region).filter(|p| !p.is_empty())`. `"  "` → `""` → `None`. Failure scenario: an admin editing a province-specific rate (e.g. `BC PST 7%`) submits `"province": " "` (stray whitespace from a UI field). The API accepts it with 200 and silently promotes the rate to country-wide: every destination in that country now gets +7% on every order (over-collection, wrong checkout totals) with no error and no signal. Contrast with `rate_bps`/`name`, which are explicitly validated with 422s — this field is the one place bad input is accepted by coercion.

**Fix**: reject instead of coerce — in `normalized()`, `if let Some(p) = &self.province { if p.trim().is_empty() { return Err(Error::invalid("province must be null or non-empty")); } }`.

### 3. Postgres constraint names are echoed to API clients on 409/422 — Low (information disclosure)
**`crates/db/src/lib.rs:39–41`** (reached from `crates/tax/src/repo.rs:91–107, 110–127`)

`map_err` maps `23505` → `Error::conflict(d.constraint()…)` and `23503` → `Error::invalid("reference: …")`; these are *not* sanitized by the HTTP boundary (only `Internal` is, `crates/core/src/error.rs:33–38`). Concretely: `POST /admin/api/v1/tax_rates` with a duplicate country/province returns `{"error":{"code":"conflict","message":"conflict: tax_rates_shop_id_country_province_key"}}`; an FK failure returns `reference: tax_rates_shop_id_fkey`. This discloses table/constraint names to any authenticated admin caller and contradicts the module's own rule ("never echo `d.message()`") — the constraint name is schema detail, not client-actionable.

**Fix**: log the constraint name, return a fixed message:
```rust
Some("23505") => { tracing::debug!(?d); Error::conflict("duplicate value".to_owned()) }
```
(and likewise for `23503`), or map to per-endpoint pre-checked conflicts (the `(shop_id, country, province)` uniqueness could be pre-checked inside the tx for a clean 409 message).

### 4. `update`/`delete`/`list` rely on RLS as the *only* tenant scoping — Low (defense in depth)
**`crates/tax/src/repo.rs:69–77, 110–127, 129–137`**

`update`, `delete` (and `list`/`for_country`) filter solely by `id` (or nothing) with no `shop_id` predicate. This is correct *today* because the policy is `FORCE`d, but a future migration that forgets `crk_enable_tenant_rls` on a new tenant table, or any code path that runs these queries outside `tenant_tx` (e.g. a job using the raw pool), turns every id-keyed call into a cross-tenant read/write with no second line of defense. The composite-FK discipline added in `20261221000000_harden_tenancy.sql` shows the project already values belt-and-braces tenancy.

**Fix**: thread the tenant into the repo functions and add the predicate — e.g. `UPDATE tax_rates SET … WHERE id = $1 AND shop_id = $8` / `DELETE … WHERE id = $1 AND shop_id = $8` (the `Staff` extractor already supplies a trustworthy `shop_id`; `create` already takes it, `repo.rs:91`). A policy regression then degrades to `NotFound` instead of a breach.

### 5. No upper bound on `name`/`province`, and no request body limit anywhere — Low
**`crates/tax/src/repo.rs:29–31`** and `crates/api/src/extract.rs:11–22`

`TaxRateInput::normalized` validates that `name` is non-empty but imposes no length cap, and `axum::Json` in `Body<T>` has no default body limit (no `DefaultBodyLimit`/tower limit layer exists anywhere under `crates/server`). An authenticated admin (or anything holding a leaked `admin`-role API key) can store megabyte-scale strings per rate and send arbitrarily large request bodies. Admin-only and low impact, but it's trivially closeable.

**Fix**: in `normalized()`, `if name.chars().count() > 64 { return Err(Error::invalid("name too long")); }` (same for `province`, e.g. 32 chars), and add `DefaultBodyLimit::max(64 * 1024)` to the API router in the server crate.

## Notes on categories with no findings in this crate

- **Inventory concurrency / order-cart state machines**: not present in `crates/tax` — tax reads are side-effect-free within the caller's tx and there are no state transitions here. The only concurrency-adjacent race (`create` uniqueness) is resolved by the DB's `UNIQUE NULLS NOT DISTINCT (shop_id, country, province)` (`20261214000002_tax.sql:11`) → clean `23505` → 409.
- **Auth/token handling**: the tax crate does no token or password handling; the staff principal it consumes is resolved by `commercerack_auth` from a hashed session/API-key lookup and is outside this crate's scope.
- **SECURITY DEFINER**: no such functions exist in the schema (the only functions, `crk_enable_tenant_rls`/`crk_touch_updated_at`, are `SECURITY INVOKER` and run only as migrator/staff).

Overall: this is a well-hardened crate — the four reportable items are hardening/consistency gaps rather than exploitable defects on the current call paths.

_exit=0 elapsed=233s_

## crates/events

# Security review — `crates/events` (transactional outbox)

**Scope read:** `crates/events/Cargo.toml`, `crates/events/src/lib.rs`, `crates/events/tests/outbox.rs`, plus the call-path evidence: `crates/db/migrations/20261214002100_outbox.sql`, `20261209000001_tenancy.sql`, `20261221000000_harden_tenancy.sql`, `crates/db/src/lib.rs`, `crates/jobs/src/lib.rs`, `crates/core/src/error.rs`, and the `publish` call sites (`crates/order/src/lib.rs:299-303`, `crates/payments/src/ledger.rs:383`).

**What checks out (no finding):** all SQL is parameterized (no injection); `tenant_tx` uses `set_config('app.shop_id', $1, true)` — transaction-local, so no `app.shop_id` leakage across pooled connections (`crates/db/src/lib.rs:25`); `SET LOCAL ROLE` is tx-scoped so the `crk_relay` switch in `drain` cannot contaminate a pooled connection even on the error path before `RESET ROLE`; `publish`'s RLS `WITH CHECK` correctly rejects forged foreign `shop_id` (asserted by the crate's own test); `Error::Internal` detail is masked to `"internal error"` at the HTTP boundary (`crates/core/src/error.rs:46-49`); drain/enqueue is atomic in one tx with an idempotency key, so at-least-once is handled; `FOR UPDATE SKIP LOCKED` claim is correctly implemented. The real issues are below.

---

## 1. Cross-tenant outbox policy `relay_drain` applies to the login role via role membership — RLS fails *open*, not closed

**File:** `crates/db/migrations/20261214002100_outbox.sql:26` (policy), interacting with `crates/events/src/lib.rs:94-96` and `docs/deploy.md:81,87`

```sql
CREATE POLICY relay_drain ON outbox_events FOR ALL TO crk_relay USING (true) WITH CHECK (true);
```

Postgres matches policy roles by **membership**, not exact `current_user` — the codebase itself documents this in `20261221000000_harden_tenancy.sql` ("policy roles match members too, and the login role is a member of crk_app"). Production deployment *requires* the login role to be a member of `crk_relay` (`drain`'s own doc comment, `lib.rs:94`: "the login role must be a member of crk_relay"; `deploy.md:87`: `GRANT crk_app, crk_relay TO commercerack`).

**Consequence:** `relay_drain` (`USING (true) WITH CHECK (true)`) applies to the login role through its `crk_relay` membership. Any query against `outbox_events` that runs on a plain transaction **without** `SET LOCAL ROLE crk_app` (i.e., the exact "plain (non-tenant) tx" pattern `drain` itself establishes, `lib.rs:94`) sees **every tenant's events and payloads**, and can `UPDATE dispatched_at` on them. The permissive policies OR together, so `tenant_isolation` provides no protection in that state.

**Failure scenario:** a future admin "event timeline" endpoint (the stated purpose of `for_aggregate`, `lib.rs:116`) is implemented on `pool.begin()` instead of `tenant_tx` — an easy mistake given the crate's own docs normalize plain txs — and it silently returns order/payment events from all shops. Same for any path that marks rows dispatched: a bug there would silently swallow other tenants' notifications (integrity, not just confidentiality). The existing test (`tests/outbox.rs:42-53`) only proves isolation *under* `crk_app`; nothing pins the login-role behavior.

**Minimal fix:** gate the policy on the exact role so it evaluates false for the login role:

```sql
CREATE POLICY relay_drain ON outbox_events FOR ALL TO crk_relay
    USING (current_user = 'crk_relay')
    WITH CHECK (current_user = 'crk_relay');
```

For the login role the condition is false, `tenant_isolation` (PUBLIC) then applies with `app.shop_id` unset → `NULL` → zero rows (fail closed). Add a regression test asserting `for_aggregate`/raw `SELECT` on a plain `pool.begin()` tx returns `[]` for a member-of-`crk_relay` non-superuser login.

---

## 2. Migration never grants the login role membership in `crk_relay` — relay fails silently in production, outbox grows unbounded

**File:** `crates/db/migrations/20261214002100_outbox.sql:5-8` vs. `crates/db/migrations/20261209000001_tenancy.sql:12-22`

`tenancy.sql` creates `crk_app` **and** auto-grants it to the login role (`GRANT crk_app TO %I WITH SET TRUE`, with an explicit `RAISE EXCEPTION` if membership can't be granted). The outbox migration creates `crk_relay` but grants nothing — membership depends entirely on a manual infra step (`deploy.md:87`, checklist item at `deploy.md:170`).

**Failure scenario:** on a fresh non-superuser deployment where the checklist step is missed, `drain`'s `SET LOCAL ROLE crk_relay` (`crates/events/src/lib.rs:96`) fails with `insufficient_privilege` (42501) on every cycle. `relay_loop` (`crates/jobs/src/lib.rs:137-145`) just logs `tracing::error!` and sleeps: no customer emails ever send, `outbox_events` accumulates forever, and nothing fails loudly. The test suite cannot catch this: `#[sqlx::test]` runs migrations as the `DATABASE_URL` user (superuser in CI, and superusers may `SET ROLE` to anything), and the one test that exercises a non-superuser grants membership explicitly (`crates/api/tests/api.rs:1860`).

**Minimal fix:** mirror the `tenancy.sql` block into `20261214002100_outbox.sql`:

```sql
DO $$ BEGIN
    IF NOT pg_has_role(current_user, 'crk_relay', 'SET') THEN
        EXECUTE format('GRANT crk_relay TO %I WITH SET TRUE', current_user);
    END IF;
EXCEPTION WHEN insufficient_privilege THEN
    RAISE EXCEPTION 'login role % must be a member of crk_relay (GRANT crk_relay TO %)', current_user, current_user;
END $$;
```

The `RAISE EXCEPTION` makes a misconfigured deploy fail at migration time instead of silently dropping all notifications.

---

## 3. DB constraint names leak to API clients through the error path used by `publish`

**File:** `crates/db/src/lib.rs:39-42` (consumed via `DbResultExt::db()` at `crates/events/src/lib.rs:84`, `:109`, `:125`)

```rust
Some("23505") => Error::conflict(d.constraint().unwrap_or("unique").to_owned()),
Some("23503") => Error::invalid(format!("reference: {}", d.constraint().unwrap_or("fk"))),
```

`Error::Conflict`/`Error::Invalid` messages are sent verbatim to clients (`crates/core/src/error.rs:50-51`), unlike `Internal` which is masked. So any outbox insert hitting an FK/unique violation returns e.g. `422 {"error":{"message":"reference: outbox_events_shop_id_fkey"}}` — schema table/column names to an untrusted client. The crate's own test demonstrates the reachable path: a forged cross-tenant `publish` (`tests/outbox.rs:48`) lands in this error mapping (RLS 42501 itself falls to the masked `Internal` arm, but the sibling constraint arms do not). Currently low reachability because `publish` is only called with internally-derived IDs (`order/src/lib.rs:299-303`, `payments/src/ledger.rs:383`), but the same mapping serves every user-input insert in the API.

**Minimal fix:** in `map_err`, drop `d.constraint()` from client-visible text and log it instead:

```rust
Some("23505") => Error::conflict("already exists".to_owned()),
Some("23503") => { tracing::debug!(?d, "fk violation"); Error::invalid("reference not found".to_owned()) }
```

---

### Not findings (checked, deliberately excluded)

- `drain`'s early `.db()?` return before `RESET ROLE` (`lib.rs:99`): `SET LOCAL` is tx-scoped; rollback/commit restores the role — no pooled-connection contamination.
- Negative/zero `limit` in `drain`: only called with a constant `100` (`jobs/src/lib.rs:139`); a negative `LIMIT` errors out, not injects.
- `aggregate_id` has no FK: internal-only integrity concern, not tenant-security relevant; `shop_id` is RLS-enforced.
- Money arithmetic / inventory races / order state machine / password hashing / token comparison: none of these live in `crates/events`; the crate only moves opaque JSON payloads written inside the caller's state-change tx.

_exit=0 elapsed=315s_

## crates/jobs


_exit=0 elapsed=1800s_

## crates/media

# Security review — `crates/media` (+ media call path)

**Scope covered:** every file in `crates/media` (`lib.rs`, `sniff.rs`, `image_ops.rs`, `store.rs`, `tests/media.rs`, fixtures) plus the full call path: `crates/api/src/admin_media.rs`, the media parts of `crates/api/src/admin.rs`, `crates/catalog/src/repo.rs` (media fns), `crates/db/src/lib.rs`, the tenancy/product_media migrations, and `crates/auth/src/extract.rs` (Staff gate).

## Findings

### 1. "Deleted" media objects stay publicly reachable — cleanup is best-effort, with no durable retry
**Severity: Medium**
`crates/api/src/admin_media.rs:203-209`, `crates/api/src/admin.rs:519-526`, `crates/api/src/admin_media.rs:185-188`

**Scenario:** An admin removes an image (or deletes the product) to take content down. The DB row delete commits first, then `st.media.delete(&k)` fails transiently (S3 5xx, network blip). The only consequence is `tracing::warn!("media object left behind")` — there is no outbox/jobs entry (the repo already has `crates/events` + `crates/jobs`) to retry, so the object remains reachable forever at `GET /media/{shop_id}/{product_id}/{uuid}.png` (or the S3/CDN URL). Worse, the response sets `Cache-Control: public, max-age=31536000, immutable` (`admin_media.rs:228`), so CDNs and browsers keep serving the bytes even after a later successful object delete. Takedown is therefore not guaranteed by the API's contract.

**Fix:** Enqueue object deletions in the existing outbox/jobs tables inside the same tx that deletes the row, and have the worker retry them; at minimum persist orphaned keys and sweep them in the worker. Consider a shorter `max-age` (or versioned keys) so caches expire without object deletion.

### 2. Unbounded concurrent image decoding → memory-exhaustion DoS
**Severity: Medium** (requires an authenticated staff/admin token; API keys also work)
`crates/media/src/image_ops.rs:12` (`MAX_ALLOC = 512 MB`), `crates/api/src/admin_media.rs:146-151` (per-request `spawn_blocking`, no global cap), `crates/api/src/admin_media.rs:66-77` (full body buffered in RAM)

**Scenario:** `MAX_ALLOC` caps *per-request* decode at 512 MB, but nothing caps the *number* of concurrent decodes: `read_capped` buffers up to `media_max_bytes` per request and `thumbnail()` runs on every request with no semaphore or rate limit (`crates/api/src/limit.rs` only limits login/code attempts). A staff account POSTs ~N concurrent 10 MB PNGs of e.g. 11000×11000 RGBA (≈484 MB decoded, under the 512 MB cap; synthetic gradients compress well below 10 MB, and 12000² is allowed by `MAX_DIM`). N such requests multiply allocation by N → OOM kills the API process.

**Fix:** Wrap the `spawn_blocking` decode in a process-wide `tokio::sync::Semaphore` (2–4 permits), returning `Error::RateLimited` when exhausted; optionally lower `MAX_ALLOC` toward the default `media_max_bytes` (10 MB) envelope.

### 3. Orphaned original object when the thumbnail write fails
**Severity: Low**
`crates/api/src/admin_media.rs:171-175`

**Scenario:** `st.media.put(&m.key, bytes)` succeeds, then the second `put(&m.thumb_key, …)` fails → `map_err(internal)?` returns *before* the `match saved { Err(e) => delete both }` cleanup at lines 185-188, which is the only deletion path in `upload`. The original object is left in the store, publicly reachable with no DB row referencing it (and a crash between the two puts has the same effect).

**Fix:** On second-put failure, delete the first key before returning (`let _ = st.media.delete(&m.key).await;`), or fold orphan reconciliation into the durable-delete mechanism from finding 1.

### 4. Postgres constraint names echoed to clients on the media write path
**Severity: Low**
`crates/db/src/lib.rs:39-41` (consumed by `admin_media.rs:179` via `.db()?`)

**Scenario:** `23505` → `Error::conflict(d.constraint())` and `23503` → `"reference: {constraint}"` are rendered verbatim into the 409/422 JSON body. A staff account can enumerate schema structure through these messages (e.g. confirming `product_media_product_id_position_key` exists by forcing a collision, or probing FKs). The codebase is careful elsewhere (`db/src/lib.rs:45` comment: "never echo d.message()"), so this is an inconsistency in the same helper.

**Fix:** Return generic messages (`"conflict: duplicate value"`, `"invalid reference"`) and log `d.constraint()` server-side.

## Checked and sound (no finding)

- **SQL injection:** all media-path queries are fully parameterized; the only `format!`/`AssertSqlSafe` uses interpolate the const `PRODUCT_COLS`/`COLL_COLS`; `ILIKE` input is escaped (`escape_like`, catalog/repo.rs).
- **RLS / pooled-connection leakage:** `tenant_tx` (`db/src/lib.rs:18-27`) uses `SET LOCAL ROLE crk_app` + `set_config('app.shop_id', $1, true)` *inside* the transaction — `SET LOCAL`/transaction-scoped `set_config` cannot leak to the next borrower of a pooled connection, and sqlx rolls back on `Transaction` drop. Policies are `FORCE ROW LEVEL SECURITY`, fail-closed on unset `app.shop_id` (`tenancy.sql`), and `product_media` carries composite `(shop_id, …)` FKs (`harden_tenancy.sql`), so the upload path is double-scoped (RLS + explicit `shop_id` bind + FK). `add_media` serializes positions via `SELECT … FROM products … FOR UPDATE` plus `UNIQUE (product_id, position)` — no race.
- **Path traversal in `serve`:** `object_store::path::Path::parse` (v0.14, `store.rs:66-68`) rejects `..`/empty/absolute components; `serve` maps every error (including invalid keys) to 404 (`admin_media.rs:237`), and `LocalFileSystem::new_with_prefix` keeps keys under the configured dir.
- **Auth gate:** upload/delete require `Staff` + `Role::Admin` (`admin_media.rs:129, 201`); `shop_id` comes from the bearer token/session, never from client headers (`auth/src/extract.rs`).
- **Upload validation:** declared MIME must match magic bytes (`sniff.rs:check`), SVG excluded, decode is dimension- and alloc-capped, output re-encoded as PNG/JPEG and served with `X-Content-Type-Options: nosniff` and the sniffed content type — no stored-XSS vector in the media path.
- **Error leakage to clients:** `Error::Internal` is redacted to `"internal error"` at the HTTP layer (`core/src/error.rs:48-55`) and logged, so `internal()`/`map_err` internals don't reach clients (except finding 4).
- **Money arithmetic / inventory concurrency / order state machine:** no such logic exists in `crates/media` or its call path (media writes only touch `product_media`); nothing to report in this crate for those categories.

_exit=0 elapsed=358s_

## crates/notify

# Security review — `crates/notify`

## Scope & method

I read every file in the crate: `src/lib.rs`, `src/format.rs`, `src/mailer.rs`, `src/render.rs`, all 11 `templates/*` files, `tests/render.rs`, `tests/fixtures/*`. There are **no migrations and no SQL in this crate** — it is a pure render + SMTP crate. I confirmed the only call path into it (`crates/jobs/src/lib.rs::deliver`, `crates/server/src/main.rs:118`) and verified third‑party behavior against the pinned sources in the cargo registry (lettre 0.11.26, minijinja 3.1.0, iso_currency 0.7.1) rather than guessing.

**Not applicable (nothing to find):** SQL injection / RLS / `set_config('app.tenant')` leakage / `SECURITY DEFINER` — no DB code here. The adjacent query in `jobs::deliver` (`crates/jobs/src/lib.rs:110`, `SELECT name FROM shops WHERE id = $1`) is parameterized, keyed on the event's own `shop_id`, and intentionally runs on the worker login role (documented in `migrations/20261221000000_harden_tenancy.sql:46`); no cross-tenant data flows through render. Auth/token handling, password hashing, inventory, and order state machines live in other crates and were not in scope for this crate.

**Verified clean, worth noting:** HTML autoescaping is on for every HTML template (minijinja 3's default extension-based escape covers the `.html` names in `render.rs:81–90`; the `<script>` fixture test in `tests/render.rs:31–33` exercises it). Subject header injection is explicitly mitigated (`render.rs:127`, test at `tests/render.rs:63`). `format_money` handles `i64::MIN` via `unsigned_abs` and cannot overflow `10u64.pow` (max ISO exponent in iso_currency's `isodata.tsv` is ≤ 4). Errors never reach HTTP clients — they are logged by the apalis worker only.

## Findings

### 1. `smtp://` accepted with zero TLS enforcement — **Medium**
**File:** `crates/notify/src/mailer.rs:48–49`

`Mailer::from_url` passes any `smtp://` URL straight to `AsyncSmtpTransport::from_url`. I checked lettre 0.11.26's `connection_url.rs` (`("smtp", None) => builder.port(...)` with no `.tls(...)` call): a plain `smtp://` URL produces a transport that **never attempts STARTTLS at all** — not even opportunistic.

**Failure scenario:** an operator (or a copied compose/dev config, which the crate doc explicitly invites: "`smtp://host:1025` (plain, e.g. mailpit)") sets `CRK_SMTP_URL=smtp://relay.internal:25` in production. Every transactional email — customer email address, name, order numbers, totals, shipping addresses, tracking numbers — plus SMTP credentials if embedded in the URL, traverse the network in cleartext. An on-path attacker can read the PII and rewrite message bodies (e.g. swap a payment/tracking link for a phishing one) with no warning from this code.

**Minimal fix:** in `from_url`, when the scheme is `smtp://` and the URL carries no `tls=` query parameter, either default to required TLS or fail closed:
```rust
} else if url.starts_with("smtp://") && !url.contains("tls=") {
    return Err(MailerError::Config(
        "smtp:// requires an explicit ?tls=required|opportunistic (or use smtps://)".into(),
    ));
}
```
(lettre already supports `?tls=required`/`?tls=opportunistic`, and the workspace enables `tokio1-rustls-tls`, so this costs nothing.)

### 2. Unvalidated `message_id` interpolated into the `Message-ID` header — **Low**
**File:** `crates/notify/src/mailer.rs:93`

`MessageId::from(format!("<{message_id}@commercerack>"))` builds a header by string interpolation with no validation. lettre's `MessageId` is a plain textual header (`textual.rs:68` — no validation), and `HeaderValue::new` runs the RFC 2047 encoder with `.unwrap()` (`header/mod.rs:282`), so a `message_id` containing CR/LF or `>` does not get sanitized — it can inject additional headers or panic inside the worker task.

**Failure scenario:** the current caller is safe (`crates/jobs/src/lib.rs:117` passes `e.id.to_string()`, a UUID v7), so this is not exploitable today. But `build`/`send` are `pub` API; any future caller passing request-derived or operator-derived text (e.g. a support tool keying off an order field) gets header injection or a panic that apalis records as a job failure — a silent delivery-loss path.

**Minimal fix:** validate at the top of `build`:
```rust
if message_id.contains(['<', '>', '\r', '\n', ' ']) {
    return Err(MailerError::Config(format!("invalid message_id")));
}
```
or better, change the parameter type to `uuid::Uuid` so the interpolation is structurally safe.

### 3. Recipient taken from payload with no format/length validation; bad address burns the full retry budget — **Low**
**File:** `crates/notify/src/render.rs:109–112` (and failure point `crates/notify/src/mailer.rs:91`)

`render` only checks that `order["email"]` is a non-empty string. The recipient is parsed as a mailbox only later, in `Mailer::build` (`e.to.parse()?`), i.e. *after* rendering succeeded.

**Failure scenario:** a payload with a malformed `email` (legacy row, manual DB edit, or an upstream that stops validating — note `customer::ensure_guest` at `crates/customer/src/lib.rs:104–115` inserts guest emails with only `.trim()`, no format check) renders fine, then fails at send. `jobs::deliver` propagates the error, so apalis retries the event `MAX_ATTEMPTS = 10` times (`crates/jobs/src/lib.rs:33,84`) before marking it `Failed` — 10 doomed SMTP round-trips per poisoned event, and the failure mode (transient vs. permanent) is indistinguishable to the worker. Upstream `CartPatch` does use `#[validate(email)]` (`crates/cart/src/lib.rs:118`), which bounds real-world exposure — hence Low — but the crate should not delegate its input validation to a transport error.

**Minimal fix:** validate in `render` where the recipient is first read, and make the failure a distinct, non-retryable error variant:
```rust
let to = order["email"].as_str()
    .and_then(|e| e.trim().parse::<lettre::message::Mailbox>().ok())
    .ok_or(RenderError::NoRecipient)?;
```
(then have `jobs::deliver` treat `RenderError` as permanent — drop the job instead of retrying).

### 4. `format_money` silently mis-decimals currencies it fails to parse — **Low**
**File:** `crates/notify/src/format.rs:9`

`parse_currency(currency).map_or(2, ...)` falls back to 2 decimals for anything `iso_currency::Currency::from_code` rejects — including **lowercase codes** (the crate's `from_code` matches uppercase 3-char codes exactly; the crate's own test at `format.rs:26` bakes this in: `format_money(5, "usd")` → `"0.05 USD"` only because USD happens to have exponent 2).

**Failure scenario:** a payload carrying `"currency": "jpy"` (hand-authored outbox row, replay, or an integration writing lowercase) renders `5 JPY` as `0.05 JPY` and a KWD amount as a 2-decimal figure — the customer sees a receipt with the wrong amount. Not exploitable, but it is money *display* correctness in the one place the customer compares it against the charge.

**Minimal fix:** normalize before parsing:
```rust
let exp = parse_currency(&currency.trim().to_ascii_uppercase())
    .map_or(2, |c| Money::new(0, c).exponent());
```
(or return an error / render nothing instead of silently guessing, if you'd rather fail loudly).

## Summary

| # | Location | Severity | Issue |
|---|---|---|---|
| 1 | `src/mailer.rs:48–49` | Medium | `smtp://` accepted with no STARTTLS/TLS — PII in cleartext |
| 2 | `src/mailer.rs:93` | Low | Unvalidated `message_id` in `Message-ID` header (public API misuse → injection/panic) |
| 3 | `src/render.rs:109–112` | Low | Recipient unvalidated at render; malformed address → 10 doomed retries |
| 4 | `src/format.rs:9` | Low | Unparseable (e.g. lowercase) currency silently formatted with 2 decimals |

The crate is otherwise in good shape: escaping, subject-header flattening, and money rounding are all handled deliberately and are test-covered. Finding 1 is the only one I'd fix before the next production deploy.

_exit=0 elapsed=424s_

## crates/api


_exit=0 elapsed=537s_

## crates/server


_exit=0 elapsed=761s_
