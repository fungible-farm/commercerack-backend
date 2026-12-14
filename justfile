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

# pure (no-I/O) sources under mutation test; DB code is proven by api-test instead
mutants_files := "-f crates/core/src/money.rs -f crates/core/src/duration.rs -f crates/core/src/address.rs -f crates/shipping/src/lib.rs -f crates/tax/src/lib.rs -f crates/order/src/state.rs -f crates/catalog/src/variants.rs -f crates/cart/src/pricing.rs -f crates/discount/src/lib.rs -f crates/giftcard/src/lib.rs -f crates/media/src/sniff.rs -f crates/media/src/image_ops.rs -f crates/notify/src/format.rs -f crates/notify/src/render.rs"

# mutation testing (cargo-mutants) of the pure crates; report in mutants.out/
mutants *args:
    cargo mutants --no-shuffle {{mutants_files}} {{args}}

# mutation testing of lines changed vs `base` (PR gate): whole workspace incl. DB tests (needs DATABASE_URL)
# `just mutants-diff base=origin/x` or `just mutants-diff origin/x`
mutants-diff base="origin/master" *args:
    git diff {{trim_start_match(base, "base=")}}...HEAD > mutants.diff
    cargo mutants --no-shuffle --in-diff mutants.diff --test-workspace=true {{args}} -- -- --include-ignored

# apply migrations to CRK_DATABASE_URL
migrate:
    cargo run -q -p commercerack-server -- migrate

# run the API on :8080 (CRK_DATABASE_URL)
serve:
    cargo run -p commercerack-server -- serve

# outbox relay + email worker (CRK_SMTP_URL, default smtp://localhost:1025 = `just mailpit`)
worker:
    cargo run -p commercerack-server -- worker

# local Mailpit: SMTP :1025, inbox UI http://localhost:8025 (or `just up`, which includes it)
mailpit:
    docker run -d --rm --name crk-mailpit -p 127.0.0.1:1025:1025 -p 127.0.0.1:8025:8025 axllent/mailpit:latest

# write the OpenAPI spec (frontend client generation input)
openapi out="openapi.json":
    cargo run -q -p commercerack-server -- openapi > {{out}}

# compose: Postgres + API + worker + Mailpit
up:
    docker compose up -d --build

down:
    docker compose down

# bootstrap a demo shop on domain localhost (owner password from CRK_OWNER_PASSWORD); idempotent (--if-missing)
demo-shop email="owner@example.com":
    docker compose run --rm -e CRK_OWNER_PASSWORD api bootstrap --if-missing --handle demo --name Demo --domain localhost --owner-email {{email}}

docker-build:
    docker build -t commercerack:dev .

# demo: forward Stripe test-mode webhooks to the local API (stripe CLI, `stripe login` once);
# export the printed whsec_ as STRIPE_WEBHOOK_SECRET before `just serve`
stripe-listen port="8080":
    stripe listen --forward-to localhost:{{port}}/webhooks/stripe

# demo: trigger a test-mode event through the listener (e.g. payment_intent.succeeded)
stripe-trigger event="payment_intent.succeeded":
    stripe trigger {{event}}

# register a storefront domain for Apple Pay / Google Pay / Link (test key → sandbox; live key → both)
payments-register-domain domain:
    curl -sS https://api.stripe.com/v1/payment_method_domains -u "$STRIPE_SECRET_KEY:" -d "domain_name={{domain}}"
