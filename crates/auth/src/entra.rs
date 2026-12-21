//! Staff (admin) SSO with Microsoft Entra ID. Customers use Zitadel ([`crate::oidc`]); staff never do.
//!
//! Token: an Entra **v2 access token for this API** (`aud` = the API app registration), verified by the
//! same JWKS [`crate::oidc::Verifier`] (issuer `https://login.microsoftonline.com/<tenant>/v2.0` pins the
//! tenant). Authorization is decided ONLY from Entra:
//! 1. app roles (`roles` claim): `Commerce.Owner|Admin|Staff`, assigned to an Entra security group (or
//!    to an agent's service principal). Preferred: never overflows, works for app-only (agent) tokens.
//! 2. else `groups` claim mapped by `CRK_ENTRA_GROUP_ROLES` (`<group object id>=admin,…`).
//!    With > 200 groups Entra omits `groups` and sends `_claim_names.groups` (overage) → denied with
//!    reason `groups_overage`: assign an app role to the group instead (no Graph call, no app secret).
//!
//! Every decision is emitted as a structured `audit` tracing event (JSON logs → Log Analytics), keyed by
//! Entra `oid`/`tid`/`azp` so it joins Entra sign-in and agent logs (docs/entra-admin.md).

use commercerack_core::{Error, Id, new_id};
use commercerack_db::{DbResultExt, Tx};
use serde::Deserialize;

use crate::Role;

/// Entra staff login: token verifier (issuer pins the tenant) + role policy.
pub struct Entra {
    pub verifier: crate::oidc::Verifier,
    pub policy: Policy,
}

impl Entra {
    /// From config strings; empty issuer → `None` (off).
    pub fn from_parts(
        issuer: &str,
        audiences: &str,
        group_roles: &str,
    ) -> Result<Option<Self>, Error> {
        let Some(cfg) = crate::oidc::OidcConfig::from_parts(issuer, audiences)? else {
            return Ok(None);
        };
        Ok(Some(Self {
            verifier: crate::oidc::Verifier::new(cfg)?,
            policy: Policy::parse(group_roles)?,
        }))
    }
}

/// Claims of an Entra v2 access token that matter here.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct EntraClaims {
    /// Object id of the user or service principal: stable across apps (unlike pairwise `sub`).
    pub oid: String,
    pub tid: String,
    #[serde(default)]
    pub preferred_username: Option<String>,
    #[serde(default)]
    pub upn: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub roles: Vec<String>,
    #[serde(default)]
    pub groups: Vec<String>,
    /// Present (with `groups`) when the user is in too many groups for the token.
    #[serde(default, rename = "_claim_names")]
    pub claim_names: Option<serde_json::Value>,
    /// `"app"` for app-only tokens (daemons, agents); absent/`"user"` for delegated.
    #[serde(default)]
    pub idtyp: Option<String>,
    /// Client app that obtained the token (the agent / admin UI).
    #[serde(default)]
    pub azp: Option<String>,
}

impl EntraClaims {
    #[must_use]
    pub fn is_app(&self) -> bool {
        self.idtyp.as_deref() == Some("app")
    }

    fn groups_overage(&self) -> bool {
        self.claim_names
            .as_ref()
            .and_then(|c| c.get("groups"))
            .is_some()
    }

    /// Label for the staff row: the sign-in name, else a synthetic one for app-only principals.
    #[must_use]
    pub fn login_name(&self) -> String {
        fn nonblank(n: Option<&str>) -> Option<&str> {
            n.map(str::trim).filter(|n| !n.is_empty())
        }
        nonblank(self.preferred_username.as_deref())
            .or_else(|| nonblank(self.upn.as_deref()))
            .map_or_else(|| format!("{}@entra-app.invalid", self.oid), str::to_owned)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Denied {
    NoRole,
    GroupsOverage,
}

impl Denied {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Denied::NoRole => "no_role",
            Denied::GroupsOverage => "groups_overage",
        }
    }
}

/// Entra → staff role policy.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Policy {
    /// `(group object id, role)`, from `CRK_ENTRA_GROUP_ROLES`.
    pub group_roles: Vec<(String, Role)>,
}

