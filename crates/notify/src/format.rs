//! Money display for emails: `1234 USD` → `12.34 USD`, `-5 JPY` → `-5 JPY`.

use commercerack_core::Money;
use commercerack_core::money::parse_currency;

/// Format minor units with the currency's ISO 4217 exponent; unknown currencies use 2 decimals.
#[must_use]
pub fn format_money(amount_minor: i64, currency: &str) -> String {
    let exp = parse_currency(currency).map_or(2, |c| Money::new(0, c).exponent());
    let sign = if amount_minor < 0 { "-" } else { "" };
    let abs = amount_minor.unsigned_abs();
    let code = currency.to_ascii_uppercase();
    if exp == 0 {
        return format!("{sign}{abs} {code}");
    }
    let scale = 10u64.pow(u32::from(exp));
    let width = usize::from(exp);
    format!("{sign}{}.{:0width$} {code}", abs / scale, abs % scale)
}

#[cfg(test)]
mod tests {
    use super::format_money;

    #[test]
    fn exponents() {
        assert_eq!(format_money(6600, "USD"), "66.00 USD");
        assert_eq!(format_money(5, "usd"), "0.05 USD");
        assert_eq!(format_money(-1205, "EUR"), "-12.05 EUR");
        assert_eq!(format_money(500, "JPY"), "500 JPY");
        assert_eq!(format_money(1234, "KWD"), "1.234 KWD");
        assert_eq!(format_money(0, "GBP"), "0.00 GBP");
        assert_eq!(format_money(i64::MIN, "USD"), "-92233720368547758.08 USD");
        assert_eq!(format_money(150, "XXQ"), "1.50 XXQ");
    }
}
