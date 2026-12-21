# Payments: Stripe (cards, Apple Pay, Google Pay)

`crates/payments` (crate `commercerack-payments`) is a library that `commercerack-api` mounts. It uses
Stripe **PaymentIntents** with `automatic_payment_methods`. The storefront renders Stripe's
**Express Checkout Element** for the Apple Pay, Google Pay and Link buttons, and/or the **Payment Element**
for a card form. One backend path covers every wallet, so there is no separate Apple Pay or Google Pay
integration.

Greenfield design: there is no legacy schema or Perl compatibility. Ids are uuid v7. Money is `i64` minor
units plus an uppercase ISO 4217 currency.

## Flow

```mermaid
sequenceDiagram
    participant B as Storefront
    participant A as commercerack-api (payments routes)
    participant O as commercerack-order
    participant S as Stripe
    participant DB as Postgres (RLS per shop)
    B->>A: GET /storefront/api/v1/payments/config
    A-->>B: publishable_key
    B->>A: POST /storefront/api/v1/payments/intents {order_id, cart_id} (X-Shop-Domain / Host; Bearer if signed in)
    A->>O: amount_due(tx, order_id)
    A->>S: create PaymentIntent (idempotency key crk-order-amount-currency)
    A->>DB: payment_intents (metadata.shop_id/order_id set on the intent)
    A-->>B: client_secret
    B->>S: stripe.confirmPayment (card / Apple Pay / Google Pay)
    S->>A: POST /webhooks/stripe (signed)
    A->>DB: tenant_tx(metadata.shop_id): stripe_events de-dup, intent (RLS-checked), payment_transactions
    A->>O: record_payment(tx, PaymentEvent) → orders.financial_status
```

## Mounting

```rust
let payments = PaymentsState::new(pool.clone(), commercerack_payments::Config::from_env()?)?;
router
    .nest("/storefront/api/v1/payments", commercerack_payments::storefront_routes(payments.clone())) // OpenApiRouter<S>
    .merge(commercerack_payments::webhook_routes(payments)); // /webhooks/stripe
```

Both routers come back with the payments state already applied, so they work with any outer state `S`.
The tenant comes from the `commercerack_auth::Shop` extractor (`X-Shop-Domain`, else `Host`).

## Routes

| Route | Body / result |
|---|---|
| `GET …/payments/config` | `{publishable_key, manual_capture}`. No secrets. |
| `POST …/payments/intents` | `{order_id, cart_id?}` → `{id, stripe_intent_id, client_secret, amount_minor, currency}`. Caller must be the order's signed-in customer (`Authorization: Bearer`) or a guest presenting the order's `cart_id`. Errors: 401 bad session; 404 unknown order, another shop's (RLS), or caller not its owner / cart holder; 409 order not payable or already paid/authorized; 422 currency unsupported by Stripe, or a three-decimal amount Stripe cannot charge exactly |
| `POST /webhooks/stripe` | Verified with `Stripe-Signature` → `{result: {applied, order_event, order_outcome}}` or `{result: null}` for ignored types. 400 bad signature; 5xx makes Stripe retry (also for authentic but unparseable ledger events, kept in `stripe_unparsed_events`) |

🚩 The amount comes from `commercerack_order::amount_due`, never from the browser.

## Schema (`crates/db/migrations/20261214002000_payments.sql`)

| Table | RLS | Purpose |
|---|---|---|
| `payment_intents` | yes | One row per Stripe intent: `order_id` (FK orders), amount, currency, `status` enum, livemode |
| `payment_transactions` | yes | Ledger rows: `kind` ∈ authorization/sale/capture/void/refund/dispute, `status` ∈ pending/success/failure. Unique on `(stripe_object_id, kind)`, so cumulative refunds and disputes upsert |
| `stripe_events` | no | Webhook idempotency (`evt_…`) |

Tenant resolution for webhooks: `metadata.shop_id` is set on every intent, and Stripe copies it to the
Charge. Disputes carry no metadata, so the handler retrieves the PaymentIntent. The intent must then exist
under that shop's RLS. If it doesn't, the event is ignored as `unknown_intent`. No table crosses tenants.

## Status rules (`src/status.rs`)

- The intent status mirrors Stripe. `requires_confirmation` maps to `requires_action`. Unknown future statuses are ignored.
- **Forward-only:** a terminal status (`succeeded`, `canceled`) is never left, because Stripe does not guarantee event order. Every other move is allowed. For example, `processing` → `requires_payment_method` happens when an async debit fails.
- Ledger rows by event:

