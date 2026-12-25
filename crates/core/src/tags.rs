//! Staff tags on orders and customers.

use crate::Error;

/// Trimmed, lower case, sorted, no duplicates.
///
/// # Errors
/// More than 20 tags, or one that is empty or longer than 40 characters.
pub fn normalize_tags(tags: &[String]) -> Result<Vec<String>, Error> {
    let mut out: Vec<String> = tags.iter().map(|t| t.trim().to_lowercase()).collect();
    out.sort_unstable();
    out.dedup();
    if out.len() > 20 || out.iter().any(|t| t.is_empty() || t.chars().count() > 40) {
        return Err(Error::invalid("up to 20 tags of 1 to 40 characters each"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::normalize_tags;

    fn tags(l: &[&str]) -> Vec<String> {
        l.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn tags_are_clean_and_bounded() {
        assert_eq!(
            normalize_tags(&tags(&[" Rush", "gift", "RUSH"])).expect("ok"),
            tags(&["gift", "rush"])
        );
        let n = |n: usize| (0..n).map(|i| format!("t{i}")).collect::<Vec<_>>();
        assert!(normalize_tags(&n(20)).is_ok());
        assert!(normalize_tags(&n(21)).is_err());
        assert!(normalize_tags(&["x".repeat(40)]).is_ok());
        assert!(normalize_tags(&["x".repeat(41)]).is_err());
        assert!(normalize_tags(&tags(&[" "])).is_err());
    }
}
