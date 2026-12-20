# Porting status

Snapshot 2026-12-09. Authoritative plan + appendices: project file `port-map/00-rust-port-plan.md` (KEEP-PORT / REPLACE-LIB / DEAD per module, 441 commands classified 69 REQUIRED / 239 ADMIN-ONLY / 133 UNUSED). This page is the summary.

Legend: ✅ done · 🔄 in progress (PR/branch) · ⏳ not started · 🗑 proposed drop.

## Work streams

| Stream | Status | Where |
|---|---|---|
| Postgres schema | ✅ greenfield sqlx migrations + forced RLS | PR #6 (PRs #1/#3 pgloader approach closed) |
| Rust core API (catalog, inventory, customers, cart, checkout, orders) | ✅ draft, reviewed | PR #6 |
| Containerization (Dockerfile, compose, Postgres 16) | ✅ | PR #6 (PR #7 legacy-Perl containers closed as superseded) |
| Payments: Stripe + Google Pay + Apple Pay | 🔄 reviewed, fixes in PR #8 branch | PR #5 (ancestor of #8), see [payments.md](payments.md) |
| Zero-Perl: shipping, tax, discounts, gift cards, jobs/email, media | 🔄 ready for owner sign-off | PR #8 (stacked on #6; deletes Perl) |
| CI (fmt, clippy, tests, mutants, e2e) | ✅ in #6/#8 | `.github/workflows/rust.yml` |
| Apple Advanced Commerce API | ⏳ plan | PR #10 |
| App4.Dog giveaway, deploy runbook, Godot client | 🔄 | PR #9 |
| Documentation | 🔄 | this branch (PR #4) |

Merge order: #6 → #5 → #8 (then #9/#10 as rebased).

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

Perl SQL is **not** converted (the Perl tree is deleted in PR #8). Queries MUST be rewritten as `sqlx` queries in the owning Rust crate, not patched in Perl.
