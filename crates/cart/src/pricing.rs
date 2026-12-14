//! Pure cart pricing (no I/O): subtotal and totals.

use commercerack_core::{Currency, Error, Money};

use crate::{CartLine, Totals};

/// Sum of line totals with overflow checks. Empty → zero.
pub fn subtotal(currency: Currency, lines: &[CartLine]) -> Result<Money, Error> {
    lines.iter().try_fold(Money::zero(currency), |acc, l| {
        acc.checked_add(l.line_total)
    })
}

/// total = subtotal + shipping + tax (discount not yet implemented → 0).
pub fn totals(subtotal: Money, shipping: Money, tax: Money) -> Result<Totals, Error> {
    Ok(Totals {
        total: subtotal.checked_add(shipping)?.checked_add(tax)?,
        subtotal,
        discount: Money::zero(subtotal.currency),
        shipping,
        tax,
    })
}
