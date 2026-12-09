//! Stripe → legacy ZPAY 3-digit payment status (`ORDERS.ORDER_PAYMENT_STATUS`, char(3)).
//! Codes and meanings are defined in `lib/ZPAY.pm` `%ZPAY::PAYMENT_STATUS`; the first digit is the
//! category (0 paid, 1 pending, 2 denied, 3 returned, 4 review, 6 void, 9 error).
//! 🤓 stored ORDERS rows + Perl reports key off these codes: never invent new ones, reuse ZPAY.pm's.

use stripe_shared::{PaymentIntentCaptureMethod, PaymentIntentStatus};

/// A legacy ZPAY payment status code, e.g. `Zps("001")`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct Zps(pub &'static str);

impl Zps {
    pub const PAID_INSTANT: Zps = Zps("001"); // Paid - Processed using Instant Capture
    pub const PAID_DELAYED: Zps = Zps("002"); // Paid - Processed using Delayed Capture
    pub const WAITING_PAYMENT: Zps = Zps("101"); // Waiting for Payment
    pub const PENDING_CLEARANCE: Zps = Zps("120"); // processed, waiting for funds to clear
    pub const WAITING_AUTO: Zps = Zps("150"); // waiting to be automatically cleared (3DS / confirm)
    pub const PENDING_CAPTURE: Zps = Zps("199"); // authorized only, must be captured
    pub const DECLINED: Zps = Zps("200");
    pub const UNKNOWN: Zps = Zps("257"); // gateway returned results we do not recognize
    pub const RETURNED_BY_CUSTOMER: Zps = Zps("301"); // dispute lost
    pub const REFUNDED: Zps = Zps("303"); // gateway acknowledged partial or full refund
    pub const REVIEW: Zps = Zps("400"); // dispute opened
    pub const VOID_GATEWAY: Zps = Zps("603"); // gateway says transaction cancelled

    #[must_use]
    pub fn code(self) -> &'static str {
        self.0
    }
}

/// Map a Stripe decline code (`last_payment_error.decline_code`) to a 2xx ZPAY code.
#[must_use]
pub fn from_decline(decline_code: Option<&str>) -> Zps {
    match decline_code.unwrap_or_default() {
        "expired_card" => Zps("203"),
        "insufficient_funds" => Zps("204"),
        "fraudulent" | "stolen_card" | "lost_card" | "merchant_blacklist" => Zps("206"),
        "incorrect_cvc" | "invalid_cvc" => Zps("207"),
        "incorrect_number" | "invalid_number" => Zps("208"),
        "processing_error" | "issuer_not_available" => Zps("250"),
        "duplicate_transaction" => Zps("261"),
        _ => Zps::DECLINED,
    }
}

/// Map a PaymentIntent state to a ZPAY code.
#[must_use]
pub fn from_intent(
    status: &PaymentIntentStatus,
    capture: &PaymentIntentCaptureMethod,
    decline_code: Option<&str>,
    has_error: bool,
) -> Zps {
    use PaymentIntentStatus as S;
    match status {
        S::Succeeded if matches!(capture, PaymentIntentCaptureMethod::Manual) => Zps::PAID_DELAYED,
        S::Succeeded => Zps::PAID_INSTANT,
        S::RequiresCapture => Zps::PENDING_CAPTURE,
        S::Processing => Zps::PENDING_CLEARANCE,
        S::RequiresAction | S::RequiresConfirmation => Zps::WAITING_AUTO,
        S::RequiresPaymentMethod if has_error => from_decline(decline_code),
        S::RequiresPaymentMethod => Zps::WAITING_PAYMENT,
        S::Canceled => Zps::VOID_GATEWAY,
        _ => Zps::UNKNOWN, // S::Unknown + future #[non_exhaustive] variants
    }
}

/// Precedence rank used to drop stale/out-of-order webhook events.
fn rank(code: &str) -> u8 {
    match code.as_bytes().first() {
        Some(b'0') => 1,
        Some(b'4') => 2,
        Some(b'3' | b'6') => 3,
        _ => 0, // empty, 1xx pending, 2xx denied, 9xx error: still open
    }
}

/// `true` if moving an order from `current` (may be empty) to `new` is a forward transition.
/// Stripe does not guarantee event order; e.g. a late `processing` must not overwrite `succeeded`.
#[must_use]
pub fn should_apply(current: &str, new: Zps) -> bool {
    let cur = rank(current);
    cur == 0 || rank(new.0) > cur
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    #[derive(serde::Deserialize)]
    struct Case {
        status: String,
        capture: String,
        decline: Option<String>,
        has_error: bool,
        want: String,
    }

    #[test]
    fn intent_mapping_matches_fixture() {
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("../tests/fixtures/intent_status.json"))
                .expect("fixture");
        assert!(cases.len() > 5);
        for c in cases {
            let s = PaymentIntentStatus::from_str(&c.status).expect("status");
            let m = PaymentIntentCaptureMethod::from_str(&c.capture).expect("capture");
            let got = from_intent(&s, &m, c.decline.as_deref(), c.has_error);
            assert_eq!(
                got.code(),
                c.want,
                "{} / {} / {:?}",
                c.status,
                c.capture,
                c.decline
            );
        }
    }

    #[derive(serde::Deserialize)]
    struct Transition {
        current: String,
        new: String,
        apply: bool,
    }

    #[test]
    fn transitions_match_fixture() {
        let cases: Vec<Transition> =
            serde_json::from_str(include_str!("../tests/fixtures/transitions.json"))
                .expect("fixture");
        for t in cases {
            let new = Zps(Box::leak(t.new.clone().into_boxed_str())); // test-only leak
            assert_eq!(
                should_apply(&t.current, new),
                t.apply,
                "{} -> {}",
                t.current,
                t.new
            );
        }
    }
}
