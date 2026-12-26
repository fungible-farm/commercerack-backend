# Deployment runbook (devops)

Scope: the Rust API (`commercerack-backend`) + the Vue/wasm storefront (`anycommerce`). Every fact below is taken
from `Dockerfile`, `compose.yaml`, `crates/server/src/main.rs`, `crates/core/src/config.rs`,
`crates/payments/src/config.rs` and anycommerce `compose.demo.yaml` / `Dockerfile` / `deploy/nginx.conf.template`.
Where nothing in the repo decides it (TLS, backups, hosting), the section says **operator choice**.

## 1. Topology

```mermaid
flowchart LR
  shopper[Browser / Capacitor app / Godot client] -->|HTTPS| lb[TLS proxy / LB<br/>operator choice]
  lb -->|/ static, /storefront /media /webhooks /healthz| sf[storefront<br/>nginx + Vite build + wasm]
  sf -->|proxy| api[api<br/>commercerack serve :8080]
  lb -. admin host, restricted .-> api
  stripe[Stripe] -->|POST /webhooks/stripe| lb
  api --> pg[(Postgres 16<br/>compose default, CRK_PG_IMAGE)]
  worker[worker<br/>commercerack worker] --> pg
  worker -->|events, ids only| bus[EventBridge] --> mail[Lambda: commercerack mail] --> ses[SES]
  mail --> pg
  worker -->|sweeps| stripe
  api --> media[(media: volume or S3)]
```

One image, these subcommands (`ENTRYPOINT commercerack`):

| Command | Role | Replicas |
|---|---|---|
| `serve` (default) | HTTP API on `CRK_BIND` (image default `0.0.0.0:8080`) | N, stateless except in-process rate limits |
| `worker` | outbox relay → EventBridge; unpaid-order expiry; payments sweep (if Stripe or PayPal is configured); confirmed CSV imports | 1+ (`SKIP LOCKED`, at-least-once) |
| `mail` | AWS Lambda only: order events from SQS → customer emails through SES (§ 6) | Lambda |
| `mail-from --shop <handle> --from <address>` | sender of the shop's emails; prints its SES tenant | one-shot per shop |
| `migrate` | apply migrations, exit | one-shot per release |
| `bootstrap --if-missing --handle … --domain … --owner-email …` | create shop + owner (`CRK_OWNER_PASSWORD`) | one-shot per shop |
| `openapi` | print OpenAPI JSON, no DB | CI / client generation |

`serve` and `worker` **also run migrations on start** (`MIGRATOR.run`); sqlx serialises concurrent runs with an
advisory lock. A separate `migrate` job before rollout is still recommended so a bad migration fails the deploy,
not the pods.

Images:

| Image | Build | Base |
|---|---|---|
| backend | `docker build -t commercerack .` (backend repo) | `gcr.io/distroless/cc-debian12:nonroot`, user `nonroot`, port 8080 |
| storefront | `docker build --build-arg VITE_SHOP_DOMAIN=shop.example.com --build-arg VITE_STRIPE_PUBLISHABLE_KEY=pk_live_… .` (anycommerce) | `nginx:alpine`, port 80, env `API_UPSTREAM` |

Storefront build args are baked into the JS bundle: one image per shop domain / Stripe account.
Distroless has no shell: health checks must be HTTP from the orchestrator, not `CMD-SHELL` inside the container.

## 2. Configuration

Config = defaults ← `CRK_*` env (figment). Stripe and PayPal vars are **unprefixed** (`CRK_STRIPE_*` is ignored).