| Event | Transaction |
|---|---|
| `payment_intent.succeeded` | `sale` success (automatic capture) or `capture` success (manual), amount = `amount_received` |
| `payment_intent.amount_capturable_updated` | `authorization` success |
| `payment_intent.payment_failed` | `sale`/`authorization` failure, `failure_code` = decline_code or code |
| `payment_intent.canceled` | `void` success |
| `charge.refunded` | `refund` success, cumulative `amount_refunded` per charge |
| `charge.dispute.created/updated/closed` | `dispute`: pending, then failure if lost or success if won |

Each new or changed ledger row is passed to `commercerack_order::record_payment` as one of:
authorization → `Authorized`, sale or capture → `Captured`, failure → `Failed`, void → `Voided`,
refund or lost dispute → `Refunded{increment}`. Stripe refund totals are cumulative, so the payments
crate sends only the difference. All of this runs in the same transaction as the event de-dup.

Enable exactly these events on the Stripe webhook endpoint.

### Cancelled orders and money the order did not take (worker sweep)

`commercerack worker` with `STRIPE_SECRET_KEY` set runs `commercerack_payments::sweep` (every
max(`CRK_WORKER_POLL_MS`, 5 s), per shop in a tenant tx, Stripe called outside any tx):

- An intent still `requires_payment_method|requires_action|requires_capture` on a **cancelled** order
  (admin cancel or unpaid-order expiry) is cancelled with Stripe (`POST /v1/payment_intents/{id}/cancel`,
  reason `abandoned`), so a Payment Element left open can no longer take money and a manual-capture
  authorization hold is released.
- A capture the order **rejects** (order cancelled/voided, over-capture) or **ignores** (already paid by
  another intent) is money the shop must not keep: the webhook adds it to `payment_intents.refund_due_minor`
  and writes `refund_required` on the order timeline (`Order.events`, admin-visible). The sweep creates the
  refund once (`POST /v1/refunds`, idempotency key `crk-refund-<pi>-<due>`), sets `refund_requested_minor`
  and writes `auto_refund`. The resulting `charge.refunded` is ledgered (`payment_transactions`), but up to
  `refund_due_minor` it counts as `payment_intents.auto_refunded_minor` (timeline `auto_refund_settled`)
  and is **not** applied to the order: an over-paid order stays `paid`. Only refunds beyond that reach the
  order. Replays (same event id, or the same cumulative amount under a new id) change nothing.

- **Missed webhooks** (review round 4 F2): an intent still open locally 10 minutes after creation (and less than
  7 days old) is fetched from Stripe (`GET /v1/payment_intents/{id}`), at most every 15 minutes
  (`payment_intents.reconciled_at`, ≤ 100 per shop per pass). A different status is applied exactly like a
  webhook (`ledger::apply_event`, event id `reconcile:<pi>:<Status>`), so a `payment_intent.succeeded` that was
  never delivered or could not be parsed still pays the order (or flags a capture on a cancelled order for
  refund) instead of letting unpaid-order expiry cancel it. The real webhook arriving later is a no-op.

A failed Stripe call is logged and retried on the next sweep. Tests: `cancelled_order_cancels_open_intent`,
`capture_on_cancelled_or_paid_order_is_refunded`, `sweep_reconciles_open_intent_with_stripe`,
`sweep_rechecks_open_intents_sparingly` (wiremock).

**Unparseable events.** An event whose signature verifies but that the SDK cannot parse (API-version drift) is
stored verbatim in `stripe_unparsed_events` (`attempts`, `error`, raw `payload`). If its type is one the ledger
consumes (`payment_intent.*`, `charge.refunded`, `charge.dispute.*`) the webhook answers 500, so Stripe retries
for up to 3 days while the sweep above reconciles the intent; other types are acked (200). Forged events are
400 and never stored. Watch that table (and the `error` log) after any Stripe API-version change.

## Configuration (env, `Config::from_env`)

| Var | Notes |
|---|---|
| `STRIPE_SECRET_KEY` | `sk_test_…`. Use a restricted key in prod. 🚩 Never commit it. |
| `STRIPE_PUBLISHABLE_KEY` | `pk_test_…` |
| `STRIPE_WEBHOOK_SECRET` | `whsec_…`, from the Dashboard endpoint or `just stripe-listen` |
| `STRIPE_API_BASE` | Optional API base override (tests point it at an in-process wiremock server) |
| `PAYMENTS_CAPTURE` | `manual` authorizes now and captures later. Any other value captures automatically |

## Frontend

