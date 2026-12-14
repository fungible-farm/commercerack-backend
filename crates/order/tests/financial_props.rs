//! Property + state-machine tests for the financial state machine (`state::apply`).
//! Random event sequences from random totals must never reach an invalid state.

use commercerack_order::state::{Fin, FinancialStatus as S, Outcome, PaymentEvent as E, apply};
use proptest::prelude::*;
use proptest_state_machine::{ReferenceStateMachine, StateMachineTest, prop_state_machine};

/// Invariants every persisted state must satisfy.
fn check(f: &Fin) {
    assert!(f.total_minor >= 0, "{f:?}");
    assert!(
        0 <= f.refunded_minor && f.refunded_minor <= f.paid_minor,
        "{f:?}"
    );
    assert!(f.paid_minor <= f.total_minor, "paid exceeds total: {f:?}");
    let ok = match f.status {
        S::Pending | S::Authorized | S::Voided => f.paid_minor == 0 && f.refunded_minor == 0,
        S::PartiallyPaid => {
            0 < f.paid_minor && f.paid_minor < f.total_minor && f.refunded_minor == 0
        }
        S::Paid => f.paid_minor == f.total_minor && f.refunded_minor == 0,
        S::PartiallyRefunded => 0 < f.refunded_minor && f.refunded_minor < f.paid_minor,
        S::Refunded => f.paid_minor > 0 && f.refunded_minor == f.paid_minor,
    };
    assert!(ok, "status inconsistent with amounts: {f:?}");
}

/// Amounts biased toward the edges (≤ 0 is invalid input a provider could still send).
fn amount() -> impl Strategy<Value = i64> {
    prop_oneof![1 => -5i64..=0, 4 => 1i64..3000]
}

fn event() -> impl Strategy<Value = E> {
    prop_oneof![
        amount().prop_map(|amount_minor| E::Authorized { amount_minor }),
        amount().prop_map(|amount_minor| E::Captured { amount_minor }),
        amount().prop_map(|amount_minor| E::Refunded { amount_minor }),
        Just(E::Failed),
        Just(E::Voided),
    ]
}

struct Model;

impl ReferenceStateMachine for Model {
    type State = Fin;
    type Transition = E;

    fn init_state() -> BoxedStrategy<Fin> {
        (1i64..2000)
            .prop_map(|total_minor| Fin {
                status: S::Pending,
                total_minor,
                paid_minor: 0,
                refunded_minor: 0,
            })
            .boxed()
    }

    fn transitions(_: &Fin) -> BoxedStrategy<E> {
        event().boxed()
    }

    /// Independent model of the money: what the amounts must be after `ev`.
    fn apply(mut s: Fin, ev: &E) -> Fin {
        let done = matches!(s.status, S::Voided | S::Refunded);
        match *ev {
            E::Authorized { amount_minor } if amount_minor > 0 && s.status == S::Pending => {
                s.status = S::Authorized;
            }
            E::Captured { amount_minor }
                if amount_minor > 0
                    && !done
                    && matches!(s.status, S::Pending | S::Authorized | S::PartiallyPaid)
                    && s.paid_minor + amount_minor <= s.total_minor =>
            {
                s.paid_minor += amount_minor;
                s.status = if s.paid_minor == s.total_minor {
                    S::Paid
                } else {
                    S::PartiallyPaid
                };
            }
            E::Voided if matches!(s.status, S::Pending | S::Authorized) => s.status = S::Voided,
            E::Refunded { amount_minor }
                if amount_minor > 0
                    && matches!(s.status, S::PartiallyPaid | S::Paid | S::PartiallyRefunded)
                    && s.refunded_minor + amount_minor <= s.paid_minor =>
            {
                s.refunded_minor += amount_minor;
                s.status = if s.refunded_minor == s.paid_minor {
                    S::Refunded
                } else {
                    S::PartiallyRefunded
                };
            }
            _ => {}
        }
        s
    }
}

struct Sut;

impl StateMachineTest for Sut {
    type SystemUnderTest = Fin;
    type Reference = Model;

    fn init_test(r: &Fin) -> Fin {
        *r
    }

    fn apply(cur: Fin, model: &Fin, ev: E) -> Fin {
        let next = match apply(cur, ev) {
            Outcome::Applied(f) => f,
            Outcome::Ignored | Outcome::Rejected => cur,
        };
        assert_eq!(next, *model, "after {ev:?} from {cur:?}");
        next
    }

    fn check_invariants(s: &Fin, _: &Fin) {
        check(s);
    }
}

prop_state_machine! {
    #![proptest_config(ProptestConfig { cases: 512, ..ProptestConfig::default() })]
    #[test]
    fn random_payment_sequences_stay_valid(sequential 1..40 => Sut);
}

proptest! {
    /// Any single event from any valid state lands in a valid state (or changes nothing).
    #[test]
    fn single_event_from_any_valid_state(total in 0i64..5000, paid_frac in 0u8..=100, ev in event()) {
        let paid = total * i64::from(paid_frac) / 100;
        let status = if paid == 0 { S::Pending } else if paid == total { S::Paid } else { S::PartiallyPaid };
        let from = Fin { status, total_minor: total, paid_minor: paid, refunded_minor: 0 };
        check(&from);
        if let Outcome::Applied(f) = apply(from, ev) {
            check(&f);
            prop_assert_eq!(f.total_minor, from.total_minor);
        }
    }

    /// Overflowing amounts are rejected, never wrapped.
    #[test]
    fn huge_amounts_never_wrap(amount in (i64::MAX - 10)..=i64::MAX) {
        let from = Fin { status: S::PartiallyPaid, total_minor: 1000, paid_minor: 500, refunded_minor: 0 };
        prop_assert_eq!(apply(from, E::Captured { amount_minor: amount }), Outcome::Rejected);
        prop_assert_eq!(apply(from, E::Refunded { amount_minor: amount }), Outcome::Rejected);
    }
}
