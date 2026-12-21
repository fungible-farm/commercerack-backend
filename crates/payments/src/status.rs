//! Payment domain enums (Postgres enums in `migrations/`) and Stripe event → domain mapping.

use commercerack_order::PaymentEvent;
use serde::{Deserialize, Serialize};
use stripe_shared::{
    DisputeStatus, PaymentIntent, PaymentIntentCaptureMethod, PaymentIntentStatus,
};
use utoipa::ToSchema;

use crate::amount::from_stripe as to_minor;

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

impl TxnKind {
    /// Stripe reports these as running totals on one object (charge refunds, dispute).
    #[must_use]
    pub fn is_cumulative(self) -> bool {
        matches!(self, Self::Refund | Self::Dispute)
    }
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
    /// Tenant from `metadata.shop_id` (set at intent creation; Stripe copies it to the Charge).
    /// `None` for disputes: resolve by retrieving the PaymentIntent.
    pub shop_id: Option<uuid::Uuid>,
    /// New intent status when the event carries the intent itself.
    pub status: Option<IntentStatus>,
    pub txn: Option<Txn>,
}

/// The order-level event a ledger row implies. `prev_amount_minor` is the row's amount before this
/// upsert (0 if new): Stripe refunds are cumulative per charge, orders take increments.
#[must_use]
pub fn order_event(x: &Txn, prev_amount_minor: i64) -> Option<PaymentEvent> {
    use TxnKind as K;
    use TxnStatus as S;
    match (x.kind, x.status) {
        (K::Authorization, S::Success) => Some(PaymentEvent::Authorized {
            amount_minor: x.amount_minor,
        }),
        (K::Sale | K::Capture, S::Success) => Some(PaymentEvent::Captured {
            amount_minor: x.amount_minor,
        }),
        (K::Sale | K::Capture | K::Authorization, S::Failure) => Some(PaymentEvent::Failed),
        (K::Void, S::Success) => Some(PaymentEvent::Voided),
        // a lost dispute pulls the funds back: same effect on the order as a refund
        (K::Refund, S::Success) | (K::Dispute, S::Failure) => {
            let delta = x.amount_minor - prev_amount_minor;
            (delta > 0).then_some(PaymentEvent::Refunded {
                amount_minor: delta,
            })
        }
        _ => None,
    }
}

