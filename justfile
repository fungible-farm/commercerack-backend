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

# the shared rules must build for the browser (anycommerce wasm-api depends on them)
rules-wasm:
    cargo clippy -p commercerack-rules --target wasm32-unknown-unknown -- -D warnings

# CI policy for the review workflow (dispatch-only on the default branch, pins, least privilege, key
# never meets PR code or PR agent config, read-only agent, leak check) + tests of its scripts; needs python3 + PyYAML
workflow-policy:
    python3 scripts/check_review_workflow.py .github/workflows/review.yml
    python3 -m unittest discover -s scripts -p 'test_*.py'

# known vulnerabilities, unsound and yanked crates in Cargo.lock; unmaintained ones only warn.
# needs cargo-audit >= 0.22 (older ones cannot read CVSS 4 advisories)
audit:
    cargo audit --deny unsound --deny yanked

# DB-backed tests (RLS, catalog → cart → checkout → orders e2e); needs DATABASE_URL
api-test:
    cargo test --workspace -- --ignored

# SSO: customers via Zitadel, staff via Entra ID. Verifier + policy against a mock IdP (no DB), then
# token-exchange e2e for both (needs DATABASE_URL)
sso-test:
    cargo test -p commercerack-auth --test oidc
    cargo test -p commercerack-auth --lib entra
    cargo test -p commercerack-api --test sso --test sso_issuers --test entra -- --ignored

# Godot device-grant client vs stub Zitadel (GODOT=/path/to/godot4 binary)
godot-sso-test port="18765":
    #!/usr/bin/env bash
    set -euo pipefail
    cd examples/godot-shop
    python3 -I tests/stub_idp.py {{port}} & stub=$!
    trap 'kill $stub' EXIT
    sleep 0.5
    "${GODOT:-godot}" --headless --path . --import >/dev/null 2>&1 || true
    STUB_PORT={{port}} "${GODOT:-godot}" --headless --path . --script res://tests/device_grant_test.gd

# same tests as a NON-superuser login role (RLS/SET ROLE/grant paths a superuser would mask). needs createrole+createdb
api-test-nonsuper:
    psql "${ADMIN_DATABASE_URL:-$DATABASE_URL}" -v ON_ERROR_STOP=1 -c "DO \$\$ BEGIN CREATE ROLE crk_login LOGIN CREATEDB CREATEROLE; EXCEPTION WHEN duplicate_object THEN NULL; END \$\$"
    psql "${ADMIN_DATABASE_URL:-$DATABASE_URL}" -v ON_ERROR_STOP=1 -c "GRANT CONNECT, CREATE ON DATABASE postgres TO crk_login"
    DATABASE_URL="$(echo "$DATABASE_URL" | sed -E 's#//[^@]*@#//crk_login@#')" cargo test --workspace -- --ignored

# throwaway Postgres for api-test on :55432 (docker), prints DATABASE_URL to export
test-db:
    docker run -d --rm --name crk-test-pg -p 127.0.0.1:55432:5432 -e POSTGRES_HOST_AUTH_METHOD=trust postgres:16
    @echo 'export DATABASE_URL=postgres://postgres@127.0.0.1:55432/postgres'

# pure (no-I/O) sources under mutation test; DB code is proven by api-test instead
mutants_files := "-f crates/core/src/money.rs -f crates/core/src/duration.rs -f crates/core/src/address.rs -f crates/core/src/email.rs -f crates/shipping/src/lib.rs -f crates/tax/src/lib.rs -f crates/rules/src/order.rs -f crates/rules/src/variants.rs -f crates/rules/src/price.rs -f crates/rules/src/quote.rs -f crates/rules/src/sheet.rs -f crates/rules/src/sheet/product.rs -f crates/catalog/src/variants.rs -f crates/cart/src/pricing.rs -f crates/discount/src/lib.rs -f crates/giftcard/src/lib.rs -f crates/media/src/sniff.rs -f crates/media/src/image_ops.rs -f crates/notify/src/format.rs -f crates/notify/src/render.rs -f crates/payments/src/amount.rs -f crates/inventory/src/alloc.rs"

# mutation testing (cargo-mutants) of the pure crates; report in mutants.out/
mutants *args:
    cargo mutants --no-shuffle {{mutants_files}} {{args}}

# `shard` = k/n (k from 0), round-robin so each shard gets a mix of files; CI runs one job per shard.
# `just mutants-diff origin/x` (all), `just mutants-diff origin/x 2/6 -j 2` or `base=origin/x shard=2/6`
# mutation testing of lines changed vs base (PR gate): whole workspace incl. DB tests (needs DATABASE_URL)
mutants-diff base="origin/main" shard="0/1" *args:
    git diff {{trim_start_match(base, "base=")}}...HEAD > mutants.diff
    cargo mutants --no-shuffle --in-diff mutants.diff --test-workspace=true --shard {{trim_start_match(shard, "shard=")}} --sharding round-robin {{args}} -- -- --include-ignored

# DB-bound sources (checkout, cart, payments/webhooks/sweep): judged by the sqlx e2e tests (needs
# DATABASE_URL), so every mutant runs the whole workspace suite: slow, pass `--shard k/n` or `-F <fn>`
mutants_db_files := "-f crates/order/src/lib.rs -f crates/cart/src/lib.rs -f crates/payments/src/status.rs -f crates/payments/src/config.rs -f crates/payments/src/ledger.rs -f crates/payments/src/sweep.rs -f crates/payments/src/http.rs"