| Var | Default | Used by | Notes |
|---|---|---|---|
| `CRK_DATABASE_URL` | `postgres://postgres@localhost/commercerack` | all | 🚩 secret |
| `CRK_DB_MAX_CONNECTIONS` | 20 | all | pool limit per process, ≥ 1. On Lambda every concurrent instance has its own pool: use 1–2 |
| `CRK_ALLOW_SUPERUSER_DB` | `0` | serve, worker, lambda | `1` lets them start with a login that bypasses row-level security (superuser or `BYPASSRLS`); otherwise they **refuse to start**. Local development only (`compose.yaml` sets it); never in production |
| `CRK_BIND` | `0.0.0.0:8080` (image) | serve | |
| `CRK_CORS_ORIGINS` | empty (no CORS) | serve | comma list of exact origins. Add Capacitor origins here (see `docs/godot-client.md`) |
| `CRK_TRUSTED_PROXY_HOPS` | `0` | serve | = number of proxies appending to `X-Forwarded-For` (storefront nginx overwrites XFF → `1`). Never expose the API port directly when > 0. Server **refuses to start** if legacy `CRK_TRUST_FORWARDED_FOR` is set |
| `CRK_SESSION_TTL_HOURS` | 720 | serve | customer/staff tokens |
| `CRK_STAFF_IDLE_HOURS` | 12 | serve | a staff session ends after this many hours without a request; 0 = off |
| `CRK_SERVE_ADMIN` | `1` | serve, lambda | `0` = no `/admin/api/v1`. Run shoppers' instances with `0` and one with `1` on a private host |
| `CRK_SERVE_DOCS` | `0` | serve, lambda | `1` = `/openapi.json` and `/docs` |
| `CRK_CART_TTL_DAYS` | 90 | serve, worker, lambda | untouched carts are deleted, and a cart id stops opening its order; 0 = never |
| `CRK_RATE_LOGIN_IP_PER_MIN` / `CRK_RATE_LOGIN_ACCOUNT_PER_MIN` / `CRK_RATE_LOGIN_ACCOUNT_GLOBAL_PER_MIN` / `CRK_RATE_CODES_PER_MIN` | 30 / 10 / 100 / 20 | serve | in-process, **per replica** (N replicas ⇒ N× budget) |
| `CRK_RATE_CARTS_IP_PER_MIN` / `CRK_RATE_CHECKOUT_IP_PER_HOUR` / `CRK_RATE_PAYMENTS_IP_PER_MIN` / `CRK_RATE_PAYPAL_WEBHOOK_IP_PER_MIN` / `CRK_MAX_UNPAID_ORDERS_PER_HOUR` | 60 / 30 / 30 / 120 / 5 | serve | the first four per replica, the last one in the database. ⚠️ With a wrong `CRK_TRUSTED_PROXY_HOPS` all shoppers share one IP and one budget. See `docs/api.md` |
| `CRK_REQUEST_TIMEOUT_SECS` | 60 | serve | 0 = off |
| `CRK_MEDIA_STORE` | image: `file:///tmp/media` | serve | prod: `s3://bucket[/prefix]` (+ `AWS_*`), or `file://` on a persistent volume |
| `CRK_MEDIA_PUBLIC_URL` | `/media` | serve | CDN/bucket URL; stored per upload (changing it needs a backfill) |
| `CRK_MEDIA_MAX_BYTES` / `CRK_MEDIA_THUMB_PX` | 10 MiB / 400 | serve | |
| `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`, `AWS_REGION`, `AWS_ENDPOINT`, `AWS_ALLOW_HTTP` | – | serve | object_store S3; 🚩 secrets. `AWS_ALLOW_HTTP` only for in-cluster MinIO |
| `CRK_MEDIA_AWS_*` (the same names) | – | serve, lambda | S3 settings of the media bucket alone; when any is set, plain `AWS_*` is ignored. Needed on Lambda, where `AWS_*` is the function's role, for a bucket elsewhere such as R2 (`CRK_MEDIA_AWS_ENDPOINT=https://<account>.r2.cloudflarestorage.com`, `CRK_MEDIA_AWS_REGION=auto`) |
| `CRK_EVENT_BUS` | empty: events are logged, **no email goes out** | worker, lambda | EventBridge bus name or ARN; the role needs `events:PutEvents` on it |
| `CRK_SES_REGION` | the function's region | mail | where the shops' SES tenants are |
| `CRK_LAMBDA_COMMAND` | `lambda` | Lambda | `mail` makes the same bundle the email sender |
| `CRK_WORKER_POLL_MS` | 1000 | worker | |
| `CRK_ORDER_PENDING_TTL` | `30m` | worker | unpaid orders cancelled + stock released after this; `0` disables |
| `STRIPE_SECRET_KEY` | empty → no Stripe (payments not mounted without PayPal either) | serve, worker | 🚩 secret; use a restricted key |
| `STRIPE_PUBLISHABLE_KEY` | – | serve | returned by `GET /storefront/api/v1/payments/config` |
| `STRIPE_WEBHOOK_SECRET` | – | serve | **required** when the secret key is set (server exits otherwise). 🚩 secret |
| `PAYPAL_CLIENT_ID` | empty → no PayPal | serve, worker | public; returned by `…/payments/config` |
| `PAYPAL_CLIENT_SECRET`, `PAYPAL_WEBHOOK_ID` | – | serve, worker (secret only) | **required** with the client id (server exits otherwise). 🚩 the first is a secret |
| `PAYPAL_ENV` | `sandbox` | serve, worker | `live` takes real money |
| `PAYMENTS_CAPTURE` | automatic | serve | `manual` = authorize now, capture later |
| `RUST_LOG` | `info` | all | logs are JSON on stdout |
| `CRK_OWNER_PASSWORD` | – | bootstrap | 🚩 one-shot secret; do not keep in the long-running env |