```js
import { loadStripe } from '@stripe/stripe-js';

const api = '/storefront/api/v1/payments';
const cfg = await (await fetch(`${api}/config`)).json();
const stripe = await loadStripe(cfg.publishable_key);
const { client_secret } = await (await fetch(`${api}/intents`, {
  method: 'POST', headers: { 'content-type': 'application/json' },  // shop from Host / X-Shop-Domain
  body: JSON.stringify({ order_id }),
})).json();

const elements = stripe.elements({ clientSecret: client_secret });
const express = elements.create('expressCheckout');     // Apple Pay, Google Pay, Link
express.mount('#express-checkout');
elements.create('payment').mount('#payment-element');   // optional card form

async function pay() {
  const { error } = await stripe.confirmPayment({
    elements, confirmParams: { return_url: `${location.origin}/orders/${order_id}` },
  });
  if (error) showError(error.message); // the order outcome comes from the webhook, not from here
}
express.on('confirm', pay);
```

Wallet buttons only render on HTTPS, on a **registered domain**, and in a browser or device that has a wallet
set up. Apple Pay needs Safari or iOS. Google Pay needs Chrome with a saved card.

## Apple Pay and Google Pay setup (manual)

1. Dashboard → Settings → Payment methods: enable **Apple Pay** and **Google Pay**.
2. Register every storefront domain and subdomain with `STRIPE_SECRET_KEY=sk_… just payments-register-domain shop.example.com`, or in Dashboard → Settings → Payment method domains. A live-mode registration also covers sandboxes. Stripe performs Apple merchant validation, so you need no Apple Merchant ID or CSR.
3. Local testing needs an HTTPS tunnel, such as ngrok, and that domain registered in the sandbox.
4. Multi-shop custom domains: register each shop domain when it is added. Connect platforms register per connected account, using the `Stripe-Account` header.

## Development

```sh
just rust-ci     # fmt, clippy pedantic, unit tests
just api-test    # sqlx::test DB tests incl. payments webhooks → order state; Stripe API stubbed by wiremock (no network)
```

Tests never reach Stripe: `create_intent_charges_amount_due` and the API e2e test
(`shipping_and_tax_flow_into_checkout`) serve `POST /v1/payment_intents` from wiremock and assert the
form Stripe would receive (`amount` = order total incl. shipping + tax). A capture above the order total
is ledgered but the order rejects it (`over_capture_is_rejected_by_order`).

## Demo (Stripe test mode)

```sh
export STRIPE_SECRET_KEY=sk_test_… STRIPE_PUBLISHABLE_KEY=pk_test_…
just stripe-listen            # terminal 1: prints whsec_…; forwards to localhost:8080/webhooks/stripe
export STRIPE_WEBHOOK_SECRET=whsec_…
just serve                    # terminal 2: payments routes mount when the key is set
# storefront: checkout → POST /storefront/api/v1/payments/intents → confirm with 4242 4242 4242 4242
```

The order flips to `paid` when the forwarded `payment_intent.succeeded` arrives.

Test cards: `4242 4242 4242 4242` succeeds, and `4000 0000 0000 9995` declines with `insufficient_funds`.

## Replaced legacy code (reference only)

`lib/ZPAY/*` holds 15 Perl gateway modules. These include Authorize.Net, Payflow, PayPal NVP/EC/WPS, LinkPoint,
Skipjack, ECHO, FeeFighters, PayLeap and Amazon Simple Pay, most of them defunct, plus internal tenders
(gift card, points, manual). None of them is ported, and Stripe replaces all of the card and wallet modules.
Gift cards are planned as a v1 feature in their own crate.

## Currency units and webhook ordering

- `amount::to_stripe` / `amount::from_stripe` convert between order minor units (ISO 4217 exponent) and Stripe's `amount` ([Stripe currencies](https://docs.stripe.com/currencies)). ISK and UGX are ISO zero-decimal but Stripe takes them ×100 (5 ISK → `500`). BHD, JOD, KWD, OMR and TND are three-decimal and must be multiples of 10; other amounts get a 422 and are never rounded. async-stripe-types has no variant for these five, so they are sent as the raw code.
- Stripe does not order webhooks. A `charge.refunded` or lost dispute that arrives before its intent's capture is stored with `payment_transactions.deferred_from_minor` (`applied: "deferred"`) and replayed to the order when the capture arrives (`replayed` in the webhook result).

## Not yet

- Refund and capture admin routes (`/admin/api/v1/payments/...`). Until they exist, use the Dashboard. Webhooks keep the ledger and the order in sync either way.
- Stripe Connect for each shop's own account. Today there is a single platform account.
- HUF and TWD charge as two-decimal (ISO matches); only Stripe payouts treat them as zero-decimal, which this crate does not create.