# mutation testing of the DB-bound sources; report in mutants.out/
mutants-db *args:
    cargo mutants --no-shuffle {{mutants_db_files}} --test-workspace=true {{args}} -- -- --include-ignored

# apply migrations to CRK_DATABASE_URL
migrate:
    cargo run -q -p commercerack-server -- migrate

# run the API on :8080 (CRK_DATABASE_URL)
serve:
    cargo run -p commercerack-server -- serve

# outbox relay + email worker (CRK_SMTP_URL, default smtp://localhost:1025 = `just mailpit`)
worker:
    cargo run -p commercerack-server -- worker

# one worker pass, then exit (what a scheduled Lambda invocation does)
worker-once:
    cargo run -p commercerack-server -- worker --once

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

# ---------------------------------------------------------------- adversarial review (Claude Code headless)
# Both need `claude` (npm i -g @anthropic-ai/claude-code) authenticated (ANTHROPIC_API_KEY or login); they
# review `git diff <base>...HEAD`, never edit/commit/push, and write reports to reviews/. Paid model runs:
# CI runs them only on demand (.github/workflows/review.yml: manual dispatch or a maintainer's PR label
# `review`). These local recipes let the agent run cargo/just on your own branch; CI does not (the key
# never meets PR code there, see review.yml). Third-party skills/plugins are pinned by commit sha.

review_council_sha := "ea595fb8e0c348efc332ccef972218828bfb8233"
gauntlet_sha := "87ac0e388f0a5a5a8eb7a6e061acf9e2664fefdd"

review_tools := "Read,Grep,Glob,Task,Bash(git diff:*),Bash(git log:*),Bash(git show:*),Bash(git status:*),Bash(git rev-parse:*),Bash(git merge-base:*),Bash(cargo test:*),Bash(cargo clippy:*),Bash(just rust-ci),Bash(just api-test)"

# review-council skill (github.com/ianpcook/review-council-skill) → reviews/review-council.md
review-council $base="origin/main":
    #!/usr/bin/env bash
    set -euo pipefail
    base="${base#base=}"
    mkdir -p reviews
    test -f ~/.claude/skills/review-council/SKILL.md \
      || (cd "${TMPDIR:-/tmp}" && npx --yes "github:ianpcook/review-council-skill#{{review_council_sha}}" install --target claude)
    claude -p "Use the review-council skill (lanes=all) to review this branch: the frozen diff is \`git diff --diff-filter=d ${base}...HEAD\` at HEAD $(git rev-parse HEAD). Review only: do not edit, commit or push anything in the repository. Write the final council report (verdict, findings with evidence, critic notes, coverage) as markdown to reviews/review-council.md." \
      --allowedTools "{{review_tools}},Write(reviews/**),Edit(reviews/**)" \
      --output-format text | tee reviews/review-council.log

# code-gauntlet plugin (github.com/liatrio-labs/claude-code-gauntlet), local branch mode → reviews/code-gauntlet.md
gauntlet $base="origin/main":
    #!/usr/bin/env bash
    set -euo pipefail
    base="${base#base=}"
    mkdir -p reviews
    claude plugin list 2>/dev/null | grep -q code-gauntlet || {
      src="${XDG_CACHE_HOME:-$HOME/.cache}/code-gauntlet-{{gauntlet_sha}}"
      test -d "$src" || git clone --quiet https://github.com/liatrio-labs/claude-code-gauntlet.git "$src"
      git -C "$src" checkout --quiet --detach {{gauntlet_sha}}
      claude plugin marketplace add "$src"
      claude plugin install code-gauntlet@code-gauntlet
    }
    CODE_GAUNTLET_HEADLESS=1 CODE_GAUNTLET_DELIVERY=markdown CODE_GAUNTLET_POST_MODE=dry-run \
    CODE_GAUNTLET_PR_NOT_FOUND_POLICY=local \
      claude -p "/code-gauntlet full review of this branch's changes against ${base} (git diff ${base}...HEAD)" \
      --allowedTools "{{review_tools}},Workflow(code-gauntlet:code-gauntlet-pipeline),Bash(python3:*),Bash(python:*),Write(.code-gauntlet/**)" \
      --output-format text | tee reviews/code-gauntlet.log
    report=$(find .code-gauntlet -name '*.md' -type f -printf '%T@ %p\n' 2>/dev/null | sort -nr | head -1 | cut -d' ' -f2-)
    if [ -z "$report" ]; then echo "no gauntlet report under .code-gauntlet/" >&2; exit 1; fi
    cp "$report" reviews/code-gauntlet.md && echo "report: reviews/code-gauntlet.md (from $report)"

# App4.Dog giveaway: toy + "Shipping & handling" rate + product-scoped FREETOY code (docs/app4dog-giveaway.md)
giveaway-seed shop="demo" email="owner@example.com":
    SHOP={{shop}} OWNER_EMAIL={{email}} scripts/giveaway-seed.sh

# headless Godot 4 client run against the API (examples/godot-shop; GODOT = path to a Godot 4.3+ binary)
godot-shop code="FREETOY" email="player@example.com" api="http://localhost:8080" shop="localhost":
    ${GODOT:-godot} --headless --path examples/godot-shop --import
    ${GODOT:-godot} --headless --path examples/godot-shop --quit-after 600 -- --code={{code}} --email={{email}} --api={{api}} --shop={{shop}}
