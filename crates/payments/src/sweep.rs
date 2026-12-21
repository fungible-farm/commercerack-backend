//! Worker sweep that keeps Stripe in line with order state (review B3):
//!
//! - an intent still open (`requires_payment_method|requires_action|requires_capture`) on a cancelled
//!   order is cancelled with Stripe, so a still-mounted Payment Element can no longer take money and an
//!   authorization hold is released;
//! - an intent still open locally 10 minutes after creation (≤ 7 days old, re-checked at most every
//!   15 minutes) is fetched from Stripe and its status applied like a webhook (`ledger::apply_event`,
//!   event id `reconcile:<intent>:<status>`), so a missed or unparseable `payment_intent.succeeded` still
//!   pays the order (review round 4 F2);
//! - money a webhook captured but the order did not take (`payment_intents.refund_due_minor`, set by
//!   `ledger::apply_event`) is refunded, once (idempotency key per intent + amount due), less what a
//!   lost dispute already returned (`dispute_unapplied_minor`, review round 3 R3-1).
//!
//! Stripe is called outside any tx; the follow-up writes run in the shop's tenant tx. A failed call is
//! logged and retried on the next sweep. The resulting webhooks (`payment_intent.canceled`,
//! `charge.refunded`) are ledgered as usual; refunds up to `refund_due_minor` count as
//! `auto_refunded_minor` and never reach the order (`ledger::apply_event`, review round 2 F1).

use std::collections::HashMap;

use commercerack_core::Error;
use commercerack_db::{DbResultExt, tenant_tx};
use sqlx::PgPool;
use stripe::{Client, IdempotencyKey, RequestStrategy, StripeRequest};
use stripe_core::payment_intent::{
    CancelPaymentIntent, CancelPaymentIntentCancellationReason, RetrievePaymentIntent,
};
use stripe_core::refund::CreateRefund;
use uuid::Uuid;

use crate::Config;
use crate::status::IntentStatus;

/// What one sweep did.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SweepReport {
    /// Intents cancelled with Stripe.
    pub cancelled: usize,
    /// Refunds created with Stripe.
    pub refunded: usize,
    /// Open intents checked against Stripe (missed-webhook reconciliation).
    pub reconciled: usize,
}

pub struct Sweeper {
    pool: PgPool,
    stripe: Client,
}

struct Owed {
    id: Uuid,
    order_id: Uuid,
    stripe_intent_id: String,
    /// ISO 4217 of the intent; refund amounts go to Stripe in its units (`amount::to_stripe`).
    currency: String,
    due: i64,
    requested: i64,
}

impl Owed {
    /// What is still to refund: due (net of lost disputes) minus what was already requested.
    fn outstanding(&self) -> i64 {
        self.due - self.requested
    }
}

impl Sweeper {
    /// # Errors
    /// Invalid Stripe client configuration.
    pub fn new(pool: PgPool, cfg: &Config) -> Result<Self, stripe::StripeError> {
        Ok(Self {
            pool,
            stripe: crate::stripe_client(cfg)?,
        })
    }

    /// One pass over every shop.
    ///
    /// # Errors
    /// Database failure (Stripe failures are logged and retried next sweep).
    pub async fn run_once(&self) -> Result<SweepReport, Error> {
        let shops: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM shops ORDER BY id")
            .fetch_all(&self.pool)
            .await
            .db()?;
        let mut r = SweepReport::default();
        for shop in shops {
            r.reconciled += self.reconcile(shop).await?;
            let mut tx = tenant_tx(&self.pool, shop).await.db()?;
            let open: Vec<(Uuid, String)> = sqlx::query_as(
                "SELECT p.id, p.stripe_intent_id FROM payment_intents p JOIN orders o ON o.id = p.order_id \
                 WHERE o.status = 'cancelled' AND p.status IN ('requires_payment_method', 'requires_action', 'requires_capture')",
            )
            .fetch_all(&mut *tx)
            .await
            .db()?;
            let owed: Vec<(Uuid, Uuid, String, String, i64, i64)> = sqlx::query_as(
                "SELECT id, order_id, stripe_intent_id, currency::text, refund_due_minor - dispute_unapplied_minor, refund_requested_minor \
                 FROM payment_intents WHERE refund_due_minor - dispute_unapplied_minor > refund_requested_minor",
            )
            .fetch_all(&mut *tx)
            .await
            .db()?;
            drop(tx); // read-only; never hold a tx across a Stripe call
            for (id, pi) in open {
                r.cancelled += usize::from(self.cancel(shop, id, &pi).await?);
            }
            for (id, order_id, stripe_intent_id, currency, due, requested) in owed {
                let o = Owed {
                    id,
                    order_id,
                    stripe_intent_id,
                    currency,
                    due,
                    requested,
                };
                r.refunded += usize::from(self.refund(shop, &o).await?);
            }
        }
        Ok(r)
    }

