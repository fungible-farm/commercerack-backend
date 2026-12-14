# CommerceRack API (Rust, greenfield)

Headless Shopify-alternative backend. No Perl/legacy compatibility; the Perl tree was removed (history: `89969e0`, reference only)
(plan: `port-map/00-rust-port-plan.md`).

## Crates (`crates/<dir>` → package `commercerack-<dir>`)

| crate | role |
|---|---|
| core | `Id` (uuid v7), `Money {amount_minor: i64, currency}`, `Address`, `Error`, figment `Config` (`CRK_*`) |
| db | pool, the **single** migration set (`crates/db/migrations`, `MIGRATOR`), `tenant_tx` |
| auth | argon2id passwords, opaque bearer tokens (sha256 at rest), staff RBAC, API keys, `Shop`/`Staff`/`Customer` extractors |
| catalog | products, options, variants, collections |
| inventory | locations, items, levels (available/committed/incoming), append-only ledger |
| customer | customers (guest or registered), addresses |
| shipping | zones (countries, optional provinces) + rates (flat / weight / price tiers, free-over threshold); pure `quote()` |
| tax | destination tax rates (country + province stack), half-even rounding; pure `compute()` |
| discount | discount codes: pure `amount` (percentage bps / fixed, min subtotal, window, usage limit) + repo with atomic `redeem` |
| giftcard | gift cards: hashed codes, ledger + cached balance, row-locked `redeem`, `refund_order` |
| cart | carts + lines priced server-side; discount → shipping → tax in `totals`, gift card tender in `totals.due` |
| order | checkout → order snapshot, financial state machine, cancel, fulfill |
| payments | Stripe PaymentIntents (card, Apple Pay, Google Pay), signed webhooks → `order::record_payment` (`docs/payments.md`) |
| media | upload checks (magic bytes vs declared type, size), bounded thumbnails (`image`), object_store (fs / S3 / memory) |
| events | transactional outbox (`outbox_events`): `publish` in the state-change tx, relay `drain` (SKIP LOCKED) |
| notify | minijinja email templates per topic + lettre transports (SMTP / file / stub) |
| jobs | outbox relay → apalis-postgres queue `crk.notify` → email worker |
| api | axum routers + utoipa OpenAPI |
| server | `commercerack serve | worker | migrate | bootstrap | openapi` |

## Tenancy

One database; every tenant table has `shop_id` and **forced RLS** (`crk_enable_tenant_rls`).
Requests run in `tenant_tx`: `SET LOCAL ROLE crk_app` + `app.shop_id`, so RLS applies even to the table owner.
Unset tenant → zero rows (fail closed). `tests/rls.rs` asserts every `shop_id` table has forced RLS.
Composite FKs `(shop_id, id)` stop child rows pointing across tenants.

## HTTP

- `/admin/api/v1/*` — `Authorization: Bearer <staff session | API key>`; tenant from the token. Roles: staff < admin < owner (reads: staff, writes: admin).
- `/storefront/api/v1/*` — tenant from `X-Shop-Domain`, else `Host`. Optional customer bearer; a token from another shop is rejected.
- `/openapi.json`, `/docs` (Scalar), `/healthz`.
- Errors: `{"error": {"code": "not_found|invalid|conflict|unauthorized|forbidden|internal", "message": "…"}}`.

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
  API->>DB: lock cart, reprice, inventory available→committed, insert order (one tx)
  API-->>SF: 201 Order (financial_status=pending)
  SF->>API: POST /payments/intents {order_id}  (amount = order total − paid)
  Note over API: Stripe webhook → order::record_payment → paid
