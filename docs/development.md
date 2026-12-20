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

Target is **Postgres 16** (matches the shared infra image). Recipes ship with PR #6 (`just -l`):

```bash
just up                                   # compose: postgres:16 + API on :8080
CRK_PG_IMAGE=custom-postgres just up      # use the infra image (pgvecto-rs + PostGIS + SSL), built by
                                          #   just -f <infra>/pods/postgres/justfile build   (PromptExecution/infrastructure)
just test-db                              # throwaway postgres:16 on :55432 for tests
export DATABASE_URL=postgres://postgres@127.0.0.1:55432/postgres
just rust-ci && just api-test             # fmt + clippy + unit; then DB-backed tests (RLS, checkout e2e)
```

The login role MUST be a member of `crk_app` (RLS runs under `SET LOCAL ROLE crk_app`); the first migration creates and grants it when the role has `CREATEROLE`, otherwise pre-create it: `CREATE ROLE crk_app NOLOGIN; GRANT crk_app TO <login>;`. Tests as a non-superuser: `just api-test-nonsuper` (PR #6). The schema is greenfield sqlx migrations in `crates/db/migrations`; the pgloader port of the legacy schema (PR #1, #7) was dropped.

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