    /// Fetch this shop's stale open intents from Stripe and apply what changed; returns intents checked.
    async fn reconcile(&self, shop: Uuid) -> Result<usize, Error> {
        let mut tx = tenant_tx(&self.pool, shop).await.db()?;
        let stale: Vec<(Uuid, String, IntentStatus)> = sqlx::query_as(
            "SELECT id, stripe_intent_id, status FROM payment_intents \
             WHERE status NOT IN ('succeeded', 'canceled') \
               AND created_at < now() - interval '10 minutes' AND created_at > now() - interval '7 days' \
               AND (reconciled_at IS NULL OR reconciled_at < now() - interval '15 minutes') \
             ORDER BY created_at LIMIT 100",
        )
        .fetch_all(&mut *tx)
        .await
        .db()?;
        drop(tx); // never hold a tx across a Stripe call
        let mut checked = 0;
        for (id, pi, local) in stale {
            let fetched = match RetrievePaymentIntent::new(pi.as_str())
                .send(&self.stripe)
                .await
            {
                Ok(p) => p,
                Err(e) => {
                    tracing::warn!(intent = pi, error = %e, "stripe retrieve intent (reconcile)");
                    continue; // retried next sweep
                }
            };
            if let Some(t) = crate::status::from_intent(&fetched)
                .filter(|t| t.status.is_some_and(|s| s != local))
            {
                let status = format!("{:?}", t.status.unwrap_or(local));
                let r = crate::ledger::apply_event(
                    &self.pool,
                    shop,
                    &format!("reconcile:{pi}:{status}"),
                    "reconcile",
                    &t,
                )
                .await?;
                tracing::warn!(
                    intent = pi,
                    status,
                    ?r,
                    "reconciled intent missed by webhooks"
                );
            }
            let mut tx = tenant_tx(&self.pool, shop).await.db()?;
            sqlx::query("UPDATE payment_intents SET reconciled_at = now() WHERE id = $1")
                .bind(id)
                .execute(&mut *tx)
                .await
                .db()?;
            tx.commit().await.db()?;
            checked += 1;
        }
        Ok(checked)
    }

    async fn cancel(&self, shop: Uuid, id: Uuid, pi: &str) -> Result<bool, Error> {
        let res = CancelPaymentIntent::new(pi)
            .cancellation_reason(CancelPaymentIntentCancellationReason::Abandoned)
            .send(&self.stripe)
            .await;
        if let Err(e) = res {
            // e.g. it succeeded meanwhile: the capture webhook then flags it for refund
            tracing::warn!(intent = pi, error = %e, "stripe cancel intent");
            return Ok(false);
        }
        let mut tx = tenant_tx(&self.pool, shop).await.db()?;
        sqlx::query(
            "UPDATE payment_intents SET status = 'canceled' WHERE id = $1 AND status NOT IN ('succeeded', 'canceled')",
        )
        .bind(id)
        .execute(&mut *tx)
        .await
        .db()?;
        tx.commit().await.db()?;
        tracing::info!(intent = pi, "cancelled intent of cancelled order");
        Ok(true)
    }

    async fn refund(&self, shop: Uuid, o: &Owed) -> Result<bool, Error> {
        let amount = o.outstanding();
        let stripe_amount = match crate::amount::to_stripe(&o.currency, amount) {
            Ok(a) => a,
            Err(e) => {
                tracing::error!(intent = o.stripe_intent_id, error = %e, "auto refund amount");
                return Ok(false);
            }
        };
        let key = IdempotencyKey::new(format!("crk-refund-{}-{}", o.stripe_intent_id, o.due))
            .map_err(|e| Error::Internal(e.to_string()))?;
        let meta = HashMap::from([
            ("shop_id".to_owned(), shop.to_string()),
            ("order_id".to_owned(), o.order_id.to_string()),
            ("reason".to_owned(), "commercerack_auto_refund".to_owned()),
        ]);
        let res = CreateRefund::new()
            .payment_intent(o.stripe_intent_id.clone())
            .amount(stripe_amount)
            .metadata(meta)
            .customize()
            .request_strategy(RequestStrategy::Idempotent(key))
            .send(&self.stripe)
            .await;
        let refund = match res {
            Ok(r) => r,
            Err(e) => {
                tracing::error!(intent = o.stripe_intent_id, error = %e, "stripe auto refund");
                return Ok(false);
            }
        };
        let mut tx = tenant_tx(&self.pool, shop).await.db()?;
        sqlx::query(
            "UPDATE payment_intents SET refund_requested_minor = $2 WHERE id = $1 AND refund_requested_minor < $2",
        )
        .bind(o.id)
        .bind(o.due)
        .execute(&mut *tx)
        .await
        .db()?;
        commercerack_order::annotate(
            &mut tx,
            shop,
            o.order_id,
            "auto_refund",
            serde_json::json!({ "reference": o.stripe_intent_id, "refund": refund.id.as_str(), "amount_minor": amount }),
        )
        .await?;
        tx.commit().await.db()?;
        tracing::warn!(
            intent = o.stripe_intent_id,
            amount,
            "auto-refunded money the order did not take"
        );
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::Owed;
    use uuid::Uuid;

    #[test]
    fn outstanding_is_due_minus_requested() {
        let o = Owed {
            id: Uuid::nil(),
            order_id: Uuid::nil(),
            stripe_intent_id: "pi_x".into(),
            currency: "USD".into(),
            due: 1000,
            requested: 300,
        };
        assert_eq!(o.outstanding(), 700);
    }
}
