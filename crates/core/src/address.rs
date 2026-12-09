//! Postal address shared by customers, carts and orders.

use serde::{Deserialize, Serialize};
use validator::Validate;

#[derive(
    Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, Validate, utoipa::ToSchema,
)]
pub struct Address {
    #[serde(default)]
    pub first_name: String,
    #[serde(default)]
    pub last_name: String,
    #[serde(default)]
    pub company: String,
    #[validate(length(min = 1, max = 255))]
    pub line1: String,
    #[serde(default)]
    pub line2: String,
    #[validate(length(min = 1, max = 128))]
    pub city: String,
    #[serde(default)]
    pub region: String,
    #[serde(default)]
    pub postal_code: String,
    /// ISO 3166-1 alpha-2, e.g. "US".
    #[validate(length(equal = 2))]
    pub country: String,
    #[serde(default)]
    pub phone: String,
}
