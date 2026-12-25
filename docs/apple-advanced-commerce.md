# Apple Advanced Commerce API (ACA): implementation candidate plan

Status: **PLAN, not built.** Rev 8: Amazon Appstore (Fire). Rev 9: existing critter registry assessed (GAR + R2 + Angos → zot), SSM $0 secrets, SPIRE aligned with infra. Rev 8: Amazon. Rev 7: critters are NFTs, platform matrix, phygital twins. Rev 6: FURT, ECB, Polkadot extension point, crowdsourcing deferred. Rev 5: SPIRE on servers, zot, cost audit. Rev 4 (2026-12-20): critters as signed OCI artifacts, phygital, FURT loyalty, FX price layer. Rev 3: multi-store shared PromptExecution backend on AWS Lambda + Terraform + SPIRE (§7a). Apple docs were checked on 2026-12-20, against ACA 1.3 (2026-11-17), which added V2 request types and multiseat.
Scope: `commercerack-backend` server side. iOS/Godot/Capacitor client work is listed only where the server depends on it.
Conventions are the ones the repo already uses: `i64` minor units, uuid v7, `shop_id` + RLS via `commercerack_db::tenant_tx`, axum + utoipa, `#[sqlx::test] #[ignore]`, apalis jobs, and `commercerack_order::record_payment`.

## 0. Gate: decide this before writing code

