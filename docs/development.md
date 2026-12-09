# Development

## Toolchain

| Tool | Version | Use |
|---|---|---|
| Rust | stable ≥ 1.91 | port target |
| `sqlx-cli` | latest, `--features postgres,rustls` | migrations |
| Docker / Podman | any recent | Postgres, pgloader, containers |
| `just` | any | recipe runner (`just -l`) |
| Perl 5 + CPAN deps | — | legacy only; not required for port work |

## Postgres (local)

Recipes below land with PR #1 (`feat/postgres-schema`):

```bash
just sqlx-install                 # cargo install sqlx-cli (postgres only)
docker run -d --name crpg -e POSTGRES_PASSWORD=dev -p 5432:5432 postgres:17
export DATABASE_URL=postgres://postgres:dev@localhost:5432/postgres
just pg-migrate                   # sqlx migrate run --source migrations
just pg-test                      # fresh postgres:17, apply, assert parity with schema.sql
just pg-regen                     # regenerate migration from schema.sql via pgloader
```

## Running the legacy Perl stack

Not supported. It expects CentOS, `/backend` + `/httpd` paths, `/etc/commercerack.ini`, MySQL, Redis, Elasticsearch, Memcached and uWSGI with the PSGI plugin. Historical instructions: [legacy/BUILD-201407.md](legacy/BUILD-201407.md). Read the Perl as specification; do not try to revive it.

## Conventions

- Branch per change; MUST NOT commit to `master`.
- TDD: tests first. Integration tests SHOULD be BDD (`cucumber` crate).
- Multi-row test fixtures MUST live in data files (json/parquet), not in test code.
- Every repeatable command SHOULD be a `just` recipe.
- Conventional commits (cocogitto-compatible).

## Environment gotchas (cloud agent containers)

- `dockerd` is not running by default; start with `dockerd &`.
- `ghcr.io` may be blocked by the egress proxy; use docker.io images (e.g. `dimitri/pgloader`).
- `just` and `fdfind` may be missing; install with `cargo install just fd-find`.
