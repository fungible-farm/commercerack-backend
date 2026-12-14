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

/// Trim + uppercase an ISO 3166-1 alpha-2 code and check it exists. `normalize_country(" gb")` → `Ok("GB")`.
pub fn normalize_country(code: &str) -> Result<String, crate::Error> {
    let c = code.trim().to_ascii_uppercase();
    if c.len() == 2 && c.parse::<iso_country::Country>().is_ok() {
        Ok(c)
    } else {
        Err(crate::Error::invalid(format!("unknown country {code}")))
    }
}

/// Region/province codes compare trimmed + case-insensitively (`"on"` == `"ON"`).
#[must_use]
pub fn normalize_region(region: &str) -> String {
    region.trim().to_ascii_uppercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn countries() {
        assert_eq!(normalize_country(" gb").expect("gb"), "GB");
        assert_eq!(normalize_country("US").expect("us"), "US");
        for bad in ["", "ZZ", "USA", "1A"] {
            assert!(normalize_country(bad).is_err(), "{bad}");
        }
        assert_eq!(normalize_region(" on "), "ON");
    }
}
