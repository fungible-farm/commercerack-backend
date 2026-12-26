# Customer SSO with Zitadel (OIDC)

Customers only. Staff/admin sign in with Microsoft Entra ID: [entra-admin.md](entra-admin.md).

One login across every App4.Dog property: `app4.dog`, `shop.app4.dog`, `sh0p.app4.dog` and the Godot game.
Zitadel (`PromptExecution/infrastructure/terraform/app4dog-zitadel`) **authenticates**; this backend maps the
Zitadel user to a customer per shop and issues its normal `crk_` session. Consistent with the Apple plan
(docs/apple-advanced-commerce.md, Q25): Zitadel = authN, our services = authZ.

## Before this change

- Customers: email + password (argon2id) per shop, `POST /storefront/api/v1/auth/login` → opaque `crk_` bearer
  (sha256 at rest, `sessions` table, `CRK_SESSION_TTL_HOURS`). Guests: no account, the cart id is the capability.
- Staff: email + password per shop or admin API keys; RBAC staff < admin < owner.
- No OIDC, JWT, JWKS or cookies anywhere. So: Zitadel was **not** supported.

## Flow

```mermaid
sequenceDiagram
    participant C as Client (web / Godot)
    participant Z as Zitadel (auth.app4.dog)
    participant B as commercerack API
    C->>Z: auth code + PKCE (web) / device grant (Godot)
    Note over Z: Zitadel session cookie on ITS domain = SSO for every app
    Z-->>C: access_token (JWT)
    C->>B: POST /storefront/api/v1/auth/oidc {access_token}<br/>X-Shop-Domain: shop.app4.dog
    B->>Z: discovery + JWKS (cached), userinfo if no email claim
    B-->>C: {token: crk_…, customer}
    C->>B: Authorization: Bearer crk_… (all storefront calls)
```

- **No shared cookie domain is needed.** SSO lives in Zitadel's own session cookie; each property (and the game)
  runs its own OIDC client against it and gets a silent login (`prompt=none`) once the user signed in anywhere.
  The API stays bearer-only, so there is no `.app4.dog` cookie, no CSRF surface, and CORS stays as configured.
- Verification (`commercerack_auth::oidc`, crate `jsonwebtoken` 12, RustCrypto backend): signature against the
  IdP JWKS (asymmetric algs only, unknown `kid` → one refetch, throttled 30 s; the cached set expires after 1 h
  and is replaced, so a key the IdP removed stops verifying without a restart, and an IdP outage past that age
  fails closed), `iss`, `aud`, `exp`, `nbf`.
  Discovery is lazy: the API starts even when Zitadel is down (then `/auth/oidc` → 500).
- Profile: email / `email_verified` / names from the token, else from userinfo (whose `sub` must match).

## Zitadel token as the storefront bearer (no exchange)

Every storefront and payments endpoint also accepts the Zitadel access token itself:
`Authorization: Bearer <zitadel JWT>`. A bearer starting with `crk_` is a session; anything else is verified as
an IdP token (when `CRK_OIDC_ISSUER` is set). The first request in a shop links the customer exactly like
`/auth/oidc` (same rules below, incl. 422 for an unverified email); later requests cost a signature check
(cached JWKS) and one indexed lookup, and never call Zitadel. A token that cannot be linked (e.g. unverified
email) asks userinfo at most once per user per 60 s (answers cached per subject, a 401 per token), so it cannot
turn storefront traffic into IdP calls (review round 4 F5). Clients that already hold a fresh Zitadel token
(Godot, app4.dog) can skip the exchange; `/auth/oidc` stays for clients that prefer a long-lived `crk_`
session. Revocation (below) applies to both.

## Revocation webhook (Zitadel Actions v2)

`POST /webhooks/zitadel` is an Actions v2 **event** target. On a revoking user event the user's shop access ends
immediately, in every shop:

- every `crk_` session minted from that Zitadel login is deleted (`sessions.idp_issuer/idp_subject`; password
  sessions of a linked account stay);
- `oidc_revocations` records the time: Zitadel tokens with `iat` ≤ that time (or no `iat`) are refused as
  bearer and by `/auth/oidc` until they expire. After reactivation a fresh login has a later `iat` and works.
  The time is the delivery's **signed** `t=` (capped at now), and it only moves forward: an older event that
  arrives late never shortens a revocation.

