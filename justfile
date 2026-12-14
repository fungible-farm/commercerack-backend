# CommerceRack backend task runner. `just -l`
set dotenv-load := true

compose := "docker compose"

default:
    @just --list

# create .env from template (PG_PASSWORD etc.) if missing
init:
    test -f .env || cp .env.example .env

# lint Dockerfile + validate compose
check:
    docker build --check .
    {{compose}} config -q

# build app image; CA_BUNDLE=/path/ca.crt for TLS-intercepting proxies
build *args:
    {{compose}} build {{args}} backend

# start postgres/redis/memcached + backend
up: init
    {{compose}} up -d --wait

# start only the datastores (no app image needed)
up-db: init
    {{compose}} up -d --wait postgres redis memcached

down:
    {{compose}} down

# DESTRUCTIVE: drop containers + pg volume
nuke:
    {{compose}} --profile migrate down -v

logs svc="backend":
    {{compose}} logs -f {{svc}}

# psql shell
psql:
    {{compose}} exec postgres psql -U ${PG_USER:-commercerack} -d ${PG_DB:-commercerack}

# re-port schema.sql (MySQL) -> Postgres via mariadb + pgloader (profile: migrate)
db-migrate: init
    {{compose}} --profile migrate up pgloader --abort-on-container-exit --exit-code-from pgloader
    {{compose}} --profile migrate rm -sf mysql-legacy pgloader
    just db-verify

# refresh committed PG schema (applied by postgres initdb on an empty volume)
db-dump:
    {{compose}} exec -T postgres pg_dump -U ${PG_USER:-commercerack} -d ${PG_DB:-commercerack} --schema-only --no-owner --no-privileges --restrict-key=commercerack > db/postgres/10-schema.sql

# assert table count parity: MySQL dump vs Postgres. output: tables mysql=152 pg=152
db-verify:
    #!/usr/bin/env bash
    set -euo pipefail
    want=$(grep -c '^CREATE TABLE' schema.sql)
    got=$({{compose}} exec -T postgres psql -U ${PG_USER:-commercerack} -d ${PG_DB:-commercerack} -Atc "select count(*) from information_schema.tables where table_schema='public'")
    echo "tables mysql=$want pg=$got"
    test "$want" = "$got"

# unit tests (host perl, no deps)
test:
    prove -l t/

# unit tests inside the app image
test-image:
    {{compose}} run --rm --no-deps backend prove -l t/

sh:
    {{compose}} exec backend bash
