//! Order financial state machine (pure). Replaces legacy ZPAY 3-digit codes with explicit states.
//! Payment providers report `PaymentEvent`s; `apply` decides the next state or rejects/ignores it.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum FinancialStatus {
    Pending,
    Authorized,
    PartiallyPaid,
    Paid,
    PartiallyRefunded,
    Refunded,
    Voided,
}

impl FinancialStatus {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Authorized => "authorized",
            Self::PartiallyPaid => "partially_paid",
            Self::Paid => "paid",
            Self::PartiallyRefunded => "partially_refunded",
            Self::Refunded => "refunded",
            Self::Voided => "voided",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        serde_json::from_value(serde_json::Value::String(s.to_owned())).ok()
    }
}

/// What a payment provider observed. Amounts are minor units of the order currency.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PaymentEvent {
    Authorized { amount_minor: i64 },
    Captured { amount_minor: i64 },
    Failed,
    Voided,
    Refunded { amount_minor: i64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fin {
    pub status: FinancialStatus,
    pub total_minor: i64,
    pub paid_minor: i64,
    pub refunded_minor: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// New state to persist.
    Applied(Fin),
    /// Out-of-order or duplicate event: record in the timeline, change nothing.
    Ignored,
    /// Impossible transition (e.g. refund more than paid): reject.
    Rejected,
}

#[must_use]
pub fn apply(cur: Fin, ev: PaymentEvent) -> Outcome {
    use FinancialStatus as S;
    use PaymentEvent as E;
    let done = matches!(cur.status, S::Voided | S::Refunded);
    match ev {
        E::Failed => Outcome::Ignored,
        E::Authorized { amount_minor } if amount_minor <= 0 => Outcome::Rejected,
        E::Authorized { .. } => match cur.status {
            S::Pending => Outcome::Applied(Fin {
                status: S::Authorized,
                ..cur
            }),
            _ => Outcome::Ignored, // late auth after capture/void
        },
        E::Captured { amount_minor } if amount_minor <= 0 => Outcome::Rejected,
        E::Captured { amount_minor } => match cur.status {
            S::Pending | S::Authorized | S::PartiallyPaid => {
                // over-capture (more than the order total) is an anomaly, never silently stored
                let Some(paid) = cur
                    .paid_minor
                    .checked_add(amount_minor)
                    .filter(|p| *p <= cur.total_minor)
                else {
                    return Outcome::Rejected;
                };
                let status = if paid == cur.total_minor {
                    S::Paid
                } else {
                    S::PartiallyPaid
                };
                Outcome::Applied(Fin {
                    status,
                    paid_minor: paid,
                    ..cur
                })
            }
            _ if done => Outcome::Rejected,
            _ => Outcome::Ignored,
        },
        E::Voided => match cur.status {
            S::Pending | S::Authorized => Outcome::Applied(Fin {
                status: S::Voided,
                ..cur
            }),
            S::Voided => Outcome::Ignored,
            _ => Outcome::Rejected, // money moved: refund instead
        },
        E::Refunded { amount_minor } if amount_minor <= 0 => Outcome::Rejected,
        E::Refunded { amount_minor } => match cur.status {
            S::PartiallyPaid | S::Paid | S::PartiallyRefunded => {
                let refunded = cur.refunded_minor.saturating_add(amount_minor);
                if refunded > cur.paid_minor {
                    return Outcome::Rejected;
                }
                let status = if refunded == cur.paid_minor {
                    S::Refunded
                } else {
                    S::PartiallyRefunded
                };
                Outcome::Applied(Fin {
                    status,
                    refunded_minor: refunded,
                    ..cur
                })
            }
            _ => Outcome::Rejected,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Deserialize)]
    struct Case {
        name: String,
        from: Fin,
        event: PaymentEvent,
        want: Outcome,
    }

    #[test]
    fn transitions_from_fixture() {
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("../tests/fixtures/financial_transitions.json"))
                .expect("fixture");
        assert!(cases.len() >= 10);
        for c in cases {
            assert_eq!(apply(c.from, c.event), c.want, "{}", c.name);
        }
    }

    #[test]
    fn status_roundtrip() {
        for s in [
            "pending",
            "authorized",
            "partially_paid",
            "paid",
            "partially_refunded",
            "refunded",
            "voided",
        ] {
            assert_eq!(
                FinancialStatus::parse(s).map(FinancialStatus::as_str),
                Some(s)
            );
        }
        assert_eq!(FinancialStatus::parse("bogus"), None);
    }
}
