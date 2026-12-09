//! Payment domain enums (Postgres enums in `migrations/`) and Stripe event → domain mapping.

use serde::{Deserialize, Serialize};
use stripe_shared::{
    DisputeStatus, PaymentIntent, PaymentIntentCaptureMethod, PaymentIntentStatus,
};
use utoipa::ToSchema;

/// Mirrors the Stripe PaymentIntent lifecycle. `succeeded` and `canceled` are terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "payment_intent_status", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum IntentStatus {
    RequiresPaymentMethod,
    RequiresAction,
    Processing,
    RequiresCapture,
    Succeeded,
    Canceled,
}

impl IntentStatus {
    #[must_use]
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Succeeded | Self::Canceled)
    }

    /// Stripe does not guarantee webhook order: never leave a terminal state
    /// (a late `processing` must not overwrite `succeeded`). Other moves are legal,
    /// e.g. `processing` → `requires_payment_method` when an async debit fails.
    #[must_use]
    pub fn can_transition(self, to: Self) -> bool {
        self != to && !self.is_terminal()
    }

    /// `None` for statuses Stripe may add later; such events are ignored.
    #[must_use]
    pub fn from_stripe(s: &PaymentIntentStatus) -> Option<Self> {
        use PaymentIntentStatus as S;
        Some(match s {
            S::RequiresPaymentMethod => Self::RequiresPaymentMethod,
            S::RequiresAction | S::RequiresConfirmation => Self::RequiresAction,
            S::Processing => Self::Processing,
            S::RequiresCapture => Self::RequiresCapture,
            S::Succeeded => Self::Succeeded,
            S::Canceled => Self::Canceled,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "payment_transaction_kind", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum TxnKind {
    Authorization,
    Sale,
    Capture,
    Void,
    Refund,
    Dispute,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "payment_transaction_status", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum TxnStatus {
    Pending,
    Success,
    Failure,
}

/// One ledger row derived from a Stripe object. Upserted on `(stripe_object_id, kind)`, so
/// cumulative objects (charge refunds, disputes) overwrite their previous amount/status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Txn {
    pub kind: TxnKind,
    pub status: TxnStatus,
    pub amount_minor: i64,
    /// ISO 4217, uppercase.
    pub currency: String,
    pub stripe_object_id: String,
    pub failure_code: Option<String>,
}

/// What one webhook event means for one PaymentIntent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Transition {
    pub stripe_intent_id: String,
    /// New intent status when the event carries the intent itself.
    pub status: Option<IntentStatus>,
    pub txn: Option<Txn>,
}

fn upper(c: &impl ToString) -> String {
    c.to_string().to_ascii_uppercase()
}

/// Map a PaymentIntent snapshot (from a `payment_intent.*` event).
#[must_use]
pub fn from_intent(pi: &PaymentIntent) -> Option<Transition> {
    let status = IntentStatus::from_stripe(&pi.status)?;
    let manual = matches!(pi.capture_method, PaymentIntentCaptureMethod::Manual);
    let obj = pi.id.to_string();
    let txn = |kind, status, amount_minor, stripe_object_id, failure_code| Txn {
        kind,
        status,
        amount_minor,
        currency: upper(&pi.currency),
        stripe_object_id,
        failure_code,
    };
    let t = match status {
        IntentStatus::Succeeded => {
            let kind = if manual {
                TxnKind::Capture
            } else {
                TxnKind::Sale
            };
            Some(txn(
                kind,
                TxnStatus::Success,
                pi.amount_received,
                obj.clone(),
                None,
            ))
        }
        IntentStatus::RequiresCapture => Some(txn(
            TxnKind::Authorization,
            TxnStatus::Success,
            pi.amount_capturable,
            obj.clone(),
            None,
        )),
        IntentStatus::Canceled => Some(txn(
            TxnKind::Void,
            TxnStatus::Success,
            pi.amount,
            obj.clone(),
            None,
        )),
        IntentStatus::RequiresPaymentMethod => pi.last_payment_error.as_deref().map(|e| {
            let kind = if manual {
                TxnKind::Authorization
            } else {
                TxnKind::Sale
            };
            // one failure row per attempted payment method
            let attempt = e
                .payment_method
                .as_ref()
                .map_or("unknown", |pm| pm.id.as_str());
            let code = e
                .decline_code
                .clone()
                .or_else(|| e.code.as_ref().map(|c| c.as_str().to_owned()));
            txn(
                kind,
                TxnStatus::Failure,
                pi.amount,
                format!("{obj}:{attempt}"),
                code,
            )
        }),
        IntentStatus::RequiresAction | IntentStatus::Processing => None,
    };
    Some(Transition {
        stripe_intent_id: obj,
        status: Some(status),
        txn: t,
    })
}

/// Map a webhook event object; `None` = not relevant to payment state.
#[must_use]
pub fn from_event(obj: &stripe_webhook::EventObject) -> Option<Transition> {
    use stripe_webhook::EventObject as E;
    match obj {
        E::PaymentIntentSucceeded(p)
        | E::PaymentIntentPaymentFailed(p)
        | E::PaymentIntentProcessing(p)
        | E::PaymentIntentCanceled(p)
        | E::PaymentIntentRequiresAction(p)
        | E::PaymentIntentAmountCapturableUpdated(p) => from_intent(p),
        E::ChargeRefunded(c) => Some(Transition {
            stripe_intent_id: c.payment_intent.as_ref()?.id().to_string(),
            status: None,
            txn: Some(Txn {
                kind: TxnKind::Refund,
                status: TxnStatus::Success,
                amount_minor: c.amount_refunded, // cumulative per charge
                currency: upper(&c.currency),
                stripe_object_id: c.id.to_string(),
                failure_code: None,
            }),
        }),
        E::ChargeDisputeCreated(d) | E::ChargeDisputeUpdated(d) | E::ChargeDisputeClosed(d) => {
            Some(Transition {
                stripe_intent_id: d.payment_intent.as_ref()?.id().to_string(),
                status: None,
                txn: Some(Txn {
                    kind: TxnKind::Dispute,
                    status: match d.status {
                        DisputeStatus::Lost => TxnStatus::Failure, // funds gone
                        DisputeStatus::Won
                        | DisputeStatus::WarningClosed
                        | DisputeStatus::Prevented => TxnStatus::Success,
                        _ => TxnStatus::Pending,
                    },
                    amount_minor: d.amount,
                    currency: upper(&d.currency),
                    stripe_object_id: d.id.to_string(),
                    failure_code: None,
                }),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    #[derive(Deserialize)]
    struct Case {
        from: IntentStatus,
        to: IntentStatus,
        ok: bool,
    }

    #[test]
    fn transitions_match_fixture() {
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("../tests/fixtures/transitions.json"))
                .expect("fixture");
        assert!(cases.len() > 5);
        for c in cases {
            assert_eq!(
                c.from.can_transition(c.to),
                c.ok,
                "{:?} -> {:?}",
                c.from,
                c.to
            );
        }
    }

    #[test]
    fn every_known_stripe_status_maps() {
        for s in [
            "requires_payment_method",
            "requires_confirmation",
            "requires_action",
            "processing",
            "requires_capture",
            "canceled",
            "succeeded",
        ] {
            let st = PaymentIntentStatus::from_str(s).expect("parse");
            assert!(IntentStatus::from_stripe(&st).is_some(), "{s}");
        }
        let unknown = PaymentIntentStatus::from_str("brand_new_status").expect("parse");
        assert_eq!(IntentStatus::from_stripe(&unknown), None);
    }
}
