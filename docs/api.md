# CommerceRack API (Rust, greenfield)

Headless Shopify-alternative backend on Postgres.

## Crates (`crates/<dir>` → package `commercerack-<dir>`)

| crate | role |
|---|---|
| core | `Id` (uuid v7), `Money {amount_minor: i64, currency}`, `Address`, `Error`, figment `Config` (`CRK_*`) |
| db | pool, the **single** migration set (`crates/db/migrations`, `MIGRATOR`), `tenant_tx` |
| auth | argon2id passwords, opaque bearer tokens (sha256 at rest), staff RBAC, API keys, `Shop`/`Staff`/`Customer` extractors |
| catalog | products, options, variants, collections |
| inventory | locations, items, levels (available/committed/incoming), append-only ledger; sellable = active locations, checkout draws default-first then other locations, cancel/fulfill return to the drawn locations |
| customer | customers (guest or registered, separate rows), addresses |
| shipping | zones (countries, optional provinces) + rates (flat / weight / price tiers, free-over threshold); pure `quote()` |
| tax | destination tax rates (country + province stack), half-even rounding; pure `compute()` |
| discount | discount codes: pure `amount` (percentage bps / fixed, min subtotal, window, usage limit) + repo with atomic `redeem` |
| giftcard | gift cards: hashed codes, ledger + cached balance, row-locked `redeem`, `refund_order` |
| cart | carts + lines priced server-side; discount → shipping → tax in `totals`, gift card tender in `totals.due` |
| rules | pure rules shared with the browser (wasm32): order state machine, variant grid, price changes, shipping + tax quotes |
| order | checkout → order snapshot, cancel, fulfill |
| payments | Stripe PaymentIntents (card, Apple Pay, Google Pay), signed webhooks → `order::record_payment` (`docs/payments.md`) |
| media | upload checks (magic bytes vs declared type, size), bounded thumbnails (`image`), object_store (fs / S3 / memory) |
| events | transactional outbox (`outbox_events`): `publish` in the state-change tx, relay `claim` + `mark_dispatched` (SKIP LOCKED) |
| notify | minijinja email templates per topic, sent through Amazon SES (one tenant per shop) |
| jobs | outbox relay → EventBridge; email of one event (`mail::deliver`); unpaid-order expiry + Stripe reconciliation sweeps |
| api | axum routers + utoipa OpenAPI |
| server | `commercerack serve | worker | migrate | bootstrap [--if-missing] | openapi` |

## Tenancy

One database; every tenant table has `shop_id` and **forced RLS** (`crk_enable_tenant_rls`).
Requests run in `tenant_tx`: `SET LOCAL ROLE crk_app` + `app.shop_id`, so RLS applies even to the table owner.
Unset tenant → zero rows (fail closed). `tests/rls.rs` asserts every `shop_id` table has forced RLS.
Production should log in as a non-superuser member of `crk_app` + `crk_relay` + `crk_platform`; `non_superuser_login_role_serves_admin_and_checkout`
runs admin auth and a checkout that way (superuser test pools bypass RLS and once hid a staff-auth bug).
`crk_platform` holds the pre-tenant access (sessions, API keys, shop bootstrap); `crk_app` has no grant on
`sessions` / `api_keys`, sees only its own `shops` row (may bump `order_seq` only), reads `shop_domains` and only
inserts `stripe_events` (`tests/rls.rs` `crk_app_grants_are_narrow`).
Composite FKs `(shop_id, id)` stop child rows pointing across tenants; `tenant_fks_include_shop_id` guards every FK.

## HTTP

