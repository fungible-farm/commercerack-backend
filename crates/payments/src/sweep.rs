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
//! Refunds staff started that got no answer are finished here too (`desk::Desk::finish_pending`).
//!
//! PayPal orders (`payment_intents.provider = 'paypal'`) go through the same three steps. One difference:
//! an uncaptured PayPal order holds no money and has no cancel call, so it is only closed here (the capture
//! route refuses it from then on, because the order is cancelled).
//!
//! Rows of a provider that is not configured are left alone.
//!
//! Providers are called outside any tx; the follow-up writes run in the shop's tenant tx. A failed call is
//! logged and retried on the next sweep. The resulting webhooks (`payment_intent.canceled`,
//! `charge.refunded`) are ledgered as usual; refunds up to `refund_due_minor` count as
//! `auto_refunded_minor` and never reach the order (`ledger::apply_event`, review round 2 F1).

use std::collections::HashMap;
use std::sync::Arc;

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
use crate::desk::Desk;
use crate::ledger::Provider;
use crate::paypal::{self, Amount, ApiError};
use crate::status::{IntentStatus, Transition};

/// What one sweep did.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SweepReport {
    /// Intents of cancelled orders closed.
    pub cancelled: usize,
    /// Refunds created.
    pub refunded: usize,
    /// Refunds started by staff that were still without an answer and tried again.
    pub staff_refunds: usize,
    /// Open intents checked with their provider (missed-webhook reconciliation).
    pub reconciled: usize,
}

pub struct Sweeper {
    pool: PgPool,
    stripe: Option<Client>,
    paypal: Option<Arc<paypal::Client>>,
    desk: Desk,
}

struct Owed {
    id: Uuid,
    order_id: Uuid,
    stripe_intent_id: String,
    provider: Provider,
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
    /// Invalid client configuration.
    pub fn new(pool: PgPool, cfg: &Config) -> Result<Self, Error> {
        let stripe = crate::stripe_client(cfg)?;
        let paypal = crate::paypal_client(cfg)?.map(Arc::new);
        Ok(Self {
            desk: Desk::new(pool.clone(), stripe.clone(), paypal.clone()),
            pool,
            stripe,
            paypal,
        })
    }

    /// One pass over every shop.
    ///
    /// # Errors
    /// Database failure (provider failures are logged and retried next sweep).
    pub async fn run_once(&self) -> Result<SweepReport, Error> {
        let shops: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM shops ORDER BY id")
            .fetch_all(&self.pool)
            .await
            .db()?;
        let mut r = SweepReport::default();
        for shop in shops {
            r.reconciled += self.reconcile(shop).await?;
            r.staff_refunds += self.desk.finish_pending(shop).await?;
            let mut tx = tenant_tx(&self.pool, shop).await.db()?;
            let open: Vec<(Uuid, String, Provider)> = sqlx::query_as(
                "SELECT p.id, p.stripe_intent_id, p.provider FROM payment_intents p JOIN orders o ON o.id = p.order_id \
                 WHERE o.status = 'cancelled' AND p.status IN ('requires_payment_method', 'requires_action', 'requires_capture')",
            )
            .fetch_all(&mut *tx)
            .await
            .db()?;
            let owed: Vec<(Uuid, Uuid, String, Provider, String, i64, i64)> = sqlx::query_as(
                "SELECT id, order_id, stripe_intent_id, provider, currency::text, refund_due_minor - dispute_unapplied_minor, refund_requested_minor \
                 FROM payment_intents WHERE refund_due_minor - dispute_unapplied_minor > refund_requested_minor",
            )
            .fetch_all(&mut *tx)
            .await
            .db()?;
            drop(tx); // read-only; never hold a tx across a provider call
            // ⚠️ accepted risk (owner, 2026-12-26; docs/review/triage.md): a lost dispute landing between this
            // read and the provider refund below can refund the shopper twice.
            for (id, pi, provider) in open {
                r.cancelled += usize::from(self.cancel(shop, id, &pi, provider).await?);
            }
            for (id, order_id, stripe_intent_id, provider, currency, due, requested) in owed {
                let o = Owed {
                    id,
                    order_id,
                    stripe_intent_id,
                    provider,
                    currency,
                    due,
                    requested,
                };
                r.refunded += usize::from(self.refund(shop, &o).await?);
            }
        }
        Ok(r)
    }