Replay: each accepted revoking delivery is remembered in `oidc_webhook_events` by sha256 of the signed message
`"<t>.<raw body>"` (so a reshaped header does not make it new). Sending the same delivery again is
acknowledged (204), logged as `outcome = "replay"`, and changes nothing, so a captured webhook cannot end a
reactivated user's new sessions. Records older than the window (+60 s) are pruned by the webhook itself: the
signature check refuses those deliveries anyway.

| Env | Default |
|---|---|
| `CRK_OIDC_WEBHOOK_SIGNING_KEY` | (off → 404) the target's `signingKey` |
| `CRK_OIDC_WEBHOOK_TOLERANCE_SECS` | `300` window on the signed `t=`, seconds; must be > 0 (startup refuses `0`) |
| `CRK_OIDC_REVOKE_EVENTS` | `user.deactivated,user.locked,user.removed,user.token.removed,user.refresh.token.removed,user.human.signed.out` |

Signature: `ZITADEL-Signature: t=<unix>,v1=<hex HMAC-SHA256(key, "<t>.<raw body>")>` (any `v1` may match while
keys rotate). Other event types are acknowledged (204) and ignored. Setup (Zitadel API / terraform):

```sh
# 1. target (async: Zitadel does not wait), keep the returned signingKey → CRK_OIDC_WEBHOOK_SIGNING_KEY
POST /v2/actions/targets {"name":"crk-revoke","restAsync":{},"endpoint":"https://api.app4.dog/webhooks/zitadel","timeout":"10s"}
# 2. one execution per event type
PUT /v2/actions/executions {"condition":{"event":{"event":"user.locked"}},"targets":["<target id>"]}
```

⚠️ Async targets are not retried: if the API is down during the event, sessions live to their TTL; keep
`CRK_SESSION_TTL_HOURS` modest.

## Account model (per shop)

`customer_identities (shop_id, issuer, subject) → customer_id`, tenant RLS like every shop table.

| Case | Result |
|---|---|
| Login already linked in this shop | that customer |
| Not linked, IdP says email **verified** | the shop's guest record for that email becomes the account (its guest orders follow), else a new customer |
| Not linked, email unverified or missing | 422, nothing created |
| Request also carries a valid customer `crk_` bearer | links the SSO login to **that** (password) account; already linked elsewhere → 409 |
| Password account with the same email | **never** auto-linked: its email was never verified, so whoever registered it could otherwise read the SSO user's orders. The owner links it explicitly (row above) |

The same Zitadel user is a **separate customer in each shop** (shops are tenants). Cross-shop views (e.g. one
order history over shop + sh0p) belong in reporting, keyed by `(issuer, subject)`.

Guests are unchanged: carts stay reachable by cart id; checkout without login still works.

⚠️ Once a guest record is linked, later **anonymous** checkouts with that email also land on it (they did
before, on the guest record). The verified owner sees them; nobody else can.

## Config

| Env | Example |
|---|---|
| `CRK_OIDC_ISSUER` | `https://auth.app4.dog` (exactly the discovery `issuer`; trailing slash matters) |
| `CRK_OIDC_AUDIENCES` | `<zitadel project id>` (comma-separated; any match passes) |

## Per-shop issuers

One deployment hosts stores of different endeavours; each shop may use its own IdP (another Zitadel instance or
org), while `CRK_OIDC_ISSUER` stays the default for shops without one.

- Operator allowlist `CRK_OIDC_ISSUERS` (comma-separated, IaC/env). Issuers are fetched server-side
  (discovery, JWKS, userinfo), so a shop owner may only **pick** an allowed issuer, never type any URL (🚩 SSRF).
- Owner API: `PUT /admin/api/v1/identity-provider {issuer, audiences}`, `GET` (admin), `DELETE` (back to default).
- Exchange, direct bearer and revocation all use the shop's issuer; a token from another shop's IdP is 401.
  Identities are per issuer: after switching, SSO customers sign in through the new IdP (new link, same rules).
- Revocation per issuer: `CRK_OIDC_WEBHOOK_KEYS=<issuer>|<signing key>,…`; the key that verifies the
  signature names the issuer (one Zitadel target per issuer).

## Zitadel setup (terraform, provider `zitadel/zitadel`)

One project "app4dog-commerce", one app per client type. **Access token type must be JWT**: an opaque token can
not be audience-checked locally, and userinfo alone accepts tokens minted for *any* client of the instance.

