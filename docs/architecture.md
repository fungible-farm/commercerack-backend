# Architecture

Diagrams are Mermaid: GitHub renders them inline; [kroki](https://kroki.io) renders them as `mermaid` too.

## 1. Legacy runtime (as found, release 201408)

Single-host CentOS install under `/backend` (symlinked `/httpd`). Config: `/etc/commercerack.ini` + per-tenant `platform.yaml` (`lib/CFG.pm`).

```mermaid
flowchart LR
  client[anycommerce SPA / admin UI / marketplaces] -->|HTTPS 443, 9000| nginx
  subgraph host[/backend host/]
    nginx -->|/jsonapi/, /jquery/| jsonapi[uwsgi jsonapi.pl<br/>7 procs]
    nginx -->|/jsonapi/ws/| ws[uwsgi jsonapi-ws.pl]
    nginx -->|/webapi/| webapi[uwsgi webapi.pl]
    nginx -->|/media/| media[uwsgi media.pl<br/>Image::Magick]
    nginx -->|/ (storefront)| vstore[uwsgi vstore.pl<br/>TOXML/TLC render]
    nginx --> apptimizer[uwsgi apptimizer.pl]
    jsonapi -->|enqueue| spooler[uwsgi spooler<br/>/dev/shm/spooler]
    cron[cron + monit] --> batch[BATCHJOB / scripts]
    servers[servers/*<br/>marketplace daemons]
  end
  jsonapi & webapi & vstore & spooler & batch & servers --> mysql[(MySQL 5.x<br/>MyISAM)]
  jsonapi & vstore & media --> redis[(Redis)]
  jsonapi --> es[(Elasticsearch)]
  jsonapi --> memcached[(Memcached)]
  servers <--> mkt[Amazon / eBay / Newegg / Sears / HSN / buy.com]
  jsonapi --> pay[ZPAY gateways]
  jsonapi --> ship[ZSHIP carriers]
```

Routing source: `platform/nginx/conf/commercerack-locations.conf`; process config: `uwsgi/vassals/*.ini`.

## 2. JSON API request flow

`lib/JSONAPI.pm` (30 kLOC) holds a dispatch table of **441 commands** (`appProductGet`, `cartItemAppend`, `cartOrderCreate`, `admin*`, …). Clients POST a batch (`_cmd` per item); the frontend's dispatch queue (mutable / immutable / passive) mirrors this.

```mermaid
sequenceDiagram
  participant FE as anycommerce
  participant NX as nginx
  participant JA as jsonapi.pl (Plack)
  participant J as JSONAPI.pm
  participant DB as MySQL
  participant SP as spooler
  FE->>NX: POST /jsonapi/ {_cmds:[...]}
  NX->>JA: uwsgi_pass
  JA->>J: resolve tenant (domain) + session
  loop each _cmd
    J->>DB: DBINFO / CART2 / PRODUCT queries
  end
  J-->>SP: cartOrderCreate → async order job
  J-->>FE: batched JSON responses (by _tag/datapointer)
```

## 3. Target architecture (proposal)

⚠️ Proposal, not built. Crate choices are candidates; each port PR MUST verify the current crate API (context7 / docs.rs).

```mermaid
flowchart LR
  fe[anycommerce Vue3 + WASM] -->|/jsonapi/ compat| api
  subgraph containers
    api[api: axum + tokio<br/>JSONAPI compat router]
    worker[worker: job queue<br/>orders, feeds, emails]
    media[media: image resize<br/>image crate]
  end
  api & worker --> pg[(Postgres 17<br/>sqlx migrations)]
  api & worker --> cache[(Redis)]
  api --> search[(search engine)]
  api -->|PaymentIntents| stripe[Stripe<br/>cards, Google Pay, Apple Pay]
  stripe -->|webhooks| api
  worker <--> mkt[surviving marketplace APIs]
```

| Concern | Legacy | Target (candidate) |
|---|---|---|
| HTTP | Plack + uWSGI | `axum` |
| DB | DBI/DBD::mysql | `sqlx` (Postgres, compile-checked queries) |
| Async jobs | uWSGI spooler, BATCHJOB, cron | Postgres-backed job queue (e.g. `apalis`) |
| Payments | 15 `ZPAY::*` gateways | Stripe only (`async-stripe`) |
| Images | Image::Magick | `image` crate |
| Templates | TOXML/TLC server render | TOXML dropped; TLC kept for emails/listings (`pest`) |
| Search | Elasticsearch (old client) | `tantivy` or `meilisearch-sdk` |
| Config | `/etc/commercerack.ini`, `platform.yaml` | `figment` |

Design rules for the port:

- Each subsystem MUST land as its own crate in the root Cargo workspace (`members = ["crates/*"]`), named `commercerack-<context>` (core, db, api, catalog, cart, order, payments, shipping, tlc, media, jobs, migrate), tests first (TDD).
- The compat router MUST preserve command names and response shapes the frontend consumes; new endpoints MAY be REST.
- Card data MUST NOT touch the backend; Stripe Elements / Payment Request handles it (PCI SAQ-A).
- Tenancy (`MID`/`USERNAME` columns) SHOULD be preserved in schema v1, then enforced via Postgres RLS.

Payments, containers, CI and the Perl inventory are owned by separate work streams; see [porting-status.md](porting-status.md).