- `/admin/api/v1/*` — `Authorization: Bearer <staff session | API key>`; tenant from the token. Roles: staff < admin < owner (reads: staff, writes: admin).
- `/storefront/api/v1/*` — tenant from `X-Shop-Domain`, else `Host`. Optional customer bearer; a token from another shop is rejected.
- `/healthz`. `/openapi.json` and `/docs` (Scalar, loads its script from a CDN) only with `CRK_SERVE_DOCS=1`; `just openapi` writes the same document. `CRK_SERVE_ADMIN=0` removes `/admin/api/v1`, for an instance that faces shoppers only.
- Every response carries `Strict-Transport-Security`, `X-Content-Type-Options: nosniff` and a `Content-Security-Policy` that lets a browser run, load and frame nothing (`/docs`: its own).
- Staff sessions end after `CRK_STAFF_IDLE_HOURS` (12) without a request, and at their lifetime at the latest. API keys end after `expires_in_days` (1 to 730, default 365); `GET /api-keys` shows `expires_at`, null for keys made before this existed.
- A cart id opens the order it became for `CRK_CART_TTL_DAYS` (90) after checkout; a signed-in customer keeps access to their own. The worker deletes carts nobody changed for that long.
- Errors: `{"error": {"code": "not_found|invalid|conflict|unauthorized|forbidden|rate_limited|busy|internal", "message": "…"}}`.
- Rate limits (in process, per replica; 429 `rate_limited`): staff + customer login and registration, discount +
  gift card code attempts, new carts, checkouts, payment calls. Config below (`0` disables a limit).
- Time limits: 60 s per request, 15 s per SQL statement, 5 s per lock wait, 30 s idle inside a transaction, 10 s
  for a free connection. Running into one is 503 `busy`: nothing was committed, so the client may send it again.
- Staff login runs exactly one argon2 verify whether the email exists or not (no timing oracle). Argon2 runs on the blocking pool, at most one job per CPU (`password::hash_async` / `verify_async`).
- Customers: `POST /customers` creates a **new registered** customer; a guest record with the same email (from
  guest checkouts) stays separate and its orders are **not** adopted, and later anonymous checkouts never attach
  to a registered account (only a logged-in checkout does). Linking guest orders to an account needs a
  verified email: SSO login provides it (below).
- Customer SSO (Zitadel / any OIDC IdP): `POST /auth/oidc {"access_token"}` → the same `{token, customer}` as
  password login. One IdP login = one customer **per shop**. The Zitadel access token also works directly as
  the storefront/payments bearer (non-`crk_` bearer). See [zitadel-sso.md](zitadel-sso.md).
- Staff SSO (Microsoft Entra ID, never Zitadel): `POST /admin/api/v1/auth/entra {shop, access_token}`; role from
  Entra app roles / managed group; every admin login and request is an `audit` event. Existing password staff
  rows join only via `POST /admin/api/v1/auth/entra/link {access_token}` (their own session). See [entra-admin.md](entra-admin.md).

### Rate limits and client IP

