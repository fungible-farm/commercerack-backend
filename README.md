# commercerack-backend

Fork of the CommerceRack backend (release 201408): multi-tenant e-commerce backend-as-a-service (catalog, cart, checkout, orders, marketplace syndication) exposing a JSON API consumed by [anycommerce](https://github.com/fungible-farm/anycommerce).

**Status:** `master` is still the legacy Perl 5 / MySQL / uWSGI tree (reference only; nothing here runs). The product is now a **zero-Perl Rust + Postgres** backend, built greenfield in stacked PRs: #6 core API → #5 payments → #8 zero-Perl (deletes the Perl tree; history keeps it at `89969e0`). See [docs/porting-status.md](docs/porting-status.md).

## Goals

The port MUST:

1. Replace Perl with Rust (b00t rust patterns, stable ≥ 1.91).
2. Replace MySQL with Postgres (sqlx migrations).
3. Ship as OCI containers (Postgres 16, same major as the shared infra image `PromptExecution/infrastructure` → `pods/postgres`: pgvecto-rs + PostGIS + SSL).
4. Drop features whose upstream APIs are dead; replace hand-rolled integrations with maintained crates/SDKs.
5. Serve a REST/OpenAPI API consumed by the anycommerce frontend (the legacy `/jsonapi/` wire format is NOT preserved; the frontend uses the Rust REST client).

## Docs

| Doc | Content |
|---|---|
| [docs/architecture.md](docs/architecture.md) | Legacy runtime topology, request flow, target Rust architecture (diagrams) |
| [docs/development.md](docs/development.md) | Local setup, toolchain, `just` recipes, env gotchas |
| [docs/schema.md](docs/schema.md) | Database notes, MySQL→Postgres mapping pointer |
| [docs/payments.md](docs/payments.md) | Stripe (cards, Google Pay, Apple Pay) flow, env, routes, ZPAY gateway status (PR #2) |
| `docs/api.md` (on PR #6/#8) | Rust API: crates, tenancy/RLS, checkout flow, just recipes |
| [docs/porting-status.md](docs/porting-status.md) | Subsystem inventory, size, port/drop decisions, status |
| [docs/legacy/](docs/legacy/) | Original 2014 README and CentOS build notes (reference only) |

## Layout

```
lib/               Perl modules (≈220 kLOC); JSONAPI.pm is the API surface (441 commands)
uwsgi/             PSGI entrypoints + uWSGI vassal configs
servers/           marketplace daemons (amazon, ebay, newegg, sears, …)
syndication-maps/  marketplace feed field maps
platform/          nginx, monit, cron, redis, mysql, init.d configs
scripts/ utils/    cron jobs, maintenance tools
schema.sql         canonical MySQL schema (152 tables)
patches/           historical schema patches (already folded into schema.sql)
```

## Quick start

See [docs/development.md](docs/development.md). Recipes: `just -l`.

## License

[license.txt](license.txt).
