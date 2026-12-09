# MySQL → Postgres migration

Source of truth: `schema.sql` (MySQL 5.6 dump, 152 tables, 148 MyISAM). Generated, not hand-written:
`schema.sql` → mysql:5.7 → **pgloader** (`db/pgloader/schema.load`) → postgres:17 → `pg_dump -s` → `migrations/20261209000000_initial_schema.sql`.
Regenerate: `just pg-regen` (deterministic). Test: `just pg-test`.

## Mapping (pgloader)
| MySQL | Postgres |
|---|---|
| `UPPERCASE` identifiers | lowercase (unquoted legacy SQL still resolves) |
| `enum(...)` / `set(...)` | `CREATE TYPE <table>_<col> AS ENUM` / `enum[]` |
| `int unsigned`, `int(11)` | `bigint` (widened, no `CHECK >= 0`) |
| `AUTO_INCREMENT` | `bigserial`-style sequence |
| `ON UPDATE CURRENT_TIMESTAMP` (19) | per-table `BEFORE UPDATE` trigger |
| `timestamp`/`datetime` | `timestamptz` |
| `0000-00-00` zero-date defaults | dropped; column nullable |
| `tinyint(4)` | `smallint` (not boolean) |

## ⚠️ Guesses — review
1. Zero-dates → NULL: 103 columns (`timestamp`/`datetime`/`date` defaulting to `0000-00-00`) become nullable, no default. Code comparing to `0`/`'0000-00-00'` must test `IS NULL`.
2. Unix-epoch `*_GMT` int columns stay `bigint`, not converted to `timestamptz`.
3. MySQL trigger `STORE_OPTIONGROUPS_CREATED_TS` → `DEFAULT now()` (migration `…0001`); explicit values no longer overwritten.
4. Signed `int(11)` widened to `bigint` (safe; narrows later if wanted).
5. `latin1` charset → UTF8 database. Data migration MUST transcode (pgloader does when moving data).
6. 36 tables have no primary key (MyISAM legacy). Left as-is; add PKs in a later migration.
7. Fixed source bug: `SYNDICATION_SUMMARY.FEEDTYPE` enum listed `'INVENTORY'` twice (Postgres rejects).

## Queries (Perl, not converted — to be rewritten in Rust/sqlx)
MySQL-isms found in `*.pm/*.pl/*.cgi` (files/hits):
`NOW()` 46/130 · `FROM_UNIXTIME` 23/33 · `UNIX_TIMESTAMP` 17/42 · `LAST_INSERT_ID`/`mysql_insertid` 26/35 (→ `RETURNING`) ·
`LIMIT a,b` 17/31 (→ `LIMIT b OFFSET a`) · backticks 16/65 · `REPLACE INTO` 1 · `IFNULL` 1 (→ `COALESCE`) ·
`DBI:mysql` DSNs in `lib/DBINFO.pm`, `lib/WATCHER.pm`, `lib/DOMAIN.pm`. Central upsert helper `DBINFO::insert` (`update=>0|1|2`) → `INSERT … ON CONFLICT`.