| env | default | meaning |
|---|---|---|
| `CRK_RATE_LOGIN_IP_PER_MIN` | 30 | staff + customer login and registration attempts per client IP |
| `CRK_RATE_LOGIN_ACCOUNT_PER_MIN` | 10 | attempts per account (shop + email, trimmed and case-folded exactly as login matches it) **from one client IP**: one source guessing at an account does not touch the owner's budget |
| `CRK_RATE_LOGIN_ACCOUNT_GLOBAL_PER_MIN` | 100 | attempts per account from all clients together (distributed guessing). A client IP that logged in to (or registered) that account successfully in the last 30 days is exempt, so others cannot lock the owner out of the addresses they use |
| `CRK_RATE_CODES_PER_MIN` | 20 | discount + gift card code attempts per client IP |
| `CRK_RATE_CARTS_IP_PER_MIN` | 60 | new carts per client IP |
| `CRK_RATE_CHECKOUT_IP_PER_HOUR` | 30 | checkouts per client IP |
| `CRK_RATE_PAYMENTS_IP_PER_MIN` | 30 | POSTs to `/storefront/api/v1/payments/*` per client IP; each one calls the provider |
| `CRK_RATE_PAYPAL_WEBHOOK_IP_PER_MIN` | 120 | `POST /webhooks/paypal` per client IP; verifying one is a call to PayPal. Over it: 429, and PayPal sends the event again. `/webhooks/stripe` is verified here, so it has no limit |
| `CRK_MAX_UNPAID_ORDERS_PER_HOUR` | 5 | open unpaid orders one customer (by email) may have placed in the last hour. The next checkout is 429 and holds no stock |
| `CRK_REQUEST_TIMEOUT_SECS` | 60 | whole request, body included; then 503. Raise it if staff upload large images over slow links |
| `CRK_OIDC_ISSUER` | (off) | customer SSO issuer, exactly as the IdP advertises it (e.g. `https://auth.app4.dog`); unset → `/auth/oidc` is 404. See zitadel-sso.md |
| `CRK_OIDC_AUDIENCES` | | comma-separated accepted `aud` (Zitadel project id); required with an issuer |
| `CRK_OIDC_ISSUERS` | | further issuers a shop owner may select (`PUT /admin/api/v1/identity-provider`) |
| `CRK_OIDC_WEBHOOK_KEYS` | | `<issuer>\|<key>,…` webhook signing keys of those issuers |
| `CRK_OIDC_WEBHOOK_SIGNING_KEY` | (off) | Zitadel Actions v2 target signing key for `POST /webhooks/zitadel` (revocation) |
| `CRK_OIDC_WEBHOOK_TOLERANCE_SECS` | 300 | window for that signature's signed `t=`, seconds; must be > 0 (0 is refused at startup). Replays inside it are dropped |
| `CRK_OIDC_REVOKE_EVENTS` | user.deactivated,… | Zitadel event types that end a user's sessions (zitadel-sso.md) |
| `CRK_ENTRA_ISSUER` | (off) | staff SSO via Microsoft Entra ID: `https://login.microsoftonline.com/<tenant>/v2.0`; see entra-admin.md |
| `CRK_ENTRA_AUDIENCES` | | API app registration client id |
| `CRK_ENTRA_GROUP_ROLES` | | optional `<group id>=<role>,…`; app roles `Commerce.*` win |
| `CRK_ENTRA_SESSION_TTL_HOURS` | 8 | Entra staff session lifetime |
| `CRK_TRUSTED_PROXY_HOPS` | 0 | reverse proxies in front of the API that append to `X-Forwarded-For`. The client IP is the N-th entry **from the right** (the address the outermost trusted proxy saw); entries further left are client-controlled and ignored. `0`, too few entries, or a non-IP entry: the TCP peer |

Behind a proxy keep `CRK_TRUSTED_PROXY_HOPS` equal to the number of proxies, otherwise every client shares the
proxy's budget (`0`) or picks its own key (too high). The anycommerce storefront nginx sets
`X-Forwarded-For $remote_addr` (overwrites whatever the client sent) and its demo compose runs the API with
`CRK_TRUSTED_PROXY_HOPS=1`; `$proxy_add_x_forwarded_for` (append) is equally safe with 1 hop. Do not expose the
API port directly when hops > 0, or a client can supply the "proxy" entry itself.
`CRK_TRUST_FORWARDED_FOR` (leftmost entry, spoofable) was removed; the server refuses to start while it is set.

A client IP is the IPv4 address or the IPv6 **/64** (IPv4-mapped IPv6 counts as IPv4), so one IPv6 subscriber
prefix is one client. Each limiter drops idle keys once a minute (`retain_recent` + `shrink_to_fit`); remembered
successful (account, client) pairs are capped at 100k per process. Residual: during a sustained distributed attack
on one account (≥ global quota / per-IP quota addresses), the owner logging in from a never-used address is
refused until it stops.

### Checkout flow

```mermaid
sequenceDiagram
  participant SF as Storefront
  participant API
  participant DB as Postgres
  SF->>API: POST /carts
  SF->>API: POST /carts/{id}/lines {variant_id, quantity}
  SF->>API: PATCH /carts/{id} {email, shipping_address}
  SF->>API: GET /carts/{id}/shipping_rates
  SF->>API: PATCH /carts/{id} {shipping_rate_id}
  SF->>API: POST /carts/{id}/checkout
  API->>DB: lock cart, reprice, inventory available→committed, insert order, take order number last (one tx)
  API-->>SF: 201 Order (financial_status=pending, or paid when the total is 0)
  SF->>API: POST /payments/intents {order_id, cart_id}  (amount = order total − paid; owner or cart holder only)
  Note over API: Stripe webhook → order::record_payment → paid
```