## 3. Postgres

- Compose default `postgres:16` (override `CRK_PG_IMAGE`, e.g. the shared infra `custom-postgres` PG16 image); CI service: see `.github/workflows/rust.yml`. Only extension needed: `citext` (created by migration 1).
- Migrations create cluster roles `crk_app`, `crk_relay`, `crk_platform` (NOLOGIN) and grant `crk_app` (first
  migration) and `crk_relay` (`20261228100000`) to the migrating login `WITH SET TRUE` (PG16+ needs it: a
  `CREATEROLE` login that created a role holds it with ADMIN but not SET, and a later plain `GRANT` does not add
  SET) → that login needs `CREATEROLE` once, or a DBA pre-creates the roles and runs
  `GRANT crk_app, crk_relay TO <login> WITH SET TRUE`; otherwise the migration fails with "must be a member of …".
- Membership alone gives the login nothing on the outbox: the relay's cross-tenant policy holds only after
  `SET ROLE crk_relay` (`current_user = 'crk_relay'`), like `crk_app`'s on `shops`.
- Login role: owns the schema, **not superuser**, member of `crk_app` and `crk_relay`. Requests do
  `SET LOCAL ROLE crk_app`; RLS is forced on every tenant table (tested by `non_superuser_login_role_serves_admin_and_checkout`).
  `serve`, `worker` and `lambda` check the login (`session_user`) at start and refuse a superuser or `BYPASSRLS` role:
  such a login skips RLS on every query outside a tenant transaction (sessions, relay, sweeps), so one shop's bug
  could read another's rows. `migrate` and `bootstrap` may still run as an owner or superuser. Opt out for local
  development only with `CRK_ALLOW_SUPERUSER_DB=1`.
  ```sql
  CREATE ROLE commercerack LOGIN PASSWORD '…' CREATEROLE;   -- CREATEROLE: first migration only, then ALTER … NOCREATEROLE
  CREATE DATABASE commercerack OWNER commercerack;
  -- after the first migrate:
  GRANT crk_app, crk_relay, crk_platform TO commercerack WITH SET TRUE;   -- PG15: drop WITH SET TRUE
  ```
