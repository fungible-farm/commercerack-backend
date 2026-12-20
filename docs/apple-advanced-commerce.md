# Apple Advanced Commerce API (ACA): implementation candidate plan

Status: **PLAN, not built.** Apple docs were checked on 2026-12-20, against ACA 1.3 (2026-11-17), which added V2 request types and multiseat.
Scope: `commercerack-backend` server side. iOS/Godot/Capacitor client work is listed only where the server depends on it.
Conventions are the ones the repo already uses: `i64` minor units, uuid v7, `shop_id` + RLS via `commercerack_db::tenant_tx`, axum + utoipa, `#[sqlx::test] #[ignore]`, apalis jobs, and `commercerack_order::record_payment`.

## 0. Gate: decide this before writing code

⚠️ **ACA is opt-in, and Apple approves it per app** through the [request form](https://developer.apple.com/contact/request/advanced-commerce/). The app's model has to be core to it and be one of these:
1. A very large catalog of one-time purchases (courses, audiobooks, mini apps).
2. A large catalog of creator subscriptions.
3. A subscription with optional subscription add-ons that renew as one purchase.

The Account Holder must also sign the ACA Addendum. Without it, every endpoint returns errors. ([program page](https://developer.apple.com/in-app-purchase/advanced-commerce-api/), [docs](https://developer.apple.com/documentation/advancedcommerceapi))

⚠️ **Physical goods MUST NOT go through IAP or ACA.** That includes the App4.Dog toy and its shipping. They stay on Stripe and Apple Pay ([payments.md](payments.md)). ACA only applies to **digital** content that is unlocked in the iOS app.

Candidate App4.Dog fit (owner decides, see Q1): a base "dog training" subscription with per-dog or per-program **add-ons** (model 3), or a large catalog of game content and training packs (model 1). If neither qualifies, standard StoreKit IAP plus the App Store Server API covers it, and so would §5–§6 of this plan minus the signing endpoint.

## 1. Requirements (left side of the V)

| ID | Requirement | Verified by |
|---|---|---|
| R1 | The server builds and signs every in-app ACA request. Price, SKU and tax code come from the catalog, never from the client. | T-sign, T-price, T-http |
| R2 | Prices are converted exactly from minor units to Apple milliunits, and currencies with the wrong number of decimals are rejected. | T-milli (proptest) |
| R3 | App Store Server Notifications V2 are verified (x5c chain to Apple Root CA G3, bundleId, appAppleId, environment) before any write. | T-verify |
| R4 | Notifications are idempotent, and their order doesn't matter: de-dup on `notificationUUID`, and entitlement transitions only move forward by `signedDate`. | T-dedup, T-fsm |
| R5 | Entitlements reflect purchase, renewal, expiry, refund and revoke. Service is turned off as of `revocationDate`. | T-fsm, T-db |
| R6 | Server ops (cancel, revoke, refund, changePrice, changeMetadata, migrate) can be retried safely: `requestReferenceId` is saved before the call and reused only after a timeout. | T-ops |
| R7 | Rate limits are respected: 5/s for cancel, refund and revoke; 50/s for the others; on 429, wait until `Retry-After` (Unix time in **ms**). | T-ops |
| R8 | Tenant isolation: no table crosses tenants, and the existing RLS guard test stays green. | existing `rls` guard |
| R9 | Missed notifications are recovered (sandbox never retries) by reconciling against Notification History and Transaction History. | T-reconcile |
| R10 | Secrets never reach logs, the repo or API responses. | review + T-config |

## 2. Architecture

New crate **`crates/appstore`** (`commercerack-appstore`). It mirrors `commercerack-payments`: a library mounted by `commercerack-api`, plus a sweep that the worker runs.

```mermaid
sequenceDiagram
    participant G as iOS app (Godot/Capacitor, StoreKit 2)
    participant A as commercerack-api (appstore routes)
    participant DB as Postgres (RLS)
    participant AS as App Store
    G->>A: POST /storefront/api/v1/appstore/requests {op, variant_ids, storefront}
    A->>DB: price variants from catalog, insert appstore_requests(request_reference_id)
    A-->>G: {advanced_commerce_data} (signed JWS wrapper)
    G->>AS: product.purchase(options:[.custom("advancedCommerceData"), .appAccountToken])
    AS-->>G: signed transaction (StoreKit)
    AS->>A: POST /webhooks/appstore/{shop_id} {signedPayload}
    A->>A: SignedDataVerifier (x5c → Root G3, bundleId, env)
    A->>DB: appstore_notifications de-dup, tenant_tx: transactions, entitlements, order record_payment
    A->>AS: (worker) cancel/revoke/refund/changePrice via ACA client, rate-limited
```

### 2.1 Crate choice (prefer libraries, per b00t)

| Need | Choice | Why / caveat |
|---|---|---|
| ACA client, in-app request signing, JWS/x5c verification, Notification V2 models | [`app-store-server-library`](https://crates.io/crates/app-store-server-library) **7.0.0** (2026-12-03, MIT, `namecare`, ~1.5M downloads), features `api-client` | Has `AdvancedCommerceApiClient` (cancel, revoke, v1+v2 changePrice/changeMetadata/migrate/requestRefund), `AdvancedCommerceInAppSignatureCreator`, `SignedDataVerifier` with OCSP, and multiseat models. Apple's official libraries (Python/Node 4.0.0, Java 6.0.0, released 2026-12-18) are the reference to check behaviour against. |
| Missing endpoint `GET /advancedCommerce/v2/bundleItems/details/{tid}` | **Upstream PR** to the crate | Only needed for bundles, which Apple currently allows in sandbox only. Deferred to M7. |
| HTTP | its `api-client-reqwest` feature, **or** our workspace `reqwest 0.13 rustls-no-provider` | ⚠️ Spike (M0): confirm the crate pulls neither `aws-lc-rs` (our memory notes that mixing it with ring panics) nor a second reqwest major. If it does, wrap our own reqwest transport and leave `aws_lc` off. |
| Rate limiting | `governor` (already in the workspace) | Two keyed limiters: 5/s and 50/s. |
| Jobs | `apalis` / `apalis-postgres` (already used) | Server ops run as jobs. |
| Test certificates | `rcgen` (dev-dep) | Builds a throwaway root, intermediate and leaf so `SignedDataVerifier` can be tested offline. |

Don't hand-roll JWS. `jsonwebtoken` 12 is the fallback only if the spike rules the crate out.

### 2.2 Module layout

```
crates/appstore/
  src/lib.rs        // mount fns: storefront_routes, admin_routes, webhook_routes
  src/config.rs     // Config::from_env (§7)
  src/money.rs      // minor <-> milli, currency exponent table (iso_currency)
  src/request.rs    // V2 request builders: OneTimeCharge, SubscriptionCreate, Modify, Reactivate
  src/sign.rs       // thin wrapper over AdvancedCommerceInAppSignatureCreator
  src/verify.rs     // SignedDataVerifier per environment; bundleId/appAppleId/env checks
  src/notify.rs     // NotificationTypeV2 + subtype -> Effect (pure; unit-tested)
  src/entitle.rs    // entitlement FSM (pure; proptest-state-machine)
  src/ledger.rs     // DB writes inside tenant_tx
  src/ops.rs        // server ops as apalis jobs + governor
  src/sweep.rs      // reconciliation (history APIs)
  src/http.rs       // axum handlers + utoipa
  tests/fixtures/   // golden V2 request JSON, signed notifications (rcgen-signed)
```

## 3. API surface

### 3.1 Apple endpoints we call

Hosts: `https://api.storekit.apple.com` (production) and `https://api.storekit-sandbox.apple.com` (sandbox; 10% of production rate limits). `{tid}` is the original transaction ID or any later one.

| Op | Path | Limit |
|---|---|---|
| Cancel (turns auto-renew off) | `POST /advancedCommerce/v1/subscription/cancel/{tid}` | 5/s |
| Revoke (immediate, with refund) | `POST /advancedCommerce/v1/subscription/revoke/{tid}` | 5/s |
| Refund | `POST /advancedCommerce/v2/transaction/requestRefund/{tid}` | 5/s |
| Change price | `POST /advancedCommerce/v2/subscription/changePrice/{tid}` | 50/s |
| Change metadata | `POST /advancedCommerce/v2/subscription/changeMetadata/{tid}` | 50/s |
| Migrate from IAP | `POST /advancedCommerce/v2/subscription/migrate/{tid}` | 50/s |
| Bundle details (M7) | `GET /advancedCommerce/v2/bundleItems/details/{tid}` | n/a |
| Server API (reconcile) | `GET /inApps/v1/notifications/history`, `GET /inApps/v2/history/{tid}`, `GET /inApps/v1/subscriptions/{tid}`, `POST /inApps/v1/notifications/test`, `PUT /inApps/v1/transactions/consumption/{tid}` | Server API limits |

Bearer token: ES256 with `aud=appstoreconnect-v1`, `iss`, `iat`, `exp` ≤ 60 min and `bid`. It is cached and reused until shortly before it expires. Errors come back as `{errorCode, errorMessage}`. Only `GeneralInternalRetryableError` and timeouts are retried. A 429 is retried at `Retry-After` ms.

### 3.2 In-app signed request (made by us, sent by the app)

The steps follow Apple's [generating-jws-to-sign-app-store-requests](https://developer.apple.com/documentation/storekit/generating-jws-to-sign-app-store-requests):
1. Serialize the V2 request as JSON and base64-encode it.
2. Build the JWS: header `{alg:ES256, kid, typ:JWT}`, payload `{iss, iat, aud:"advanced-commerce-api", bid, nonce:<uuid>, request:<b64>}`.
3. ⚠️ **Don't include `exp`**: Apple rejects the request if it is there.
4. Wrap it as `{"signatureInfo":{"token":"<jws>"}}`.
5. Sign with the **In-App Purchase key** (.p8), not an App Store Connect API key.

Example V2 one-time charge (golden fixture):
```json
{"operation":"CREATE_ONE_TIME_CHARGE","version":"2",
 "requestInfo":{"requestReferenceId":"<uuid v7>","appAccountToken":"<uuid>"},
 "currency":"USD","taxCode":"C003-00-2","storefront":"USA",
 "items":[{"SKU":"A4D-PACK-AGILITY","displayName":"Agility pack","description":"Agility training pack","price":49900}]}
```

Limits we validate before signing:
- SKU ≤ 128 characters, displayName ≤ 30, description ≤ 45.
- `taxCode` ends in `-2` for one-time charges and `-1` for subscriptions.
- `period` is one of `P1W`, `P1M`, `P2M`, `P3M`, `P6M`, `P1Y`.
- Offers take `periodCount` 1–12.
- Bundles hold 2–15 items.
- `seatPriceTiers` takes 1–5 tiers.

### 3.3 Our endpoints

| Route | Auth | Body → result |
|---|---|---|
| `POST /storefront/api/v1/appstore/requests` | customer session | `{op: one_time_charge\|subscription_create\|subscription_modify\|subscription_reactivate, variant_ids[], storefront, currency, transaction_id?, effective?}` → `{request_reference_id, app_account_token, advanced_commerce_data}`. Errors: 404 unknown variant, 409 not digital or not ACA-enabled, 422 currency or price-point mismatch |
| `GET /storefront/api/v1/appstore/entitlements` | customer session | Active entitlements for the customer |
| `POST /admin/api/v1/appstore/subscriptions/{tid}/{cancel\|revoke}` | admin | Enqueues the op → 202 `{request_reference_id}` |
| `POST /admin/api/v1/appstore/transactions/{tid}/refund` | admin | `{sku, refund_type, amount_minor?, reason}` → 202 |
| `POST /admin/api/v1/appstore/subscriptions/{tid}/price` | admin | `{items[{sku, price_minor, dependent_skus?}]}` → 202. Must be sent ≥ 24 h before renewal |
| `POST /webhooks/appstore/{shop_id}` | Apple-signed | `{signedPayload}` → 200 when applied or a duplicate. 400 when verification fails. 5xx makes Apple retry (production only: after 1, 12, 24, 48 and 72 h) |

**Tenant routing.** The tenant comes from the `{shop_id}` in the URL, which is configured per app in App Store Connect. The verified `bundleId` and `appAppleId` must then equal that shop's `appstore_apps` row, read under RLS. That gives no cross-tenant routing table, which is the same rule `payments` follows.

`appAccountToken` is a uuid v5 of `(shop_id, customer_id)` stored on the request row. It lets a notification be tied back to the customer without putting PII into Apple's data.

## 4. Data model (`crates/db/migrations/2026122X_appstore.sql`)

| Table | RLS | Key columns |
|---|---|---|
| `appstore_apps` | yes | `shop_id`, `bundle_id`, `app_apple_id` (bigint), `environment` enum(sandbox, production), `enabled`; UNIQUE(shop_id, bundle_id, environment) |
| `appstore_skus` | yes | `variant_id` FK, `sku` (≤128), `kind` enum(one_time, subscription), `tax_code`, `period?`, `display_name` (≤30), `description` (≤45) |
| `appstore_prices` | yes | `sku_id`, `currency` char(3), `price_minor`; optional `storefront` char(3). Holds the Apple price point per currency (Q3) |
| `appstore_requests` | yes | `request_reference_id` uuid PK, `op`, `customer_id`, `app_account_token`, `payload` jsonb (unsigned request), `order_id?`, `status` enum(signed, completed, failed, expired), `created_at` |
| `appstore_transactions` | yes | `transaction_id` text UNIQUE, `original_transaction_id`, `request_reference_id?`, `product_id`, `type`, `environment`, `storefront`, `currency`, `price_milli` bigint, `tax_exclusive_price_milli?`, `estimated_tax_milli?`, `purchase_date`, `expires_date?`, `revocation_date?`, `revocation_reason?`, `signed_date`, `decoded` jsonb |
| `appstore_entitlements` | yes | `customer_id`, `original_transaction_id`, `sku`, `status` enum(active, grace, billing_retry, expired, revoked, refunded), `expires_at?`, `last_signed_date`; UNIQUE(shop_id, original_transaction_id, sku) |
| `appstore_ops` | yes | `request_reference_id` PK, `op`, `transaction_id`, `body` jsonb, `attempts`, `status`, `last_error_code?` |
| `appstore_notifications` | **no** | `notification_uuid` PK, `type`, `subtype?`, `environment`, `received_at`. Global de-dup, same as `stripe_events` |

**Order integration.**
- A one-time charge creates or updates a normal order with `payment_provider='app_store'`.
- On `ONE_TIME_CHARGE`, or `SUBSCRIBED` / `DID_RENEW` for each period, we call `record_payment(Captured{amount_minor})`.
- `REFUND` maps to `Refunded{increment}`, where increment = refunded amount minus what was already recorded. That is the same cumulative logic as Stripe.
- Apple is the merchant of record: it collects tax and pays out net proceeds, so `estimated_tax` is kept for reporting only and the tax crate is not run on these orders.

**Money.**
- `milli = minor × 10^(3 − exponent)`. Example: USD 49.90 = `4990` minor = `49900` milli, the value in the fixture above (Apple: USD 1.99 → `1990`).
- Going from milli back to minor must divide exactly, otherwise the value is rejected.
- Exponents come from `iso_currency`, cross-checked with Apple's list of 0-decimal currencies (JPY, KRW, HUF, TWD …). ⚠️ That list differs from ISO in places: HUF and TWD have 2 decimals in ISO but 0 for Apple. We therefore keep an **Apple override table** and a test for it.

## 5. Notification handling

Pipeline: verify, then de-dup, then `tenant_tx`, then upsert the transaction, then run the entitlement FSM, then call order `record_payment`, then write to the outbox (`events`). All of it happens in one transaction.

| Type (subtype) | Effect |
|---|---|
| `ONE_TIME_CHARGE` | Store the transaction, set the request to `completed`, grant the entitlement, record `Captured` |
| `SUBSCRIBED` (INITIAL_BUY / RESUBSCRIBE), `DID_RENEW` | Entitlement becomes `active` with `expires_at`, record `Captured` for the period |
| `DID_FAIL_TO_RENEW` (GRACE_PERIOD / none) | `grace` or `billing_retry` |
| `EXPIRED`, `GRACE_PERIOD_EXPIRED` | `expired` |
| `DID_CHANGE_RENEWAL_STATUS`, `DID_CHANGE_RENEWAL_PREF` (incl. INCREASE/DECREASE_QUANTITY, BUNDLE_PLAN_CHANGE) | Update renewal info; save the latest `consistencyToken` (needed for Modify/Reactivate/Resubscribe) |
| `REFUND` (incl. SEATS), `REVOKE` | `refunded` or `revoked` as of `revocationDate`; record `Refunded{increment}` |
| `REFUND_DECLINED`, `REFUND_REVERSED` | Op status updated; `REFUND_REVERSED` restores the entitlement |
| `CONSUMPTION_REQUEST` | Enqueue a Send Consumption Information job (Q5). Only sent if `refundRiskingPreference=true` |
| `PRICE_CHANGE`, `PRICE_INCREASE`, `METADATA_UPDATE`, `MIGRATION` | Update the SKU and op status; record in the timeline |
| `UNCLAIM_SEATS` | Multiseat (M7) |
| `TEST` | 200 and log only |

Ordering: an event only changes an entitlement when its `signedDate` is later than `last_signed_date`. Terminal states (`revoked`, `refunded`) are left only by `REFUND_REVERSED`. Unknown future types return 200 and are ignored, the same as the Stripe handler.

## 6. Server ops and reconciliation

- **Ops** follow a fixed sequence:
  1. The admin route inserts an `appstore_ops` row with a new `request_reference_id`.
  2. An apalis job calls Apple through `governor`.
  3. A timeout or retryable error retries with the **same** id.
  4. Any other error marks the op `failed`, with `errorCode` saved.
  5. The result is confirmed by the notification that follows, not by the HTTP 200.
- **Sweep** (worker, every N min, Apple calls made outside the transaction):
  1. Notification History since the last checkpoint is replayed through the same handler. De-dup makes the replay harmless.
  2. For entitlements that are `active` and past `expires_at`, Get All Subscription Statuses is called.
  3. `appstore_requests` still `signed` after 24 h become `expired`.

## 7. Config and secrets

| Var | Notes |
|---|---|
| `APPSTORE_ISSUER_ID` | From App Store Connect → Users and Access → Integrations → **In-App Purchase** |
| `APPSTORE_KEY_ID` | IAP key id (`kid`) |
| `APPSTORE_PRIVATE_KEY_FILE` | Path to the .p8 (container secret mount). 🚩 Never put it in env, logs or the repo. `Debug` is redacted |
| `APPSTORE_BUNDLE_ID` | Must match the `bid` claim and the notification `bundleId` |
| `APPSTORE_APP_APPLE_ID` | Required to verify production notifications |
| `APPSTORE_ENVIRONMENT` | `sandbox` or `production`; picks the host |
| `APPSTORE_ROOT_CERTS_DIR` | Apple Root CA G3 (DER). Shipped in the image, with its SHA-256 pinned in a test |
| `APPSTORE_ONLINE_CHECKS` | OCSP on (default) or off (tests) |
| `APPSTORE_API_BASE` | Override for wiremock |

The routes are mounted only when the key file is set, the same way Stripe works. Multi-tenant (M6): `appstore_apps` gains a `key_ref` that points to a secret-store entry. Private keys are never stored in Postgres.

## 8. Test plan (TDD, right side of the V)

Write each test first and keep it failing until its milestone lands. DB tests use `#[sqlx::test] #[ignore]` and run under `just api-test`.

| ID | Level | Test |
|---|---|---|
| T-milli | unit + proptest | Minor ↔ milli round trip for every ISO currency. Values that are not exact are rejected. Apple 0-decimal overrides |
| T-price | unit | Request builder takes the price from `appstore_prices` and ignores client input. Field length and period validation |
| T-sign | unit | Golden V2 JSON for all 4 ops. JWS decodes with a test P-256 key: `aud=advanced-commerce-api`, `kid`, `bid`, `nonce` unique, **no `exp`**, `request` b64 equals the golden JSON |
| T-verify | unit | rcgen chain: valid notification accepted; wrong root, wrong bundleId, wrong environment, tampered payload and expired leaf each rejected |
| T-notify | unit | Type × subtype → `Effect` table, loaded from `tests/fixtures/notifications.json` (not inline) |
| T-fsm | proptest-state-machine | Any permutation or duplicate of events reaches the same final entitlement; terminal states hold |
| T-dedup | sqlx | The same `notificationUUID` twice changes nothing the second time; RLS hides other shops' rows |
| T-db | sqlx | `ONE_TIME_CHARGE` → order `paid`; `REFUND` → `refunded` with the correct increment |
| T-http | axum + sqlx | `/appstore/requests` returns 404, 409 or 422; another shop's variant is invisible; webhook `{shop_id}` mismatched with bundleId gives 400 |
| T-ops | wiremock | 429 with `Retry-After` ms is honoured; a retryable 500 reuses the same `requestReferenceId`; a non-retryable error marks the op `failed`; `governor` caps at 5/s |
| T-reconcile | wiremock + sqlx | A missed notification is recovered from the history replay |
| T-config | unit | Missing or invalid key leaves the routes unmounted; `Debug` hides the key |
| Sandbox E2E | manual checklist | Sandbox Apple ID: one-time charge, subscribe, modify (add-on), cancel, revoke, refund with `SIMULATE_REFUND_DECLINE`, `POST notifications/test`. ⚠️ Xcode StoreKit config files reportedly can't test ACA ([forum](https://developer.apple.com/forums/thread/833085)), so use sandbox or TestFlight |

`cargo-mutants`: add `crates/appstore/src/{money,request,notify,entitle}.rs` to `mutants_files`, and `ledger,ops,http` to `mutants_db_files`.

## 9. justfile recipes (to add)

```just
appstore-test:                 # unit + wiremock + sqlx (needs DATABASE_URL)
    cargo test -p commercerack-appstore -- --include-ignored
appstore-sign op="one_time_charge" sku="A4D-PACK-AGILITY":   # print a signed sample (sandbox key)
    cargo run -p commercerack-server -- appstore sign --op {{op}} --sku {{sku}}
appstore-test-notification:    # ask Apple to send TEST to the configured URL
    cargo run -p commercerack-server -- appstore test-notification
appstore-replay since="24h":   # notification-history replay (same as sweep)
    cargo run -p commercerack-server -- appstore replay --since {{since}}
```

## 10. Milestones

| M | Deliverable | Exit criteria |
|---|---|---|
| M0 | Owner decisions Q1–Q4. ACA form + Addendum filed. Generic product IDs created (`{bundle}.aca.generic.consumable`, `.aca.generic.subscription`). Crate spike for TLS/crypto feature compatibility | Spike notes in `docs/review-log.md` |
| M1 | Crate skeleton, `config`, `money`, `request`, `sign` | T-milli, T-price, T-sign and T-config green; mutants 0 missed |
| M2 | Migration, `verify`, `notify`, `entitle`, `ledger`, webhook route | T-verify, T-notify, T-fsm, T-dedup and T-db green; RLS guard green |
| M3 | `/appstore/requests` one-time charge, order integration, entitlement read | T-http green; sandbox one-time charge E2E |
| M4 | Subscriptions: create, modify (add-ons), reactivate, cancel, revoke | Sandbox subscription E2E |
| M5 | Refund, consumption, changePrice/changeMetadata/migrate, ops queue | T-ops green |
| M6 | Reconciliation sweep, per-shop `appstore_apps` + `key_ref`, admin UI hooks | T-reconcile green; 2-shop isolation test |
| M7 (opt) | Multiseat, bundles (sandbox only today), upstream `bundleItems/details` PR | Upstream PR link |

The review bar for every PR is the same: draft PR, then review-council, gauntlet and mutants, then owner sign-off.

## 11. Risks

| Risk | Mitigation |
|---|---|
| App not approved for ACA (eligibility) | Gate in M0. Standard IAP fallback reuses §4–§6 |
| Physical items sold via IAP (App Review rejection) | `appstore_skus` only allowed on variants flagged digital (409 otherwise) |
| V1 and V2 request shapes differ; Apple's StoreKit guide still shows V1 | V2 only, separate serde types, golden fixtures |
| Milliunit or decimals error: no payment sheet appears | T-milli and the Apple override table |
| Godot iOS export lacks StoreKit 2 + `.custom("advancedCommerceData")` | Small Swift plugin (Capacitor or GDExtension). Tracked in the anycommerce repo |
| Community Rust crate lags Apple (bundle details missing) | Pin the version, contribute upstream, keep the client behind our own trait |
| Out-of-order or missing notifications (no sandbox retries) | `signedDate` FSM plus history sweep |
| Price change after the customer has been notified is blocked; India price increases unsupported | Surface `errorCode` to admin; no auto-retry |
| Stale `consistencyToken` → `InvalidConsistencyTokenError` | Always read the latest renewal info first |
| Key leak | File mount, redacted `Debug`, no DB storage |

## 12. Open questions (owner)

- **Q1.** Which App4.Dog digital product justifies ACA (subscription + add-ons, or a large catalog)? Or is plain IAP enough?
- **Q2.** Single app via env (M1–M5), with multi-shop ACA deferred to M6. OK?
- **Q3.** Do prices follow Apple price points per currency (recommended) or shop prices converted on the fly?
- **Q4.** Should ACA purchases appear as regular orders (recommended, for reporting) or only as entitlements?
- **Q5.** Should consumption info be sent on `CONSUMPTION_REQUEST`? It needs a policy on what "consumed" means for training content.

## Sources

- https://developer.apple.com/in-app-purchase/advanced-commerce-api/
- https://developer.apple.com/documentation/advancedcommerceapi (changelog, ratelimits, errorcodes, prices, taxcodes, period, requestinfo, onetimechargecreaterequest, subscriptioncreaterequest, setting-up-generic-product-identifiers)
- https://developer.apple.com/documentation/storekit/sending-advanced-commerce-api-requests-from-your-app
- https://developer.apple.com/documentation/storekit/generating-jws-to-sign-app-store-requests
- https://developer.apple.com/documentation/appstoreservernotifications (notificationtype, subtype, responding-to-app-store-server-notifications)
- https://developer.apple.com/documentation/appstoreserverapi (jwstransactiondecodedpayload, jwsrenewalinfodecodedpayload, generating-json-web-tokens-for-api-requests)
- https://crates.io/crates/app-store-server-library, https://pypi.org/project/app-store-server-library/
