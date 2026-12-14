//! The one email normalisation: what login matches on and what per-account rate limits key on.

/// Trimmed and case-folded. Logins compare this against the stored `citext` email; the login rate
/// limiter keys accounts by it (review round 2 F3), so `" Ada@X.test"` and `"ada@x.test"` are one account.
#[must_use]
pub fn normalize_email(email: &str) -> String {
    email.trim().to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::normalize_email;

    #[test]
    fn trims_and_case_folds() {
        assert_eq!(normalize_email(" \tAda@X.Test \n"), "ada@x.test");
        assert_eq!(normalize_email("ÄDA@x.test"), "äda@x.test");
        assert_eq!(normalize_email("ada@x.test"), "ada@x.test");
    }
}
