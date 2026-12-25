# qwen4 ponytail review (raw output)

Model: shinydgx/qwen4-35b-a3b via https://shinydgx.tail66c8ec.ts.net:5172/v1 (llama-swap), driven by pi 0.73.1 `pi -p --no-session --tools read,grep,find,ls`. Reviewed tree: 7155b4a. Unedited model output follows; triage is in triage.md.

## crates/core

# Over-engineering review: `crates/core` (+ `crates/db` build/CI surface)

Overall this crate is already quite boring — small modules, no trait objects, no generic layers. Five things are worth cutting; the rest is fine.

## Findings

### 1. Unused `Result` type alias — delete
- **`crates/core/src/error.rs:21`** — `pub type Result<T, E = Error> = std::result::Result<T, E>;`
- **`crates/core/src/lib.rs:12`** — the `pub use error::{Error, Result}` re-export.
- **Cut:** both lines. **Why safe:** grep across the whole workspace shows zero uses — every call site either uses `std::result::Result` implicitly or spells out `Result<_, Error>`/`Result<_, String>` explicitly (e.g. `money.rs:34`, `address.rs:34`, `duration.rs:9`), none of which need the alias. It's public API surface nobody consumes.

### 2. `DEFAULT_OIDC_REVOKE_EVENTS` exported but only used in its own module — make private
- **`crates/core/src/config.rs:8`** — `pub const DEFAULT_OIDC_REVOKE_EVENTS`.
- **Cut:** drop the `pub` (or inline the string into `Default::default()` at line 101).
- **Why safe:** the only reference in the entire repo is `config.rs:101`. No other crate imports it.