fn shop(meta: &std::collections::HashMap<String, String>) -> Option<uuid::Uuid> {
    meta.get("shop_id").and_then(|s| s.parse().ok())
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
    let cur = upper(&pi.currency);
    let txn = |kind, status, stripe_amount, stripe_object_id, failure_code| Txn {
        kind,
        status,
        amount_minor: to_minor(&cur, stripe_amount),
        currency: cur.clone(),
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
        shop_id: shop(&pi.metadata),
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
            shop_id: shop(&c.metadata),
            status: None,
            txn: Some(Txn {
                kind: TxnKind::Refund,
                status: TxnStatus::Success,
                amount_minor: to_minor(&upper(&c.currency), c.amount_refunded), // cumulative per charge
                currency: upper(&c.currency),
                stripe_object_id: c.id.to_string(),
                failure_code: None,
            }),
        }),
        E::ChargeDisputeCreated(d) | E::ChargeDisputeUpdated(d) | E::ChargeDisputeClosed(d) => {
            Some(Transition {
                stripe_intent_id: d.payment_intent.as_ref()?.id().to_string(),
                shop_id: None, // disputes carry no PI metadata: resolved by retrieving the intent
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
                    amount_minor: to_minor(&upper(&d.currency), d.amount),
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
    fn cumulative_refund_becomes_increment() {
        let x = Txn {
            kind: TxnKind::Refund,
            status: TxnStatus::Success,
            amount_minor: 1999,
            currency: "USD".into(),
            stripe_object_id: "ch_1".into(),
            failure_code: None,
        };
        assert_eq!(
            order_event(&x, 500),
            Some(PaymentEvent::Refunded { amount_minor: 1499 })
        );
        assert_eq!(order_event(&x, 1999), None, "replayed cumulative total");
        let pending = Txn {
            kind: TxnKind::Dispute,
            status: TxnStatus::Pending,
            ..x
        };
        assert_eq!(order_event(&pending, 0), None);
    }

    #[test]
    fn only_refunds_and_disputes_are_cumulative() {
        use TxnKind as K;
        for k in [K::Authorization, K::Sale, K::Capture, K::Void] {
            assert!(!k.is_cumulative(), "{k:?}");
        }
        assert!(K::Refund.is_cumulative() && K::Dispute.is_cumulative());
    }

    #[test]
    fn ledger_rows_map_to_order_events() {
        use PaymentEvent as P;
        use TxnKind as K;
        use TxnStatus as S;
        let row = |kind, status| Txn {
            kind,
            status,
            amount_minor: 700,
            currency: "USD".into(),
            stripe_object_id: "x".into(),
            failure_code: None,
        };
        let auth = Some(P::Authorized { amount_minor: 700 });
        let cap = Some(P::Captured { amount_minor: 700 });
        for (kind, status, want) in [
            (K::Authorization, S::Success, auth),
            (K::Sale, S::Success, cap),
            (K::Capture, S::Success, cap),
            (K::Sale, S::Failure, Some(P::Failed)),
            (K::Capture, S::Failure, Some(P::Failed)),
            (K::Authorization, S::Failure, Some(P::Failed)),
            (K::Void, S::Success, Some(P::Voided)),
            (K::Void, S::Failure, None),
            (K::Sale, S::Pending, None),
            (K::Refund, S::Failure, None),
            (K::Dispute, S::Success, None),
            (
                K::Dispute,
                S::Failure,
                Some(P::Refunded { amount_minor: 700 }),
            ),
        ] {
            assert_eq!(
                order_event(&row(kind, status), 0),
                want,
                "{kind:?}/{status:?}"
            );
        }
    }

    /// A signed event built from a captured fixture object, parsed like the webhook handler does.
    fn parsed(kind: &str, obj: &serde_json::Value) -> stripe_webhook::EventObject {
        let payload = serde_json::json!({
            "id": "evt_1", "object": "event", "api_version": "2025-01-27.acacia",
            "created": 1_765_000_000, "data": { "object": obj }, "livemode": false,
            "pending_webhooks": 0, "request": null, "type": kind
        })
        .to_string();
        let sig = stripe_webhook::Webhook::generate_test_header(&payload, "whsec_x", None);
        stripe_webhook::Webhook::construct_event(&payload, &sig, "whsec_x")
            .expect("event")
            .data
            .object
    }

    #[test]
    fn disputes_map_to_ledger_rows_by_outcome() {
        let mut d: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/objects/dispute.json"))
                .expect("fixture");
        d["payment_intent"] = serde_json::json!("pi_1");
        for (status, want) in [
            ("lost", TxnStatus::Failure),
            ("won", TxnStatus::Success),
            ("warning_closed", TxnStatus::Success),
            ("needs_response", TxnStatus::Pending),
        ] {
            d["status"] = serde_json::json!(status);
            for kind in [
                "charge.dispute.created",
                "charge.dispute.updated",
                "charge.dispute.closed",
            ] {
                let t = from_event(&parsed(kind, &d)).expect(kind);
                assert_eq!(t.stripe_intent_id, "pi_1");
                assert_eq!(t.shop_id, None);
                let x = t.txn.expect("txn");
                assert_eq!(
                    (x.kind, x.status, x.amount_minor, x.currency.as_str()),
                    (TxnKind::Dispute, want, 1000, "USD"),
                    "{kind} {status}"
                );
            }
        }
    }

    #[test]
    fn refund_currency_is_uppercased() {
        let mut c: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/objects/charge.json"))
                .expect("fixture");
        c["payment_intent"] = serde_json::json!("pi_1");
        let t = from_event(&parsed("charge.refunded", &c)).expect("refund");
        assert_eq!(t.txn.expect("txn").currency, "USD");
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