Totals: `total = (subtotal − discount) + shipping + tax`; the order snapshots them.
If the shop has any shipping rate, checkout requires a `shipping_rate_id` that still quotes for the address (422 otherwise);
shops with no rates ship free. Cart JSON adds `weight_g`, `shipping_rate`, `tax_lines`.

- **Zero total** (100 % discount + free shipping, no tax): the order is `paid` at checkout (timeline entry
  `payment` / `zero_total`) and `order.paid` fires; there is no PaymentIntent.
- **Reservation expiry**: stock is committed at checkout, before payment. `commercerack worker` cancels open,
  unfulfilled orders older than `CRK_ORDER_PENDING_TTL` (default `30m`; `1800`, `45s`, `2h`; `0` disables) that took
  no card/wallet money and have no intent `processing|requires_capture|succeeded`: stock, the discount use and gift
  card debits are released, `order.cancelled` fires, and the payments sweep cancels the open intent
  (`docs/payments.md`). The shopper must pay within the TTL.
- **Order numbers** stay gapless per shop, but are taken as the checkout tx's last lock (the order is inserted
  with a negative placeholder from a lock-free sequence), so checkouts in one shop no longer queue on the `shops`
  row while waiting for stock/discount/gift card rows. Concurrent anonymous checkouts with the *same* email still
  serialise briefly on their guest customer row.

### Discounts + gift cards

- Storefront: `POST /carts/{id}/discount_codes {code}` (one per cart, replaces; case-insensitive) and
  `DELETE /carts/{id}/discount_codes/{code}`; `POST /carts/{id}/gift_cards {code}` (dashes/spaces/case ignored)
  and `DELETE /carts/{id}/gift_cards/{gift_card_id}`. Unknown or ineligible → 422 with the reason.
- Admin: `/discount_codes` (GET, POST, `GET|PUT|DELETE /{id}`); `/gift_cards` (GET, POST → `code` shown once,
  `GET /{id}` with ledger, `PATCH /{id} {active}`, `POST /{id}/adjustments {amount_minor, note}`).
- Product-scoped codes: `product_ids: [uuid]` (admin create/update; empty = whole cart, unknown id → 422). The code
  then prices only those products' lines (min subtotal too); no such line → not applicable ("applies to no item in
  the cart"). Fixed value = one unit's price ⇒ one unit free, the rest of the cart paid (App4.Dog giveaway,
  `docs/app4dog-giveaway.md`; cases `crates/discount/tests/fixtures/eligible_cases.json`).
- Pricing order **discount → shipping → tax**: shipping tiers / free-over and tax use `subtotal − discount`.
  Percentage = basis points, rounded down; fixed is capped at the subtotal. Cases:
  `crates/discount/tests/fixtures/amount_cases.json`, `crates/api/tests/fixtures/promo.json`.
- Cart JSON (additive): `discount_codes: [{code, kind, amount, applicable, message}]`,
  `gift_cards: [{id, last4, balance, amount, message}]`, `totals.gift_cards`, `totals.due` (= total − gift cards).
- Checkout (one tx): a code that no longer applies → 409; `UPDATE … usage_count + 1 WHERE usage_count < usage_limit`
  row-locks the code so concurrent checkouts never exceed the limit (loser 409); once-per-customer = unique
  `(discount_id, email_key(email))` (canonical: case, `+tag`, Gmail dots); `once_per_address` = unique
  `(discount_id, address_key(shipping address))`. Gift cards are debited under row lock (a card spent concurrently covers less;
  never overspent) and recorded as one `captured` payment (`gift_card:<last4>`), so Stripe `amount_due` is the rest.
  Cancelling (or expiring) an order credits gift card debits back (ledger `refund`) and records the refund, and
  gives the discount use back (redemption deleted, `usage_count − 1`, once-per-customer slot freed).
  Code attempts are rate-limited per IP (see HTTP).

