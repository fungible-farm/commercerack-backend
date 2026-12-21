//! Process config via figment: defaults ← `CRK_*` env. `CRK_DATABASE_URL` → `database_url`.

use std::net::SocketAddr;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    pub database_url: String,
    pub bind: SocketAddr,
    /// Customer/staff session lifetime in hours.
    pub session_ttl_hours: i64,
    /// Comma-separated CORS origins for the storefront; empty → none.
    pub cors_origins: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            database_url: "postgres://postgres@localhost/commercerack".into(),
            bind: SocketAddr::from(([0, 0, 0, 0], 8080)),
            session_ttl_hours: 24 * 30,
            cors_origins: String::new(),
        }
    }
}

impl Config {
    pub fn load() -> Result<Self, Box<figment::Error>> {
        use figment::providers::{Env, Serialized};
        figment::Figment::from(Serialized::defaults(Self::default()))
            .merge(Env::prefixed("CRK_"))
            .extract()
            .map_err(Box::new)
    }
}
