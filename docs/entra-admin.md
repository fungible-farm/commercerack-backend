# Staff (admin) SSO with Microsoft Entra ID

Staff and agents sign in to `/admin/api/v1` with **Microsoft Entra ID**. Zitadel is for customers only
([zitadel-sso.md](zitadel-sso.md)). Password staff login and API keys still work.

## Flow

```mermaid
sequenceDiagram
    participant A as Admin UI / agent
    participant E as Entra ID (tenant)
    participant B as commercerack API
    A->>E: auth code + PKCE (person) / client credentials (agent)
    E-->>A: v2 access token, aud = commercerack-admin API, roles = [Commerce.Admin]
    A->>B: POST /admin/api/v1/auth/entra {shop, access_token}
    B->>E: discovery + JWKS (cached)
    B-->>A: {token: crk_…} (CRK_ENTRA_SESSION_TTL_HOURS, default 8)
    A->>B: Authorization: Bearer crk_… (admin calls, each one audited)
```

- Verification: the shared JWKS verifier (`commercerack_auth::oidc::Verifier`). The `iss` claim pins the tenant,
  `aud` must be the API app, and `exp`/`nbf` are checked.
- Principal: the Entra `oid` maps to one `staff_users` row per shop (`staff_identities`). The row is found **only**
  by `oid`; the sign-in name (`preferred_username`/`upn`, mutable in Entra) never adopts an existing row
  (review round 4 F1). A first sign-in provisions a new passwordless row; if a staff row with that name already
  exists the sign-in is refused (`reason=link_required`) until that person links explicitly:
  `POST /admin/api/v1/auth/entra/link {access_token}` with their own password session (both proofs). After the
  link the row is Entra-only (password cleared) and its role comes from Entra. The **shop owner's** password row
  (role `owner` with a password, from bootstrap) can link too, but SSO never changes its role or password: it
  stays the break-glass login.