### Customers (admin)

| call | role | does |
|---|---|---|
| `GET /customers?q=&email=&tag=&accepts_marketing=&before=&limit=` | any | newest first, with `orders`, `spent_minor`, `last_order_at`. `q` = part of a name, email or phone |
| `POST /customers` | staff | adds a customer without a login; 409 when the email is in use |
| `GET /customers/{id}` | any | + `addresses`, `notes`. Their orders: `GET /orders?customer_id=` |
| `PATCH /customers/{id}` | staff | name, phone, `tags`, marketing consent; `email` only while they have no login |
| `POST /customers/{id}/addresses`, `PUT\|DELETE .../{address_id}` | staff | saved addresses; the first is the default |
| `POST /customers/{id}/notes` | staff | staff only, like tags: the storefront serves neither |
| `DELETE /customers/{id}` | admin | erases their personal data; 409 while an order is open and not fully shipped |

Erasing (`crates/customer/src/erase.rs`) keeps each order's number, lines, amounts, dates, country and region. It removes
the account, sessions, addresses, notes, carts, and once-per-customer discount keys. The
outbox and the events on the bus hold ids only, so there is nothing to erase there. ⚠️ It cannot reach database backups, emails already sent, logs, unparsed Stripe events or the payment provider's own
records. A registered customer and a guest with the same email are two records: erase both.

### Reports (admin)

`crates/report`. Any role. Days are those of the shop's time zone; `from` and `to` are both included (or `days` up to `to`;
default: the last 30). An order counts on the day it was placed, with everything refunded on it since; cancelled orders do not count. So
the totals are the sums of the orders behind them, and a refund today changes the day of its order.

- `GET /reports/sales?from=&to=&days=&by=day|week|month`: a row per period, `total`, `previous` (as many days before), `waiting`
  (open orders to ship, partly shipped, unpaid, to capture; variants out of stock; now). Up to 3,660 days, 400 by day.
- `GET /reports/products?from=&to=&days=`: per variant as sold, before order discounts, shipping and tax.
- `GET /reports/stock?days=30`: units, value at today's price, days left at the pace of the past `days`.
- `GET /reports/discounts?from=&to=&days=`: per code that still exists.

### CSV files (admin)

`crates/transfer`; columns, cell formats and row checks in `commercerack_rules::sheet`, which the admin also runs in the
browser. Data sets: `products` (a row per variant), `stock` (a row per variant and location), `customers`, `orders`.

- `POST /exports/{dataset}?after=`: `{csv, next}`. Join the pages. Nothing is stored; the start of an export is audited.
- `POST /imports` `{dataset, file_name, csv}`: checks the file (4 MB, 20,000 rows) and changes nothing. `errors` has line,
  column and message, never the cell. Unconfirmed files are dropped after a day.
- `POST /imports/{id}/run`: confirms it and applies the next 100 rows or products. Call it until `status` is `done`; the
  worker goes on when nobody does (10 s per `worker --once` pass). Rows with a problem are skipped.
- `GET /imports` (the newest 50), `GET /imports/{id}`.

A column that is left out keeps its values, an empty cell empties them. Nothing is ever deleted by an import. Text cells that
a spreadsheet would run as a formula are written with a leading `'`, which an import removes. `stock` sets counts, so a file
exported before a sale puts the sold units back. `orders` only reads `number`, `tracking`, `carrier`: a new tracking number ships
what is left and emails the customer.

### Settings (admin)

Reads and writes need admin; domains, owner.

- `PATCH /shop` `{name?, timezone?, contact_email?}`: IANA time zone; the contact address becomes the `Reply-To` of
  customer emails (empty = none). The currency is fixed.
- `GET /staff`: role, last sign-in, live sessions, Entra or password. `DELETE /staff/{id}/sessions` signs a person out
  everywhere (an admin cannot do that to the owner). Accounts and roles come from Entra (`docs/entra-admin.md`).
