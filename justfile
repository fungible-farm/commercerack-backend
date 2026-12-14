# 🤓 `just -l` lists recipes. Local == CI: workflows call these recipes.
# DB tests use sqlx::test (one fresh database per test) against $DATABASE_URL.

set dotenv-load := true

default:
    @just --list

# fmt + clippy (pedantic, -D warnings) + unit tests; no services needed
rust-ci:
    cargo fmt --all --check
    cargo clippy --workspace --all-targets -- -D warnings
    cargo test --workspace

# DB-backed tests (RLS, catalog → cart → checkout → orders e2e); needs DATABASE_URL
api-test:
    cargo test --workspace -- --ignored

# throwaway Postgres for api-test on :55432 (docker), prints DATABASE_URL to export
test-db:
    docker run -d --rm --name crk-test-pg -p 127.0.0.1:55432:5432 -e POSTGRES_HOST_AUTH_METHOD=trust postgres:17
    @echo 'export DATABASE_URL=postgres://postgres@127.0.0.1:55432/postgres'

# apply migrations to CRK_DATABASE_URL
migrate:
    cargo run -q -p commercerack-server -- migrate

# run the API on :8080 (CRK_DATABASE_URL)
serve:
    cargo run -p commercerack-server -- serve

# write the OpenAPI spec (frontend client generation input)
openapi out="openapi.json":
    cargo run -q -p commercerack-server -- openapi > {{out}}

# compose: Postgres + API
up:
    docker compose up -d --build

down:
    docker compose down

# bootstrap a demo shop on domain localhost (owner password from CRK_OWNER_PASSWORD)
demo-shop email="owner@example.com":
    docker compose run --rm -e CRK_OWNER_PASSWORD api bootstrap --handle demo --name Demo --domain localhost --owner-email {{email}}

docker-build:
    docker build -t commercerack:dev .

# stripe-mock on :12111 for payments integration tests (picked up by api-test via STRIPE_MOCK_URL)
stripe-mock:
    docker run -d --rm --name crk-stripe-mock -p 127.0.0.1:12111:12111 stripe/stripe-mock:latest
    @echo 'export STRIPE_MOCK_URL=http://127.0.0.1:12111'

# forward Stripe test-mode webhooks to the local api server (stripe CLI); prints whsec_ to export
payments-listen:
    stripe listen --forward-to localhost:8080/webhooks/stripe

# register a storefront domain for Apple Pay / Google Pay / Link (test key → sandbox; live key → both)
payments-register-domain domain:
    curl -sS https://api.stripe.com/v1/payment_method_domains -u "$STRIPE_SECRET_KEY:" -d "domain_name={{domain}}"