### 3. Hand-rolled duration parser for a single config knob — collapse to plain integer
- **`crates/core/src/duration.rs`** (whole file, ~45 lines incl. tests) + **`crates/core/src/config.rs:33-35`** (`order_pending_ttl: String`).
- **Cut:** change the knob to `order_pending_ttl_secs: u64` (figment parses env ints natively), delete `duration.rs`, and simplify `crates/server/src/main.rs:120-122` (`parse_duration(...)` → `Duration::from_secs(cfg.order_pending_ttl_secs)`).
- **Why safe:** `parse_duration` has exactly one production caller. The `45s`/`30m`/`2h` sugar is pure UX for one env var; `CRK_ORDER_PENDING_TTL_SECS=1800` is equally boring and removes a parser, its error messages, and its mutation-testing surface (it's listed in `justfile` `mutants_files` for that reason). `0 = disabled` semantics carry over unchanged.

### 4. One-shot guard for a deleted env var — scheduled for deletion
- **`crates/core/src/config.rs:107-116`** — the `CRK_TRUST_FORWARDED_FOR` refusal in `Config::load()`.
- **Cut:** once every deployment has migrated (the guard itself says the var was "removed (review round 2 F2)"), this is dead code that can never fire in a healthy install.
- **Why safe:** it only produces an error; nothing depends on its absence. Judgment call on timing — if you want zero-maintenance code, delete it now and rely on figment silently ignoring unknown `CRK_*` vars.

### 5. `db::map_err` public only to be passed as a function value at one call site — use the existing trait
- **`crates/db/src/lib.rs:32-35`** — `pub fn map_err` carrying `#[allow(clippy::needless_pass_by_value)] // used as map_err(map_err)`.
- **`crates/api/src/lib.rs:93`** — `.map_err(commercerack_db::map_err)?` is the *only* place the function is used as a value.
- **Cut:** at that call site use `.db()?` (the `DbResultExt` trait at `crates/db/src/lib.rs:53-60` already wraps this exact `Result<_, sqlx::Error>`), then make `map_err` private in the db crate and delete the `#[allow]`.
- **Why safe:** `tenant_tx` returns `Result<Tx, sqlx::Error>`, which the trait covers; the error mapping is identical. This removes the only awkward lint-suppression in the crate.

## Checked and deliberately kept
- **All `Config` fields**: every knob (rate limits, media, OIDC/Entra, TTLs, `trusted_proxy_hops`) has at least one production reader in `api`/`server`/`auth` — no dead config.
- **`Error` variants incl. `Forbidden`/`RateLimited`**: all constructed in `auth`/`api`; the `http` feature is enabled by the three crates that return `Error` from axum handlers.
- **`new_id()`** (`crates/core/src/id.rs:10`): a one-line wrapper, but it's the single named point for "uuid v7" across ~15 files — cheap intent-documentation, not worth inlining.
- **`normalize_email`/`normalize_region`/`normalize_country`**: one-line functions, but they centralize rules that login matching and rate-limit keying depend on; deleting them would scatter the logic.
- **`db::map_err` + `DbResultExt`** (after fix 5): not duplicated — `.db()` for query results, direct calls gone; both stay, one becomes private.
- **justfile / `rust.yml`**: the 16-shard mutation matrix and the review-tooling recipes are CI-policy machinery with documented rationale, not speculative code; nothing in scope is worth cutting.

## Verdict
Nothing structural: no gratuitous traits, generics, or abstractions in `core`. Items 1–2 are pure deletions; 3–5 are small simplifications that each delete code without behavior change.

_exit=0 elapsed=292s_

## crates/db

## Over-engineering review: `crates/db`

The crate is small and mostly tight — `lib.rs` is ~60 lines, the `DbResultExt`/`map_err` pair is genuinely used across every domain crate, and the tests are real behavior guards. Findings are short:

### Findings

**1. Unused dependency: `tracing`** — `crates/db/Cargo.toml:13`
`tracing.workspace = true` but nothing in `crates/db/src` or `crates/db/tests` references `tracing`. Delete the line; the crate compiles and behaves identically.

**2. Dead dev-dependencies** — `crates/db/Cargo.toml:16-18`
`http-body-util`, `tower`, `serde_json` are dev-deps, but the only test target is `tests/rls.rs`, which imports only `commercerack_core`, `commercerack_db`, and `sqlx` (verified by grep). Dev-deps exist solely to compile tests; none are used. Delete all three — zero build/test impact, and it removes three workspace deps that only exist to serve a dead surface.

**3. Unnecessary re-export: `pub use sqlx;`** — `crates/db/src/lib.rs:9`
No crate consumes `commercerack_db::sqlx` (grep across `crates/**` finds no match); every domain crate that needs sqlx already has `sqlx.workspace = true` in its own `Cargo.toml`. This re-export is needless indirection with zero callers. Delete the line.

### Checked and intentionally left alone

- **`build.rs`** (`println!("cargo:rerun-if-changed=migrations")`) — required so `sqlx::migrate!` re-runs when migration files change; minimal and correct.
- **`connect`'s hardcoded `max_connections(20)`** — a constant, not a config knob; fine as-is.
- **`map_err` + `DbResultExt`** — two items, but the trait is used ~100 times across the domain crates; the `#[allow]` comment explains the by-value signature. Not duplication worth collapsing.
- **`tests/rls.rs` duplicated `SET LOCAL ROLE crk_app` in `rls_fails_closed_without_tenant`** — deliberate: that test must exercise the no-tenant path that `tenant_tx` sets up. Not duplication to cut.
- **Migrations** — 28 files, each a distinct schema change; the "placeholder" sequence migration is load-bearing for checkout serialization (documented in its header). Nothing speculative found.
- **Root `justfile` / `.github/workflows/rust.yml`** — DB tests run via `just api-test` (`cargo test --workspace -- --ignored`) and the `mutants-diff` shard gate; nothing db-specific to trim there.

**Net:** three lines of dependency/re-export churn to delete (Cargo.toml:13, 16-18, lib.rs:9); nothing else in `crates/db` is worth changing.

_exit=0 elapsed=68s_

## crates/auth

# Over-engineering review: `crates/auth`

Scope read: `crates/auth/{Cargo.toml, src/*.rs, tests/oidc.rs, tests/fixtures/*}`, plus root `justfile`, `.github/workflows/rust.yml`, `crates/db/src/lib.rs` and the `shop_identity_providers` migration for context. I grepped the whole workspace to confirm every "unused" claim.

Overall this crate is tight — most abstractions earn their keep (the `IdentityLinker` trait exists purely to break an auth→customer dependency cycle; the argon2 semaphore and userinfo cache are defended by tests). The following is what I'd cut or simplify.

## Findings

### 1. Dead field: `EntraClaims.name` — `crates/auth/src/entra.rs:55`
`pub name: Option<String>` is never read anywhere in the workspace. Every consumer (`crates/api/src/admin.rs` audit logs, `entra.rs` `login_name`/`decide`) uses `oid`, `tid`, `preferred_username`, `upn`, `roles`, `groups`, `_claim_names`, `idtyp`, `azp`.
**Cut:** delete the field. **Safe:** serde ignores unknown JWT claims by default; no references exist outside this struct.

### 2. `not_shop_owner!` macro is just a string literal — `crates/auth/src/entra.rs:167-171`
A `macro_rules!` with no arguments that expands to one string constant, used only inside `concat!` in four queries.
**Simplify:** replace with `const NOT_SHOP_OWNER: &str = "NOT (role = 'owner' AND password_hash IS NOT NULL)";`. **Safe:** `concat!` accepts consts in the same position as macro calls here; identical SQL, less indirection.

### 3. Unnecessary `pub` on `MIN_LEN` / `MAX_LEN` — `crates/auth/src/password.rs:14,16`
Workspace-wide grep shows both constants are used only inside `password.rs` and its own `#[cfg(test)]` module.
**Cut:** drop `pub` from both. **Safe:** no other crate references them; the unit tests are in-module so they still see them.

### 4. Unnecessary `pub` on `bearer` and `shop_by_domain` — `crates/auth/src/extract.rs:121,148`
Neither is imported by any other crate (only used within `extract.rs` and its in-module tests).
**Cut:** make both private. **Safe:** grep confirms no `extract::bearer` / `extract::shop_by_domain` consumers; extractors are the crate's public surface.

### 5. Duplicated doc sentence — `crates/auth/src/oidc.rs:321-324`
The `verify_claims` doc says "Any token defect → `Unauthorized`; IdP unreachable → `Internal`." twice (lines 321-322 and 324).
**Cut:** delete one copy. **Safe:** comment-only.

### 6. Speculative guard: empty-audiences check in `Registry::get` — `crates/auth/src/oidc.rs:499-501`
The only reachable path with a non-empty check needed is `for_shop`, and the DB already enforces `CHECK (cardinality(audiences) > 0)` (`crates/db/migrations/20261221040000_shop_identity_providers.sql:6`); `OidcConfig::from_parts` also rejects empty audiences.
**Optional cut:** remove the guard (and the assertion at `oidc.rs:566-571`). It's two lines and defensive, so I'd call this borderline — only worth it if you also drop the matching test lines; otherwise leave it.

## Checked and deliberately *not* flagged

- **`with_userinfo_ttl` / `with_jwks_max_age` / `with_jwks_min_refresh`** (`oidc.rs:210-228`): test-only knobs, but `tests/oidc.rs` (an integration test) genuinely uses all three to make TTL/rotation tests deterministic. Gating them would require a cargo feature — more engineering than the three setters. Keep.
- **`tolerance_secs` / `oidc_webhook_tolerance_secs`**: wired end-to-end (`core/src/config.rs:61,100` → `zitadel_hook.rs:65`); the `0 = off` branch is exercised in `revoke.rs` tests. Keep.
- **`create_session` vs `create_idp_session`** (`token.rs:42-63`): the wrapper is one line over the private `insert_session`; merging them would push `Option<(&str,&str)>` into four call sites. Keep.
- **`IdentityLinker` trait with boxed future** (`extract.rs:28-38`): ugly but necessary — auth cannot depend on the customer crate, and `dyn` + `async fn` isn't stable. Keep.
- **`OidcBearer`/`Option<OidcBearer>` via `FromRef`**: consumed by `payments` and `api` state; keep.
- **comma-split parsing repeated in `OidcConfig::from_parts`, `Policy::parse`, `Registry::new`**: similar but each carries different validation; a shared helper would save ~3 lines and add a coupling. Not worth it.

## Out-of-scope note (justfile/workflow)

- `.github/workflows/rust.yml:41` comment says "2 of 10 shards hit the 90 min timeout" while the matrix is now 16 shards and `timeout-minutes: 150` — stale comment, worth a one-word fix if you touch the file.

Everything else in `crates/auth` is behavior I'd leave alone.

_exit=0 elapsed=169s_

## crates/catalog

# Over-engineering review: `crates/catalog` (+ `crates/db` roots)

## 1. `variants::generate` is dead production code — tests are its only callers
- **`crates/catalog/src/variants.rs:12-25`** (`generate`), plus its tests at `variants.rs:129-161` and the whole file **`crates/catalog/tests/variant_props.rs`**.
- Nothing in `crates/api` (or anywhere else) calls `generate` — there is no bulk-variant-creation endpoint; variants are added one at a time via `repo::add_variant`. The function exists purely to be property-tested.
- **Cut:** `generate`, the two unit tests that exercise it, `tests/variant_props.rs`, and the `proptest` dev-dependency (`crates/catalog/Cargo.toml:23`).
- **Why safe:** no production caller exists (verified by grep across the workspace). `validate` coverage survives via the JSON fixture test and the remaining unit tests in `variants.rs`. If you want to keep the two *validation* property cases (`duplicates_rejected`, `foreign_value_or_arity_rejected`), rewrite them as plain `#[test]` fns with fixed inputs — the fixture file already covers the same rules.

## 2. Unused / redundant dependencies
- **`crates/catalog/Cargo.toml:25-27`** — `http-body-util` and `tower` dev-deps are used by nothing in the crate (only `variant_props.rs` exists as an integration test and imports neither). `serde_json` is re-listed under `[dev-dependencies]` but is already a normal dependency, which tests can use automatically. Delete all three lines.
- **`crates/db/Cargo.toml:16-17`** — same story: `http-body-util` and `tower` dev-deps are unused by `crates/db/tests/rls.rs` (it only uses `sqlx::test` + core). Delete.
- **Why safe:** cargo dev-deps that no test imports cost nothing functionally, only build-graph time and confusion; removing them cannot break compilation.

## 3. `escape_like` is `pub` but crate-internal
- **`crates/catalog/src/repo.rs:398`** — the only callers are `list_products` in the same file and the `#[cfg(test)]` module at `repo.rs:658-666`. No other crate references it.
- **Cut:** drop `pub` (keep `#[must_use]`).
- **Why safe:** grep confirms zero external callers; visibility reduction is non-behavioral.

## 4. `Page<T>` is a generic with one instantiation
- **`crates/catalog/src/model.rs:223-227`** — `Page<T>` is only ever `Page<Product>` (`repo.rs:350`, `api/admin.rs:454/459`, `api/storefront.rs:76/81`).
- **Simplify:** make it concrete (`items: Vec<Product>`), or leave it — it's 3 lines, so this is the lowest-priority item. The generic anticipates other paginated resources that don't exist.

## 5. `add_variant` fabricates fake input structs just to call `validate`
- **`crates/catalog/src/repo.rs:170-196`** — to re-run `variants::validate`, the code reconstructs `Vec<OptionInput>` from `ProductOption` and a `Vec<VariantInput>` of existing variants filled with placeholder junk (`price_minor: 0`, `weight_g: 0`, `track_inventory: true`, `title: None`...). The new variant is then cloned into the vector solely for validation.
- **Simplify:** the rules `validate` actually applies here are "each variant names one existing value per option, in order, and no combination is duplicated" — that could be checked directly against `&[ProductOption]` + the existing `Vec<Vec<String>>` combo list, deleting ~25 lines of dummy-struct construction.
- **Why safe:** the SQL lookup at `repo.rs:197-208` already resolves values per position; the placeholder fields (`price_minor: 0` etc.) are never read by the option-combination/SKU rules that matter for this path. (Note: this one is a refactor, not a deletion — keep or drop at your discretion.)

## 6. `ProductStatus::parse`'s silent `_ => Draft` fallback
- **`crates/catalog/src/model.rs:28-34`** — unknown DB strings silently become `Draft`, and `as_str`/`parse` manually reimplement the `#[serde(rename_all = "snake_case")]` the enum already derives.
- **Simplify:** the column is `CHECK (status IN ('draft','active','archived'))` (`crates/db/migrations/20261209000002_catalog.sql:7`), so the fallback arm is unreachable — an exhaustive match with `_ => unreachable!()` (or `Self::Draft` with no comment ceremony) is equally correct and stops the enum from lying about corrupt data. Optional; behavior on valid data is identical.

## 7. Defensive `try_from` noise in `list_products`
- **`crates/catalog/src/repo.rs:373-380`** — `limit` is `unwrap_or(50).clamp(1, 250)` two lines earlier, so `usize::try_from(limit).unwrap_or(usize::MAX)` and `i64::try_from(rows.len()).unwrap_or(i64::MAX)` cannot fail. `limit as usize` / `rows.len() as i64` say the same thing with no false "this might overflow" signal.
- **Why safe:** the clamp makes the conversions total; identical results.

## 8. Minor: three mutation-testing recipes in the justfile
- **`justfile`** — `mutants` (fixed file list), `mutants-db` (fixed file list), and `mutants-diff` (the CI PR gate) all exist. `mutants` and `mutants-db` maintain hardcoded per-crate file lists (`mutants_files`, `mutants_db_files`) that must be updated whenever files move; `mutants-diff` is what CI actually runs. If the local variants aren't used in practice, they're a maintenance knob nobody needs — but they're documented local conveniences, so only cut if you confirm nobody runs them.

## Not worth changing
- The SQL in `repo.rs` (the keyset/collection query looks gnarly but every branch is exercised), `hydrate`'s batching, `DbResultExt`, the migrations, and the CI workflows are all justified — nothing speculative found there.
- `CollectionDetailQuery`, `NewMedia`, `media_keys`/`delete_media` all have live API callers.

**Biggest win:** finding #1 — ~200 lines of production+test code and one dev-dependency exist solely to property-test a cartesian product generator no endpoint uses.

_exit=0 elapsed=161s_

## crates/inventory

# Over-engineering review — `crates/inventory`

Scope read: `crates/inventory/Cargo.toml`, `src/lib.rs`, `src/alloc.rs` (no tests/ or migrations/ in this crate); `crates/db` (lib.rs, migration `20261209000003_inventory.sql`), root `justfile`, `.github/workflows/rust.yml`. All public fns are called from `api`, `cart`, `order`, `catalog` — none are dead API surface.

## Worth cutting

### 1. Five unused dependencies — `crates/inventory/Cargo.toml:13,15,19,22,23-24`
`serde_json`, `thiserror`, `validator`, and dev-deps `http-body-util`, `tower` are never referenced anywhere in `src/` (only two files exist: `lib.rs`, `alloc.rs`; grep finds zero hits). `serde_json` is even listed twice (deps line 13 and dev-deps line 24). **Cut all five.** Removing an unreferenced dependency cannot change behavior; it only shrinks the dependency graph.

### 2. Dead `incoming` field/column — `src/lib.rs:59`, SELECT lists at `src/lib.rs:158,188`; `crates/db/migrations/20261209000003_inventory.sql:35`
`inventory_levels.incoming` is **never written** by anything in the workspace (grep: only reads and the migration). It is permanently 0. **Cut** the `Level.incoming` field, the two `l.incoming` select-list entries, and (in a follow-up migration) the column. Speculative scaffolding for a feature that doesn't exist; the only "behavior change" is an always-zero field disappearing from JSON.

### 3. `LEVEL_SELECT` + `AssertSqlSafe(format!(…))` — `src/lib.rs:174-182`
`AssertSqlSafe` guards against SQL injection, but the `format!` interpolates nothing user-controlled — it only concatenates a `const &str` with a literal `WHERE … $1`. And `LEVEL_SELECT` is used exactly once. **Replace with a single literal `query_as` string and delete the const and `AssertSqlSafe`.** This is guarding yourself against future-you with a runtime-checked wrapper where a normal `let sql = "…"` comment suffices; behavior identical.

### 4. `take_back`'s second return value is never used — `src/alloc.rs:44-61`, caller at `src/lib.rs:293`
`give_back` does `let (parts, _never_committed) = alloc::take_back(...)`. The remainder is discarded at the only call site, so the `(Vec, i32)` tuple plus the 4-line comment explaining the caller's semantics is indirection nobody consumes. **Make `take_back` return just `Vec<(Uuid, i32)>`** and trim the remainder asserts from the `take_back_in_order_with_remainder` test. Pure internal signature change; behavior identical.

### 5. Duplicated conflict message — `src/lib.rs:252` and `src/lib.rs:309` (minor)
`format!("insufficient inventory for variant {variant}")` is constructed in two places (`commit`'s `ok_or_else` and `insufficient()`'s `map_err`). Minor duplication; if you keep the wrapper, at least have one call site reuse the other's string via a tiny `fn insufficient_msg(variant) -> Error` helper. Behavior-neutral either way; lowest priority.

## Checked, not worth changing

- **`Reason::as_str` vs `serde(rename_all)`** (`src/lib.rs:18-39`): duplicates the serde naming, but the alternative (strum) adds a dependency — keeping the six-arm match is the *more* boring choice.
- **`Reason::Restock`**: no internal caller, but it's reachable via the admin adjust endpoint request body (`crates/api/src/admin.rs:701-720` rejects only the three order reasons), so it isn't dead.
- **`ensure_level`'s `EXISTS` pre-check** (`src/lib.rs:226-234`): the composite FK on `inventory_levels` already rejects unknown/foreign locations, but the pre-check exists to surface `NotFound` instead of the FK's `invalid` — a deliberate error-code choice; deleting it would change API behavior.
- **`alloc::allocate` oversell `find`** (`src/alloc.rs:31-36`): looks like it could check `out.first()` instead, but the first level may legitimately be absent from `out` (zero/negative stock), so the search is correct, not speculative.
- **justfile / rust.yml**: inventory-relevant bits are just the `mutants` file list (`alloc.rs` — appropriate for pure logic) and `api-test`; nothing inventory-specific to cut. `crates/db` files read show no inventory-related over-engineering.

**Summary:** items 1–4 are the real cuts (unused deps, dead column, self-inflicted SQL-safety ceremony, unused return value); the rest of the crate is already fairly boring.

_exit=0 elapsed=145s_

## crates/customer

# Over-engineering review: `crates/customer`

I read `crates/customer/Cargo.toml`, `src/lib.rs` (the crate has no `tests/` dir), the customer migrations in `crates/db/migrations`, the root `justfile`, and `.github/workflows/rust.yml`.

## Verdict

The Rust source is genuinely lean — every `pub` item in `lib.rs` has a live caller (`api/src/admin.rs`, `api/src/storefront.rs`, `api/src/lib.rs`, `order/src/lib.rs`), there are no traits/generics, no unused config knobs, and no dead branches. The only real findings are in `Cargo.toml`.

## Findings

### 1. Unused dependencies — `crates/customer/Cargo.toml:13` and `:15`
- `serde_json` (line 13) and `thiserror` (line 15) are declared but never referenced anywhere in the crate (`src/lib.rs` is the only source file; it uses `commercerack_core::Error`, not `thiserror`, and never touches JSON).
- **Cut both lines.** Safe: nothing in the crate references either crate; cargo will still build the workspace identically.

### 2. Entirely dead `[dev-dependencies]` block — `crates/customer/Cargo.toml:21–25`
- The crate has **no tests at all** (no `tests/` dir, no `#[cfg(test)]` in `lib.rs`), yet it declares `http-body-util`, `tower`, and a *second* `serde_json`. This block is copy-pasted boilerplate — the same `http-body-util`/`tower` pair appears in 11 other crates' Cargo.tomls.
- **Delete the whole `[dev-dependencies]` section.** Safe: dev-deps are only compiled for tests/examples/benches of this crate; with zero test targets they contribute nothing but compile-graph weight. (If a test is added later, re-add the specific dep then — that's the "make it boring" fix.)

### 3. Minor: duplicated conflict-error string — `crates/customer/src/lib.rs:122` and `:171`
- The literal `"this sign-in is already linked to another account"` appears twice in `sign_in_oidc`. Could be a `const`. **Optional** — two occurrences of a short string is below the bar for extracting anything; noting it only for completeness.

## Explicitly NOT findings (checked, left alone)

- **`authenticate`'s `map_or((None, None), …)` (lib.rs:82)** — looks like needless indirection, but it deliberately runs `password::verify_async` even when no row exists, keeping verification time constant so a missing email can't be probed by timing. Deleting it would change observable behavior (timing side-channel). Keep.
- **The second `SELECT customer_id FROM customer_identities` + repeated link check in `sign_in_oidc` (lib.rs:165–175)** — duplicates an earlier query/check, but the comment documents why: a concurrent-first-sign-in race needs a fresh-statement re-read under READ COMMITTED. Behavior-preserving only as written. Keep.
- **`COLS` + `format!` + `sqlx::AssertSqlSafe` repeated in 4 queries** — it's the minimal way to share one column list with `query_as`; a macro or `query_as!` would add machinery, not remove it.
- **`add_address`'s `has_any` EXISTS + conditional demote UPDATE** — both statements are needed for the "first address becomes default / demote previous default" semantics enforced by the partial unique index `customer_addresses_one_default` (migration `20261209000004_customers.sql`). No dead logic.
- **`list`'s `limit.clamp(1, 250)`** — one hardcoded bound, not a config knob.
- **Migrations, `justfile`, `rust.yml`** — the customer migrations are minimal (each adds exactly what the SQL uses); CI recipes are all invoked by `rust.yml` or documented workflows. Nothing customer-specific to cut.

**Bottom line:** delete the 2 unused deps and the 5-line dead dev-deps block in `crates/customer/Cargo.toml`; everything else in the crate is already as boring as it gets.

_exit=0 elapsed=107s_

## crates/cart

# Over-engineering review — `crates/cart` (+ cart bits of `crates/db`, root `justfile`, `.github/workflows/rust.yml`)

Overall this crate is already lean: ~450 lines, no traits, no generics, pure pricing module properly separated and property-tested. What follows is short.

## Findings

### 1. Unused dependencies — `crates/cart/Cargo.toml`
- **`thiserror` (line 15)** — the crate defines no error types; it uses `commercerack_core::Error`. Delete.
- **`serde_json` (lines 13 and 30)** — listed in *both* `[dependencies]` and `[dev-dependencies]`, and never referenced anywhere in `src/` or `tests/` (verified by grep). Delete both.
- **`tower` + `http-body-util` (lines 28–29, dev-deps)** — the only test is `pricing_props.rs`, which uses just `proptest`, `uuid`, `commercerack_cart`, `commercerack_core`. Delete both.
- **Why safe:** no `use` of any of these exists in the crate; `cargo build` proves it. Also removes a duplicate entry (`serde_json` twice).

### 2. `pub const MAX_QTY` — `crates/cart/src/lib.rs:24`
- Used exactly once (`lib.rs:441`, the `least(...)` upsert cap), and the same `1000` is re-hardcoded in the `#[validate(range(...))]` attrs (lines 94, 100) and the DB `CHECK (quantity <= 1000)`. Nothing outside the crate references it (grep: only these two hits repo-wide).
- **Cut:** drop `pub` (make it crate-private) or delete the const and bind `1000` literally to match the validator/DB literals. Behavior identical; removes a `pub` surface nobody consumes and reduces the illusion that 1000 is centralized when it isn't.

### 3. `c.usable(now)` evaluated twice per card — `crates/cart/src/lib.rs:389–407`
- `applied_gift_cards` calls `c.usable(now)` once building the `usable: Vec<i64>` (line 392) and again extracting the message (line 404).
- **Simplify:** collect `Vec<Result<i64, String>>` once and derive both the amount list and messages from it. Pure function, `now` already captured once — byte-identical behavior.

### 4. `totals` computed twice to get the same `total` — `crates/cart/src/lib.rs:271–275`
- `before_cards = totals(..., Money::zero(currency))` is built only to read `.total`; the grand total is recomputed identically on the next line's `totals(..., tender)`.
- **Simplify (minor):** compute `total` once — `discounted(subtotal, discount)?.checked_add(ship)?.checked_add(tax.total)?` — cap the allocation against it, then call `totals(...)` once for the struct (it re-validates tender ≤ total anyway). `totals`/`discounted` are pure and deterministic, so output is unchanged. Low priority: the current form is readable and each call is O(1).

### 5. 9-field tuple + `#[allow(clippy::type_complexity)]` — `crates/cart/src/lib.rs:209–245`
- The lines query decodes into an anonymous 9-tuple, then the closure destructures all 9 names (`_weight` included) under a clippy allow.
- **Simplify:** a small `#[derive(sqlx::FromRow)] struct LineRow { ... }` (the file already does exactly this pattern for `CartRow`, lines 131–141) removes the `#[allow]`, the destructuring block, and the unnamed-field errors. Same SQL, same behavior — it deletes code, not adds an abstraction.

### 6. Decorative proptest case — `crates/cart/tests/pricing_props.rs:45–50`
- `subtotal_overflow_is_error` runs proptest over `n in 2usize..5` — a deterministic 3-value domain, i.e. a plain loop. The saved regression (`pricing_props.proptest-regressions`) shows it shrank to the fixed point `n = 2` anyway.
- **Cut:** rewrite as a plain `#[test]` asserting the `n = 2` case (or a 2..5 loop). Same coverage, less ceremony. Keep the other four property tests; they use real ranges.

### 7. Duplicated SELECT column list — `crates/cart/src/lib.rs:169–178`
- `row()` writes the identical ~100-char column list twice, differing only by the trailing `FOR UPDATE`. Borderline: **may keep** — two full SQL literals are auditable and `sqlx`-idiomatic. If you touch it anyway, build one string plus `if lock { " FOR UPDATE" }`. Flagging for completeness, not strongly recommending.

### 8. Dead columns (schema, not code) — `crates/db/migrations/20261209000005_cart_orders.sql:19`, `.../20261214002300_discounts_gift_cards.sql:73`
- `cart_lines.updated_at` and `cart_gift_cards.updated_at` are never read or written (`touch` only updates `carts.updated_at`; `attach`/`detach` never set them). Grep confirms no reader anywhere.
- **Cut (when convenient):** they're speculative. Migrations are append-only history, so the safe move is simply *not to propagate the pattern* to new tables rather than writing a drop-migration. Zero behavior risk either way.

## Not flagged (checked, fine)
- `AppliedDiscount.discount_id` (`#[serde(skip)]`): consumed by `order/src/lib.rs:169` — not dead.
- `discount_codes: Vec<...>` for a "v1, at most one code" cart is speculative generality, but collapsing to `Option` changes the JSON wire format — a behavior change, so out of scope by your own rule.
- `pricing.rs` — pure, tiny, property-tested, in the mutation-testing set (`justfile` `mutants_files`); nothing to cut.
- `justfile` / `rust.yml`: the cart entries (`mutants_files`, `mutants_db_files`, the 16-shard `mutants-diff`) are infrastructure, and cart code is covered by both; I'd leave them alone for this review's purposes.

**Bottom line:** item 1 (deps) is the only clear-cut delete; items 2–5 are small safe simplifications; 6–8 are low-priority.

_exit=0 elapsed=180s_

## crates/order

# Over-engineering review: `crates/order` (+ db/justfile/CI context)

Overall this crate is refreshingly boring: one `lib.rs`, one pure state machine, raw SQL, no traits/generics/feature flags. The state machine (`state.rs`) and its property tests earn their keep. Most findings are small; nothing structural needs to be torn out.

## Findings

### 1. Unused dependencies in `crates/order/Cargo.toml`
- **`crates/order/Cargo.toml:16,20`** — `thiserror` and `validator` are declared but never used: no `#[derive(Error)]`, no `Validate`/`validator` derives anywhere in `src/` (grep-verified; errors come from `commercerack_core::Error`). **Cut both lines.** Safe: compile fails nothing, `cargo clippy`/`cargo tree` confirm no usage.
- **`crates/order/Cargo.toml:31-32`** — dev-deps `http-body-util` and `tower` are unused. The crate's only test file (`tests/financial_props.rs`) uses just `proptest`/`proptest_state_machine`. **Cut both.** Dev-deps don't leak to dependents, so nothing else can break.
- **`crates/order/Cargo.toml:33`** — `serde_json` listed again under `[dev-dependencies]` after already being a regular dependency (line 12). **Delete the duplicate entry.** Behavior identical.

### 2. `pub` surface nothing consumes — `crates/order/src/lib.rs`
- **`lib.rs:703` `pub fn may_pay`** and **`lib.rs:771` `pub fn becomes_paid`** — both are only called from within this crate (`authorize_payer`, `record_payment`) and from the in-crate `#[cfg(test)] mod tests`. Grep across the workspace shows no external callers (only docs mention them). **Drop the `pub`** (keep `#[must_use]` and the tests, which are in the same module tree and still compile). Safe: `api`, `jobs`, `payments` depend on the crate but never import these names. This shrinks the public API without touching behavior.

### 3. Speculative parameter — `insert_address` `kind` (`crates/order/src/lib.rs:370`)
`insert_address` takes a `kind: &str`, but the only call site passes `"shipping"` (`lib.rs:155`) and the only read side (`hydrate`) hard-codes `kind = 'shipping'`. The "billing address later" generality is speculative. **Inline the constant or drop the parameter** and bind `"shipping"` directly. Safe: identical SQL, one call site, one reader.

### 4. Duplicated serialization table — `FinancialStatus::as_str` (`crates/order/src/state.rs:19-30`)
The 7-arm `match` manually restates what `#[serde(rename_all = "snake_case")]` already encodes. It's small and the `status_roundtrip` test pins it, but it is a second source of truth. Two boring options: keep as-is (fine — a strum dep would be worse), or if you touch it anyway, derive it once. **Lowest priority; only flagging the duplication.** Not worth a change on its own.

### 5. Not findings (deliberately left alone)
- **`state.rs` state machine + `tests/financial_props.rs` reference model duplicating `apply`** — that duplication *is* the point of property-based reference modeling; the fixture-driven test (`state.rs:163`) and the two proptests cover different scopes (transition table, single-event invariants, sequences, overflow). Keep.
- **Placeholder sequence + `assign_number`** (`lib.rs:126-129, 165-177`) — looks odd, but it's a documented lock-ordering optimization for per-shop order numbers. Behavior-essential; keep.
- **`emit`/`event`/`annotate` helpers** — thin, each used 4+ times, and `annotate` is the crate's boundary for the payments worker (`crates/payments/src/ledger.rs:329,381,475`, `sweep.rs:233`). Keep.
- **`OrderQuery` knobs (`limit`/`before`/`financial_status`/`status`)** — all bound in `list()` and all wired to `crates/api/src/{admin,storefront}.rs:785,342`. No dead config.
- **10-tuple with `#[allow(clippy::type_complexity)]` in `hydrate` (`lib.rs`)** — ugly, but replacing it with a `FromRow` struct adds code for no behavior gain; not worth it.
- **justfile / `.github/workflows/rust.yml`** — every recipe the workflow invokes (`rust-ci`, `workflow-policy`, `api-test`, `mutants-diff`) exists and is referenced; the mutants file lists include `crates/order/src/state.rs` and `crates/order/src/lib.rs`, which match reality. Nothing order-related to cut. (The `stripe-*`/`godot-*`/`giveaway-*` recipes are demo tooling outside this crate's scope.)

## Summary
The crate is close to minimally engineered. The only concrete cuts are the **4 unused/duplicated Cargo.toml entries** (#1), **de-`pub` two functions** (#2), and **inlining the `kind` parameter** (#3). Everything else is either load-bearing or already as boring as it gets.

_exit=0 elapsed=131s_

## crates/discount

# Ponytail review: `crates/discount` (+ justfile, rust.yml, crates/db)

Overall this crate is in good shape — mostly plain functions and SQL. Four things are worth cutting; the rest is fine.

## Findings

### 1. `Rule` struct + `DiscountCode::rule()` — a hand-copied 9-field subset of a type in the same crate
- `crates/discount/src/lib.rs:43-55` (`Rule`), `crates/discount/src/repo.rs:39-52` (`rule()`)
- `Rule` is `DiscountCode` minus `id`/`code`/timestamps, with `product_scoped` just being `!product_ids.is_empty()`. The only reason for the split is "keep `amount` pure"; but both types live in the *same crate*, and `DiscountCode` is a plain data struct with no DB coupling.
- **Cut:** delete `Rule` and `rule()`; make `amount(r: &DiscountCode, …)` and compute `r.product_scoped` as `!r.product_ids.is_empty()` inline (~40 lines gone, one less struct to keep in sync when fields are added).
- **Safe:** `Rule` is only used by `amount`, `repo.rs:324`, `cart/src/lib.rs:352`, and the test helper in `tests/rules.rs:13` — all in-repo. No behavior change: the mapping is field-identical.

### 2. Dead defensive branch in `amount` (percentage)
- `crates/discount/src/lib.rs:141`: `i64::try_from(i128::from(sub) * bps / 10_000).unwrap_or(sub)`
- With `bps ≤ 10_000`, `sub*bps/10_000 ≤ sub ≤ i64::MAX` — the `try_from` **cannot fail**. The `.unwrap_or(sub)` fallback is unreachable dead code.
- **Simplify:** `((i128::from(sub) * bps) / 10_000) as i64`. The `r.value.clamp(0, 10_000)` on line 140 is worth keeping (pure fn, cheap), but this branch adds nothing.

### 3. `backfill_once_keys` — a one-time data fix that will live in the codebase forever
- `crates/discount/src/repo.rs:388-446`, called at every server boot from `crates/server/src/main.rs:77`
- ~60 lines: marker table, per-shop RLS txs, advisory lock, collision-skip UPDATE. It repairs rows written before `email_key` canonicalisation — a bug window that has since closed. Once every deployed instance has run it once, it is permanently dead weight that runs at startup and needs its own DB test (`tests/backfill.rs`).
- **Cut:** delete (plus the `data_migrations` marker use and the test) after one release cycle post-deploy. Even if you keep it, the per-shop `pg_advisory_xact_lock` (repo.rs:407) is belt-and-braces: the collision-skipping `UPDATE … NOT EXISTS` is idempotent under concurrent replicas, so the lock buys nothing beyond serialising work that would converge anyway.

### 4. Speculative fallback in `From<Row>`
- `crates/discount/src/repo.rs:110`: `Kind::parse(&r.kind).unwrap_or(Kind::Fixed)`
- The DB has `CHECK (kind IN ('percentage','fixed'))` (`crates/db/migrations/20261214002300_discounts_gift_cards.sql:10`), so `parse` cannot fail. Silently coercing a corrupt kind to `Fixed` is the worst of both worlds: hides corruption and guesses a behaviour.
- **Simplify:** `.expect("kind constrained by CHECK")`. Same behavior on every reachable input.

## Looked at, judged fine (no change)

- **`fold()` / `address_key` unicode machinery** (`lib.rs:198-248`): three normalization deps for address keys is exotic, but the tests (`tests/rules.rs:193-238`) show it's deliberate abuse-prevention (homoglyphs, full-width, ß), and it's tested. One nit: `lib.rs:247` case-folds a second time after `lib.rs:236` already did — likely a no-op since skeleton output is ASCII and case-folding is idempotent, but I can't prove it for every confusable, so verify with the fixture tests before removing.
- **`COLS` + `sqlx::AssertSqlSafe(format!(…))`** (repo.rs:118): hacky, but it's the boring way to share a column list without `query!` macros. Fine.
- **`Row` → `DiscountCode` duplication** (repo.rs:87-116): annoying but load-bearing (`kind` as `String` for lenient decode; citext cast). Not worth churn.
- **`used_by`/`used_at` vs `redeem`'s SQL guards**: apparent duplication, but the SQL conditions in `redeem` exist for atomicity and the pre-checks exist for shopper-facing messages in `cart/src/lib.rs:353-368`. Keep.
- **`release_order` loop** (repo.rs:362-377): a loop of UPDATEs is more boring than a `FROM (… count(*) …)` rewrite. Keep.
- **`justfile` / `.github/workflows/rust.yml`**: three mutants recipes look redundant but each has a distinct role (pure run, PR diff gate, DB-bound run); CI uses only the diff gate. Nothing to cut.
- **Trivial test gap** (not over-engineering, but noticed): `Ineligible::AddressRequired` is the one variant missing from the Display-message loop in `tests/rules.rs:96-124`.

_exit=0 elapsed=175s_

## crates/giftcard

# Over-engineering review: `crates/giftcard` (+ db migration, justfile, rust.yml)

Overall this crate is small and mostly boring. Only a handful of things are worth cutting.

## Findings

### 1. `src/lib.rs:22-29` — `generate_code` has a needless byte→String→Vec→join pipeline
```rust
let raw: Vec<u8> = (0..16).map(|_| SAFE[...]).collect();
raw.chunks(4).map(|c| String::from_utf8_lossy(c).into_owned())...join("-")
```
Collecting into `Vec<u8>`, chunking it, running each ASCII chunk through `String::from_utf8_lossy`, collecting again into `Vec<String>`, then joining — three intermediate collections and a lossy conversion for known-ASCII bytes. Simplify to one pass, e.g. build a 16-char `String` from the random symbols directly, then format `&s[..4]-&s[4..8]…` (or insert dashes). Behavior identical; `tests/props.rs::codes` covers the format and is the safety net.

### 2. `src/repo.rs:279` — `allocate` used for a single card
```rust
let take = crate::allocate(want_minor, &[c.balance.amount_minor])[0];
```
Allocating a one-element vec, indexing `[0]`, is just `want_minor.max(0).min(c.balance.amount_minor)`. `redeem` reaches this only after `usable()` proved the balance > 0, so the `max(0)`/`min` semantics are the same. Cuts a heap alloc and an index; pure logic is still property-tested for the multi-card path in `cart`. (Lowest-priority item — arguably fine as-is for reusing the tested function.)

### 3. `src/repo.rs:159-183` — `get` decodes transactions into a 6-tuple + `#[allow(clippy::type_complexity)]`
The crate already uses `FromRow` structs (`Row`) everywhere else; here it suppresses a lint instead. Replace the tuple with a small `#[derive(sqlx::FromRow)]` row struct (or decode directly into a struct mirroring the columns). Removes the `allow` attribute and is the same pattern as the rest of the file; `sqlx` compile-time column checking actually works better with named rows than positional tuple decoding.

### 4. `src/repo.rs:323-331` — `for_cart` cleverly string-mangles `COLS` to prefix columns
```rust
COLS.split(", ").map(|c| format!("g.{c}")).collect::<Vec<_>>()...join(", ")
```
Splitting a column-list constant on `", "` and re-joining with a `g.` prefix is cute and brittle (breaks if `COLS` ever gains a space or a function call). Since every column of `Row` comes from `gift_cards`, `SELECT g.* FROM cart_gift_cards cg JOIN gift_cards g …` decodes fine (`sqlx::FromRow` ignores extra columns), or just duplicate the prefixed list once. Either way, delete the split/map/join machinery.

### 5. `src/repo.rs:224-235` — `set_active` writes then re-selects
`UPDATE … ; rows_affected()` then `row(tx, id, false)` re-reads the row it just wrote. A single `UPDATE gift_cards SET active = $2 WHERE id = $1 RETURNING {COLS}` with `.map(card)` + `.ok_or(Error::NotFound)` gives identical behavior with one round trip and no second query path. (Minor; keep the two-query version if you prefer it, it's not wrong.)

## Checked and fine (no action)

- **No dead public API**: every `pub` fn (`issue`, `list`, `get`, `find_by_code`, `adjust`, `set_active`, `redeem`, `refund_order`, `attach`, `detach`, `for_cart`, `usable`, `generate_code`, `normalize`, `hash`, `last4`, `allocate`) has a caller in `cart`, `order`, or `api/src/admin_promo.rs`; `normalize` is pub only so the integration test can exercise it directly — acceptable.
- **No unused config knobs** for gift cards anywhere (no env vars, no feature flags).
- **Migration** (`crates/db/migrations/20261214002300_discounts_gift_cards.sql`) is minimal: 3 tables, two supporting indexes both used by the queries in `repo.rs`. Nothing speculative.
- **Validation duplication** (`initial_minor > 0` in Rust and SQL CHECK) is cheap friendly-422 vs. DB backstop — leave it.
- **`justfile` / `.github/workflows/rust.yml`**: giftcard only appears in the mutation-testing file lists, which CI actively consumes; nothing gift-card-specific to cut there.
- `refund_order`'s `saturating_add` and the `HAVING sum < 0` double-refund guard are cheap correctness, not gold-plating.

None of the findings change behavior; all are covered by existing tests (`tests/props.rs`, `crates/api/tests/api.rs`).

_exit=0 elapsed=141s_

## crates/payments

# Over-engineering review: `crates/payments` + `crates/db` (+ root justfile, `rust.yml`)

The crate is mostly lean for what it does (Stripe webhooks + money reconciliation is inherently fiddly). Findings, smallest-surface first:

## Findings

**1. Unused dependency — `crates/db/Cargo.toml:13`**
`tracing.workspace = true` appears nowhere in `crates/db/src` or `crates/db/tests`. Delete the line. Safe: `cargo check` proves nothing references it.

**2. Write-only `livemode` — `crates/payments/src/ledger.rs:23`, `ledger.rs:88`, `crates/payments/src/http.rs:208`**
`NewIntent.livemode` is bound into `payment_intents.livemode` (migration `20261214002000_payments.sql`) but never read by any query in the workspace (only `pi.livemode` at the write site). Cut the field, the bind, and the `livemode: pi.livemode` in `http.rs`. Safe: no reader exists; the DB column can stay (or be dropped in a later migration) without touching behavior. This is the one clear "dead code" item.

**3. Hand-rolled `Arc` clone dance — `crates/payments/src/http.rs:59-67`**
`PaymentsState::with_oidc` manually reconstructs `Inner` field-by-field after `Arc::try_unwrap`. `Arc::unwrap_or_clone(self.0)` (or `Arc::get_mut`) does exactly this, and `Inner` could get `#[derive(Clone)]`-free simplicity back. ~7 lines cut, identical semantics; the only caller is `server/src/main.rs:148`.

**4. `Owed` struct + `outstanding()` + its test — `crates/payments/src/sweep.rs:48-61`, tests `sweep.rs:~252`**
`Owed` carries a 5-field struct whose sole method is `due - requested`, and the "test" asserts subtraction. The sibling `open` query two screens up already uses a plain tuple. Fold `Owed` into a tuple (as `open` does) and inline `o.due - o.requested` in `refund()`. Safe: private type, no external consumers; the deleted test tests nothing but arithmetic.

**5. Unnecessarily `pub` items — `crates/payments/src/lib.rs:26`, `crates/payments/src/status.rs:25`**
`stripe_client` and `IntentStatus::is_terminal` are `pub` but only used inside the crate (grep across workspace: `http.rs`, `sweep.rs`, `status.rs` only). Make both `pub(crate)`/private. Safe: no cross-crate callers.

**6. Duplicated test helper — `crates/payments/tests/http.rs:529` vs `:1009`**
`lost_dispute_refunds_order` builds a local `dispute` closure that duplicates the file-level `dispute(pi_id, dp, status, amount_minor)` fn defined later in the same file. The closure could call the fn. Safe: test-only, identical struct.

## Looked at, deliberately not flagged

- `config.rs` manual `Debug` (secrets redaction), `stripe_api_base`, `payments_capture` — all read by real code (`create_intent`, `GET /config`, tests, `jobs`).
- `DbResultExt` in `crates/db` — one-trait sugar used workspace-wide; boring enough.
- The `defer`/`replay_deferred`/regression machinery in `ledger.rs` — complex, but each piece is exercised by a distinct integration test (`refund_before_capture_is_replayed_after_capture`, `out_of_order_cumulative_refund_does_not_regress`); not speculative.
- `justfile` and `rust.yml` — the 16-shard mutants matrix is heavy but justified by the timeout note in its own comment; nothing cuttable without weakening the gate.

No speculative traits/generics found: the only generic (`storefront_routes<S>`) is forced by `OpenApiRouter`, and `FromRef<PaymentsState>` impls are required by axum extractors.

_exit=0 elapsed=174s_

## crates/shipping

# Ponytail review — `crates/shipping` (+ db/CI context)

The crate is mostly boring already: pure `quote()` in `lib.rs`, plain CRUD in `repo.rs`, one proptest file, no traits, no generics, no config knobs. Four things are worth cutting.

## Findings

### 1. Dead code: `get_rate` — `crates/shipping/src/repo.rs:186-197`
**Cut:** delete the whole function.
**Why safe:** I grepped the entire workspace — no callers anywhere. `admin_shipping.rs` uses `list_rates`/`create_rate`/`update_rate`/`delete_rate`; `cart` uses `quote_for`; `order` uses `any_rates`. `get_rate` is pure speculative API ("might need to fetch one rate later") — nothing fetches a single rate.

### 2. `format!` + `AssertSqlSafe` + column constants — `repo.rs:106-108` and all 8 query sites (131, 142, 158, 178, 188, 202, 223)
**Cut:** drop `sqlx::AssertSqlSafe(format!(...))` and the `{ZONE_COLS}`/`{RATE_COLS}` interpolation; use plain string literals (or `concat!("SELECT ", ZONE_COLS, " FROM shipping_zones ...")` if you want to keep the constants for the 3× repetition).
**Why safe:** every interpolated token is a compile-time constant — there is zero runtime input, so `format!` and the safety wrapper buy nothing. Note the code already uses the *unchecked* `AssertSqlSafe` path, so it gets no compile-time query verification either; the ceremony has no benefit at all. Behavior is byte-identical SQL.

### 3. Three-layer delete: `delete_rate`/`delete_zone` → `delete()` helper — `repo.rs:172-174, 240-242, 244-255`
**Cut:** inline the two `DELETE FROM shipping_zones|rates WHERE id = $1` statements into the two public functions and delete the `delete()` helper.
**Why safe:** the helper's only flexibility is the `table: &'static str` parameter, and both callers pass a fixed literal. Inlining removes the `format!`/`AssertSqlSafe` indirection and one hop; identical behavior (`rows_affected == 0 → NotFound`). The `delete_zone`/`delete_rate` public wrappers stay (they're the API surface used by `admin_shipping.rs:79,133`).

### 4. Re-normalizing stored provinces on every comparison — `lib.rs:99`
**Cut:** `normalize_region(p)` → `p` in `zone_matches`.
**Why safe (mostly):** provinces are already normalized on write (`ZoneInput::normalized`, `repo.rs:37-41`), and `quote` normalizes the incoming province once (`lib.rs:118`). The read-side `normalize_region` is idempotent re-work on every rate quote. Caveat: rows inserted outside `ZoneInput` (hand-written SQL/fixtures) bypass `normalized()` — if you care about that, skip this one; it's the weakest of the four.

## Checked and *not* worth changing

- **`RateKind::as_str`/`parse`** (`lib.rs:41-57`): looks like it duplicates serde's `rename_all = "snake_case"`, but the DB column is `text`, so manual conversions are needed for binds; `parse` + roundtrip test is minimal and correct.
- **`zone_matches`' `with_provinces: bool`** (`lib.rs:94`): a flag param, but both rules are 5 lines and the two-pass call in `quote` (province zones win, else country zones) reads fine. Splitting into two functions would be a wash.
- **`list_rates` ORDER BY** (`repo.rs:178`): `quote` re-sorts anyway, so the DB ordering only serves the admin list display — harmless, not worth touching.
- **Duplicate validation** between `RateInput::check` and the migration's `CHECK` constraints (`20261214000001_shipping.sql:15-26`): DB constraints catch 500-class leaks; app checks give 422s. That's defense, not over-engineering.
- **Tests** (`quote_props.rs`, fixture-driven unit test in `lib.rs`): no overlap in what they assert; proptest is used, fixture is used.
- **`crates/db`** (`lib.rs`, `build.rs`, migrations): `map_err` and `DbResultExt` are both genuinely used (6+ direct `map_err` callers in `api`/`discount`); nothing shipping-specific to cut.
- **Root `justfile` / `.github/workflows/rust.yml`**: the shipping-specific bits (`mutants_files` entry for `crates/shipping/src/lib.rs`) are all consumed. Nothing dead found.

Net: ~25 lines deletable (findings 1–3) with zero behavior change; finding 4 is optional.

_exit=0 elapsed=138s_

## crates/tax

# Over-engineering review — `crates/tax` (+ root `justfile`, `.github/workflows/rust.yml`)

Overall this crate is small and mostly boring already. Five things worth cutting, a couple of borderline knobs.

## Findings

### 1. `Row` struct + `From<Row>` is a verbatim copy of `TaxRate` — delete it
- **`crates/tax/src/repo.rs:44-67`** (`COLS`, `struct Row`, `impl From<Row> for TaxRate`)
- `Row` has exactly the same six fields as `TaxRate` (`lib.rs:22-31`). There's no layering reason for the shim: `commercerack-db`/`sqlx` is already a direct dependency of this crate (`Cargo.toml`). Add `#[derive(sqlx::FromRow)]` to `TaxRate` (or a `row` feature-free derive) and drop `Row` + `From`, ~30 lines and four `.map(TaxRate::from)` call sites.
- **Safe:** field names/types are identical; `FromRow` decodes by column name, so the same queries work. Public API of the crate is unchanged.

### 2. `#[serde(default)]` on `province: Option<String>` is a no-op
- **`crates/tax/src/repo.rs:13-15`**
- Serde already treats a missing `Option` field as `None`; `default` changes nothing. (The one on `shipping_taxable` at line 19 *is* meaningful — keep that.)
- **Safe:** delete the attribute; deserialization behavior for missing `province` is identical.

### 3. `country::text AS country` cast is likely dead
- **`crates/tax/src/repo.rs:44`**
- The column is `char(2)` (`crates/db/migrations/20261214000002_tax.sql:5`), which sqlx decodes to `String` fine, and the CHECK constraint guarantees exactly two uppercase ASCII letters. If the cast isn't working around an sqlx BPCHAR decoding quirk, it's noise in every query.
- **Safe after one verification run** (`cargo test --workspace` exercises all four queries): drop the cast and use plain `country`. If sqlx chokes on `char(2)`, revert — but then the CHECK constraint means you could also just relax nothing and keep as-is.

### 4. `rate_bps.max(0)` guard + its property test defend against data the DB cannot store
- **`crates/tax/src/lib.rs:91`**, **`crates/tax/tests/tax_props.rs:110-114`** (`negative_rate_is_zero`)
- Negative bps are rejected twice already: `TaxRateInput::normalized` (`repo.rs:26-28`) and a DB CHECK `rate_bps BETWEEN 0 AND 10000` (migration line 7). The only way to reach the guard is constructing a `TaxRate` by hand, which production never does. This is speculative defense that forces `i128` gymnastics.
- **Safe:** remove `.max(0)` and the test; behavior is unchanged for every input the system can actually produce. (If you'd rather keep `compute` total-by-construction, the current code is fine — but pick one, not two layers.)

### 5. `round_half_even` is `pub` but has no external consumer
- **`crates/tax/src/lib.rs:46-55`**
- Grep shows it's used only inside `compute`, in this crate's own unit test, and in `tests/tax_props.rs`. No other crate calls it. It doesn't need to be part of the public API.
- **Safe:** make it private and move the two `round_half_even` proptests (`half_even_is_nearest`, `half_even_monotone`) into the `#[cfg(test)] mod tests` in `lib.rs`. Shrinks the crate's API surface; no behavior change.

## Borderline knobs (flag, don't necessarily cut)

- **`justfile:36-38, 61-64`** (`mutants_files`/`mutants` and `mutants_db_files`/`mutants-db`): CI only ever runs `mutants-diff`. The two whole-run recipes plus their long file lists are parallel config that duplicates what the diff gate covers. Comments claim local use — if that isn't happening, delete both recipes and the file lists; `mutants-diff -f ...` covers the same ground on demand.
- **`.github/workflows/rust.yml:75-79`**: uploading `mutants.out` from all 16 shard jobs on *every* PR consumes artifact storage; the artifacts only matter when a shard fails. Adding `if: failure()` to the upload step (or dropping it, since logs are retained) is a trivial trim. The 16-shard matrix itself is justified by the comments.

## Explicitly *not* flagged (looked at, kept)

- `COLS` const, `normalized()`, `delete`'s rows-affected check, the sort in `compute`, and the fixture-driven tests — all simple and load-bearing.
- Re-normalization in `compute` (`country.trim()`, `normalize_region`) is defensive but it's what the fixtures pin (`"bc"` case) and it's two cheap calls — boring.
- The property tests as a whole: this is money/tax code under a mutation-testing gate; that's appropriate, not gold-plating.

_exit=0 elapsed=139s_

## crates/events

# Over-engineering review: `crates/events` (+ db migrations, justfile, rust.yml)

The crate is small and mostly tight. Four things are worth cutting; the rest I'd leave.

## Findings

### 1. `for_aggregate` is dead production code — delete it
**`crates/events/src/lib.rs:116-126`**
The doc comment claims "admin timeline / tests", but the admin timeline is actually `Order.events` inside the payload (`crates/order/src/lib.rs:396`), and every other outbox reader (`crates/api/tests/api.rs:128`, `crates/payments/tests/http.rs:248`) queries the table with raw SQL. The only caller of `for_aggregate` is the events crate's own test (`crates/events/tests/outbox.rs:43`) — production code exercising itself.
**Cut:** delete the function; in `publish_is_transactional_and_tenant_scoped`, replace the call with the same `SELECT ... FROM outbox_events WHERE aggregate_id = $1` the other tests already use (the test still proves tenant_tx + RLS scoping). Safe: no production caller exists.

### 2. `Topic`'s `Serialize`/`Deserialize`/`Hash` derives are unused — delete them
**`crates/events/src/lib.rs:17-30` and test at `crates/events/src/lib.rs:133-142`**
Topic never crosses a serde boundary: it's stored as `text` and read back via `Topic::parse` (`jobs/src/lib.rs:78,115`, `notify/tests/render.rs:17`); the serde-visible payload type is `OutboxEvent`, which holds `topic: String`. `Hash` has no consumer either. As a bonus, each `#[serde(rename = "...")]` duplicates the string already in `as_str()` — a third copy of every topic name.
**Cut:** `#[derive(Debug, Clone, Copy, PartialEq, Eq)]`, drop all five `rename` attrs, drop the serde assertions from the unit test (keep the parse round-trip). Safe: grep shows no `serde_json` conversion or map-key use of `Topic` anywhere in the workspace.

### 3. `publish` returns a `Uuid` nobody reads — return `()`
**`crates/events/src/lib.rs:64-83`**
Every call site discards the result: `order/src/lib.rs:301` (`emit` drops it), `payments/src/ledger.rs:383`, and both tests. The relay's idempotency key comes from the row drained back, not from `publish`'s return.
**Cut:** make `publish` return `Result<(), Error>` and drop the `Ok(id)`. Safe: no caller binds the id; behavior identical.

### 4. `outbox_aggregate` index only served the deleted function — optional cut
**`crates/db/migrations/20261214002100_outbox.sql:22`**
`outbox_aggregate (shop_id, aggregate_id, id)` is a tenant-scoped aggregate lookup — exactly `for_aggregate`. Test queries filter on bare `aggregate_id` with a superuser pool, which this leading-`shop_id` index doesn't even serve.
**Cut:** remove the index line with finding 1. Safe: after `for_aggregate` is gone, no query in the repo benefits; the greenfield project can edit applied migrations freely (no deployed DBs to preserve, per the justfile's throwaway-Postgres workflow).

## Minor (mention, low priority)

- **`crates/events/src/lib.rs:64`** — `payload: &P where P: Serialize + ?Sized`: no caller passes an unsized `&dyn`; `?Sized` is speculative. Dropping it is a one-word change with zero call-site impact.

## Checked and deliberately *not* flagged

- `Topic::ALL` / `parse` / `as_str` — all used (jobs, notify, tests).
- `rows.sort_by_key(|e| e.id)` in `drain` (lib.rs:111) — RETURNING order is unspecified, and this preserves per-aggregate ordering (confirmation before "payment received") through `push_tasks`; keep.
- `UNIQUE (shop_id, id)` and `updated_at` in the outbox migration — workspace-wide tenant/FK and touch-trigger conventions (see `20261209000001_tenancy.sql`); consistent, not bespoke.
- `publish<P: Serialize>` generic itself — real value: `order` passes `&Order`, `payments` passes ad-hoc `json!` data.
- `DbResultExt`, `SET LOCAL ROLE crk_relay` dance, `SKIP LOCKED` drain — minimal for what they do.
- **justfile / `.github/workflows/rust.yml`** — nothing events-specific that's unused; the 16-shard mutants job is explained and load-bearing per its own comments.

Nothing else in `crates/events` (src, tests, Cargo.toml) or `crates/db` (build.rs, lib.rs) is worth changing.

_exit=0 elapsed=166s_

## crates/jobs

# Ponytail review: `crates/jobs`

Read: `crates/jobs/Cargo.toml`, `src/lib.rs`, `tests/worker.rs`, `tests/sweeps.rs` (no migrations of its own — the outbox table lives in `crates/db/migrations/20261214002100_outbox.sql` and apalis' schema is created at runtime by `PostgresStorage::setup`), plus the root `justfile` and `.github/workflows/rust.yml`, and `crates/db` for context.

Overall the crate is close to boring already: every dep in `Cargo.toml` is used, all `JobsError` variants are produced, no unused config knobs, the `Sweeps` bag is justified (5+ params otherwise). A few things are worth cutting.

## Findings

### 1. `deliver`'s `bool` return is dead — collapse it
`crates/jobs/src/lib.rs:114-131` — `deliver` returns `Result<bool, JobsError>`, but the only caller (`notify_job`, line 131) does `map(|_| ())` and throws the bool away. Nothing outside the crate uses `deliver` or `Deps` (verified by grep). Simplify: make `deliver` and `Deps` private and return `Result<(), JobsError>`, folding the two `Ok(false)` early returns and the final `Ok(true)` into `Ok(())`. Behavior is identical: the discarded flag never affected control flow, and the early returns themselves stay (they're the topic-gate). Cuts ~6 lines of return plumbing and shrinks the public API.

### 2. Over-wide `pub` surface — most items are crate-internal
`crates/jobs/src/lib.rs:33, 55, 77, 138, 245, 295, 335` — grep shows these are used only inside the crate (or by its own tests, which can reach `pub(crate)`):
- `MAX_ATTEMPTS` (line 33): no external user → `const` (private).
- `Notify` (line 55): only appears in apalis generics and the job fn → private.
- `notifies` (line 77): only `relay_once` calls it → private.
- `relay_loop` / `expire_loop` / `purge_sessions_loop` (138, 295, 335): only `run` spawns them → private.
- `sweep_every` (245): only `run` + the crate's own unit test → private (unit tests can use `super::`).

Externally used and should stay `pub`: `run`, `setup`, `relay_once`, `expire_pending`, `purge_sessions`, `Sweeps`, `NOTIFY_QUEUE` (worker.rs test), `JobsError`, `payments_tick` (see #3). This is a visibility-only change; zero runtime effect. Same for the two `#[must_use]` on `notifies`/`sweep_every` — noise once they're private.

### 3. `payments_tick` is a one-line wrapper whose `Option` exists only for log volume
`crates/jobs/src/lib.rs:225-231` — the entire function is `Ok((r != SweepReport::default()).then_some(r))`, and the `Option` only suppresses a "0 cancelled, 0 refunded" log line. It's also `pub` solely so the integration test can call it. Boring alternative: inline the check into `payments_loop` (`let r = s.run_once().await?; if r != SweepReport::default() { log }`), keeping the exact log behavior, and have `sweeps.rs` assert against `Sweeper::run_once` directly. Cuts the function, its 4-line doc comment, and a `pub` item. (Judgment call: if the "idle sweep stays quiet" contract is deliberate API, keep it — but then it earns its place less than it does now.)

### 4. `setup` is a 3-line passthrough
`crates/jobs/src/lib.rs:70-73` — wraps `PostgresStorage::setup(pool)` with an `Ok(())`. Callers: `run` and `worker.rs`. Replace both call sites with `PostgresStorage::setup(&pool).await?` directly and delete the wrapper; `JobsError`'s `#[from] apalis_postgres::Error` already covers conversion. Removes an indirection and one doc block.

### 5. Test-file duplication: the spawn/poll/stop dance exists twice
`crates/jobs/tests/worker.rs:63-104` (`worker_sends_emails` hand-rolls what `crates/jobs/tests/sweeps.rs:97-127` `with_worker` already does: spawn `run`, poll a predicate ~10 s, send stop, join with timeout). Cheapest fix: move `worker_sends_emails` into `sweeps.rs` (or a small shared `common` module) and reuse `with_worker`. Safe: both tests use the same `run(...)` wiring and `Mailer::stub`.

### 6. Minor: `dbg` job dump exists only for an assertion message
`crates/jobs/tests/worker.rs:91-96` — the `SELECT status, attempts, last_result FROM apalis.jobs` query runs on every pass just to enrich the failure message on line 96. The subsequent `statuses` check (line 99-100) already covers the meaningful assertion. Deleting the `dbg` query costs nothing at runtime; keep it if the debugging value has paid for itself — this one's optional.

## Not worth changing (checked, deliberately left alone)
- `relay_once`'s `limit` param and `relay_loop`'s hardcoded `100`: used, and the test drives `relay_once` with the same batch.
- `expire_pending`'s per-shop `tenant_tx` loop, `PURGE_BATCH`/`PURGE_SESSIONS_EVERY` constants, `sweep_every` bounds: all exercised by tests or the unit test.
- `justfile` / `rust.yml`: no dead recipes for this crate (`worker`, `api-test` are used); the 16-shard mutants matrix is heavy but it's CI policy, not crate code.
- `Sweeps` struct + `Default`: saves a sprawling `run` signature; used in 4 places.

**Net:** items 1, 2 and 4 are pure deletions with zero behavior change (~30 lines); 3 and 5 are small simplifications. None of the current complexity is load-bearing beyond what the at-least-once outbox design genuinely requires.

_exit=0 elapsed=145s_

## crates/media

# Over-engineering review: `crates/media` + `crates/db`

## crates/media

### 1. Unused `reqwest` dependency — `crates/media/Cargo.toml:13`
`reqwest` appears nowhere in `crates/media/src/**` or tests (verified by grep). The crate does HTTP-free work (bytes in, bytes out); the API layer owns reqwest. **Cut:** delete the line. Safe: nothing references it; the crate compiles without it.

### 2. Dead `Thumb::width`/`Thumb::height` fields — `crates/media/src/image_ops.rs:19-20`
Production code (`crates/api/src/admin_media.rs:143-173`) reads only `thumb.kind`, `thumb.bytes`, and gets dimensions from `media::dimensions()` on the *original* image. The two fields are read only by `crates/media/tests/media.rs:73,77,81`. **Cut:** drop both fields; have the test assert via `dimensions(&t.bytes, t.kind)` instead (it already does this for the JPEG case at line 78). Safe: no behavior change, purely a smaller return struct. (If you value the test as-is, this is a wash — but as shipped API it's speculative.)

### 3. Speculative derives — `crates/media/src/sniff.rs:5`
`ImageKind` derives `Hash`; no `HashMap`/`HashSet` keyed by `ImageKind` exists anywhere. `Thumb` derives `Clone, Eq` (`image_ops.rs:15`) — `Clone` is never used (Thumb is moved out once). **Cut:** remove `Hash`, `Clone`, `Eq`. Safe: derives change no logic; `PartialEq` (needed by `check`) stays. Nit-level.

Everything else in the crate is justified: `fit` is proptest'd and used by `thumbnail`; `from_ext`/`ext` are used by the API (`admin_media.rs:217`); `MAX_ALLOC`/`MAX_DIM` are wired into decoder limits; `Store::delete`'s idempotency and `local` flag are used (`api/src/lib.rs:181`, `admin_media.rs:187`).

## crates/db

### 4. Unused `tracing` dependency — `crates/db/Cargo.toml:11`
No `.rs` file in `crates/db` mentions `tracing`. **Cut:** delete. Safe: unused, zero references.

### 5. Unused dev-dependencies — `crates/db/Cargo.toml:14-16`
`http-body-util`, `tower`, `serde_json` — `crates/db/tests/rls.rs` (the only test) uses none of them. **Cut:** delete all three lines. Safe: nothing references them.

### 6. `uuid` is test-only — `crates/db/Cargo.toml:10`
`src/lib.rs` never names `uuid`; only `tests/rls.rs` does (via the normal-dep access integration tests get). **Simplify:** move `uuid` from `[dependencies]` to `[dev-dependencies]`. Safe: same resolution for the test, and it stops advertising uuid in the lib's public surface. Nit-level.

### 7. `pub use sqlx;` re-export — `crates/db/src/lib.rs:8`
No crate uses `commercerack_db::sqlx`; they all have sqlx directly. **Cut:** one line, zero effect. Nit-level (harmless convention if you keep it).

Everything else earns its place: `tenant_tx` (used by api/extract, events, jobs, bootstrap), `map_err`/`DbResultExt` (dozens of call sites), `build.rs` (migrations are `include_str!`-embedded; without it edits under `migrations/` don't trigger recompiles), and the five RLS tests each assert a distinct invariant — including the two "guards future migrations" catalog queries, which are cheap and load-bearing.

## justfile / .github/workflows/rust.yml

Nothing to cut. Recipes I checked for orphan status (`mutants`, `mutants-db`, `api-test-nonsuper`, `stripe-*`, `demo-shop`, `giveaway-seed`) are all developer conveniences explicitly documented as local-only; none is claimed dead, and the CI file only invokes `rust-ci`, `workflow-policy`, `api-test`, `mutants-diff` — all of which exist. The 16-shard mutants matrix is heavy but each shard is commented with its measured justification (90-min timeouts without sharding).

## Bottom line

The code is mostly boring already. The only clear wins are dependency hygiene: **remove `reqwest` from crates/media (1) and `tracing` + three dev-deps from crates/db (4, 5)** — three lines of Cargo.toml deletion that shorten builds and stop advertising unused surface. Items 2–3, 6–7 are optional nit-level trims.

_exit=0 elapsed=117s_

## crates/notify

# Over-engineering review — `crates/notify` (+ root justfile, rust.yml)

Read: `src/{lib,format,render,mailer}.rs`, `templates/*`, `tests/render.rs`, `tests/fixtures/*`, `Cargo.toml`, plus consumers (`crates/jobs`, `crates/server`) to check for dead code; root `justfile` and `.github/workflows/rust.yml`. No migrations in `crates/notify`.

**Overall: the crate is genuinely lean.** No traits, no generics, no config knobs, one enum for transport, templates embedded with `include_str!`. Most of what I'd normally flag here is used. Findings, smallest first:

## Findings

**1. `Mailer::build` is public API nobody calls — `crates/notify/src/mailer.rs:80-93`**
`build` is invoked only by `send` at line 108; no external caller exists (grep across all crates; jobs/server only use `from_url`/`stub`/`send`/`sent`). Make it a private method (or inline it into `send`). Safe: behavior unchanged, and it shrinks the public surface of the crate. This is the only public method whose "Errors" contract isn't actually needed by any caller.

**2. `MailerError::Stub` variant is likely unreachable — `crates/notify/src/mailer.rs:26-27`**
The only stub transport ever constructed is `AsyncStubTransport::new_ok()` (mailer.rs:44-45), whose `send` never fails. The `#[from] lettre::transport::stub::Error` variant can therefore never be produced in this crate. Verify lettre's stub error type for the `new_ok` mode; if it's `Infallible`-backed or the variant is unreachable, delete the variant and write `Transport::Stub(t) => { t.send(m).await; }`. Safe: identical runtime behavior. (If unsure of lettre's internals, leave it — but check.)

**3. `Email` re-export is unused outside the crate — `crates/notify/src/lib.rs:19`**
No crate other than notify ever names `commercerack_notify::Email` (jobs destructures `render`'s `Ok(Some(mail))` inline; tests use type inference). Dropping `Email` from the re-export list changes nothing for callers. Minor — the type still needs to stay `pub` in `render` since it's in `render`'s return type, so this is cosmetic only.

## Checked and deliberately *not* flagged

- **`Mailer::stub` / `Mailer::sent` (mailer.rs:66-77)** — test-only, but used by other crates' integration tests (`crates/jobs/tests/worker.rs:67,83`, `sweeps.rs:105`), so they're live API, not speculative.
- **`env()` rebuilt on every `render` call (render.rs:88-96)** — re-parsing 11 tiny templates per email is fine at this volume; a `LazyLock` cache would be *added* machinery, not removed.
- **`Transport` enum (mailer.rs:31-35)** — three variants, three real transports, all constructed and exercised. Minimum viable design.
- **`format_money` (format.rs)** — one pure function with tests; the proptest round-trip (tests/render.rs:125-137) asserts a real invariant (digit preservation) not covered by the unit tests.
- **Template "duplication"** between `layout.html` and `lines.txt` — it's the same content in two output formats for `multipart/alternative`; not dedupe-able without a feature.
- **`template_for` (render.rs:62-68)** — used by jobs (`crates/jobs/src/lib.rs:79`) to decide what becomes a job. Not speculative.
- **justfile / rust.yml** — the 16-way mutants shard matrix and the `mutants`/`mutants_files` recipes look like over-engineering, but the comments cite measured 90-min shard timeouts and CI explicitly documents `just mutants` as the local full run. `mutants` isn't dead; it's a documented local entry point. Keep.

**Net:** items 1–3 are the only cuts; item 1 is the only one I'd insist on. Everything else in the crate is already the boring version.

_exit=0 elapsed=132s_

## crates/api

# Ponytail review — `crates/api` (over-engineering only)

Overall the crate is impressively thin for what it does; most "clever" machinery (rate limiting, timing-parity verify, idempotent bootstrap) is behavior-justified and tested. What follows is what I'd still cut.

## Worth deleting

**1. Dead crate dependencies — `crates/api/Cargo.toml:29,36`**
`thiserror` and `validator` appear in zero `.rs` files under `crates/api` (src + tests). Cut both lines. Safe: nothing references them; build proves it.

**2. Duplicated dev-dependencies — `crates/api/Cargo.toml:50,51`**
`tokio` and `serde_json` are listed again under `[dev-dependencies]` after already being in `[dependencies]` (:24, :27). Regular deps are available to integration tests, so the dev copies are redundant. Delete. Safe: no resolution change.

**3. `staff_password_check`'s injected verifier — `crates/api/src/admin.rs:350-386`**
The `verify: impl AsyncFnOnce(&str, Option<&str>) -> bool` parameter is a test seam: there is exactly one production caller passing `verify_async`, and the "verifies exactly once on every path" property is structural (the single `verify(...)` call at :363 covers both branches; the unit test at :365-386 only tests the seam itself). Inline the one call into `login`, delete the parameter, the helper's test, and the `#[cfg(test)] mod tests`. Safe: the property follows from there being one call site; behavior is identical.

**4. Duplicated logout token parsing — `crates/api/src/admin.rs:388-400` vs `crates/api/src/storefront.rs:258-270`**
Byte-identical blocks: read `authorization` header → `strip_prefix("Bearer ")` → `token::revoke_session(...trim())`. Extract one `pub fn bearer_token(headers: &HeaderMap) -> Option<String>` into `extract.rs` and call it from both handlers. Safe: same logic, same `.trim()`, same revoke call.

**5. Duplicated shop-currency query — `crates/api/src/admin.rs:55` vs `crates/api/src/admin_promo.rs:119`**
`issue_gift_card` re-implements the private `currency()` helper inline (and uses `map_err(map_err)` instead of `.db()`). Move `currency()` to `pub(crate)` (or `extract.rs`) and call it. Safe: identical SQL and error mapping once `.db()` is used.

**6. `api()` is public with no external caller — `crates/api/src/lib.rs:139`**
Only `openapi()` (:163) and `app_with()` (:172) use it; nothing outside the crate references `commercerack_api::api`. Make it `pub(crate)`. Safe: crate-internal. (I would *not* further split the router/spec build — the shared construction is deliberate per the comment at :154.)

## Test-side duplication (safe, test-only)

**7. `crates/api/tests/api.rs:1852-1875` vs `1916-1939`**
`non_superuser_login_role_serves_admin_and_checkout` and `..._takes_payment` repeat the same ~25-line block: `CREATE ROLE crk_test_login`, `GRANT`, connect restricted pool, assert `!rolsuper`. Extract `async fn restricted_pool(pool: &PgPool) -> PgPool` (or a small struct). Safe: pure test scaffolding.

**8. Four copies of the JWT-signing / harness scaffolding**
- Signing: `sso.rs:89-140` (three near-identical builders: `token`, `token_iat`, `token_without_profile`), `entra.rs:93-113`, `sso_issuers.rs:47-66`, plus `now_secs` repeated (`sso.rs:481` + inline blocks in each file).
- Each of `api.rs`, `sso.rs`, `entra.rs`, `sso_issuers.rs` defines its own `T` harness with a `call()` that builds headers, `oneshot`s, and JSON-decodes the body (`api.rs:56-129`, `sso.rs:130-165`, `entra.rs:115-140`, `sso_issuers.rs:69-95` — all the same shape).

Consolidate into one `tests/common/mod.rs` (a `sign()` helper + one `call` helper). Safe: test-only; every call site's arguments are equivalent.

## Checked and *not* flagged (deliberate, leave alone)

- **`limit.rs` dual `Known` stores** (:100-127): a single bounded cache would be simpler, but the split is behavior-motivated — registration churn could evict staff pairs from a shared LRU, and `customer_churn_cannot_switch_off_staff_known_pairs` proves it. Keep.
- **`UploadForm` `#[allow(dead_code)]`** (`admin_media.rs:44-53`): doc-only OpenAPI shape, intentional.
- **`CustomerLinker` + `FromRef` impls** (`lib.rs:82-113`): required by axum's `FromRef` bounds in `commercerack_auth`'s extractors (`auth/src/extract.rs:169-278`); not dead.
- **`app()` vs `app_with()`**: `app()` is one line and used by all SSO tests.
- **justfile / rust.yml**: recipes are all wired up (`rust-ci`, `api-test`, `sso-test`, `mutants-diff` are all called by CI); no unused knobs found there.

Nothing else in `crates/api` reads as speculative abstraction — the handlers are genuinely just `tx → repo call → commit`.

_exit=0 elapsed=215s_

## crates/server

# Ponytail review — `crates/server` + `crates/db` (+ root justfile, `.github/workflows/rust.yml`)

Scope read: `crates/server/src/main.rs`, `crates/server/Cargo.toml` (server has no tests dir), `crates/db/{Cargo.toml,build.rs,src/lib.rs,tests/rls.rs}`, all 29 migrations, root `justfile`, `rust.yml`. Verified usage claims by grepping the workspace.

The code itself is lean — `main.rs` is 200 lines of straight-line wiring, the db crate is 50 lines with every item used, and the migrations are append-only history (nothing to squash post-hoc). The findings are almost all dead dependency declarations and one dead re-export.

## Findings

### 1. `crates/server/Cargo.toml:25-29` — entire `[dev-dependencies]` block is dead
`http-body-util`, `tower`, `serde_json` are declared, but the server crate has **no tests at all** (no `tests/` dir, no `#[cfg(test)]` in `main.rs`). Delete the block. Safe: nothing references them; `cargo build`/`cargo test -p commercerack-server` are unaffected.

### 2. `crates/db/Cargo.toml:16-19` — same dead `[dev-dependencies]` block
The only db test (`tests/rls.rs`) uses `sqlx`, `commercerack_core`, and `uuid` — none of `http-body-util`/`tower`/`serde_json`. Delete. Safe: identical reasoning; unused dev-deps still compile and link into `cargo test --workspace`, wasting CI time.

### 3. `crates/db/Cargo.toml:13` — `tracing` dependency unused
No `tracing` reference anywhere in `crates/db` src, tests, or build script. Delete. Safe: zero usages; removing it just drops a crate from db's dep graph.

### 4. `crates/db/Cargo.toml:12` — `uuid` is a normal dep but only tests use it
`src/lib.rs` never names `uuid` (`tenant_tx` binds `shop_id.to_string()`); only `tests/rls.rs` uses `uuid::Uuid`. Move `uuid` from `[dependencies]` to `[dev-dependencies]` (it's currently absent there). Safe: lib code compiles unchanged; tests keep it.

### 5. `crates/db/src/lib.rs:10` — `pub use sqlx;` re-export is dead
No crate references `commercerack_db::sqlx`; every crate that touches sqlx declares `sqlx.workspace = true` directly (verified across all 15 crates). Delete the line. Safe: purely a re-export with no referents.

### 6. `crates/server/src/main.rs:85` — dead `Cmd::Openapi` match arm (cosmetic, low value)
`Openapi` returns early at `main.rs:60-63` before `Config::load()`, so `Cmd::Migrate | Cmd::Openapi => Ok(())` can never see `Openapi`. The arm is still required for match exhaustiveness (deleting it breaks compilation, and the alternative — handling `Openapi` after the match — would make the DB-free `openapi` command require a database). **Leave as-is**; noted only so a future reader doesn't think the arm is live.

### 7. `justfile:39-41, 56-60` — `mutants` / `mutants-db` duplicate the CI gate (verify before cutting)
CI (`rust.yml:77`) only ever runs `mutants-diff`. The two whole-run recipes carry hardcoded per-crate file lists (`mutants_files`, `mutants_db_files`) that must be manually updated whenever source files move — a maintenance knob CI doesn't consume. However, `docs/verification.md` documents them as the local verification procedure, so unlike findings 1-5 this is a *documented* convenience, not obviously dead. Recommendation: keep, or cut both recipes + file lists if the team confirms nobody runs them locally (`mutants-diff -f <file>` covers the same ground).

## Checked and deliberately not flagged

- **`main.rs` `payments_config`/`payments`, `shutdown`, `sso`** — small, each called, no indirection to collapse.
- **`db::map_err` + `DbResultExt`** — both used heavily workspace-wide (`.db()` in ~10 crates); not speculative.
- **`crates/db/build.rs`** — one `rerun-if-changed` line; minimal.
- **All 29 migrations** — append-only, each applied in order; the incremental ALTERs (e.g. `payment_intents` refund columns across five files) look sprawling but squashing would rewrite applied history. Index churn (`payment_intents_refund_due` drop/recreate) is normal migration sequencing.
- **`rust.yml` 16-shard mutants matrix** — heavy, but the comment cites measured timeout evidence for the shard count; not speculative.
- **`justfile` review-council/gauntlet recipes** — big block, but referenced by `review.yml:17-18` as intentional local-only tooling with pinned SHAs; by design, not over-engineering.

**Bottom line:** cut findings 1-5 outright (all mechanical, zero behavior change); decide on 7; 6 is noise.

_exit=0 elapsed=198s_