- `GET /api-keys` (no secrets), `DELETE /api-keys/{id}` revokes from the next request on. Keys cannot manage keys.
- `GET|POST /domains`, `DELETE /domains/{domain}`: host names the shop answers on; the primary one stays.
  🚩 Ownership is not verified: a name nobody uses yet goes to the first shop that adds it. DNS and TLS are the host's.
- `GET /email-templates`, `PUT|DELETE /email-templates/{name}`, `POST /email-templates/{name}/preview`: a shop's own
  subject and message (minijinja, plain text; `order`, `shop.name`, `tracking`, filter `money`) for
  `order_confirmation`, `payment_received`, `shipped`. The lines and totals are always added. Mistakes are refused on
  save; if saved wording still fails for a real order, the built-in email is sent.
- `GET /payment-providers`: enabled, live or test, webhook set. Never the keys.

### Shipping + tax rules

The rules are in `commercerack_rules::quote`; `estimate()` prices a basket for the admin's preview exactly as checkout does.

- Admin: `/shipping_zones`, `/shipping_rates`, `/tax_rates` (GET list, POST, `PUT|DELETE /{id}`; writes need admin).
- Zone matches on country (ISO 3166-1 alpha-2); a zone with `provinces` matches only those and beats country-wide zones.
- Rate `kind`: `flat` always; `weight` (grams) / `price` (subtotal minor units) when `min_value <= x < max_value`.
  Subtotal ≥ `free_over_minor` → 0. Cases: `crates/shipping/tests/fixtures/quote_cases.json`.
- Tax: country-wide (`province: null`) and matching province rates **stack**; base = subtotal (+ shipping if
  `shipping_taxable`); each line rounded half-even. Cases: `crates/tax/tests/fixtures/tax_cases.json`.

### Catalog browse + search

- `GET /products?collection={handle}` orders and keyset-pages by the collection's admin-set position
  (`PUT /admin/api/v1/collections/{id}/products`), then id; otherwise by id (creation order).
- `GET /collections/{handle}` returns the collection plus `products` (first page, same shape as `/products` items,
  `?limit=` 1–250, default 50) and `products_next` (pass as `after` to `/products?collection=`).
- `q`: Postgres full-text (`english`, `websearch_to_tsquery`: `"phrase"`, `-word`, `or`) over title (weight A),
  tags (B), description (C) via a GIN-indexed generated `products.search`; plus case-insensitive substring of
  title or variant SKU (`%`/`_` literal). Cases: `crates/api/tests/fixtures/search_catalog.json`.

Checkout is idempotent per cart. Oversell → 409 (row locks in variant-id order; concurrent last-unit test).
Financial states: `pending → authorized → partially_paid → paid → partially_refunded → refunded`, `voided`
(`crates/rules/src/order.rs`, cases in `tests/fixtures/financial_transitions.json`). A capture that would make
`paid > total` is rejected. Verification layers (proptest, mutants): `docs/verification.md`.

### Order desk (admin)

| call | role | does |
|---|---|---|
| `GET /orders?q=&tag=&status=&financial_status=&fulfillment_status=&customer_id=&from=&to=&before=&limit=` | any | newest first. `q` = whole order number (`#1001`), or part of an email, recipient or SKU |
| `GET /orders/{id}` | any | order + `tags`, `notes`, `fulfillments`, `refunds`, `refundable`, `capturable` |
| `PATCH /orders/{id}` | staff | `tags` (replaces), `email`, `shipping_address` (until something ships; shipping and tax are not recalculated) |
| `POST /orders/{id}/notes {body}` | staff | note with the author's name |
| `POST /orders/{id}/fulfillments {id?, lines?, tracking?, carrier?}` | staff | ships `lines` (`[{line_id, quantity}]`), or everything left. One shipped email per parcel |
| `POST /orders/{id}/refunds {id, method, amount_minor, reason?, restock?}` | admin | see `docs/payments.md` |
| `POST /orders/{id}/capture` | admin | takes the money of an authorized card |
| `POST /orders/{id}/emails {email}` | staff | sends `confirmation` or `shipped` again |

