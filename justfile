# 🤓 `just -l` lists recipes. Postgres migration toolchain (sqlx + pgloader, docker).

# regenerate migrations/*_initial_schema.sql from schema.sql (MySQL) via pgloader
pg-regen:
    db/regen.sh

# apply sqlx migrations to fresh postgres:17 and assert parity with schema.sql
pg-test:
    tests/db/schema_test.sh

# apply migrations to $DATABASE_URL
pg-migrate:
    sqlx migrate run --source migrations

# install sqlx-cli (postgres only)
sqlx-install:
    cargo install sqlx-cli --no-default-features --features postgres,rustls

# 🤓 CI entrypoint: .github/workflows/ci.yml runs this; Rust workspace jobs live in rust.yml (payments thread)
ci-db: pg-test
