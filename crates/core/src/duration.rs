//! Human durations for config: `"1800"` (seconds), `"45s"`, `"30m"`, `"2h"`. `"0"` = zero (disabled).

use std::time::Duration;

/// Parse a non-negative whole number with an optional `s`/`m`/`h` suffix.
///
/// # Errors
/// Empty, non-numeric, unknown suffix or overflow.
pub fn parse_duration(s: &str) -> Result<Duration, String> {
    let s = s.trim();
    let (num, unit) = match s.char_indices().last() {
        Some((i, c @ ('s' | 'm' | 'h'))) => (&s[..i], c),
        _ => (s, 's'),
    };
    let n: u64 = num
        .parse()
        .map_err(|_| format!("bad duration {s:?} (want e.g. 1800, 45s, 30m, 2h)"))?;
    let mult = match unit {
        'h' => 3600,
        'm' => 60,
        _ => 1,
    };
    n.checked_mul(mult)
        .map(Duration::from_secs)
        .ok_or_else(|| format!("duration {s:?} overflows"))
}

#[cfg(test)]
mod tests {
    use super::parse_duration as p;
    use std::time::Duration;

    #[test]
    fn units_and_errors() {
        let secs = |n| Ok(Duration::from_secs(n));
        assert_eq!(p("1800"), secs(1800));
        assert_eq!(p(" 45s "), secs(45));
        assert_eq!(p("30m"), secs(1800));
        assert_eq!(p("2h"), secs(7200));
        assert_eq!(p("0"), secs(0));
        for bad in ["", "m", "-1m", "1.5h", "3d", "abc", "18446744073709551615h"] {
            assert!(p(bad).is_err(), "{bad:?}");
        }
        assert_eq!(p("18446744073709551615"), secs(u64::MAX));
    }
}
