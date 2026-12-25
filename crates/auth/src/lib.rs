//! commercerack-auth: argon2id passwords, opaque bearer tokens (sha256 at rest), staff RBAC,
//! OIDC access-token verification (Zitadel customers, Entra staff), and axum extractors that resolve the tenant (`Shop`) and principal (`Staff`, `Customer`).

pub mod audit;
pub mod entra;
pub mod extract;
pub mod oidc;
pub mod password;
pub mod revoke;
pub mod token;

pub use extract::{Customer, IdentityLinker, MaybeCustomer, OidcBearer, Shop, Staff};

use serde::{Deserialize, Serialize};

/// Staff roles, ordered: Staff < Admin < Owner.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Staff,
    Admin,
    Owner,
}

impl Role {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Staff => "staff",
            Role::Admin => "admin",
            Role::Owner => "owner",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "staff" => Some(Role::Staff),
            "admin" => Some(Role::Admin),
            "owner" => Some(Role::Owner),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Role;

    #[test]
    fn role_order() {
        assert!(Role::Staff < Role::Admin && Role::Admin < Role::Owner);
        assert_eq!(Role::parse("admin"), Some(Role::Admin));
        assert_eq!(Role::parse("root"), None);
    }
}