impl Policy {
    /// `"<gid>=admin, <gid2>=staff"`; empty → app roles only.
    pub fn parse(s: &str) -> Result<Self, Error> {
        let mut group_roles = vec![];
        for part in s.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            let (g, r) = part.split_once('=').ok_or_else(|| {
                Error::invalid(format!(
                    "CRK_ENTRA_GROUP_ROLES: `{part}` is not <group id>=<role>"
                ))
            })?;
            let role = Role::parse(r.trim()).ok_or_else(|| {
                Error::invalid(format!("CRK_ENTRA_GROUP_ROLES: unknown role `{r}`"))
            })?;
            group_roles.push((g.trim().to_ascii_lowercase(), role));
        }
        Ok(Self { group_roles })
    }

    /// Highest role granted by app roles, else by mapped groups.
    pub fn decide(&self, c: &EntraClaims) -> Result<Role, Denied> {
        let by_app_role = c
            .roles
            .iter()
            .filter_map(|r| match r.as_str() {
                "Commerce.Owner" => Some(Role::Owner),
                "Commerce.Admin" => Some(Role::Admin),
                "Commerce.Staff" => Some(Role::Staff),
                _ => None,
            })
            .max();
        if let Some(r) = by_app_role {
            return Ok(r);
        }
        let by_group = self
            .group_roles
            .iter()
            .filter(|(g, _)| c.groups.iter().any(|cg| cg.eq_ignore_ascii_case(g)))
            .map(|(_, r)| *r)
            .max();
        match by_group {
            Some(r) => Ok(r),
            None if c.groups_overage() => Err(Denied::GroupsOverage),
            None => Err(Denied::NoRole),
        }
    }
}

/// Find-or-provision this shop's staff user for the Entra principal and set its role to what Entra
/// granted (Entra is authoritative: a demotion there applies at the next sign-in; sessions are short).
/// An existing password staff row with the same sign-in name is linked: staff rows are created by the
/// shop owner, and the tenant-pinned Entra name is not self-asserted. Runs in the shop's tenant tx.
pub async fn sign_in_staff(
    tx: &mut Tx,
    shop_id: Id,
    issuer: &str,
    c: &EntraClaims,
    role: Role,
) -> Result<Id, Error> {
    let linked: Option<Id> = sqlx::query_scalar(
        "SELECT staff_user_id FROM staff_identities WHERE issuer = $1 AND subject = $2",
    )
    .bind(issuer)
    .bind(&c.oid)
    .fetch_optional(&mut **tx)
    .await
    .db()?;
    let uid = if let Some(u) = linked {
        u
    } else {
        let u: Id = sqlx::query_scalar(
            "INSERT INTO staff_users (id, shop_id, email, role) VALUES ($1, $2, $3, $4) \
             ON CONFLICT (shop_id, email) DO UPDATE SET email = staff_users.email RETURNING id",
        )
        .bind(new_id())
        .bind(shop_id)
        .bind(c.login_name())
        .bind(role.as_str())
        .fetch_one(&mut **tx)
        .await
        .db()?;
        sqlx::query(
            "INSERT INTO staff_identities (shop_id, issuer, subject, staff_user_id) VALUES ($1, $2, $3, $4) \
             ON CONFLICT DO NOTHING",
        )
        .bind(shop_id)
        .bind(issuer)
        .bind(&c.oid)
        .bind(u)
        .execute(&mut **tx)
        .await
        .db()?;
        sqlx::query_scalar(
            "SELECT staff_user_id FROM staff_identities WHERE issuer = $1 AND subject = $2",
        )
        .bind(issuer)
        .bind(&c.oid)
        .fetch_one(&mut **tx)
        .await
        .db()?
    };
    sqlx::query("UPDATE staff_users SET role = $2 WHERE id = $1 AND role <> $2")
        .bind(uid)
        .bind(role.as_str())
        .execute(&mut **tx)
        .await
        .db()?;
    Ok(uid)
}