⚠️ **ACA is opt-in, and Apple approves it per app** through the [request form](https://developer.apple.com/contact/request/advanced-commerce/). The app's model has to be core to it and be one of these:
1. A very large catalog of one-time purchases (courses, audiobooks, mini apps).
2. A large catalog of creator subscriptions.
3. A subscription with optional subscription add-ons that renew as one purchase.

The Account Holder must also sign the ACA Addendum. Without it, every endpoint returns errors. ([program page](https://developer.apple.com/in-app-purchase/advanced-commerce-api/), [docs](https://developer.apple.com/documentation/advancedcommerceapi))

⚠️ **Physical goods MUST NOT go through IAP or ACA.** That includes the App4.Dog toy and its shipping. They stay on Stripe and Apple Pay ([payments.md](payments.md)). ACA only applies to **digital** content that is unlocked in the iOS app.

App4.Dog fit (Q1 resolved): a **large catalog of critters** (model 1, one-time charges), with subscriptions and add-ons possible later. If Apple declines, standard StoreKit IAP plus the App Store Server API covers it, and so would §5–§6 of this plan minus the signing endpoint and custom prices.

## 0.1 Product scope (owner, 2026-12-20)

| Item | Decision | Channel (App Review rule) |
|---|---|---|
| **Critter** | A digital good. Purchase grants access to and ownership of a **signed OCI artifact** (§4a) | iOS: ACA one-time charge (large catalog, model 1), guideline 3.1.1. Web/Android: Stripe. Bought elsewhere, it can still be used in iOS under 3.1.3(b) multiplatform, provided it is also sold via IAP |
| **Phygital toy** | A physical toy plus a bundled critter | Toy: Stripe/Apple Pay (3.1.3(e)). The bundled critter is unlocked by a claim code under **3.1.4** (an optional physical companion product may unlock app features without IAP, *provided an IAP option is also available*), so every claimable critter must also be an ACA SKU |
| Creator-designed critters | Yes (Q11), **not on iOS** | Android/web only (§0.2) |
| Phygital twins | Robotic twin kits of owned critters (§0.3) | Physical: Stripe (3.1.3(e)) |
| **Vendor critters** | Specialized critters for vendors who advertise in the game. A critter product with a `sponsor_vendor_id` is the only addition, until campaigns are designed | Same as critters |
| Polkadot/Kusama | Investigation only (§4c) | 3.1.1 / 3.1.5 limits apply |
| **FURT loyalty points** | Convert points into retailer **discount codes** or **gift cards** (§4b) | See §4b for the Apple limits |
| Prices (Q3) | **Our catalog stays the only price source**, in the shop's currency. A translation layer converts to Apple's currency and decimals at request time (§4.1). No Apple price-point tables | ACA lets the server set the price on each request |
| Orders (Q4) | **Regular orders** | |


## 0.2 Platform matrix: critters are NFTs (owner, 2026-12-20)

**What Apple 3.1.1 means.** The quoted text: *"Apps may allow users to view their own NFTs, provided that NFT ownership does not unlock features or functionality within the app."* In practice, the iOS app may not check a wallet or chain and then turn something on because of what it finds. It may still sell NFT **services** (minting, listing, transferring) through IAP. And something bought through IAP/ACA may unlock features, because then the **App Store purchase** does the unlocking, not the token.

| Capability | iOS | Android (Google Play) | Web |
|---|---|---|---|
| Buy a critter | ACA one-time charge. The DB entitlement unlocks it; minting the NFT is a side effect, sold as an IAP "minting service" | Play Billing; the product is flagged a **Tokenized Digital Asset** + Financial features declaration | Stripe |
| Use a critter in game | Only if the entitlement comes from an App Store purchase or a 3.1.4 phygital claim. An NFT obtained elsewhere is **view-only** | NFT ownership may be used in game (Play: NFTs "should be consumed or used in the game") | Yes |
| View owned NFT critters | Yes | Yes | Yes |
| Creator-designed critters (Q11) | **Not offered** (owner decision) | Yes | Yes |
| Order a phygital twin | Allowed for critters the customer owns via an **App Store entitlement** (a physical good paid via Stripe/Apple Pay, 3.1.3(e)). NFT-only holders: link out to the web on the US storefront only (3.1.1(a)); hidden elsewhere | Yes (Stripe) | Yes (Stripe) |
| Mystery or random critter packs | ⚠️ Apple loot-box odds disclosure (3.1.1) | **Banned** for NFTs of unknown value (Play) | Avoid |

Fire (Amazon) follows the Android column, except that NFT unlocks stay off until Q22 (§0.4).

This creates a `platform_policy` module: one pure function `can(capability, platform, entitlement_source) -> Allow | ViewOnly | LinkOut | Deny`. It is unit-tested from a fixture table (T-policy). Clients ask the API; they never hard-code the rules.

### 0.3 Phygital twins (JLCPCB): investigation

The owner's flow: upload a rigged `.glb`, and get back a self-assembly kit (3D-printed and laser-cut parts, PCB, motors). What JLCPCB actually offers, verified 2026-12-20:
- **JLC3DP API.** A Pricing API, plus an Ordering API (upload, quote, order, status) that is **partner-gated by monthly volume**; apply via support@jlcpcb.com. Formats are **STL/STEP/OBJ/3MF, not GLB**. ([JLC3DP API](https://jlc3dp.com/help/article/JLC3DP-API))
- **PCB/PCBA** has a separate API (api.jlcpcb.com). **Laser cutting and CNC: no API found.**
- **Correction (owner):** JLCPCB has a **private, custom GLB → kit service**. It was demonstrated at their booth at APEC 2026 (Shenzhen, HQB) and is not in the public docs; the owner has a direct contact. Integration terms, API shape and pricing are to be obtained from them (Q20).
- **Shape:** a `TwinFabricator` trait (`quote(glb_ref, options)`, `submit(order)`, `status(id)`), with these adapters:
  - `jlc_custom` (the private API, once the contract exists)
  - `jlc3dp` (public API: STL/3MF parts)
  - `manual` (admin task; the default until a contract exists)
- **Our side** (we are building the simulator anyway): the rigged `.glb` lives in zot next to the critter (§4a). Simulator-side validation (rig → servo count and placement, part split, printability) runs before quoting, so a fabricator only receives validated input. The pipeline is shared with the simulator rather than built twice.
- A twin order is a Stripe order line with `fulfillment = twin` and a `fabricator` reference. Status comes back by polling `status()` in the worker tick, or through a webhook if the custom API offers one.

## 0.4 Amazon Appstore (Fire tablets / Fire TV): can be added, with limits

Facts checked 2026-12-20:
- Amazon **shut its Appstore on regular Android phones on 2025-08-20**. The Appstore remains on **Fire tablets and Fire TV** (Fire OS, which is Android-based). ([TechCrunch](https://techcrunch.com/2025/02/20/amazon-is-shutting-down-its-app-store-on-android/))
- **New Fire TV Sticks run Vega OS**: locked down, no sideloading, and not Android ([AFTVnews](https://www.aftvnews.com/amazon-confirms-all-future-fire-tv-sticks-will-run-vega-os-no-more-android-or-sideloading-on-new-models/)). A Godot or Capacitor Android build **cannot** target Vega. ⚠️ So the realistic target is **Fire tablets** plus older/Android-based Fire TV.

| Concern | Amazon IAP | Plan impact |
|---|---|---|
| Client | Appstore SDK (Amazon IAP) in the Fire OS build. Godot needs an Android plugin for it; the Capacitor build uses an IAP plugin | Separate `amazon` flavor of the Android build. Play Billing isn't on Fire |
| Pricing | **Fixed SKUs** set in the Developer Console (list price, converted per marketplace). **No per-request server price**, unlike ACA | Our price layer (§4.1) can't drive Amazon. **One SKU per critter**, bulk-uploaded from the catalog with prices from the translation layer (Q21 resolved) |
| Purchase verification | **RVS** (Receipt Verification Service) REST call per receipt with a **shared secret**. A cloud sandbox exists ([RVS](https://developer.amazon.com/docs/in-app-purchasing/rvs-overview.html)) | 🚩 The secret travels in the URL path, so URL logging must be redacted. Store it in SSM Parameter Store (SecureString) per app |
| Server notifications | **RTN**: an SNS-format HTTPS POST to our endpoint, confirmed via a token flow. Types include `CONSUMABLE_PURCHASED/CANCELLED`, `ENTITLEMENT_PURCHASED/CANCELLED` and `SUBSCRIPTION_*`. Ignore unknown types. `betaProductTransaction=true` marks Live App Testing traffic ([RTN](https://developer.amazon.com/docs/in-app-purchasing/real-time-notifications)) | `POST /webhooks/amazon/{shop_id}`: verify the SNS signature (cert host `sns.*.amazonaws.com`), then **re-verify the receipt with RVS** before writing anything. De-dup on the SNS `MessageId` |
| NFTs | No Amazon NFT policy found (UNVERIFIED) | Default to the iOS-like rule (no NFT unlocks) until confirmed (Q22) |
| Physical twins | Physical goods outside IAP (Stripe) | Same as Android |

**Fire tablets, the owner's real Amazon target** (checked 2026-12-20):
- **Fire OS 8** is at feature parity with **Android 11 (API 30)**. There are **no Google services** (Play Billing, FCM, Maps); use Amazon's SDKs instead ([Fire OS 8](https://developer.amazon.com/docs/fire-tablets/fire-os-8.html)).
- **Hardware access** uses standard Android runtime permissions:
  - Microphone, camera and location work, with one-time permissions.
  - Foreground services that use the camera or mic must declare `camera` / `microphone` service types.
  - Audio uses standard Android audio.
  - Bluetooth/BLE (for the IoT toy) uses the standard `android.bluetooth.le` API. Amazon's Fire OS 8 page doesn't call it out, so **verify per model**.
- **Our builds.** Godot 4 Android export (minSdk 24) and Capacitor (minSdk 23) both target API 30 fine. Fire builds need the Amazon IAP plugin instead of Play Billing. Sideloading the APK works on Fire OS for testing.
- ⚠️ **Market reality.**
  - IDC puts Amazon at **1.9% of global tablet shipments in Q2 2026** (about 640k units, down 79% year on year) ([ctol.digital, citing IDC](https://ctol.digital/news/amazon-alexa-tablets-share-idc-fire-os-android/)).
  - Amazon's new **"Alexa Tablets"** (8/11/12 Pro, shipping from 14 Oct 2026) **run Android with full Google Play**. Amazon hasn't said whether Fire OS or its Appstore continues.
  - **So a Google Play build reaches new Amazon tablets, and the Amazon Appstore provider (M15, last) only serves the legacy Fire OS installed base.** The owner's doubt is justified (Q27).

**Samsung TV (Tizen) comes before Vega** (owner sequencing):
- Tizen TV apps are **web apps**. **WebAssembly is supported from Tizen 5.5 (2020 models)** ([Samsung WebAssembly](https://developer.samsung.com/smarttv/develop/extension-libraries/webassembly/webassembly.html)), so the Vue + Rust/wasm storefront maps directly. Packaging uses Tizen Studio with the TV Extension, and publishing goes through the Samsung TV Seller Office.
- **IAP = Samsung Checkout** (TVs from 2016 on) ([Samsung Checkout](https://developer.samsung.com/tv/develop/guides/samsung-checkout)). Its **dynamic products** let *our* catalog set the item, title and price: one representative DPI item, then `buyItem(OrderItemID, OrderTitle, OrderTotal, DynmcProductID)`, plus **our Verify URI** that checks product, price and currency. That matches §4.1 (our prices) far better than Amazon's fixed SKUs.
- Server side: a `samsung` StoreProvider (Verify Purchase plus our Verify URI endpoint).
- ⚠️ Revenue share and contract terms aren't on the page, and a Samsung Account is mandatory for the buyer.

**Vega OS port options** (owner question, 2026-12-20). Vega is built on Linux components. App types are React Native for Vega (RN 0.72, Hermes, JSI Turbo Modules), **web apps in Vega WebView**, and **Vega Native**, a C++ lane that talks to system IDLs and is exposed to JS as a Turbo Module ([announcement](https://developer.amazon.com/apps-and-games/blogs/2025/09/announcing-vega-os.html), [Vega Native](https://developer.amazon.com/docs/vega-native/2.0/vega-overview)). Amazon IAP on Vega uses the **same RVS/RTN** backend ([Vega RVS](https://developer.amazon.com/docs/vega/2.0/vega-rvs-overview)), so the server side (`amazon` StoreProvider) needs no change.

| Path | Reuse | Rust? | Effort / risk |
|---|---|---|---|
| **A. Web app** (Vue shell + Rust `wasm-api`) in Vega WebView | Highest: the existing storefront and domain logic | Yes, as wasm | Lowest. ⚠️ UNVERIFIED: which WebView engine, wasm support, and how JS reaches Vega IAP. Spike first |
| **B. React Native for Vega UI + Rust core** | Domain logic: Rust `staticlib` → C ABI → C++ Turbo Module via the `cxx` crate | Yes, native | Medium. Needs the Vega SDK sysroot and target triple (not published in the overview; UNVERIFIED) and a custom `rustup` target or `cargo-zigbuild`. No official Rust support |
| **C. Godot game client** | None: Godot has no Vega port | n/a | High (port the engine). Not recommended. On Vega, ship A or B as a companion "critter viewer/shop", and keep the game on Fire tablets, Android, iOS and web |

**How independent developers build for Vega** (checked 2026-12-20):
- **Model.** It is the normal Amazon Appstore developer model: an Amazon Developer account, the Vega SDK, and publishing through the Amazon Developer Console. Amazon describes the SDK as "Open Beta"; one tutorial uses SDK 0.23.x with Vega CLI 1.3.2, while the docs tree already has 2.0. No partner gate was found. Fees: the Amazon developer account has historically been free (UNVERIFIED for Vega).
- **Language.** **TypeScript/JavaScript with React Native for Vega**, an out-of-tree RN port (RN 0.72, Hermes). There are also **web apps in Vega WebView**. **C++** is used only for Turbo Modules or Vega Native. There's no Kotlin/Java and no Android APKs, and the docs mention no game engines (Unity, Godot, Flutter).
- **Tooling.**
  - Vega CLI.
  - **Vega Studio**, a VS Code extension.
  - **Vega Virtual Device** (emulator), or a Fire TV Stick 4K Select in developer mode.
  - Amazon's "Devices Builder Tools" MCP server for Claude Code, Cursor and others.
- **Host OS.** **macOS or Linux only**; Windows and WSL are not supported.
- **Sources:** [Get started](https://developer.amazon.com/docs/vega/2.0/vega-get-started.html), [guide to building for Fire TV on Vega OS (2026-07)](https://developer.amazon.com/apps-and-games/blogs/2026/07/guide-to-building-for-fire-tv-on-vega-os).
- **For us:** Path A (wasm in WebView) or path B (RN + Rust via a C++ Turbo Module) both fit the indie model. CI can build on the Linux runners, but signing and submission remain manual in the Developer Console (UNVERIFIED: whether a CLI submission API exists).

Recommendation: **spike A** (one day: load the wasm storefront in a Vega WebView, check IAP reachability). Fall back to **B** for anything native. Q24.

**Code shape: generalize, don't fork.**
- `crates/appstore` becomes `crates/stores`, with a `StoreProvider` trait: `verify_notification`, `verify_purchase`, `refund_events`.
- Impls: `apple` (ACA) and `amazon` (RVS/RTN). `google` (Play Billing RTDN via Pub/Sub push) is the natural third, for the Android critters in §0.2.
- `appstore_apps` → `store_apps(provider, …)`. `entitlements.source` gains `amazon_appstore` (and `google_play`).
- The notification de-dup table becomes `store_notifications(provider, id)`.
- `platform_policy` gains a `fire` platform.
- Crates: no official Amazon Rust SDK. RVS is one GET, using the workspace `reqwest`. For SNS signature verification, evaluate an existing crate in the M0 spike before writing about 60 lines with `x509-parser` plus `ring`.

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
| `appstore_apps` | yes | `shop_id`, `bundle_id`, `app_apple_id` (bigint), `environment` enum(sandbox, production), `team_id`, `issuer_id`, `key_id`, `key_ref` (SSM parameter name, never the key), `enabled`; **global** UNIQUE(bundle_id, environment) |
| `appstore_skus` | yes | `variant_id` FK, `sku` (≤128), `kind` enum(one_time, subscription), `tax_code`, `period?`, `display_name` (≤30), `description` (≤45) |
| `fx_rates` | **no** (reference data) | `base`, `quote`, `rate` numeric, `as_of`, `source`; PK(base, quote, as_of) |
| `appstore_requests` | yes | `request_reference_id` uuid PK, `op`, `customer_id`, `app_account_token`, `payload` jsonb (unsigned request), `order_id?`, `status` enum(signed, completed, failed, expired), `created_at` |
| `appstore_transactions` | yes | `transaction_id` text UNIQUE, `original_transaction_id`, `request_reference_id?`, `product_id`, `type`, `environment`, `storefront`, `currency`, `price_milli` bigint, `tax_exclusive_price_milli?`, `estimated_tax_milli?`, `purchase_date`, `expires_date?`, `revocation_date?`, `revocation_reason?`, `signed_date`, `decoded` jsonb |
| `entitlements` | yes | `customer_id`, `product_id`, `asset_ref?`, `source` enum(app_store, stripe, phygital_claim, grant), `source_ref`, `original_transaction_id?`, `sku`, `status` enum(active, grace, billing_retry, expired, revoked, refunded), `expires_at?`, `last_signed_date`; UNIQUE(shop_id, source, source_ref, sku). Shared by every channel, not Apple-only |
| `claim_codes` | yes | `code_hash` (argon2, like passwords), `product_id`, `order_id` (Stripe phygital order), `redeemed_by?`, `redeemed_at?` |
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

### 4.1 Apple price translation layer (`appstore::pricing`)

`quote(variant, storefront, apple_currency, customer) -> Quote{price_milli, fx_rate, fx_as_of, discount_minor}` works in this order:
1. **Base price.** Use the catalog `price_minor` in the shop currency, after scoped discounts and loyalty redemptions (§4b). This is the existing `cart::pricing` and `discount` logic, not a new price source.
2. **FX.** If the storefront currency differs, convert with the latest `fx_rates` row (global reference data with no `shop_id`, like `stripe_events`). Rates are refreshed daily by `crk-worker` from the **ECB euro foreign exchange reference rates** (Q12 resolved). The ECB publishes them once per working day around 16:00 CET for about 30 currencies, all quoted against EUR, so cross rates are computed through EUR. The fetch is a `reqwest` GET of the daily XML plus a `quick-xml` parse, about 40 lines. Currencies Apple supports but the ECB does not (e.g. NGN, PKR, VND, KZT, TZS) are **disabled** for that storefront (Q18 resolved). Math uses `rust_decimal`; no floats.
3. **Round.** Round to Apple's decimals for that currency (the override table: JPY, KRW, HUF, TWD … have 0), using the rounding policy set per shop (`ceil` / `nearest` / `charm .99`). Then convert to milli.
4. **Freeze.** The quote is written to `appstore_requests.payload` with the FX rate and `as_of`. The order records both the Apple-currency amount and the shop-currency equivalent, so reporting is exact and Apple's later price-point drift doesn't matter.
5. A quote is valid for 15 min. After that, `/appstore/requests` re-quotes.

The `appstore_prices` table is removed. T-price tests the layer: FX × rounding × currency-decimal property tests, and no client-supplied price is ever accepted.

### 4a. Critter = signed OCI artifact

- **Artifact.** Each critter is an OCI 1.1 artifact (`artifactType: application/vnd.promptexecution.critter.v1`) in a private registry, addressed by **digest**. A publisher signature (cosign/sigstore, KMS key) is attached as an OCI referrer.
- **Catalog link.** `products` gains `asset_ref` (`registry/repo@sha256:…`). Its `appstore_skus.sku` is `CRT-<short digest>` (≤ 128).
- **Ownership.** On a successful charge (`ONE_TIME_CHARGE`, a Stripe `payment_intent.succeeded`, or a claim-code redemption), `entitlements` gets a row with `source` = app_store | stripe | phygital_claim | grant. Ownership is an **ownership attestation** (in-toto statement: subject = artifact digest; predicate = {shop_id, customer_id (uuid), source, transaction ref, issued_at}). The backend signs it and pushes it as a referrer of the critter (see below).
  - 🚩 No PII in the attestation.
  - Revoke or refund marks the entitlement and pushes a revocation attestation. Clients check the latest one.
- **Registry decision (owner 2026-12-20, [app4dog/workspace#462](https://github.com/app4dog/workspace/pull/462), `docs/architecture/critter-r2-backup.md` ACCEPTED). This supersedes the zot recommendation below for now:**
  - **GAR is the source of truth** (#413 staging/backup/release) while the registry stabilises. **R2 is the durable backup** at the lowest storage cost: blobs in Infrequent Access, bucket lock on `critter-package/`. Making R2 the primary is not a priority.
  - #462 adds `tools/critter-oci/mirror.py` + `just critter-mirror SRC@sha256 R2`: copies by digest only (`oras cp -r` → `rclone --immutable`), add-only and idempotent, and backs up every referrer (signatures, in-toto/SLSA provenance, approvals). Releases are treated like commits; model and pipeline attribution is stored with every asset.
  - It keeps the OCI standard with our own logic (`worker.mjs`, `project.py`), not `cloudflare/serverless-registry`. zot is used only as a GAR stand-in in tests.
  - **What changes in this plan:**
    1. Paid access is enforced at the **read edge**, not in a registry. `worker.mjs` (GET/HEAD only, served from R2) checks a short-lived JWT minted by the middleware: `sub` = customer or family, `access` = critter repo + digest. The middleware decides from commercerack `entitlement.granted/revoked` outbox events. That is about 30 lines in the Worker, zero servers and $0 standing.
    2. Entitlements and NFT metadata reference the **manifest digest** (`@sha256`), never a tag. #462 guarantees a digest is never rewritten or dropped.
    3. Publishing (`critter-registry.sh promote` → mirror) stays in the app4dog pipeline. commercerack only reads the catalog and digests to list sellable critters (`products.critter_digest`).
    4. zot on the servers is **deferred**. Re-evaluate if GAR is retired or per-tenant registries are needed. The table below is kept as that option.
- *(Deferred option)* **Registry = zot.** zot already provides most of the critter platform, so the backend only mints tokens. Features are per the zot v2.1.24 docs ([authn/authz](https://zotregistry.dev/v2.1.24/articles/authn-authz/)):

| Need | zot provides (config, no code) | Our code |
|---|---|---|
| Store critter blobs, OCI 1.1 artifacts + referrers (signatures, attestations) | Core registry; S3-compatible storage driver, dedupe, GC, scrub | none |
| Per-customer pull access | `http.auth.bearer`: `realm`, `service`, verification key `cert` **or `awsSecretsManager`**, required `iss`, `aud` and `exp`. Repo permissions come from the JWT **`access` claim**, with a **per-entry `exp`**, so one token can carry many critters | **One endpoint**: `POST /storefront/api/v1/critters/token` mints a JWT (`jsonwebtoken`, ES256) whose `access` lists the customer's active entitlements as `{type:repository, name:critters/<id>, actions:[pull]}`. About 100 lines |
| Publisher, CI and servers pushing critters | **mTLS with `identityAttributes: ["URI"]` + `uriSanPattern`** means a SPIFFE X.509-SVID *is* the identity. `accessControl` grants `create` on `critters/**` to `spiffe://promptexecution.com/{env}/publisher/*`. GitHub Actions can use `bearer.oidc` (`issuer`, `audiences`) | none |
| Per-repo policy, anonymous off | `accessControl.repositories`, `defaultPolicy`, `anonymousPolicy: []`, `disableAnonymousCatalog: true` | none |
| Signature verification and listing | Image-trust extension (cosign/notation), search extension `/v2/_zot/ext/search` | none (clients use `cosign verify` or zot search) |
| Mirror to edge or Cloudflare | `sync` extension (zot-to-zot, on-demand or scheduled) | none |
| Metrics | `/metrics` (Prometheus) | none |

  ⚠️ To verify in the M0 spike:
  - **Cloudflare R2** as zot's S3 backend: the R2 S3 API has known gaps around multipart and checksums with the distribution driver.
  - Image-trust verification on artifacts that aren't images.
  - Whether zot emits events or webhooks: unconfirmed, so the plan doesn't depend on them.

- **Registry: what already exists** (found 2026-12-20 in `PromptExecution/infrastructure` and `app4dog/workspace`):
  - **Owner direction in [workspace#387](https://github.com/app4dog/workspace/issues/387):** a BYO OCI critter registry using Cloudflare Workers plus regional R2/S3, integrated with the App4.Dog middleware; no managed registry.
  - **Read-only OCI serving.** Validated, licence-gated v1 packages are served from R2 by a Worker ([workspace#388](https://github.com/app4dog/workspace/pull/388), [infra#361](https://github.com/PromptExecution/infrastructure/pull/361)).
  - **R2 buckets** `critter-packages`, `user-data` and `model-cache`, plus scoped tokens ([infra#294](https://github.com/PromptExecution/infrastructure/pull/294), not applied).
  - **Angos registry** on `fung1`, R2-backed and reached over Tailscale (#294).
  - **Rust `ArtifactStore`** on OpenDAL ([infra#296](https://github.com/PromptExecution/infrastructure/pull/296)).
  - **GAR stopgap.** `gar-app4dog--workspace-{staging,backup,release}` plus `critters-dev`, with 30/90-day cleanup, a licence-gated `promote`, and `publish` to the middleware **family package API** ([infra#362](https://github.com/PromptExecution/infrastructure/pull/362), [#364](https://github.com/PromptExecution/infrastructure/pull/364), [#372](https://github.com/PromptExecution/infrastructure/pull/372); merged, **not applied**).
  - ⚠️ #362 rejected zot at the time for two reasons: "standing server cost and no documented undelete".
- **Assessment: zot collapses the two subsystems (GAR + R2) into one** (Q13, owner recommends zot):

| Today | With zot on `fung1` (storage = R2 `critter-packages` via the S3 driver) |
|---|---|
| Angos (R2-backed) on fung1 | **Replaced by zot.** Same host, so the "standing server cost" objection disappears; the server already exists |
| GAR staging/backup/release/dev + cleanup policies | zot repos `staging/`, `release/` and `dev/`. Staging and dev expiry via zot **retention** policies (UNVERIFIED for the S3 driver; spike) or R2 lifecycle rules. `promote` becomes `oras copy staging → release` with the existing licence gate unchanged |
| GAR backup (the undelete answer) | A second R2 bucket, `critter-packages-backup`, kept 90 days by an R2 lifecycle rule and written on push by `oras copy`. ⚠️ R2 has no object versioning, so a backup copy or **R2 bucket lock** on `release/` (verify) is the undelete answer |
| Worker read path (#388) | **Keep** as the public edge (cache, no body-size issue on reads), with zot as origin. Or retire it if the Tailscale or Cloudflare tunnel path to zot suffices |
| Per-family/per-customer access | zot `bearer` + `access` claim. A token is minted by the **middleware entitlement model** or by commercerack (see below) |
| `critter-registry.sh`, `ArtifactStore`, licence gate | Kept. They target OCI, so pointing them at zot is a URL change |

  - Commerce ↔ critter boundary:
    - The middleware already owns family packages and entitlements, so commercerack does **not** duplicate them.
    - On a paid order or entitlement, commercerack emits `entitlement.granted` / `revoked` to the outbox. The middleware consumes it and decides access. Its token endpoint mints the zot `access` JWT.
    - The `/storefront/api/v1/critters/token` endpoint above moves to the middleware, unless the owner wants it in commercerack (Q25).
  - GAR can then be destroyed (it was never applied), or kept as a write-only off-site mirror via `oras copy` if a third copy is wanted.
- **Ownership attestation** (optional at M9). `cosign attest --type custom` or `oras attach` runs from the worker using the backend's signing key, so no Rust OCI code is needed. The DB `entitlements` row is the source of truth for access; the attestation is a portable proof.
- **Rust OCI crates are no longer needed** for M9 (`oci-client`, `sigstore`). Reach for them only if attestation must run inside Lambda without CLIs.
- **Critters are NFTs** (owner). The DB `entitlements` row is still the **authority for access**: it decides zot tokens and iOS unlocks. The NFT is the portable ownership record, minted through `ChainAnchor` (§4c), and its token metadata points at the OCI digest. Per platform: §0.2.

### 4b. FURT loyalty points → discounts / gift cards

- **Ledger.** `loyalty_accounts` and `loyalty_ledger` (RLS, append-only; `delta_points`, `reason`, `source_ref`, unique `(source, source_ref)` for idempotency). Points are earned on orders reaching `paid`, from outbox events, minus reversals on refunds.
- **FURT (Q14 resolved)** is a FurThing: an early-stage loyalty points system, possibly retailer-integrated. There is no external API, so it is the **internal ledger above**, behind a minimal `LoyaltyProvider` trait so that a retailer or partner adapter can plug in later. Vendor-sponsored critters may award FURT later; YAGNI until campaigns exist. Points stay **off-chain** (§4c).
- **Redeem.** `POST /storefront/api/v1/loyalty/redeem {points, into: discount|gift_card}`. In one transaction it burns the points and issues either:
  - a single-use, customer-scoped **discount code** (existing `discount` crate, product-scoped codes from PR 9), or
  - a **gift card** (existing `giftcard` crate).
  - The conversion rate is set per shop.
- **Apple limits:**
  - A discount code **can** lower an ACA price, because the price layer (§4.1) applies it before signing. The discount comes from loyalty earned, not money bought outside IAP.
  - **Gift card balance cannot pay for digital goods in the iOS app.** Gift cards redeemable for digital goods may only be sold via IAP (3.1.1), and spending outside value in-app is an unlock mechanism outside IAP. Gift cards apply to Stripe checkouts (web, physical, phygital) only. The API returns 409 `giftcard_not_allowed_for_app_store`.
  - Points bought for money would be an in-app currency. Out of scope: points are only earned.

### 4c. Polkadot/Kusama: NFT minting and provenance (extension point)

The owner says notes exist in their Claude project notes ("app4.dog" or "crypt0"). **Not found** in this project's memory, either repo (all branches) or the project files. Bring those notes in before scoping further.

**Shape** (YAGNI until the notes are in):
- A trait `ChainAnchor { anchor(digest) -> TxRef; verify(digest, TxRef) }` in `commercerack-core`. The default impl is `NoopAnchor`.
- A future Substrate impl uses **`subxt`** (Parity's Rust client), the library route rather than hand-written RPC.
- Use: **mint critter NFTs** (metadata = OCI digest + attestation hash), and transfer them on resale. Chain: **Polkadot Asset Hub `nfts` pallet** (Q19 resolved). On iOS, nothing is unlocked by chain state (§0.2).

**Apple constraints** (App Review Guidelines 3.1.1 / 3.1.5):

| Idea | iOS verdict |
|---|---|
| Anchor attestation hashes on-chain (proof only) | OK. No unlock, no currency |
| Mint or transfer critters as NFTs | **Planned.** On iOS only as an IAP-sold service (3.1.1), and ownership may not unlock features (§0.2). Android: declare as Tokenized Digital Assets |
| Unlock critters with a wallet or crypto | **Banned** (3.1.1: crypto/wallets can't be an unlock mechanism) |
| FURT as an on-chain token earned for in-app actions | **Banned** on iOS (3.1.5: crypto apps may not give currency for completing tasks). FURT stays off-chain on iOS |
| Wallet features | Only if the app is published by an organization (3.1.5) |

Q17/Q19 resolved: Polkadot Asset Hub `nfts` (owner 2026-12-23).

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
  2. A worker tick (apalis in the container, the EventBridge-driven `crk-worker` on Lambda, §7a.1) claims the row and calls Apple through `governor`.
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
| `APPSTORE_KEY_SOURCE` | `file:<dir>` (container: `<dir>/<key_ref>.p8`) or `secretsmanager` (Lambda: `key_ref` is the secret name). Per-app values (bundle ID, appAppleId, environment, issuer, `kid`, `key_ref`) live in `appstore_apps`, set via the admin API. Issuer and `kid` come from App Store Connect → Users and Access → Integrations → **In-App Purchase**. 🚩 Never put the key itself in env, logs, tfstate or the repo. `Debug` is redacted |
| `APPSTORE_ROOT_CERTS_DIR` | Apple Root CA G3 (DER). Shipped in the image, with its SHA-256 pinned in a test |
| `APPSTORE_ONLINE_CHECKS` | OCSP on (default) or off (tests) |
| `APPSTORE_API_BASE` | Override for wiremock |
| `CRK_DB_SVID_SECRET_ARN` | Option B (§7a.2): SVID + key + bundle for DB mTLS; sqlx `PgConnectOptions::ssl_client_cert_from_pem` |

The signer routes are mounted only when `APPSTORE_KEY_SOURCE` is set, the same way Stripe works. A shop without an enabled `appstore_apps` row gets 409 from `/appstore/requests`. Private keys are never stored in Postgres.

## 7a. Deployment: shared PromptExecution backend on AWS Lambda, Terraform (OpenTofu), SPIRE

Owner decisions (2026-12-20, corrected the same day):
- **One shared PromptExecution backend** serves **many stores** across back-office endeavors, with shared reporting and analytics. This is the existing `shop_id` + RLS multi-tenant model.
- Hosting is AWS Lambda, managed as IaC, with workload identity from SPIRE.

| Store (tenant) | Endeavor | Purpose | Apple app (ACA) |
|---|---|---|---|
| `shop.app4.dog` | App4.Dog | Live store | App4.Dog app: **Production** Server URL → `/webhooks/appstore/{shop_id of shop.app4.dog}` |
| `sh0p.app4.dog` | App4.Dog | Staging/next store | Same App4.Dog app: **Sandbox** Server URL → `/webhooks/appstore/{shop_id of sh0p.app4.dog}` |
| `sh0p.aws.promptexecution.com` | PromptExecution | Platform test store | **PromptExecution test app, not public** (TestFlight-only, never released): **Sandbox** Server URL → `/webhooks/appstore/{shop_id of test store}`; Production URL unset |

The infrastructure is not per store. Stores are **data**: a `shops` row, its domains, and its `appstore_apps` rows. Terraform only maps each store's custom domain to the shared API.

### 7a.0 What Apple approves per app, per team and per domain

| Item | Scope | Notes |
|---|---|---|
| ACA access request (form) and approval | **Per app** (bundle ID) | Domains don't matter to Apple. A new SKU or business model, or a significant price change, means filing the form again. |
| ACA Addendum | **Per developer account** (Account Holder) | Each Apple team that owns an ACA app signs it once. |
| Generic product IDs (`.aca.generic.consumable`, `.aca.generic.subscription`) | Per app | |
| Server Notification URLs | Per app: **one Production + one Sandbox** | So one app can feed at most two stores (prod and staging), as in the table above. |
| In-App Purchase key (.p8, `kid`), issuer ID | **Per team** | It signs for every app of that team. Stored per team: `crk/appstore/{team_id}/{key_id}`. |
| Apple Pay on the web (Stripe payment method domain) | **Per domain** | Register each store domain: `shop.app4.dog`, `sh0p.app4.dog`, `sh0p.aws.promptexecution.com`. |

So App4.Dog needs **one ACA request**, and the PromptExecution test app needs **its own**, described to Apple as an internal TestFlight-only test harness for the platform. ⚠️ Apple may decline ACA for an app that never ships. Fallback: the test store runs on standard sandbox IAP plus signed fixtures. TestFlight builds always use the sandbox environment, so the test app never touches production money. Internal testers (up to 100 team members) need no beta App Review; external testers would need it. Each further endeavor with its own iOS app files its own request, and signs its own Addendum if it is under a different Apple team.

**Webhook routing (multi-store).**
- The tenant still comes from the URL `{shop_id}`, which is set per app and per environment in App Store Connect. Verification then requires that the notification's `bundleId`, `appAppleId` and `environment` match that shop's `appstore_apps` row.
- `appstore_apps` has a **global** `UNIQUE (bundle_id, environment)`. Constraints apply across tenants even under RLS, so one app environment can never point at two shops.
- No cross-tenant routing table, so the RLS guard holds.

**Signing (multi-store).** `crk-api` resolves shop → `appstore_apps` row → `key_ref`. It fetches that team's key through the Parameters and Secrets Lambda extension (SSM) and caches the parsed `SigningKey` per `key_ref` for each Lambda instance.

**Shared reporting and analytics** (cross-tenant on purpose, kept separate from the request path):
- Postgres role `crk_reporting`: `BYPASSRLS`, read-only (`default_transaction_read_only = on`), with `SELECT` only on a `reporting` schema of views (orders, appstore_transactions, entitlements, payments). No app function can assume it.
- The analytics feed reuses the existing outbox (`events`). **Q9 resolved: S3 + Athena, usage-only.**
  - `crk-worker` relays events to **Firehose** (Direct PUT, Parquet conversion via a Glue table), which writes hourly Parquet files to S3 partitioned by `dt=`.
  - Athena queries across shops. Every row carries `shop_id` and the endeavor tag.
  - **No QuickSight**: it charges per user per month.
  - The bucket uses SSE-S3, not a KMS CMK (a CMK costs $1/month standing).
  - A lifecycle rule moves files to Intelligent-Tiering, and Athena results expire after 7 days.
  - Cost: §7a.5.
- 🚩 Cross-tenant data leaves RLS here. Access to the reporting role is audited and gated by SPIRE/IAM (§7a.3). PII columns are excluded from the views or hashed.

### 7a.1 Lambda shape

Rust on `provided.al2023`, arm64, built with `cargo lambda build --release --arm64`.
- `lambda_http` 1.2.x runs the existing axum `Router` unchanged. A new thin `crates/lambda` binary calls `lambda_http::run(app)`.
- The axum app is the same code that `commercerack serve` runs, so local and container behaviour stay identical.

| Function | Trigger | Routes / job | Secrets it may read (IAM) |
|---|---|---|---|
| `crk-api` | API Gateway HTTP API (custom domain, ACM cert) | `/storefront/*`, `/admin/*` (including the ACA request signer) | DB credential/SVID, **IAP keys** (`crk/appstore/*`), Stripe keys |
| `crk-webhooks` | Same API, routes `/webhooks/*` | Apple Notifications V2 + Stripe webhooks | DB credential/SVID, Stripe webhook secret. **No IAP key**: verification needs only Apple's root certs, which ship in the bundle |
| `crk-worker` | EventBridge Scheduler (every 1 min) | One bounded tick: drain `appstore_ops` (queued → Apple), Stripe sweep, ACA reconcile sweep, outbox relay | DB credential/SVID, IAP key, Stripe secret key |

Notes:
- **No apalis on Lambda.** A worker process that runs and polls forever doesn't fit. Ops are rows in `appstore_ops`, and each worker tick claims a batch (`FOR UPDATE SKIP LOCKED`) and processes it. The `governor` limits apply within each tick, and `reserved_concurrency = 1` on `crk-worker` keeps the 5/s cap global. The container/`commercerack worker` path keeps apalis; the tick fn is shared.
- **Cold start.**
  - Rust init is typically tens of ms.
  - The DB pool is created with `connect_lazy` and `max_connections` of 2 per instance.
  - Secrets and the SVID are fetched once at init and cached until the TTL, using the AWS Parameters and Secrets Lambda Extension.
  - The Apple bearer JWT is cached per instance.
  - Apple's webhook timeout is generous and it retries in production, so `crk-webhooks` needs no provisioned concurrency. Add it to `crk-api` only if p99 latency on the storefront demands it.
  - SnapStart: UNVERIFIED for `provided.al2023`; not relied on.
- **Webhook body.** API Gateway HTTP API (payload v2) passes the raw body. The Stripe signature check needs the exact bytes, so keep `isBase64Encoded` handling in `lambda_http` and add no body transform.
- **Concurrency cap.** Reserved concurrency on each function bounds the total DB connections to (sum of concurrency) × 2.

### 7a.2 Postgres from Lambda

**Owner decision: SPIRE runs on our own servers (Q8).** That makes **option B** the fit: Postgres, PgBouncer, SPIRE and zot share those servers.
- **Recycle, don't build (owner 2026-12-20).** The database is the existing `PromptExecution/infrastructure` `pods/postgres` container: PG16 + pgvecto-rs (`vectors`) + PostGIS (app4dog geo tables), with Apache AGE and TimescaleDB stubbed, a podman pod, `ssl.conf` with `ssl_ca_file` (point it at the SPIRE bundle, with `spiffe-helper` rotating `server.crt` and the key) and a postgres-exporter. commercerack migrations run against it, and no new database server is created.
  - The Azure server `pe-mcp-pg` (B1ms, created 2026-03-21 for the MCP stack's pgwire sidecar) is **not** the target. Running it 24/7 conflicts with "SPIRE/DB on our servers", it depends on the Azure free tier, and it holds only the `mcp` database (size not checked).
- Lambda runs **outside any VPC**. A NAT gateway costs about $32/month standing and each interface endpoint about $7/month per AZ, so both are avoided.
- Lambda reaches PgBouncer over the internet using **SVID mTLS only**. Postgres listens only on localhost or the private network. PgBouncer requires a client certificate verified against the SPIRE bundle and uses no passwords.
- 🚩 Port 6432 is internet-facing, protected only by mTLS. Lambda egress IPs aren't fixed, so there is no IP allow-list. Mitigations:
  - cert-only `auth_type`
  - `client_tls_sslmode=verify-full`
  - fail2ban/rate limit on the server
  - a short SVID TTL
  - Optional: `ghostunnel`, which is SPIFFE-aware, as the TLS front.

| Option | Pooling | Auth | SPIRE role |
|---|---|---|---|
| **A. RDS/Aurora PostgreSQL + RDS Proxy** | RDS Proxy | IAM DB auth token (15 min, from the function's role) | None for the DB hop. RDS does not support client-cert auth |
| **B. Self-managed Postgres 17 (EC2/EKS) + PgBouncer ≥ 1.21** (prepared statements in transaction mode) | PgBouncer | **mTLS with the X.509-SVID**: `hostssl … cert clientname=DN map=spiffe`, where `pg_ident` maps the SVID subject to a role | Direct |

**Q6 resolved by Q8: option B.** Option A also carries standing costs (RDS instance, RDS Proxy, VPC, NAT).

⚠️ Risks to verify before committing:
- With A, verify whether sqlx's prepared statements cause RDS Proxy **pinning**. If they do, the proxy holds one DB connection per client session, which removes the pooling benefit.
- With B, Postgres cert auth matches CN/DN, not the URI SAN. SPIRE registration entries must set an X.509 subject (`-x509SVIDTTL`, `subject` via the entry's DNS name or CN template), and the mapping must be tested.
- RLS needs `SET LOCAL` within a transaction. Both poolers must run in **transaction** mode; `tenant_tx` already scopes it.

### 7a.3 SPIRE workload identity

No SPIRE agent runs inside Lambda, so SVIDs are **pushed** to the function instead ([SPIFFE serverless pattern](https://spiffe.io/blog/2021-12-20-enabling-authenticated-communication-for-serverless-workloads-with-spire/)).

```mermaid
flowchart LR
  S[SPIRE Server<br/>trust domain promptexecution.com] --> A[SPIRE Agent on fung1/sm3lly<br/>spiffe-helper per Lambda identity]
  A -- X.509-SVID per Lambda identity, rotated --> SM[(SSM Parameter Store SecureString<br/>/crk/{env}/svid/{fn}, aws/ssm key)]
  SM -- Parameters and Secrets extension, cached --> L[crk-api / crk-webhooks / crk-worker]
  L -- mTLS SVID --> PG[(Postgres via PgBouncer)]
  L -- IAM role --> K[(SSM SecureString: IAP .p8, Stripe, RVS)]
```


**SPIRE on servers (Q8 resolved): components and plugins**

| Component | Where | Plugins / config | Standing cost |
|---|---|---|---|
| `spire-server` | **Existing design** ([infra docs/spire-workload-identity.md](https://github.com/PromptExecution/infrastructure/blob/main/docs/spire-workload-identity.md)): trust domain `promptexecution.com`, OIDC at `spire-oidc.promptexecution.com`, agents on `sm3lly` and `fung1` (`fleet/spire-agents.json`). **HA: 3 servers (fung1, sm3lly, rock-5c), §7a.3.1** | Today: SQLite, `join_token`, KeyManager `disk`, single server (`vultr1-1`, live, the SPOF; migration §7a.3.2). Target: DataStore `sql` → shared Postgres (primary fung1, replica sm3lly). KeyManager `disk`. UpstreamAuthority `disk`: an offline root CA signs the intermediate. NodeAttestor `x509pop` (each host gets a cert from the offline CA), plus `join_token` for bootstrap. If any host is EC2, also `aws_iid`. **Not `aws_pca`**: AWS Private CA costs about $400/month standing | none |
| `spire-agent` | Every server | NodeAttestor `x509pop`. WorkloadAttestor `unix` (uid, path, sha256) and `systemd` (unit). Add `docker` if services are containerized | none |
| **SVID push to SSM** (Q15: $0) | fung1 **and** sm3lly, both active (node alias, §7a.3.1) | No SVIDStore plugin exists for SSM, so the push is assembled from parts:<br>- One `spiffe-helper` per Lambda identity, running as its own unix user. The `unix:user:svid-crk-api` selector gives exactly one SVID per user.<br>- `spiffe-helper` writes the cert and key and calls `cmd` on every rotation: `aws ssm put-parameter --type SecureString --overwrite --name /crk/{env}/svid/{fn}`.<br>- There's no new Rust code.<br>- AWS credentials come from **JWT-SVID → IAM OIDC federation** (`AssumeRoleWithWebIdentity` against `spire-oidc.promptexecution.com`; free).<br>- Cert, key and chain for P-256 are about 2–3 KB, under the 4 KB standard-tier limit | **$0**: standard parameters are free, and the `aws/ssm` key is free |
| `spire-oidc-discovery-provider` | Servers, public HTTPS `oidc.aws.promptexecution.com` | Publishes JWKS so AWS IAM (OIDC provider), zot (`bearer.oidc`) and GitHub/others can verify JWT-SVIDs | none |
| `spiffe-helper` | Next to SPIFFE-unaware daemons | Writes and rotates SVID cert files, then reloads the daemon: PgBouncer, Postgres server cert, zot TLS | none |
| `ghostunnel` (optional) | Server edge | SPIFFE-native mTLS proxy in front of PgBouncer or zot | none |

Workload SPIFFE IDs:
- `…/{env}/srv/{postgres,pgbouncer,zot}`
- `…/{env}/publisher/{name}`
- `…/{env}/lambda/{fn}`
- `…/{env}/reporting/{consumer}`

The flow, step by step:
1. **SPIFFE IDs** are `spiffe://promptexecution.com/{env}/lambda/{fn}`, for example `spiffe://promptexecution.com/prod/lambda/crk-webhooks`. Add `…/{env}/reporting/{consumer}` for analytics readers.
2. **Registration entries.** One per Lambda identity: parent = the `svid-pushers` node alias (fung1 + sm3lly), selector `unix:user:svid-{env}-{fn}`. Each environment gets its own entries.
3. **The pusher's IAM role** (assumed with the JWT-SVID) can only `ssm:PutParameter` on `/crk/*/svid/*`.
4. **Each Lambda's execution role** can `ssm:GetParameter` on **its own** `/crk/{env}/svid/{fn}` and nothing else, so a function is entitled to exactly one SVID.
5. **Rotation.** The agent re-pushes before expiry. The function re-reads when the extension's cache TTL (≤ ¼ of the SVID TTL) runs out, and reconnects the DB pool when the certificate changes.
6. **What uses the SVID:**
   - DB mTLS (option B).
   - Service-to-service calls to any non-AWS internal service, which verify against the SPIRE trust bundle.
   - The function's own Apple, Stripe and Amazon secrets are still read with the IAM role. AWS IAM is the authority on AWS resources, and SPIRE does not front SSM.
7. **Terraform/CI:** GitHub Actions deploys through OIDC → IAM role. Optional: the operator workstation and CI get AWS credentials from SVIDs through **IAM Roles Anywhere** (trust anchor = SPIRE upstream CA, `aws-spiffe-workload-helper`).
8. **Watch:** AWS IAM "agent and workload identity" (SPIFFE, in preview since 2026-12-04) currently covers EKS and AgentCore, **not Lambda**. If Lambda support arrives, it could replace the svidstore push. Re-evaluate at M8.

🚩 An SVID stored in SSM is a bearer credential while it is valid. Keep the TTL short (≤ 1 h), use one parameter per function (`aws/ssm` managed key, no $1/month CMK), and have CloudTrail alert on any `GetParameter` from a principal that isn't the matching function role.

#### 7a.3.1 SPIRE HA: no single server (Q26, owner 2026-12-20)

`vultr1-1` (rebuilt after vultr1 was destroyed) is today the only SPIRE server, so it is a single point of failure. Target: **3 servers on hosts we already run, $0 extra.**

| Host | Role |
|---|---|
| `fung1` | spire-server + Postgres **primary** (SPIRE datastore) + oidc-discovery-provider + cloudflared connector |
| `sm3lly` | spire-server + Postgres **streaming replica** + oidc-discovery-provider + cloudflared connector |
| `rock-5c` (confirmed by owner) | spire-server only (talks to the primary). Gives a quorum of servers while one host is down for maintenance |

Design, per [Scaling SPIRE](https://spiffe.io/docs/latest/planning/scaling_spire/) (HA servers in one trust domain share one SQL datastore; each server keeps its own CA):
1. **Datastore:** `sql` plugin → Postgres on fung1, async streaming replica on sm3lly. SQLite can't be shared. 🚩 Bottom turtle: SPIRE's own DB connection MUST NOT depend on SVIDs; use a static client cert from the offline root (or scram password from SSM), not spiffe-helper.
2. **Trust anchor:** UpstreamAuthority `disk` with one offline root; each server's intermediate is signed by it. The trust bundle (root) stays the same whichever server signs, so agents, PgBouncer, zot and AWS IAM Roles Anywhere never see an anchor change. KeyManager `disk` per server.
3. **Agent addressing:** `server_address = spire.aws.promptexecution.com`, one A record per server (tailnet 100.x addresses; Route 53 records in the existing zone are free). This replaces `vultr1-1.tail66c8ec.ts.net` in `spire-agent/agent.conf.tpl`. Failover when one record is dead must be proven in the drill below (gRPC re-dial behaviour).
4. **Node attestation:** `x509pop` (host cert from the offline root) replaces `join_token`, so a re-provisioned agent needs no manual token. `join_token` stays only for first bootstrap.
5. **Lambda SVID push:** one **node alias** (`spiffe://promptexecution.com/node-alias/svid-pushers`, selector = x509pop subject of fung1 and sm3lly). Each Lambda entry's parent is the alias, so spiffe-helper runs on **both** hosts and both push to `/crk/{env}/svid/{fn}`. Both SVIDs are valid; last writer wins. One host down = no gap.
6. **OIDC:** oidc-discovery-provider on fung1 and sm3lly behind one Cloudflare tunnel with two connectors (cloudflared replicas, free). The JWKS is read from the shared datastore, so both return the same keys.
7. **Backups:** nightly `pg_dump` of the SPIRE DB + offline root kept offline; age-encrypted copy to R2 (pattern from infra#266).

Failure behaviour (SVID TTL 1 h, agents renew at ½ TTL):

| Failure | Effect | Recovery |
|---|---|---|
| 1 SPIRE server down | None. Agents reach another A record | Restart host |
| fung1 down (DB primary + 1 pusher) | Agents keep cached SVIDs. Servers can't write → no new or renewed SVIDs. sm3lly keeps pushing until its SVIDs expire. **≈30–60 min before workloads break** | Promote the sm3lly replica (`pg_ctl promote`, runbook), point the servers' `connection_string` at it. Target < 15 min |
| sm3lly down | None (replica + 2nd pusher lost) | Restart, re-sync replica |
| Offline root compromised | Full re-key | Runbook: new root, bundle rotation |

Alerts: SVID remaining TTL < 30 min in SSM (CloudWatch metric from the Lambda, free tier), replica lag, fewer than 2 servers healthy.

**Later (watch):** the spiffe.io blog "Bottom Turtle That Heals Itself" (2026-08-23) pattern (two fully independent servers, own SQLite each, `spire-trust-sync` federation, `spire-ha-agent`) removes the shared-DB failure mode entirely. Its client side is young; re-evaluate at M8 and move if it is stable.

**Infra work (separate PR in `PromptExecution/infrastructure`):** server config on 3 hosts, `agent.conf.tpl` address + x509pop, Route 53 records, node-alias entry, cloudflared replica, promote runbook, failover drill as a `just spire-ha-drill` recipe.

#### 7a.3.2 Migration runbook: vultr1 → fung1/sm3lly/rock-5c, then retire vultr1 (plan only)

**Current state (verified 2026-12-20, infra `main` f81eb3b):** the original vultr1 was destroyed 2026-10-07 (infra#265). It was rebuilt as **`vultr1-1`** ($5/mo, 1 GB), which is the **only live SPIRE server**. It runs, as podman containers under `spire.service`: `spire-spire-server` (SQLite + `keys.json` on `/mnt/hub-data/spire-server`, self-signed CA rotating about every 12 h), `spire-oidc-discovery-provider` and `cloudflared-spire` (tunnel for `spire-oidc.promptexecution.com`), plus a nightly age→R2 backup. Agents are `fung1` and `sm3lly` (join_token). Sources: infra `docs/nats-topology.md`, `docs/journal/2026-12-06.md`. Its Terraform (`terraform/vultr-hub`, PR #267) was closed unmerged; Vultr state was removed and `terraform/b00t/vultr_node.tf` still defines the old node (never `apply`).

**Why a cutover and not a live join:** SPIRE can't share a SQLite file, and there's no supported SQLite → Postgres datastore migration. The new cluster also moves from a self-signed, 12-hour-rotating CA to a stable offline root (§7a.3.1), so the X.509 anchor changes once. Only 2 agents trust it today, and AWS IAM, Entra and Tailscale trust the **JWKS** at the same issuer URL, which they re-fetch. One planned window is cheaper and safer than running two clusters side by side.

🚩 Bottom turtle: `tofu`, the AWS console and Entra all sign in through SPIRE (`AWS_PROFILE=spire-agent`). Before the window, confirm a **break-glass login that does not use SPIRE** (AWS root or an IAM user with MFA, plus the Vultr and Cloudflare API tokens), or a failed cutover locks us out of the tools needed to roll back.

| Phase | Steps | Verify | Rollback |
|---|---|---|---|
| P0 Prep | Break-glass check. Fresh vultr1-1 backup to R2 (`spire-backup.service`) and test the restore on a scratch host. `entry show -output json` → file. Inventory every relying party: AWS IAM OIDC provider + `spire-agent-*` roles, Entra federated credentials, Tailscale federation, anything else reading the JWKS. Make the offline root and the x509pop host certs for fung1, sm3lly and rock-5c | Restore test boots with the same bundle | n/a |
| P1 Build (no traffic) | Postgres primary on fung1, replica on sm3lly (§7a.3.1). spire-server on fung1, sm3lly and rock-5c: `sql` datastore, UpstreamAuthority `disk`, same `trust_domain` and `jwt_issuer = https://spire-oidc.promptexecution.com`. Port 8081 on the tailnet only. oidc-discovery-provider on fung1 and sm3lly, **not yet on the tunnel**. Import the entries, re-parented to the `svid-pushers` node alias or to the new x509pop agent IDs | `healthcheck` OK on all 3. A test agent on rock-5c attests with x509pop and fetches an SVID. The local JWKS has keys | Stop the new units |
| P2 Agent dry run | Second agent instance on sm3lly (new socket path, new data dir) points at `spire.aws.promptexecution.com` | Gets an SVID with the expected SPIFFE ID | Stop it |
| P3 Cutover window (~30 min) | (a) Add cloudflared connectors on fung1 and sm3lly to the `spire-oidc` tunnel, routed to the new providers. Remove the vultr1-1 connector. (b) On fung1 and sm3lly: stop the agent, move `agent-data.json` aside (2026-12-06 lesson: the cached bundle wins over `trust_bundle_path`), install the new `agent.conf` (server address, x509pop, offline root bundle; drop the `--add-host vultr1-1` line from `container-spire-agent.service.tpl`), then start. (c) Stop `spire.service` on vultr1-1, **without deleting anything** | `AWS_PROFILE=spire-agent aws sts get-caller-identity` = `spire-agent-<host>` on both. Entra and Tailscale federation logins work. `curl https://spire-oidc.promptexecution.com/keys` shows the new `kid`s. `tofu plan` works through SPIRE | Start `spire.service` on vultr1-1, restore the old connector, old agent.conf and the moved `agent-data.json` |
| P4 Failover drill | Stop the server and Postgres on fung1. Promote the sm3lly replica. Then stop rock-5c's server | Agents keep SVIDs, AWS sts works, and Lambda SVIDs in SSM keep refreshing (§7a.3.1 table) | Restart and re-sync |
| P5 Bake (7 days) | vultr1-1 stays powered on with SPIRE stopped. Watch the alerts from §7a.3.1 | No SVID-TTL alerts | P3 rollback still possible |
| P6 Retire vultr1-1 | Final age→R2 archive of `/mnt/hub-data` (keep 90 days). Update infra docs and config: `fleet/tailscale-ips.json` and the `vultr1-1.ts.promptexecution.com` record, `spire-agent/agent.conf.tpl`, `docs/spire-workload-identity.md`, `docs/ENTRA-ONBOARDING.md`, the `nats-topology.md` banner, and remove `terraform/b00t/vultr_node.tf`. Remove the tailnet node. Destroy the instance and its block volume in Vultr (not in Terraform state, so this is a one-off API call or console action, logged in `docs/journal/`) | `dig` and tailnet show no vultr1-1. Vultr bill is $0 | Archive restore onto a new host (same `keys.json` = same old CA) |

All infra changes go through one PR in `PromptExecution/infrastructure` (server configs, agent template, DNS, tunnel connectors, a `just spire-ha-drill` recipe, this runbook). Saving: −$5/mo, and the single point of failure is gone.

### 7a.4 Terraform layout (OpenTofu ≥ 1.10)

```
infra/
  modules/
    crk-analytics/      # S3 (SSE-S3, lifecycle), Glue table, Firehose (Parquet), Athena workgroup (bytes-scanned cap)
    crk-iam-oidc/       # IAM OIDC provider for SPIRE oidc-discovery (JWT-SVID → AWS roles)
    crk-secrets/        # secrets (AWS-managed key): appstore-iap-key, stripe-*, db; spire-svid/* placeholders
    crk-lambda/         # function + role + log group + alarms + reserved concurrency (for_each over fns)
    crk-http/           # API Gateway HTTP API, routes, custom domain, ACM, Route53 record
    crk-schedule/       # EventBridge Scheduler → crk-worker
    spire-svidstore/    # IAM policy for the SPIRE agent; registration entries (spire-server CLI via terraform_data, UNVERIFIED provider)
  envs/
    dev/   main.tf (pre-prod copy of the stack; api.dev.aws.promptexecution.com)        backend: s3 + use_lockfile
    prod/  main.tf (shared backend; stores = { "shop.app4.dog" = {...}, "sh0p.app4.dog" = {...},
                    "sh0p.aws.promptexecution.com" = {...} } → custom domains, ACM, Route53) backend: s3 + use_lockfile
```

- The bundle zip is the only artifact (`target/lambda/*/bootstrap.zip`). Terraform consumes the zip path, and the hash triggers the update.
- Secrets *values* are **never** in tfstate: Terraform creates empty secrets, and values are put out-of-band (`just secret-put`). The state bucket is versioned and encrypted.
- Prod `apply` only runs through CI on a tag, with a manual approval environment. Dev `apply` runs on merge to the integration branch.
- Envs are **infrastructure** stages (dev, prod), not stores. All three stores run on prod: `sh0p.*` stores are staging *tenants* on the shared prod backend, with Apple sandbox for `sh0p.app4.dog`. The dev stack is for backend changes before prod and holds only seeded test shops.
- Adding a store = add an entry to the `stores` map (domain, ACM, Route53 zone) + `POST /admin/api/v1/shops` + its `appstore_apps` row. No new Lambda.
- Terraform creates the empty secret `crk/appstore/{team_id}/{key_id}` for each Apple team (`apple_teams` var); the value is put with `just secret-put`.


### 7a.5 Cost: standing vs usage

The owner's target is analytics **under $1/month total, with usage-only charges**. Existing DNS zones (`aws.promptexecution.com`) are assumed.

| Analytics item | Pricing (us-east-1) | Estimate (1M events/month, ~1 GB, 300 queries) |
|---|---|---|
| Firehose Direct PUT + Parquet conversion | ~$0.029/GB ingested (5 KB record rounding) + ~$0.018/GB conversion | ~$0.25 (with records batched to ≥ 5 KB) |
| S3 Standard + PUT/GET | $0.023/GB-month, $0.005/1k PUT | < $0.05 |
| Glue Data Catalog | Free up to 1M objects and 1M requests | $0 |
| Athena | $5/TB scanned, 10 MB minimum per query | 300 × 10 MB = 3 GB ≈ $0.015 |
| **Total** | Usage only | **≈ $0.30/month**. It stays under $1 up to roughly 3–4M events/month or about 150 GB scanned |

⚠️ **Standing costs in the rest of this plan.** These are not analytics, but they fall outside "usage only":

| Item | Standing | Plan choice |
|---|---|---|
| NAT gateway / interface VPC endpoints | ~$32/month / ~$7/month per AZ each | **Avoided**: Lambda runs outside the VPC |
| AWS Private CA (`aws_pca`) | ~$400/month | **Avoided**: `disk` upstream authority |
| KMS customer-managed keys | $1/key/month | **Avoided**: AWS-managed keys |
| QuickSight | Per user per month | **Avoided**: Athena only |
| RDS + RDS Proxy | Instance-hours | **Avoided**: option B, Postgres on our servers |
| Secrets | **$0** (Q15 resolved) | **SSM Parameter Store, standard tier, SecureString**, declared as code in [PromptExecution/infrastructure#379](https://github.com/PromptExecution/infrastructure/pull/379) (`terraform/aws/ssm-crk-secrets.tf`, `SSM-CRK-SECRETS.md`; no clickops), with the AWS-managed `aws/ssm` key, which has no monthly fee. It holds Lambda SVIDs, Apple IAP keys, Stripe keys and Amazon RVS secrets. Limits: 4 KB per value, 10,000 parameters, default throughput. KMS decrypt calls on the AWS-managed key fall in the free tier at Lambda-cached volumes. zot's bearer verification key is a file on fung1. **Secrets Manager is not used** |
| Route53 | $0.50 per hosted zone per month | Existing zone; a new store domain zone adds $0.50 |
| Lambda, API Gateway HTTP API, EventBridge Scheduler, CloudWatch Logs | Usage only | Set log retention to 14 days |

## 8. Test plan (TDD, right side of the V)

Write each test first and keep it failing until its milestone lands. DB tests use `#[sqlx::test] #[ignore]` and run under `just api-test`.

| ID | Level | Test |
|---|---|---|
| T-milli | unit + proptest | Minor ↔ milli round trip for every ISO currency. Values that are not exact are rejected. Apple 0-decimal overrides |
| T-price | unit + proptest | Price layer: catalog price → discount/loyalty → FX (`rust_decimal`) → Apple rounding → milli; quote frozen and expires after 15 min; client price never accepted. Field length and period validation |
| T-critter | sqlx + real zot in CI (single binary) | Entitlement from each `source`; a non-owner gets 403 on `/token`; token scope = one repo, pull only; revoke pushes a revocation attestation; attestation verifies with the KMS public key and contains no PII |
| T-policy | unit | `can()` table from `tests/fixtures/platform_policy.json`: iOS never unlocks from an NFT source; iOS hides creator features; Android allows NFT use |
| T-loyalty | sqlx + proptest | Earn/burn ledger never goes negative; redeem is atomic (points burned ⇔ code/card issued); replay of the same `source_ref` is a no-op; gift card rejected for App Store checkout |
| T-sign | unit | Golden V2 JSON for all 4 ops. JWS decodes with a test P-256 key: `aud=advanced-commerce-api`, `kid`, `bid`, `nonce` unique, **no `exp`**, `request` b64 equals the golden JSON |
| T-verify | unit | rcgen chain: valid notification accepted; wrong root, wrong bundleId, wrong environment, tampered payload and expired leaf each rejected |
| T-notify | unit | Type × subtype → `Effect` table, loaded from `tests/fixtures/notifications.json` (not inline) |
| T-fsm | proptest-state-machine | Any permutation or duplicate of events reaches the same final entitlement; terminal states hold |
| T-dedup | sqlx | The same `notificationUUID` twice changes nothing the second time; RLS hides other shops' rows |
| T-db | sqlx | `ONE_TIME_CHARGE` → order `paid`; `REFUND` → `refunded` with the correct increment |
| T-http | axum + sqlx | `/appstore/requests` returns 404, 409 or 422; another shop's variant is invisible; webhook `{shop_id}` mismatched with bundleId/environment gives 400; a second shop claiming the same (bundle_id, environment) violates the unique constraint; shop A's request is signed with shop A's team key only |
| T-ops | wiremock | 429 with `Retry-After` ms is honoured; a retryable 500 reuses the same `requestReferenceId`; a non-retryable error marks the op `failed`; `governor` caps at 5/s |
| T-reconcile | wiremock + sqlx | A missed notification is recovered from the history replay |
| T-config | unit | Missing or invalid key leaves the routes unmounted; `Debug` hides the key; FILE and SECRET_ARN are mutually exclusive |
| T-lambda | unit | `lambda_http` request fixtures (API Gateway v2, including base64 bodies) through the same `Router`: webhook raw bytes preserved, routes reach the same handlers as `serve`. Worker tick is bounded and idempotent under two concurrent invocations (`SKIP LOCKED`) |
| T-infra | CI | `tofu fmt -check`, `tofu validate`, `tflint`, and `checkov` or `trivy config` on `infra/`; `tofu plan` per env with no secret values in the plan |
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
lambda-build:                  # arm64 bootstrap zips for crk-api / crk-webhooks / crk-worker
    cargo lambda build --release --arm64 -p commercerack-lambda --output-format zip
tf-plan env="dev":             # env ∈ dev|prod
    tofu -chdir=infra/envs/{{env}} init -input=false && tofu -chdir=infra/envs/{{env}} plan -input=false
tf-apply env="dev":            # prod only through CI with approval
    tofu -chdir=infra/envs/{{env}} apply -input=false
secret-put env name file:      # put a secret value out-of-band (never in tfstate)
    aws secretsmanager put-secret-value --secret-id crk/{{env}}/{{name}} --secret-binary fileb://{{file}}
```

## 10. Milestones

| M | Deliverable | Exit criteria |
|---|---|---|
| M0 | Owner decisions done (Q5, Q10, Q12, Q18 resolved 2026-12-23). Two ACA requests (App4.Dog app on the App4.Dog team, PromptExecution test app on the PromptExecution team). ACA form + Addendum filed **per team**. Generic product IDs created (`{bundle}.aca.generic.consumable`, `.aca.generic.subscription`). Crate spike for TLS/crypto feature compatibility | Spike notes in `docs/review-log.md` |
| M1 | Crate skeleton, `config`, `money`, `request`, `sign` | T-milli, T-price, T-sign and T-config green; mutants 0 missed |
| M2 | Migration, `verify`, `notify`, `entitle`, `ledger`, webhook route | T-verify, T-notify, T-fsm, T-dedup and T-db green; RLS guard green |
| M3 | `/appstore/requests` one-time charge, order integration, entitlement read | T-http green; sandbox one-time charge E2E |
| M4 | Subscriptions: create, modify (add-ons), reactivate, cancel, revoke | Sandbox subscription E2E |
| M5 | Refund, consumption, changePrice/changeMetadata/migrate, ops queue | T-ops green |
| M6 | Reconciliation sweep (iterates over every enabled `appstore_apps` row), per-app admin config, `reporting` schema + `crk_reporting` role, outbox → S3 Parquet | T-reconcile green; 2-shop isolation test; reporting role can't write and app roles can't read across tenants |
| M8 | `crates/lambda` + `infra/` modules: dev stack, then the prod shared backend with stores `sh0p.aws.promptexecution.com` → `sh0p.app4.dog` (Apple sandbox) → `shop.app4.dog` (Apple production). SPIRE svidstore + per-fn secrets | T-lambda green; `tofu plan` clean in CI; sandbox `TEST` notification reaches `sh0p.app4.dog`; SVID rotation drill passes |
| M9 | Critter OCI ownership (§4a), claim codes (phygital), price translation layer (§4.1) | T-critter, T-price green; a phygital claim unlocks the critter in a TestFlight build |
| M10 | FURT loyalty ledger + redeem (§4b) | T-loyalty green |
| M11 | `platform_policy` (§0.2), NFT mint via `ChainAnchor` (`subxt`), `TwinFabricator` (manual → jlc_custom) | T-policy green; mint on testnet (Paseo/Westend) |
| M12 | `stores` generalization + **Google Play Billing** provider (RTDN via Pub/Sub push, `purchases.products` verify/acknowledge). **Priority #1 after Apple** (owner) | T-google (fixtures: RTDN envelope, Play Developer API via wiremock) green; license-tester purchase reaches the test store |
| M13 | Samsung Tizen TV: wasm storefront as a Tizen web app + `samsung` StoreProvider (Checkout dynamic products, Verify URI) | Purchase on a 2020+ Samsung TV reaches the test store |
| M14 | Vega (Fire TV Stick 4K Select): Vega CLI / Vega Studio, spike path A, then B. **After M13** (owner) | Q24 spike result |
| M15 | Amazon Appstore provider (RVS/RTN), Fire OS build flavor | T-amazon (fixtures: RTN SNS envelope, RVS responses via wiremock, `betaProductTransaction` routing) green; Live App Testing purchase reaches the test store. **Last** (owner) |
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
| Key leak | SSM SecureString, IAP keys readable only by `crk-api`/`crk-worker`, one secret per Apple team, redacted `Debug`, no DB or tfstate storage. A leaked team key affects all of that team's apps: revoke it in App Store Connect and rotate `key_ref` |
| Cross-tenant leak via shared backend | RLS on every tenant table (guard test), global UNIQUE on app environment, the reporting role is the only BYPASSRLS role and is read-only on views |
| One app has only 2 notification URLs | Max 2 stores per app (prod + staging); more stores need more apps |
| Phygital claim code read as "own unlock mechanism" (3.1.1 bans QR or license-key unlocks) | Rely on 3.1.4: the toy is optional, and every claimable critter is also an ACA SKU. Explain this in App Review notes and give a reviewer claim code |
| Gift card or points mistaken for unlocking digital goods | Gift cards are Stripe-only (409 on App Store); points are never sold |
| FX drift between quote and purchase | 15-min quote TTL; the order stores the frozen Apple amount and the rate |
| Lambda DB connection storms | `connect_lazy`, pool max 2, reserved concurrency, PgBouncer/RDS Proxy |
| RDS Proxy pinning with sqlx prepared statements (option A) | Spike in M8; fall back to option B |
| SVID in SSM is a bearer credential | ≤ 1 h TTL, per-fn parameter, CloudTrail alert |
| SPIRE agent down → SVIDs expire → DB auth fails | Two agents (HA), alarm when the SVID's remaining TTL < 50% |

## 12. Open questions (owner)

- ~~**Q1.**~~ **Resolved:** critters (signed OCI artifacts), a large one-time catalog; phygital toys, crowdsourcing and FURT loyalty are in scope (§0.1).
- ~~**Q2.**~~ **Resolved 2026-12-20:** multi-store from the start. One shared PromptExecution backend; stores `shop.app4.dog`, `sh0p.app4.dog` and test store `sh0p.aws.promptexecution.com`; shared reporting and analytics; AWS Lambda via Terraform; SPIRE identity (§7a).
- ~~**Q3.**~~ **Resolved:** our catalog is the only price source; Apple currency is handled by a translation layer (§4.1). No Apple price-point storage.
- ~~**Q4.**~~ **Resolved:** regular orders.
- ~~**Q5.**~~ **Resolved (owner 2026-12-23):** yes, send consumption info. A critter counts as consumed once its OCI blob has been downloaded (the Worker's signed-URL/JWT fetch is the evidence); `crk-worker` answers each `CONSUMPTION_REQUEST` from that record.

- ~~**Q7.**~~ **Resolved:** the test store gets a non-public test app (TestFlight-only, sandbox) with its own ACA request (§7a.0).
- ~~**Q9.**~~ **Resolved:** S3 + Athena, usage-only, under $1/month (§7a.5).
- ~~**Q10.**~~ **Resolved (owner 2026-12-23): one Apple developer team per endeavor.** Each team files its own ACA request + Addendum and has its own IAP key; `appstore_apps.key_ref` is already per app (team key), so no schema change. App4.Dog app → App4.Dog team; the PromptExecution test app → PromptExecution team.
- ~~**Q8.**~~ **Resolved:** SPIRE runs on our servers (§7a.3 plugin table). ~~**Q6.**~~ follows from that: option B.
- ~~**Q11.**~~ **Resolved:** creator-designed critters, on Android and web only. Creator payouts will need Stripe Connect (KYC/tax) when monetized; YAGNI until then.
- ~~**Q12.**~~ **Resolved:** ECB daily reference rates; default rounding policy per shop = `nearest` (owner 2026-12-23).
- ~~**Q13.**~~ **Revised (owner 2026-12-20, workspace#462):** GAR stays the source of truth, R2 is the add-only backup, and the Worker enforces paid access with middleware-minted JWTs. zot is deferred (§4a).
- ~~**Q15.**~~ **Resolved:** SSM Parameter Store standard tier, $0 (§7a.5).
- ~~**Q16.**~~ **Resolved:** found in `PromptExecution/infrastructure` #294/#296/#361–#364/#372 and `app4dog/workspace` #387/#388/#413/**#462** (GAR → R2 mirror, the Cloudflare/R2 work); assessed in §4a.
- ~~**Q25.**~~ **Evaluated: Zitadel authenticates, the middleware authorizes and mints zot tokens.**
  - Zitadel is already deployed (`PromptExecution/infrastructure/terraform/app4dog-zitadel`: Cloud Run with `min_instances` and `cpu_idle`, plus Neon with autosuspend, so standing cost is near $0).
  - Zitadel is the right **identity** source: users and families, Apple/Microsoft IdPs, OIDC for the apps. It is the wrong **zot access-token** minter, for three reasons:
    1. zot's `bearer.oidc` mode treats tokens as identity only and ignores the per-repo `access` claim, so per-critter grants would need static `accessControl` config.
    2. zot's `bearer.cert` mode wants a fixed public key, while Zitadel rotates its signing keys (JWKS).
    3. Putting entitlements into Zitadel tokens through Actions (complement token) means an HTTP call to the middleware on every token issuance, stale grants until expiry after a refund, and token bloat with large critter collections.
  - Flow: the app logs in with Zitadel → calls the middleware's zot token realm with its Zitadel access token → the middleware checks entitlements (fed by commercerack outbox events) → mints a short-lived zot JWT with the `access` claim, signed by the middleware's own key (`bearer.cert`).
  - commercerack stays the source of purchase truth.
- ~~**Q26.**~~ **Resolved (owner 2026-12-20): multiple SPIRE servers, no SPOF.** Design in §7a.3.1. rock-5c confirmed as the 3rd host; vultr1-1 retired after cutover (§7a.3.2).
- ~~**Q14.**~~ **Resolved:** FURT is an internal points ledger with an adapter trait. Earn and conversion rates are set per shop.
- ~~**Q17/Q19.**~~ **Resolved (owner 2026-12-23): Polkadot.** Critter NFTs are minted on Polkadot Asset Hub with the `nfts` pallet (common-good chain, no parachain slot).
- **Q20.** Deferred (owner 2026-12-23: too early in the process). `TwinFabricator` stays `manual`; revisit when the simulator and kit pipeline exist.
- ~~**Q18.**~~ **Resolved (owner 2026-12-23):** disable those storefront currencies; no secondary feed.
- ~~**Q21.**~~ **Resolved (owner 2026-12-23): one SKU per critter**, bulk-uploaded from the catalog. The §4.1 translation layer computes each SKU's list price at upload time; a catalog price change means a re-upload.
- **Q22.** Deferred to M15 (owner 2026-12-23). NFT unlocks stay off on Fire until Amazon confirms.
- ~~**Q23.**~~ **Resolved (owner 2026-12-20):** Google Play is #1 after Apple (M12).
- ~~**Q24.**~~ **Spiked 2026-12-25 (anycommerce PR #9, `docs/vega-spike.md`), on the Vega Virtual Device: path A is GO for browse + cart.** Vega WebView = Chromium 144; wasm incl. SIMD, WebGL2, IndexedDB work; the `--mode vega` single-file storefront boots from packaged files. The API must be https + accept origin `null` (or serve the storefront over https). IAP is still unverified: Amazon's IAP lib crashes on first call without App Tester (needs a developer-portal download). Path B is not needed for the storefront.
- ~~**Q27.**~~ **Resolved (owner 2026-12-20):** Amazon Appstore is last (M15).

## Sources

- https://developer.apple.com/in-app-purchase/advanced-commerce-api/
- https://developer.apple.com/documentation/advancedcommerceapi (changelog, ratelimits, errorcodes, prices, taxcodes, period, requestinfo, onetimechargecreaterequest, subscriptioncreaterequest, setting-up-generic-product-identifiers)
- https://developer.apple.com/documentation/storekit/sending-advanced-commerce-api-requests-from-your-app
- https://developer.apple.com/documentation/storekit/generating-jws-to-sign-app-store-requests
- https://developer.apple.com/documentation/appstoreservernotifications (notificationtype, subtype, responding-to-app-store-server-notifications)
- https://developer.apple.com/documentation/appstoreserverapi (jwstransactiondecodedpayload, jwsrenewalinfodecodedpayload, generating-json-web-tokens-for-api-requests)
- https://crates.io/crates/app-store-server-library, https://pypi.org/project/app-store-server-library/
- https://docs.aws.amazon.com/lambda/latest/dg/rust-http-events.html, https://docs.rs/crate/lambda_http/1.2.1
- https://spiffe.io/blog/2021-12-20-enabling-authenticated-communication-for-serverless-workloads-with-spire/ (svidstore push model)
- https://pkg.go.dev/github.com/spiffe/aws-spiffe-workload-helper (IAM Roles Anywhere with SVIDs)
- https://www.unite.ai/aws-iam-previews-spiffe-identities-for-ai-agents-and-workloads/ (AWS IAM workload identity preview, 2026-12-04)
- https://developer.apple.com/app-store/review/guidelines/ (3.1.1 gift cards/NFTs/crypto, 3.1.3(b), 3.1.3(e), 3.1.4 hybrid physical products)