- `id` of a shipment or refund is chosen by the caller (UUID): repeating the request changes nothing.
- Tags, notes and refund reasons are staff-only: the storefront serves `Order`, which has none of them. The
  timeline (`events`) **is** in `Order`, so nothing private may be written there.

### Product desk (admin)

- `GET /products`: `q` (words, or part of a title or SKU), `status`, `vendor`, `product_type`, `tag`, `sort`
  (`newest`, `oldest`, `title`); answers `{items, next, total}`. `GET /products/facets`: values in use.
- `PUT /products/{id}/options`: options and variants in one step. A row with `id` changes that variant; one
  without is new; a variant not named is deleted with its stock. SKUs may swap between rows.
- `POST /products/{id}/duplicate`: a draft copy without SKUs, barcodes, stock or images.
- `POST /products/bulk`: status, tags and prices of up to 250 products, all or nothing. Each price names the
  price the person saw (`from_minor`); 409 if one changed since, so a double press changes it once.
- `GET|PATCH|DELETE /collections/{id}`, `GET /collections/{id}/products`.
- Variant combinations, titles and price changes are in `commercerack-rules`; the browser runs the same code.

### Stock (admin)

- `GET /inventory`: variants with their stock per location; filters by text, location and low stock.
- `PUT /variants/{id}/inventory` and adjustments take a `note`; the history has who, when, how much and why.
  "Who" comes from the session: the audit entry sets `crk.actor`, the adjustments table defaults to it.
- `PATCH|DELETE /locations/{id}`: a location with stock cannot be deleted (409): move the stock or close the location.

### Product media

- Large files: `POST /products/{id}/media/uploads` answers a signed URL (15 min, content type signed). The
  browser `PUT`s the file there and calls `POST …/uploads/{upload_id}`, which runs all the checks below and
  stores it. `null` = this server keeps files itself; use the multipart upload. AWS Lambda refuses requests
  above 6 MB, so this is the only way for a large photo there.
- `PUT /products/{id}/media`: order (the first is the main image) and alt texts.

- `POST /admin/api/v1/products/{id}/media` (admin, `multipart/form-data`: `file` + optional `alt`) → 201 `Media`;
  `DELETE /admin/api/v1/products/{id}/media/{media_id}` → 204. Deleting a product removes its objects too.
- Accepted: jpeg, png, gif, webp. The part's `Content-Type` must match the magic bytes (SVG/HTML rejected),
  ≤ `CRK_MEDIA_MAX_BYTES` (default 10 MiB, streamed; 422), ≤ 12000 px per side, decoder allocation capped.
  Request bodies over 64 MiB → 413. Cases: `crates/media/tests/fixtures/check_cases.json`.
- Product JSON (admin + storefront) gains additive `media: [{id, url, alt, width, height, thumbnail_url}]`
  in display order; thumbnails fit a `CRK_MEDIA_THUMB_PX` (400) box, PNG if alpha else JPEG.
- Storage `CRK_MEDIA_STORE`: `file://<dir>` (default `./var/media`, served at `GET /media/{key}`, immutable cache
  headers, `nosniff`), `s3://bucket[/prefix]` (AWS_* env; MinIO: `docker compose --profile s3 up`), `memory:`.
  URLs are `CRK_MEDIA_PUBLIC_URL` + key, stored at upload time (changing the CDN base needs a backfill).

### Events + email

Order checkout / payment-to-`paid` / fulfill / cancel each append one row to `outbox_events`
(`order.created|paid|fulfilled|cancelled`) **in the same tx**, so an event exists iff the change committed.
🚩 A row holds ids only (shop, topic, order), never customer data: consumers load the order themselves.

