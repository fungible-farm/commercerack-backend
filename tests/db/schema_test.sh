#!/usr/bin/env bash
# Integration test: sqlx migrations apply cleanly on a fresh postgres:17 and match schema.sql (MySQL source).
# Usage: tests/db/schema_test.sh        # output: PASS lines, exit 0; first FAIL exits 1
# Needs: docker, sqlx-cli (cargo install sqlx-cli --no-default-features --features postgres,rustls)
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
PG=crk-test-pg; PORT="${PG_TEST_PORT:-55432}"
export DATABASE_URL="postgres://postgres:pw@127.0.0.1:$PORT/commercerack"
cleanup() { docker rm -f "$PG" >/dev/null 2>&1 || true; }
trap cleanup EXIT
cleanup
docker run -d --name "$PG" -p "127.0.0.1:$PORT:5432" -e POSTGRES_PASSWORD=pw -e POSTGRES_DB=commercerack postgres:17 >/dev/null
until docker exec "$PG" pg_isready -U postgres -d commercerack -h 127.0.0.1 >/dev/null 2>&1; do sleep 1; done

q() { docker exec "$PG" psql -U postgres -d commercerack -v ON_ERROR_STOP=1 -Atc "$1"; }
pass() { echo "PASS $1"; }
fail() { echo "FAIL $1" >&2; exit 1; }
eq() { [[ "$2" == "$3" ]] && pass "$1 ($2)" || fail "$1: got '$2' want '$3'"; }

sqlx migrate run --source "$ROOT/migrations" >/dev/null && pass "sqlx migrate run"
sqlx migrate run --source "$ROOT/migrations" >/dev/null && pass "sqlx migrate run is idempotent"

# Tables: same set as schema.sql, lowercased (unquoted PG identifiers fold to lowercase, so legacy UPPERCASE SQL still resolves).
want_tables="$(grep -oE '^CREATE TABLE `[^`]+`' "$ROOT/schema.sql" | cut -d'`' -f2 | tr A-Z a-z | sort)"
got_tables="$(q "select tablename from pg_tables where schemaname='public' and tablename <> '_sqlx_migrations' order by 1")"
diff <(echo "$want_tables") <(echo "$got_tables") >/dev/null && pass "table set matches schema.sql ($(echo "$got_tables" | wc -l))" \
  || { diff <(echo "$want_tables") <(echo "$got_tables") >&2; fail "table set differs"; }

# Indexes: every MySQL KEY/UNIQUE KEY/PRIMARY KEY has a PG index.
want_idx="$(awk '/^CREATE TABLE/{t=1} t&&/^  (PRIMARY |UNIQUE |FULLTEXT )?KEY /{n++} /^\) ENGINE/{t=0} END{print n}' "$ROOT/schema.sql")"
got_idx="$(q "select count(*) from pg_indexes where schemaname='public' and tablename <> '_sqlx_migrations'")"
eq "index count matches schema.sql" "$got_idx" "$want_idx"

# Enum types: one per MySQL enum column, plus one per SET column (SET -> enum[]).
want_enum="$(grep -cE '^  `[^`]+` (enum|set)\(' "$ROOT/schema.sql")"
got_enum="$(q "select count(*) from pg_type t join pg_namespace n on n.oid=t.typnamespace where n.nspname='public' and t.typtype='e'")"
eq "enum type count" "$got_enum" "$want_enum"

# AUTO_INCREMENT -> sequence-backed default.
want_ai="$(grep -cE '^  `[^`]+` .*AUTO_INCREMENT' "$ROOT/schema.sql")"
got_ai="$(q "select count(*) from information_schema.columns where table_schema='public' and column_default like 'nextval(%'")"
eq "auto_increment columns -> sequences" "$got_ai" "$want_ai"

# ON UPDATE CURRENT_TIMESTAMP -> BEFORE UPDATE trigger; behaviour check.
want_ou="$(grep -cE 'ON UPDATE CURRENT_TIMESTAMP' "$ROOT/schema.sql")"
got_ou="$(q "select count(*) from pg_trigger where not tgisinternal")"
eq "on-update triggers" "$got_ou" "$want_ou"
q "insert into amazon_document_contents(mid,docid,msgid,sku) values (1,1,1,'x')" >/dev/null
t0="$(q "select created_ts from amazon_document_contents where mid=1")"
sleep 1.1
q "update amazon_document_contents set sku='y' where mid=1" >/dev/null
t1="$(q "select created_ts from amazon_document_contents where mid=1")"
[[ "$t1" > "$t0" ]] && pass "on-update trigger bumps timestamp" || fail "on-update trigger: $t0 -> $t1"

# Mixed-case legacy SQL still resolves (Perl uses UPPERCASE unquoted identifiers).
eq "uppercase unquoted identifiers resolve" "$(q "select count(*) from AMAZON_DOCUMENT_CONTENTS where MID=1")" "1"

# Trigger parity migration: STORE_OPTIONGROUPS.CREATED_TS defaults to now().
q "insert into store_optiongroups(mid,sogid,yaml) values (1,'AA','')" >/dev/null
eq "store_optiongroups.created_ts defaulted" "$(q "select count(*) from store_optiongroups where created_ts is not null")" "1"

echo "ALL PASS"