- `lambda` and `mail` never migrate, so give them a login that owns nothing; `migrate`, `bootstrap` and `mail-from`
  keep the owner's. On Neon this is a must: roles made by its console or API have `BYPASSRLS`, and are refused.
  ```sql
  CREATE ROLE crk_login LOGIN PASSWORD '…';                 -- as the owner, after the first migrate
  GRANT crk_app, crk_relay, crk_platform TO crk_login;
  ```
  `serve` and `worker` migrate when they start, so their login must own the schema.
- Managed PG (RDS/Cloud SQL/Neon): fine; connections = `CRK_DB_MAX_CONNECTIONS` × (api replicas + workers) + headroom.
- 🚩 PG16+: end that `GRANT` with `WITH INHERIT TRUE, SET TRUE`. The login that ran the first migration is a member
  already, with both off, and a plain `GRANT` by the superuser leaves them off: the worker then logs `permission
  denied to set role "crk_relay"` and no event or email leaves the outbox. Check, must be `t, t, t`:
  ```sql
  SELECT pg_has_role('commercerack', 'crk_app', 'SET'), pg_has_role('commercerack', 'crk_relay', 'SET'),
         pg_has_role('commercerack', 'crk_platform', 'USAGE');
  ```

### AWS Lambda / scale to zero