```mermaid
flowchart LR
  tx[order tx] --> outbox[(outbox_events<br/>ids only)]
  outbox -->|relay: worker pass| bus{{EventBridge}}
  bus --> q[SQS] --> mail[commercerack mail] -->|SES v2, tenant crk-shop id| customer
  mail -.->|loads order, shop tenant tx| pg[(Postgres)]
  bus --> hooks[merchant webhooks]
  bus --> s3[(S3 reporting feed)]
```

The relay (`commercerack worker`, role `crk_relay`, the only cross-tenant policy, `FOR UPDATE SKIP LOCKED`) sends to
the bus `CRK_EVENT_BUS`: `source` = `commercerack`, `detail-type` = topic, and

```json
{"event_id": "…", "shop_id": "…", "topic": "order.paid", "order_id": "…", "occurred_at": "2026-12-26T13:00:00Z"}
```

An event the bus refuses stays in the outbox. Delivery is at-least-once: consumers drop an `event_id` they have
seen. Without `CRK_EVENT_BUS` events are only logged and no email goes out.

`commercerack mail` sends `email.order_confirmation` → order confirmation, paid → payment received, fulfilled → shipped (with that
parcel's tracking). It reads the event back from the outbox in the shop's tenant tx, so a forged or foreign event
sends nothing, and marks it (`emailed_at`) in the tx that sends, so a repeated event sends once. Each message
carries the tags `event_id` and `topic`.

🚩 `order.created` sends no email: anyone can place an order with anyone's address. `email.order_confirmation` is
published once per order, in the tx of its first authorised or captured payment (staff recording an offline payment
included), or at checkout when nothing is due. Staff resending an email publish the same topic or `email.shipped`,
so webhooks and reports see no second order.

The shop's own wording (`/email-templates`) is used first, the built-in one when it is missing or fails. The sender is
`shops.mail_from`, set by the operator (`commercerack mail-from`); a shop without one sends no email. Answers go to the
shop's contact address (`Reply-To`); handling them is not this server's job.

The worker purges expired sessions every 15 min.
`commercerack worker --once` does one bounded pass of all of this and exits (cron, AWS Lambda: `docs/deploy.md`).
The worker also runs the unpaid-order expiry sweep and, with Stripe or PayPal configured, the payments sweep (cancel intents
of cancelled orders, refund captures an order did not take; `docs/payments.md`). `CRK_WORKER_POLL_MS`,
`CRK_ORDER_PENDING_TTL`. The login role must be a member of `crk_app`, `crk_relay` and `crk_platform` (a superuser in
dev needs `CRK_ALLOW_SUPERUSER_DB=1`).

Demo: `just up` (API + worker) → `CRK_OWNER_PASSWORD=… just demo-shop` → place an order → `docker compose logs worker`
shows its events. See an email without sending: `POST /admin/api/v1/email-templates/{name}/preview`.

## Run

```sh
just test-db && export DATABASE_URL=…   # or any Postgres ≥ 15
just rust-ci api-test
just sso-test                           # Zitadel/OIDC: mock IdP verifier tests + Postgres e2e
just mutants                            # cargo-mutants on pure crates (cargo install cargo-mutants --locked)
just up && CRK_OWNER_PASSWORD=… just demo-shop   # compose: Postgres 16 + API :8080; demo-shop is idempotent
commercerack bootstrap --if-missing --handle demo --name Demo --domain localhost --owner-email o@x.test  # existing handle → its id, no changes
just review-council base=origin/main; just gauntlet base=origin/main   # adversarial review (Claude Code headless) → reviews/
just openapi                            # openapi.json for frontend client generation
```

## Not yet (see plan §3/§7)

Automatic/BOGO discounts, stacking, gift card purchase as a product, claiming guest orders after email verification (SSO done; password accounts still unverified),
a shared (cross-replica) rate limiter, carrier-calculated rates + handling fees, tax-inclusive pricing/exemptions, partial fulfillments + refunds tables, media reorder/alt edit + orphan sweep, search ranking/facets, self-service outgoing webhooks (an operator adds them as EventBridge rules),
cancellation email, mail retry backoff, creating staff users outside Entra.