```hcl
resource "zitadel_application_oidc" "shop_web" {      # app4.dog, shop.app4.dog, sh0p.app4.dog
  org_id                    = zitadel_org.app4dog.id
  project_id                = zitadel_project.commerce.id
  name                      = "shop-web"
  app_type                  = "OIDC_APP_TYPE_USER_AGENT"
  auth_method_type          = "OIDC_AUTH_METHOD_TYPE_NONE"        # PKCE, public client
  response_types            = ["OIDC_RESPONSE_TYPE_CODE"]
  grant_types               = ["OIDC_GRANT_TYPE_AUTHORIZATION_CODE", "OIDC_GRANT_TYPE_REFRESH_TOKEN"]
  redirect_uris             = ["https://shop.app4.dog/auth/callback", "https://sh0p.app4.dog/auth/callback", "https://app4.dog/auth/callback"]
  post_logout_redirect_uris = ["https://shop.app4.dog/", "https://sh0p.app4.dog/", "https://app4.dog/"]
  access_token_type         = "OIDC_TOKEN_TYPE_JWT"
  access_token_role_assertion = false
}

resource "zitadel_application_oidc" "godot" {          # in-game client
  org_id           = zitadel_org.app4dog.id
  project_id       = zitadel_project.commerce.id
  name             = "godot"
  app_type         = "OIDC_APP_TYPE_NATIVE"
  auth_method_type = "OIDC_AUTH_METHOD_TYPE_NONE"
  response_types   = ["OIDC_RESPONSE_TYPE_CODE"]
  grant_types      = ["OIDC_GRANT_TYPE_DEVICE_CODE", "OIDC_GRANT_TYPE_AUTHORIZATION_CODE", "OIDC_GRANT_TYPE_REFRESH_TOKEN"]
  redirect_uris    = ["http://127.0.0.1/callback"]                 # loopback PKCE (desktop); RFC 8252 any port
  access_token_type = "OIDC_TOKEN_TYPE_JWT"
}
```

Clients request scopes `openid email profile urn:zitadel:iam:org:project:id:<project id>:aud` so the project id
is in `aud` (= `CRK_OIDC_AUDIENCES`).

## Clients

- **Web** (anycommerce, app4.dog): any certified OIDC SPA library (e.g. `oidc-client-ts`), PKCE, then
  `POST /storefront/api/v1/auth/oidc`. Keep the `crk_` token as today. Refresh: re-exchange a fresh access
  token when the `crk_` session expires (`CRK_SESSION_TTL_HOURS`).
- **Godot**: device grant (TV/console UX, no browser in the game), implemented in
  `examples/godot-shop/zitadel_auth.gd` (autoload `ShopAuth`, RFC 8628 + refresh): discovery (issuer must
  match), `device_authorization` → `user_code` signal (show code + QR of `verification_uri_complete`) → poll
  `token` (`authorization_pending` / `slow_down` +5 s) → JWT kept in memory. `Shop.call_api` sends it as the
  bearer directly (no exchange) and refreshes it 60 s before `exp`; `invalid_grant` on refresh (revoked in
  Zitadel) signs the player out. Zitadel app: *Native*, grant types Device Code + Refresh Token, access token
  type **JWT**, scope adds `offline_access`. Test: `GODOT=… just godot-sso-test` (stub IdP,
  `examples/godot-shop/tests/`). Run: `godot --path examples/godot-shop -- --issuer=https://auth.app4.dog
  --client-id=… --project-id=… --shop=shop.app4.dog --api=https://shop.app4.dog`.

  On iOS/Android use the system browser session (ASWebAuthenticationSession / Custom Tabs) for PKCE: it shares
  the Zitadel cookie with Safari/Chrome, so a user signed in on app4.dog is signed in to the game too.
- **Logout**: `POST /auth/logout` revokes the `crk_` session; global logout = Zitadel `end_session_endpoint`.
  A Zitadel-side block/revocation stops new exchanges; existing `crk_` sessions run to their TTL (set it short
  for SSO-heavy shops) unless the Zitadel revocation webhook is configured (`POST /webhooks/zitadel`).

## Tests

`just sso-test`: `crates/auth/tests/oidc.rs` (mock IdP: claims vs userinfo, sub mismatch, revoked, wrong
aud/iss, expired, nbf, forged signature, unknown kid, HS256, key rotation, discovery issuer mismatch, IdP down)
and `crates/api/tests/sso.rs` (Postgres: per-shop customers, guest adoption, no password auto-link, explicit
linking + 409, unverified 422, disabled 404). Keys in `crates/auth/tests/fixtures/test-only-*.pem` are throwaway.

## Not yet

Staff SSO for Zitadel is out of scope (staff use Entra, entra-admin.md).
