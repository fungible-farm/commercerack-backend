# commercerack-backend

Fork of the CommerceRack backend (release 201408): multi-tenant e-commerce backend-as-a-service (catalog, cart, checkout, orders, marketplace syndication) exposing a JSON API consumed by [anycommerce](https://github.com/fungible-farm/anycommerce).

**Status:** legacy Perl 5 / MySQL / uWSGI. Port to Rust + Postgres in progress. Nothing in this repo runs end-to-end today.

## Goals

The port MUST:

1. Replace Perl with Rust (b00t rust patterns, stable ≥ 1.91).
2. Replace MySQL with Postgres (sqlx migrations).
3. Ship as OCI containers.
4. Drop features whose upstream APIs are dead; replace hand-rolled integrations with maintained crates/SDKs.
5. Keep JSON API (`/jsonapi/`) wire-compatible with the anycommerce frontend until the frontend migrates.

## Docs

| Doc | Content |
|---|---|
| [docs/architecture.md](docs/architecture.md) | Legacy runtime topology, request flow, target Rust architecture (diagrams) |
| [docs/development.md](docs/development.md) | Local setup, toolchain, `just` recipes, env gotchas |
| [docs/schema.md](docs/schema.md) | Database notes, MySQL→Postgres mapping pointer |
| [docs/payments.md](docs/payments.md) | Stripe (cards, Google Pay, Apple Pay) flow, env, routes, ZPAY gateway status (PR #2) |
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
