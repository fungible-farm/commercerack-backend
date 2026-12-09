# Schema

## Source of truth

- `schema.sql`: MySQL 5.6 dump, **152 tables**, mostly MyISAM, `latin1`. `patches/` is already folded in.
- Postgres: `migrations/*.sql` (sqlx), generated from `schema.sql` by pgloader. Mapping rules and open questions: `docs/postgres-migration.md`. Both land with PR #1.

## Tenancy

Multi-tenant by column, not by database: 140 tables carry `MID` (merchant id), 94 carry `USERNAME`. Every query MUST filter on tenant. Target: keep columns in v1, add Postgres RLS later.

## Known hazards

- 36 tables have no primary key (MyISAM legacy).
- `0000-00-00` zero-date defaults become `NULL` in Postgres; Perl compares against `0`.
- `*_GMT` columns are Unix epoch ints, not timestamps.
- Several tables store serialized blobs (YAML / Perl `Storable` / JSON) in text columns. Data migration MUST decode them; schema migration does not.

## Rules for new migrations

- MUST be additive, forward-only sqlx migrations (`sqlx migrate add <name>`).
- MUST NOT hand-edit the generated initial migration; regenerate with `just pg-regen`.
- New tables SHOULD use `uuid`/`bigint identity` PKs, `timestamptz`, `jsonb` for structured blobs.
