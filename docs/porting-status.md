# Porting status

Snapshot 2026-12-09. Authoritative plan + appendices: project file `port-map/00-rust-port-plan.md` (KEEP-PORT / REPLACE-LIB / DEAD per module, 441 commands classified 69 REQUIRED / 239 ADMIN-ONLY / 133 UNUSED). This page is the summary.

Legend: ✅ done · 🔄 in progress (PR/branch) · ⏳ not started · 🗑 proposed drop.

## Work streams

| Stream | Status | Where |
|---|---|---|
| MySQL → Postgres schema | 🔄 | PR #1 `feat/postgres-schema` (sqlx migrations, pgloader-generated) |
| Perl inventory / port plan | 🔄 | separate work stream |
| Containerization (backend + Postgres) | 🔄 | separate work stream |
| Payments: Stripe + Google Pay + Apple Pay | 🔄 | PR #2, see [payments.md](payments.md) |
| CI (build + tests green) | 🔄 | separate work stream; no `.github/workflows` on `master` yet |
| Rust workspace / first crate | ⏳ | — |
| Documentation | 🔄 | this branch |

## Subsystems (Perl LOC, `.pm`+`.pl`)

Size measured with `wc -l`. Decision column is a **recommendation** pending review unless marked decided.

| Subsystem | Modules | LOC | Recommendation |
|---|---|---:|---|
| JSON API surface | `JSONAPI`, `WEBAPI`, `ZWEBAPI`, `uwsgi/*` | 40.6k | Port: axum compat router; inventory the 441 commands, port the ones anycommerce calls first |
| Marketplaces / syndication | `AMAZON3`, `EBAY2`, `LISTING`, `SYNDICATION`, `REPRICE`, `servers/`, `syndication-maps/` | 44.8k | Mostly 🗑; see dead-API table. Re-add Amazon (SP-API) / eBay (REST) later via maintained SDKs if needed |
| Storefront render | `TOXML`, `TLC`, `PAGE`, `SITE`, `TEMPLATE`, `GTOOLSUI`, `NAVBUTTON` | 35.5k | 🗑 TOXML/`vstore.pl`/PAGE/GTOOLSUI/NAVBUTTON; **keep TLC** (`commercerack-tlc`: pest parser) because stored emails, eBay listings and campaigns use it |
| Jobs / reports | `BATCHJOB`, `REPORT`, `KPIBI`, `SCHEDULER` | 16.9k | Port: job queue worker; reports SHOULD become SQL views |
| Platform / core | `ZOOVY`, `DBINFO`, `CFG`, `DOMAIN`, `PLATFORM`, `ZTOOLKIT`, `MEDIA` | 15.1k | Port: config (env/TOML), tenancy, DB pool, media |
| Cart / checkout | `CART2`, `CART/` | 13.9k | Port first (critical path) |
| Catalog | `PRODUCT`, `POGS`, `INVENTORY2`, `NAVCAT`, `CATEGORY` | 13.5k | Port; POG (option group) logic SHOULD share types with frontend `wasm-api` |
| Payments | `ZPAY*`, `GIFTCARD`, `REWARDS` | 9.8k | Replace 15 gateways with Stripe; keep giftcard/points as internal tenders |
| Orders / customers | `ORDER/`, `CUSTOMER`, `LUSER` | 8.2k | Port; EDI (`ASCX12`, `EDIFACT`, `XCBL`) 🗑 unless a user needs it |
| Shipping | `ZSHIP*` | 6.9k | Port rules/flex/handling; carrier rating via one maintained aggregator API instead of per-carrier SOAP |
| Supply chain | `SUPPLIER`, `VENDOR`, `WAREHOUSE`, `WHOLESALE`, `ZWMS` | 6.8k | Defer |
| Plugins | `PLUGIN/*` (26) | 5.2k | Mostly 🗑; see below |
| Email / campaigns | `BLAST`, `CAMPAIGN`, `NOTIFICATIONS` | 4.6k | Port minimal transactional email (`lettre`); campaigns 🗑 |
| Search | `SEARCH`, `ELASTIC` | 3.2k | Port; legacy `ElasticSearch` CPAN client is dead |

## Integrations with defunct or replaced upstream APIs

⚠️ Status from public knowledge, not re-verified per vendor. Verify before deleting code.

| Code | Upstream | Status |
|---|---|---|
| `cartGoogleCheckoutURL`, Google Checkout refs | Google Checkout | Shut down 2013 |
| `ZPAY::FEEFIGHTERS` | FeeFighters / Samurai | Shut down 2012 |
| `ZPAY::SKIPJACK`, `LINKPOINT`, `PAYLEAP`, `ECHO` | legacy gateways | Defunct or acquired; legacy APIs |
| `ZPAY::PAYPALWP`, `PAYFLOW`, `PAYPALEC` (NVP) | PayPal classic | Superseded by REST; Stripe covers wallets |
| `ZPAY::AMZPAY` | Amazon Pay (old) | API replaced |
| `servers/googletrustedstores` | Google Trusted Stores | Retired 2015 |
| `servers/buycom`, `WATCHER::BUYCOM` | buy.com / Rakuten US | Marketplace closed |
| `servers/sears` | Sears Marketplace | Closed |
| `AMAZON3`, `servers/amazon` (MWS) | Amazon MWS | Retired; SP-API replaces |
| `PLUGIN::TWITTER` | Twitter API v1.1 | Retired |
| `PLUGIN::STRIKEIRON`, `RATEPOINT`, `CENTRALDESKTOP`, `SILVERPOP`, `RESPONSECM` | various | Defunct / acquired |

## 🚩 Security

Committed TLS keys, cloud/gateway credentials and auth bypasses exist in the tree (see port plan §2). Credentials MUST be rotated before the fork is published; history purge (`git filter-repo`) needs owner approval.

## Database query porting

Perl SQL is **not** converted. MySQL-isms inventory lives in `docs/postgres-migration.md` (PR #1). Queries MUST be rewritten as `sqlx` queries in the owning Rust crate, not patched in Perl.