One binary, one function. `commercerack lambda` (the default command when `AWS_LAMBDA_RUNTIME_API` is set, so the
binary can be the bundle's `bootstrap`) answers two kinds of invocation:

| Invocation | Does |
|---|---|
| API Gateway **HTTP API** (payload format 2.0, `$default` stage) | the same router as `serve` |
| payload exactly `{"task":"worker"}` (EventBridge schedule, async invoke) | one worker pass, as `worker --once`; a failed step fails the invocation |

- It does **not** migrate on start: run `commercerack migrate` in the deploy, before the new code goes live.
- A pass does one round of: Stripe sweep, unpaid-order expiry, outbox relay (up to 1000 events),
  session purge. Unpaid orders are therefore released at `CRK_ORDER_PENDING_TTL` **plus** up to one schedule period.
- A timer that fires every minute keeps a scale-to-zero Postgres awake all month. Schedule passes hourly and invoke
  one after a checkout or webhook.
- Large photos go from the browser straight to the bucket: allow `PUT` with `Content-Type` from the admin's
  origin in the bucket's CORS rules, and expire keys under `uploads/` after a day (abandoned uploads).
- Set `CRK_DB_MAX_CONNECTIONS` to 1–2 and `CRK_MEDIA_STORE` to `s3://…` (the file system is not kept).
- 🚩 `CRK_EDGE_SECRET` (**required**, ≥ 32 characters): every request must carry it in `x-crk-edge`, else 403. The API
  Gateway address is public; without this a caller could skip the edge proxy and forge `X-Forwarded-For`.
- `POST /internal/worker` (same header) runs a worker pass: the edge calls it after a checkout or webhook.
- `CRK_TRUSTED_PROXY_HOPS`: `2` when an edge proxy sets `X-Forwarded-For` to the shopper's address and API Gateway
  appends the proxy's (0 puts every client in one rate-limit bucket).
- Secrets: any variable may be `ssm:/parameter/name` (all commands, not only `lambda`). It is read from SSM Parameter
  Store at start (`ssm:GetParameters`), so the function's configuration and Terraform state never hold the value. A
  missing parameter stops the start.
- 🚩 The function serves **every** route, `/admin/api/*` included. Publish only the routes you need in API Gateway.
- 🚩 Rate limits are in-process, so per instance: cap the function's concurrency.
- Emails: a second function from the same bundle, with `CRK_LAMBDA_COMMAND=mail`, behind an SQS queue (§ 6).

## 4. Release procedure

```sh
docker run --rm -e CRK_DATABASE_URL commercerack:$TAG migrate                       # 1. schema
docker run --rm -e CRK_DATABASE_URL -e CRK_OWNER_PASSWORD commercerack:$TAG \
  bootstrap --if-missing --handle app4dog --name "App4.Dog" --domain shop.app4.dog \
  --currency USD --owner-email ops@app4.dog                                         # 2. first deploy only; idempotent
# 3. roll api (serve) and worker; 4. roll storefront
curl -fsS https://shop.app4.dog/healthz                                             # → ok
```

Local reference stack: `just up` (Postgres 17 + api + worker), anycommerce `just demo` (adds storefront +
seed). Both bind to 127.0.0.1 and use dev passwords: **not** production manifests.

## 5. Stripe

1. Dashboard → Developers → Webhooks → endpoint `https://<storefront host>/webhooks/stripe` (nginx proxies it), events:
   `payment_intent.*`, `charge.refunded`, `charge.dispute.*` (`docs/payments.md` lists what is handled). Copy `whsec_…` → `STRIPE_WEBHOOK_SECRET`.
2. Apple Pay / Google Pay / Link: register each storefront domain: `STRIPE_SECRET_KEY=… just payments-register-domain shop.app4.dog`.
3. Tenant routing uses `metadata.shop_id` on the PaymentIntent; one Stripe account can serve many shops.
4. Test: `just stripe-listen` + `just stripe-trigger payment_intent.succeeded` against a staging stack.

## 6. Email

Worker → EventBridge (`CRK_EVENT_BUS`) → SQS → `commercerack mail` → SES v2 API. No SMTP, no mail password: the sender's
IAM role may send for the listed shop domains only. What each event sends: `docs/api.md` "Events + email".

Each shop is one SES tenant `crk-<shop id>` with its own domain and DKIM keys, configuration set (same name),
reputation and suppression list. SES pauses a tenant with a bad reputation without touching the others.

Add a shop:
1. Terraform: add it to the shops of the events stack; publish the DKIM, SPF and DMARC records; wait until SES
   shows the domain as verified.
2. `commercerack mail-from --shop <handle> --from orders@<domain>` (prints the tenant name). From now on it sends.

The queue must report failures per message (`ReportBatchItemFailures`) and have a dead-letter queue: an email that
failed every try lands there, e.g. while SES pauses the tenant. Fix the cause, then start a redrive to the queue.
Sent ones are skipped. Alert when the dead-letter queue is not empty.

🚩 **No mail loops.** The sender reads no mailbox, so no answer or bounce can trigger an email. Beyond that:
- every message says `Auto-Submitted: auto-generated`, so autoresponders and mail agents leave it alone;
- one event is one email, and nothing is sent to the shop's own sender address;
- at most 20 emails per order a day and 500 per shop an hour. More goes to the dead-letter queue instead of out.
  After a real rush, redrive it; otherwise find what creates the events first;
- `Reply-To` (the shop's contact address) may be read by an agent. That agent MUST ignore mail marked
  `Auto-Submitted` (other than `no`), bounces, and mail from its own addresses, and cap its answers per sender.

⚠️ Migration `20261227000000` is destructive: it drops the order copies in the outbox and the old apalis queue (emails
still waiting there go back to the outbox and are sent through the bus). The previous release cannot write orders
to the new schema: replace the servers right after migrating. Roll back = restore the backup.

No cancellation email yet (`docs/api.md` "Not yet").

## 7. TLS, ingress, network

- TLS terminates at the operator's LB/ingress (Caddy, Traefik, cloud LB, Cloudflare): **operator choice**; nothing in
  the images speaks TLS.
- Public: storefront only. Its nginx proxies `/storefront`, `/media`, `/webhooks`, `/healthz` and never the admin API.
- Admin API (`/admin/api/v1`): expose only on a VPN/IP-allowlisted host, and set `CRK_SERVE_ADMIN=0` on the public instances. `/docs` and `/openapi.json` are off unless `CRK_SERVE_DOCS=1`.
- Cargo features of `commercerack-server`, all on by default: `lambda` (`lambda` and `mail` commands), `ssm` (`ssm:` settings), `gif`, `webp` (upload formats). The Docker image leaves out `lambda`; choose with `--build-arg FEATURES=…`.
- Behind an LB that sits in front of the storefront nginx, configure nginx `set_real_ip_from` (realip) so
  `$remote_addr` is the shopper; keep `CRK_TRUSTED_PROXY_HOPS=1`.
- 🚩 Godot/Capacitor/native clients calling the API cross-origin need a public API route; publish only `/storefront/*`,
  `/media/*`, `/webhooks/stripe`, `/healthz` there (same rule as the nginx template).

## 8. Health, logs, metrics

| Check | Endpoint | Expect |
|---|---|---|
| api liveness/readiness | `GET /healthz` | `200 ok` (process only; DB not probed) |
| storefront | `GET /health` | `200 healthy` (nginx) |
| DB | `pg_isready` | |
| worker | no HTTP port: alert on restarts and on backlog `SELECT count(*) FROM outbox_events WHERE dispatched_at IS NULL AND created_at < now() - interval '5 min'` (RLS is forced even for the owner: run after `SET ROLE crk_relay`, or as superuser) | 0 |

SIGTERM → graceful shutdown (serve and worker). No Prometheus endpoint yet: use JSON logs (`tower_http::trace`).

## 9. Backup / restore

State lives in Postgres (all tenants) and the media store. **Operator choice** of tooling; minimum:
- PG: PITR (managed PG snapshots + WAL, or `pgbackrest`/`wal-g`); daily `pg_dump -Fc commercerack` off-site.
- Media: S3 versioning/replication, or snapshot the `file://` volume.
- Restore drill: restore dump into a scratch DB, `commercerack migrate` (no-op if current), point a staging api at it, `GET /healthz` + place a test order.

## 10. Rollback

- Migrations are **forward-only** (sqlx, no down files). They are mostly additive (e.g. `20261215000100_discount_products.sql`
  adds a defaulted column), so the previous image runs against the newer schema: roll back = redeploy the previous tag.
  Exception: `20261227000000` (§ 6).
- A release with a destructive migration must say so in its PR; restore from the pre-release backup in that case.
- Never edit an applied migration file: sqlx checksums it and `serve`/`worker` refuse to start.

## 11. CI secrets / variables

| Repo | Name | Kind | Purpose |
|---|---|---|---|
| backend | none | – | `rust.yml` (fmt, clippy, unit + DB tests on a PG 17 service, docker build, mutants) needs no secrets |
| backend | `ANTHROPIC_API_KEY` | secret | **optional**: `review.yml` adversarial review, manual dispatch from the default branch only; the key never meets PR code |
| anycommerce | `APP_CLIENT_ID` | variable | optional GitHub App (Contents: read on commercerack-backend) for the e2e backend checkout |
| anycommerce | `APP_PRIVATE_KEY` | secret | that App's private key; without the App, e2e falls back to `GITHUB_TOKEN` (repos public today) |
| anycommerce | `BACKEND_REF` | variable | optional backend ref for e2e |

Deploy credentials (registry push, cluster) are not in either repo: **operator choice**.

## 12. Pre-go-live checklist

- [ ] `STRIPE_*` live keys, webhook endpoint + secret, domains registered
- [ ] `PAYPAL_*`: live app, `PAYPAL_ENV=live`, webhook on `/webhooks/paypal` ([payments.md](payments.md#paypal))
- [ ] DB login is non-superuser, member of `crk_app` + `crk_relay` with `SET` (query in §3); `CREATEROLE` removed after first migrate
- [ ] `CRK_CORS_ORIGINS` lists exactly the web/Capacitor origins in use
- [ ] `CRK_TRUSTED_PROXY_HOPS` matches the proxy chain; API port not public
- [ ] Media on S3 or a persistent volume (image default `/tmp/media` is ephemeral)
- [ ] `CRK_EVENT_BUS` set; per shop: SES domain verified, `mail-from` set, a test order's email arrived
- [ ] Backups + one restore drill
- [ ] 🚩 Rate limits are per replica; size them for the replica count