#[cfg(test)]
mod tests {
    use super::{Denied, EntraClaims, Policy};
    use crate::Role;
    use serde_json::json;

    fn claims(v: serde_json::Value) -> EntraClaims {
        serde_json::from_value(v).expect("claims")
    }

    #[test]
    fn app_roles_win_highest() {
        let p = Policy::default();
        let c = claims(
            json!({"oid": "o", "tid": "t", "roles": ["Other", "Commerce.Staff", "Commerce.Admin"]}),
        );
        assert_eq!(p.decide(&c), Ok(Role::Admin));
        let c = claims(json!({"oid": "o", "tid": "t", "roles": ["Commerce.Owner"]}));
        assert_eq!(p.decide(&c), Ok(Role::Owner));
    }

    #[test]
    fn groups_mapping_overage_and_none() {
        let p = Policy::parse("AAA-1=admin, bbb-2=staff").expect("parse");
        let c = claims(json!({"oid": "o", "tid": "t", "groups": ["bbb-2", "aaa-1"]}));
        assert_eq!(p.decide(&c), Ok(Role::Admin), "case-insensitive, highest");
        let c = claims(json!({"oid": "o", "tid": "t", "groups": ["bbb-2"]}));
        assert_eq!(p.decide(&c), Ok(Role::Staff));
        let c = claims(json!({"oid": "o", "tid": "t", "groups": ["zzz"]}));
        assert_eq!(p.decide(&c), Err(Denied::NoRole));
        let c = claims(json!({"oid": "o", "tid": "t", "_claim_names": {"groups": "src1"}}));
        assert_eq!(p.decide(&c), Err(Denied::GroupsOverage));
        // audit `reason` values (docs/entra-admin.md; log queries depend on them)
        assert_eq!(Denied::GroupsOverage.as_str(), "groups_overage");
        assert_eq!(Denied::NoRole.as_str(), "no_role");
        // overage does not block an app role
        let c = claims(
            json!({"oid": "o", "tid": "t", "roles": ["Commerce.Staff"], "_claim_names": {"groups": "src1"}}),
        );
        assert_eq!(p.decide(&c), Ok(Role::Staff));
        let c = claims(json!({"oid": "o", "tid": "t", "_claim_names": {"other": "x"}}));
        assert_eq!(p.decide(&c), Err(Denied::NoRole));
    }

    #[test]
    fn from_parts_off_on_and_errors() {
        use super::Entra;
        assert!(matches!(Entra::from_parts("", "", ""), Ok(None)));
        let e = Entra::from_parts(
            "https://login.microsoftonline.com/t/v2.0",
            "api-app",
            "g=admin",
        )
        .expect("ok")
        .expect("on");
        assert_eq!(e.verifier.config().audiences, vec!["api-app".to_owned()]);
        assert_eq!(e.policy.group_roles, vec![("g".to_owned(), Role::Admin)]);
        assert!(Entra::from_parts("https://login.microsoftonline.com/t/v2.0", "", "").is_err());
        assert!(
            Entra::from_parts("https://login.microsoftonline.com/t/v2.0", "a", "g=root").is_err()
        );
    }

    #[test]
    fn policy_parse_errors() {
        assert_eq!(Policy::parse(" ").expect("empty"), Policy::default());
        assert!(Policy::parse("g").is_err());
        assert!(Policy::parse("g=root").is_err());
    }

    #[test]
    fn login_name_and_app_tokens() {
        let c = claims(json!({"oid": "o1", "tid": "t", "upn": "a@corp.test", "idtyp": "app"}));
        assert_eq!(c.login_name(), "a@corp.test");
        assert!(c.is_app());
        let c = claims(json!({"oid": "o1", "tid": "t", "preferred_username": " ", "upn": "u@x"}));
        assert_eq!(
            c.login_name(),
            "u@x",
            "blank preferred_username falls back to upn"
        );
        let c = claims(json!({"oid": "o1", "tid": "t"}));
        assert_eq!(c.login_name(), "o1@entra-app.invalid", "app-only principal");
        assert!(!c.is_app());
    }
}