- **The role comes only from Entra**, and it is rewritten at every sign-in:
  1. App roles `Commerce.Owner`, `Commerce.Admin` and `Commerce.Staff` in the `roles` claim. **Use these.** Assign
     an app role to the managed security group, so membership grants access. The claim never overflows, and it
     also works for agents (app-only tokens).
  2. Otherwise `groups` claim → `CRK_ENTRA_GROUP_ROLES`. When a user is in more than 200 groups, Entra drops
     `groups` and sends `_claim_names.groups` instead (overage). That sign-in is denied with
     `reason=groups_overage`. There is deliberately no Graph fallback, because it would need an app secret and
     `GroupMember.Read.All`.
  3. No role → 403, and nothing is provisioned. If the principal is already linked to a row (other than the shop
     owner's), that row is demoted to `staff`, any password is cleared and all its sessions end at once
     (`audit` event `admin.entra.demoted`).
- Revocation: the staff role is read live on every request. So after a demotion in Entra plus one sign-in, all of
  that user's sessions drop to the new role. Someone removed from the group entirely keeps their old session
  until their next (denied) sign-in attempt or until `CRK_ENTRA_SESSION_TTL_HOURS` runs out, so keep it short.

## Config

| Env | Value |
|---|---|
| `CRK_ENTRA_ISSUER` | `https://login.microsoftonline.com/<tenant id>/v2.0` |
| `CRK_ENTRA_AUDIENCES` | client id of the `commercerack-admin` API app |
| `CRK_ENTRA_GROUP_ROLES` | optional, `<group object id>=admin,<gid>=staff` |
| `CRK_ENTRA_SESSION_TTL_HOURS` | `8` |

One Entra tenant per deployment. The role applies to every shop the request names (the PromptExecution backend
is one operator with many stores).

## Entra setup (IaC: infra `msft-corp/` Bicep, Microsoft Graph extension)

```bicep
extension microsoftGraphV1

resource api 'Microsoft.Graph/applications@v1.0' = {
  uniqueName: 'commercerack-admin'
  displayName: 'commercerack-admin'
  signInAudience: 'AzureADMyOrg'
  api: { requestedAccessTokenVersion: 2 }            // v2 tokens: iss = …/<tenant>/v2.0
  identifierUris: [ 'api://commercerack-admin' ]
  appRoles: [
    { id: guid('crk', 'owner'), value: 'Commerce.Owner', displayName: 'Commerce owner', allowedMemberTypes: [ 'User', 'Application' ], isEnabled: true, description: 'Shop owner' }
    { id: guid('crk', 'admin'), value: 'Commerce.Admin', displayName: 'Commerce admin', allowedMemberTypes: [ 'User', 'Application' ], isEnabled: true, description: 'Catalog, orders, settings' }
    { id: guid('crk', 'staff'), value: 'Commerce.Staff', displayName: 'Commerce staff', allowedMemberTypes: [ 'User', 'Application' ], isEnabled: true, description: 'Read-only' }
  ]
}

resource apiSp 'Microsoft.Graph/servicePrincipals@v1.0' = {
  appId: api.appId
  appRoleAssignmentRequired: true                     // only assigned groups/agents can get tokens
}

resource admins 'Microsoft.Graph/groups@v1.0' = {
  uniqueName: 'sg-commercerack-admins'
  displayName: 'sg-commercerack-admins'
  mailEnabled: false
  mailNickname: 'sg-commercerack-admins'
  securityEnabled: true
}

resource adminsRole 'Microsoft.Graph/appRoleAssignedTo@v1.0' = {
  resourceId: apiSp.id
  appRoleId: guid('crk', 'admin')
  principalId: admins.id
}
```

- Admin UI: a public SPA client app with delegated permission `api://commercerack-admin/.default`.
- Agents (Entra Agent ID or a service principal): give the agent's service principal an app role assignment
  (`Commerce.Staff` for read-only). It then gets a token through client credentials. The audit log records
  `app_only=true` and `azp` (the agent's client id).
- Conditional Access and sign-in risk policies apply at Entra token issuance, so the backend inherits them.

## Audit log

Two records with different jobs:

- **`audit_log` table** (`commercerack_auth::audit`): successful sign-ins and every change made through
  `/admin/api/v1`, with actor (`staff:<id>` / `api_key:<id>`), name and role at that time, action
  (`POST /orders/{id}/fulfill`) and path. Written in the change's own transaction, so an entry exists iff the
  change committed. Exceptions: `POST /api-keys` commits its entry first; a refused manual transaction keeps
  its ledger row and therefore its entry. Request code cannot update or delete entries.
  Read it with `GET /admin/api/v1/audit-log` (admin and owner; `limit` ≤ 250, `before=<id>`), or in the admin UI.
- **`audit` log events**, below: every request, reads and refusals included, for shipping to a SIEM.

### Log events

Every event is a `tracing` event with target `audit`. Run with JSON logs (`RUST_LOG=info,audit=info`) and ship
them to Log Analytics, where they can be joined with Entra sign-in logs and agent logs on `entra_oid`, `azp` and
time.

| event | fields |
|---|---|
| `admin.login` | `method` (`entra`/`password`), `outcome` (`success`/`denied`/`failure`), `reason` (`invalid_token`, `no_role`, `groups_overage`, `unknown_shop`), `shop_id`/`shop`, `staff_id`, `role`, `entra_oid`, `entra_tid`, `azp`, `app_only`, `ip` |
| `admin.request` | `method`, `path`, `shop_id`, `staff_id`, `role`, `api_key`; emitted for every authenticated admin request |

## Tests

`just sso-test`:
- `commercerack_auth::entra` unit tests: role precedence, group mapping, overage, config parsing, app-only names.
- `crates/api/tests/entra.rs` (Postgres + mock Entra issuer):
  - a managed-group app role grants access, a demotion applies live, no role → 403;
  - groups mapping, overage → 403, another API's `aud` → 401, another tenant's `iss` → 401, feature off → 404;
  - the owner row is linked and password login still works;
  - an agent app-only token gets its own principal, and a passwordless row can't be reached by password login.