```

Totals: `total = (subtotal − discount) + shipping + tax`; the order snapshots them.
If the shop has any shipping rate, checkout requires a `shipping_rate_id` that still quotes for the address (422 otherwise);
shops with no rates ship free. Cart JSON adds `weight_g`, `shipping_rate`, `tax_lines`.

### Discounts + gift cards

- Storefront: `POST /carts/{id}/discount_codes {code}` (one per cart, replaces; case-insensitive) and
  `DELETE /carts/{id}/discount_codes/{code}`; `POST /carts/{id}/gift_cards {code}` (dashes/spaces/case ignored)
  and `DELETE /carts/{id}/gift_cards/{gift_card_id}`. Unknown or ineligible → 422 with the reason.
- Admin: `/discount_codes` (GET, POST, `GET|PUT|DELETE /{id}`); `/gift_cards` (GET, POST → `code` shown once,
  `GET /{id}` with ledger, `PATCH /{id} {active}`, `POST /{id}/adjustments {amount_minor, note}`).
- Pricing order **discount → shipping → tax**: shipping tiers / free-over and tax use `subtotal − discount`.
  Percentage = basis points, rounded down; fixed is capped at the subtotal. Cases:
  `crates/discount/tests/fixtures/amount_cases.json`, `crates/api/tests/fixtures/promo.json`.
- Cart JSON (additive): `discount_codes: [{code, kind, amount, applicable, message}]`,
  `gift_cards: [{id, last4, balance, amount, message}]`, `totals.gift_cards`, `totals.due` (= total − gift cards).
- Checkout (one tx): a code that no longer applies → 409; `UPDATE … usage_count + 1 WHERE usage_count < usage_limit`
  row-locks the code so concurrent checkouts never exceed the limit (loser 409); once-per-customer = unique
  `(discount_id, customer email)`. Gift cards are debited under row lock (a card spent concurrently covers less;
  never overspent) and recorded as one `captured` payment (`gift_card:<last4>`), so Stripe `amount_due` is the rest.
  Cancelling an order credits gift card debits back (ledger `refund`) and records the refund. Usage counts are not
  given back on cancel.

### Shipping + tax rules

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
(`crates/order/src/state.rs`, cases in `tests/fixtures/financial_transitions.json`). A capture that would make
`paid > total` is rejected. Verification layers (proptest, mutants): `docs/verification.md`.

### Product media

- `POST /admin/api/v1/products/{id}/media` (admin, `multipart/form-data`: `file` + optional `alt`) → 201 `Media`;
  `DELETE /admin/api/v1/products/{id}/media/{media_id}` → 204. Deleting a product removes its objects too.
- Accepted: jpeg, png, gif, webp. The part's `Content-Type` must match the magic bytes (SVG/HTML rejected),
  ≤ `CRK_MEDIA_MAX_BYTES` (default 10 MiB, streamed; 422), ≤ 12000 px per side, decoder allocation capped.
  Request bodies over 64 MiB → 413. Cases: `crates/media/tests/fixtures/check_cases.json`.
- Product JSON (admin + storefront) gains additive `media: [{id, url, alt, width, height, thumbnail_url}]`
  in upload order; thumbnails fit a `CRK_MEDIA_THUMB_PX` (400) box, PNG if alpha else JPEG.
- Storage `CRK_MEDIA_STORE`: `file://<dir>` (default `./var/media`, served at `GET /media/{key}`, immutable cache
  headers, `nosniff`), `s3://bucket[/prefix]` (AWS_* env; MinIO: `docker compose --profile s3 up`), `memory:`.
  URLs are `CRK_MEDIA_PUBLIC_URL` + key, stored at upload time (changing the CDN base needs a backfill).

### Events + email

Order checkout / payment-to-`paid` / fulfill / cancel each append one row to `outbox_events`
(`order.created|paid|fulfilled|cancelled`, payload = the Order JSON) **in the same tx**, so an event exists
iff the change committed. `commercerack worker` relays them (role `crk_relay`, the only cross-tenant policy,
`FOR UPDATE SKIP LOCKED`) into apalis' Postgres queue in the same tx (idempotency key = event id), and the
apalis worker renders + sends: created → order confirmation, paid → payment received, fulfilled → shipped
(with tracking). Delivery is at-least-once; `Message-ID: <event id@commercerack>`.
Config: `CRK_SMTP_URL` (`smtp://localhost:1025`, `smtps://…`, `file:///dir`, `stub:`), `CRK_MAIL_FROM`,
`CRK_WORKER_POLL_MS`. The login role must be a member of `crk_app` and `crk_relay` (superuser in dev).
apalis keeps its own schema `apalis` (created by the worker; separate from `crates/db/migrations`).

Demo: `just up` (API + worker + Mailpit) → `CRK_OWNER_PASSWORD=… just demo-shop` → place an order →
open http://localhost:8025. Without Docker: `just mailpit` (or `CRK_SMTP_URL=file:///tmp/mail`), `just serve`, `just worker`.

## Run

```sh
just test-db && export DATABASE_URL=…   # or any Postgres ≥ 15
just rust-ci api-test
just mutants                            # cargo-mutants on pure crates (cargo install cargo-mutants --locked)
just up && CRK_OWNER_PASSWORD=… just demo-shop   # compose: Postgres 17 + API :8080
just openapi                            # openapi.json for frontend client generation
```

## Not yet (see plan §3/§7)

Automatic/BOGO/product-scoped discounts, stacking, gift card purchase as a product + rate limiting code guesses, carrier-calculated rates + handling fees, tax-inclusive pricing/exemptions, partial fulfillments + refunds tables, media reorder/alt edit + orphan sweep, search ranking/facets, outgoing webhooks (outbox is in place),
cancellation email, mail retry backoff, staff user management endpoints, multi-location allocation (checkout commits at the default location).
