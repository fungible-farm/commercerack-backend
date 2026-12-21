//! Pure cart pricing (no I/O): subtotal, totals, gift card tender split.
//! Order: subtotal → discount → shipping (quoted on the discounted subtotal) → tax (on the
//! discounted subtotal, + shipping where taxable). Gift cards are tender: they reduce `due`, not `total`.

use commercerack_core::{Currency, Error, Money};

use crate::{CartLine, Totals};

/// Sum of line totals with overflow checks. Empty → zero.
pub fn subtotal(currency: Currency, lines: &[CartLine]) -> Result<Money, Error> {
    lines.iter().try_fold(Money::zero(currency), |acc, l| {
        acc.checked_add(l.line_total)
    })
}

/// Merchandise subtotal after the discount (the base for shipping tiers and tax).
pub fn discounted(subtotal: Money, discount: Money) -> Result<Money, Error> {
    if discount.currency != subtotal.currency {
        return Err(Error::invalid("currency mismatch"));
    }
    if discount.amount_minor < 0 || discount.amount_minor > subtotal.amount_minor {
        return Err(Error::invalid(
            "discount must be between 0 and the subtotal",
        ));
    }
    Ok(Money::new(
        subtotal.amount_minor - discount.amount_minor,
        subtotal.currency,
    ))
}

/// total = (subtotal − discount) + shipping + tax; `gift_cards` = Σ tender applied (≤ total); due = total − gift_cards.
pub fn totals(
    subtotal: Money,
    discount: Money,
    shipping: Money,
    tax: Money,
    gift_cards: Money,
) -> Result<Totals, Error> {
    let total = discounted(subtotal, discount)?
        .checked_add(shipping)?
        .checked_add(tax)?;
    if gift_cards.currency != total.currency {
        return Err(Error::invalid("currency mismatch"));
    }
    if gift_cards.amount_minor < 0 || gift_cards.amount_minor > total.amount_minor {
        return Err(Error::invalid("gift cards must be between 0 and the total"));
    }
    Ok(Totals {
        due: Money::new(total.amount_minor - gift_cards.amount_minor, total.currency),
        total,
        subtotal,
        discount,
        shipping,
        tax,
        gift_cards,
    })
}