    /// Fetch this shop's stale open intents from their provider and apply what changed; returns intents checked.
    async fn reconcile(&self, shop: Uuid) -> Result<usize, Error> {
        let mut tx = tenant_tx(&self.pool, shop).await.db()?;
        let stale: Vec<(Uuid, String, IntentStatus, Provider)> = sqlx::query_as(
            "SELECT id, stripe_intent_id, status, provider FROM payment_intents \
             WHERE status NOT IN ('succeeded', 'canceled') \
               AND created_at < now() - interval '10 minutes' AND created_at > now() - interval '7 days' \
               AND (reconciled_at IS NULL OR reconciled_at < now() - interval '15 minutes') \
             ORDER BY created_at LIMIT 100",
        )
        .fetch_all(&mut *tx)
        .await
        .db()?;
        drop(tx); // never hold a tx across a provider call
        let mut checked = 0;
        for (id, pi, local, provider) in stale {
            let fetched = match self.fetch(&pi, provider).await {
                Ok(Some(t)) => t,
                Ok(None) => continue, // provider not configured
                Err(e) => {
                    tracing::warn!(intent = pi, error = e, "retrieve intent (reconcile)");
                    continue; // retried next sweep
                }
            };
            if let Some(t) = fetched.filter(|t| t.status.is_some_and(|s| s != local)) {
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

    /// What the provider says about an intent now. Outer `None`: provider not configured; inner `None`:
    /// nothing to ledger (e.g. a PayPal order nobody paid).
    async fn fetch(
        &self,
        id: &str,
        provider: Provider,
    ) -> Result<Option<Option<Transition>>, String> {
        match provider {
            Provider::Stripe => {
                let Some(stripe) = &self.stripe else {
                    return Ok(None);
                };
                let pi = RetrievePaymentIntent::new(id)
                    .send(stripe)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(Some(crate::status::from_intent(&pi)))
            }
            Provider::Paypal => {
                let Some(pp) = &self.paypal else {
                    return Ok(None);
                };
                let order = match pp.order(id).await {
                    Ok(o) => o,
                    // never paid: PayPal forgets such orders after a few hours
                    Err(ApiError::Status { status: 404, .. }) => return Ok(Some(None)),
                    Err(e) => return Err(e.to_string()),
                };
                match order.capture() {
                    Some(c) => paypal::from_capture(id, &c)
                        .map(Some)
                        .map_err(|e| e.to_string()),
                    None => Ok(Some(None)),
                }
            }
        }
    }

    async fn cancel(
        &self,
        shop: Uuid,
        id: Uuid,
        pi: &str,
        provider: Provider,
    ) -> Result<bool, Error> {
        if provider == Provider::Stripe {
            let Some(stripe) = &self.stripe else {
                return Ok(false);
            };
            let res = CancelPaymentIntent::new(pi)
                .cancellation_reason(CancelPaymentIntentCancellationReason::Abandoned)
                .send(stripe)
                .await;
            if let Err(e) = res {
                // e.g. it succeeded meanwhile: the capture webhook then flags it for refund
                tracing::warn!(intent = pi, error = %e, "stripe cancel intent");
                return Ok(false);
            }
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

    /// Ask Stripe for the refund; its id, or `None` when Stripe is not configured or refused.
    async fn refund_stripe(
        &self,
        shop: Uuid,
        o: &Owed,
        key: String,
    ) -> Result<Option<String>, Error> {
        let Some(stripe) = &self.stripe else {
            return Ok(None);
        };
        let key = IdempotencyKey::new(key).map_err(|e| Error::Internal(e.to_string()))?;
        let meta = HashMap::from([
            ("shop_id".to_owned(), shop.to_string()),
            ("order_id".to_owned(), o.order_id.to_string()),
            ("reason".to_owned(), "commercerack_auto_refund".to_owned()),
        ]);
        let res = CreateRefund::new()
            .payment_intent(o.stripe_intent_id.clone())
            .amount(o.outstanding())
            .metadata(meta)
            .customize()
            .request_strategy(RequestStrategy::Idempotent(key))
            .send(stripe)
            .await;
        match res {
            Ok(r) => Ok(Some(r.id.to_string())),
            Err(e) => {
                tracing::error!(intent = o.stripe_intent_id, error = %e, "stripe auto refund");
                Ok(None)
            }
        }
    }

    /// Ask PayPal for the refund of the order's capture; its id, or `None` like `refund_stripe`.
    async fn refund_paypal(
        &self,
        shop: Uuid,
        o: &Owed,
        key: &str,
    ) -> Result<Option<String>, Error> {
        let Some(pp) = &self.paypal else {
            return Ok(None);
        };
        let mut tx = tenant_tx(&self.pool, shop).await.db()?;
        let capture: String = sqlx::query_scalar(
            "SELECT stripe_object_id FROM payment_transactions \
             WHERE payment_intent_id = $1 AND kind = 'sale' AND status = 'success'",
        )
        .bind(o.id)
        .fetch_one(&mut *tx) // `refund_due_minor` is only ever set by a capture
        .await
        .db()?;
        drop(tx);
        let amount = Amount {
            value: paypal::to_value(o.outstanding(), &o.currency)?,
            currency_code: o.currency.clone(),
        };
        match pp.refund(&capture, &amount, key).await {
            Ok(r) => Ok(Some(r.id)),
            Err(e) => {
                tracing::error!(paypal_order = o.stripe_intent_id, error = %e, "paypal auto refund");
                Ok(None)
            }
        }
    }

    async fn refund(&self, shop: Uuid, o: &Owed) -> Result<bool, Error> {
        let amount = o.outstanding();
        let key = format!("crk-refund-{}-{}", o.stripe_intent_id, o.due);
        let refund = match o.provider {
            Provider::Stripe => self.refund_stripe(shop, o, key).await?,
            Provider::Paypal => self.refund_paypal(shop, o, &key).await?,
        };
        let Some(refund) = refund else {
            return Ok(false);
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
            serde_json::json!({ "reference": o.stripe_intent_id, "refund": refund, "amount_minor": amount }),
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
    use super::{Owed, Provider};
    use uuid::Uuid;

    #[test]
    fn outstanding_is_due_minus_requested() {
        let o = Owed {
            id: Uuid::nil(),
            order_id: Uuid::nil(),
            stripe_intent_id: "pi_x".into(),
            provider: Provider::Stripe,
            currency: "USD".into(),
            due: 1000,
            requested: 300,
        };
        assert_eq!(o.outstanding(), 700);
    }
}
