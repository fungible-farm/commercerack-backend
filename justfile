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

# --- Rust workspace (crates/*) ---

# fmt + clippy (pedantic, -D warnings) + unit/route tests; no services needed
rust-ci:
    cargo fmt --all --check
    cargo clippy --workspace --all-targets -- -D warnings
    cargo test --workspace

# payments integration tests: stripe-mock on :12111 + postgres at $DATABASE_URL
payments-test-int:
    cargo test -p commercerack-payments -- --ignored

# local deps for payments-test-int (docker): stripe-mock + postgres:17 on :55433
payments-deps:
    docker run -d --rm --name crk-stripe-mock -p 127.0.0.1:12111:12111 stripe/stripe-mock:latest
    docker run -d --rm --name crk-payments-pg -p 127.0.0.1:55433:5432 -e POSTGRES_PASSWORD=pw -e POSTGRES_DB=crk postgres:17
    @echo 'export DATABASE_URL=postgres://postgres:pw@127.0.0.1:55433/crk'

# run payments service (needs STRIPE_SECRET_KEY, STRIPE_PUBLISHABLE_KEY, STRIPE_WEBHOOK_SECRET)
payments-run:
    cargo run -p commercerack-payments

# forward Stripe test-mode webhooks to the local service (stripe CLI); prints whsec_ to export
payments-listen:
    stripe listen --forward-to localhost:8080/v1/payments/stripe/webhook

# register a storefront domain for Apple Pay / Google Pay / Link (test key → sandbox; live key → both)
payments-register-domain domain:
    curl -sS https://api.stripe.com/v1/payment_method_domains -u "$STRIPE_SECRET_KEY:" -d "domain_name={{domain}}"
