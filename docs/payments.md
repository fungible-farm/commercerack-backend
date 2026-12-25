# Payments: Stripe (cards, Apple Pay, Google Pay) and PayPal

Both providers are optional and work without each other. This page describes Stripe first; what differs for
PayPal is under [PayPal](#paypal).

`crates/payments` (crate `commercerack-payments`) is a library that `commercerack-api` mounts. It uses
Stripe **PaymentIntents** with `automatic_payment_methods`. The storefront renders Stripe's
**Express Checkout Element** for the Apple Pay, Google Pay and Link buttons, and/or the **Payment Element**
for a card form. One backend path covers every wallet, so there is no separate Apple Pay or Google Pay
integration.

Ids are uuid v7. Money is `i64` minor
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
| `GET …/payments/config` | `{publishable_key, manual_capture, paypal: {client_id, environment} \| null}`. No secrets. |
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

### Refunds and captures by staff (order desk)

`POST /admin/api/v1/orders/{id}/refunds {id, method, amount_minor, reason?, restock?}` (admin role):

| `method` | money goes to | limit (`refundable` on the order) |
|---|---|---|
| `original` | the card (Stripe) or PayPal account that paid | captured by that payment − already returned − pending |
| `gift_card` | the gift cards that paid | debited − credited |
| `manual` | returned outside the system; recorded only | paid − refunded − pending |

1. With the order row locked: check the limit (409) and commit a `pending` row in `refunds` under the caller's `id`.
2. Call the provider with the idempotency key `crk-staff-refund-<id>`, outside any tx.
3. `ledger::apply_event` moves the order; the provider's webhook for the same refund then finds nothing new. The row
   becomes `succeeded` and `restock` (shipped items only) goes to the default location, once.

A refusal makes the row `failed` with the provider's message. No clear answer (network, 5xx, PayPal `PENDING`) leaves
it `pending`: it keeps holding its money, and the sweep repeats steps 2 and 3 with the same key. After 23 hours the
row fails instead of being repeated, because Stripe forgets idempotency keys after 24 hours: check the provider's
dashboard before refunding again. ⚠️ A refund that the bank bounces *after* Stripe accepted it is not reversed here.

`POST /admin/api/v1/orders/{id}/capture` captures the authorized Stripe intent in full (key `crk-capture-<pi>`).
Tests: `card_refund_reaches_stripe_once_and_never_exceeds_what_was_paid`,
`unclear_refund_is_finished_later_and_a_refusal_is_shown`, `staff_refund_through_paypal`.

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

## PayPal

PayPal's own button (JS SDK v6) with Orders v2 behind it. The browser never names an amount and never takes the money.

```mermaid
sequenceDiagram
    participant B as Storefront (PayPal JS SDK)
    participant A as commercerack-api
    participant P as PayPal
    participant DB as Postgres (RLS per shop)
    B->>A: POST …/payments/paypal/orders {order_id, cart_id}
    A->>P: create order (amount_due, custom_id = shop:order)
    A->>DB: payment_intents (provider = paypal)
    A-->>B: paypal_order_id
    B->>P: shopper approves in PayPal's window
    B->>A: POST …/payments/paypal/orders/{id}/capture {order_id, cart_id}
    A->>A: order still payable, same total?
    A->>P: capture
    A->>DB: ledger row + record_payment, one tx
    A-->>B: succeeded | processing | declined
    P->>A: POST /webhooks/paypal (same capture: no-op; refunds, reversals)
```

| Route | Body / result |
|---|---|
| `POST …/payments/paypal/orders` | `{order_id, cart_id?}` → `{paypal_order_id, amount_minor, currency}`. Payer rules and errors as for `/intents`; also 409 while another payment is being processed |
| `POST …/payments/paypal/orders/{id}/capture` | `{order_id, cart_id?}` → `{status, code}`, `status` ∈ succeeded/processing/declined. Repeatable. 404 unknown PayPal order for this order; 409 order paid, cancelled or its total changed (nothing captured) |
| `POST /webhooks/paypal` | Verified by PayPal (`verify-webhook-signature`, raw body returned unchanged). 400 forged; 5xx makes PayPal retry (25 times over 3 days) |

Same tables, same rules: `payment_intents.provider` is `stripe` or `paypal`, and the `stripe_*` id columns hold PayPal's
order, capture and refund ids. `stripe_events` de-dups both providers' webhooks.

| Webhook event (enable exactly these) | Transaction |
|---|---|
| `PAYMENT.CAPTURE.COMPLETED` | `sale` success |
| `PAYMENT.CAPTURE.PENDING` | `sale` pending; the order is not expired and no second payment starts |
| `PAYMENT.CAPTURE.DECLINED` (`DENIED`) | `sale` failure |
| `PAYMENT.CAPTURE.REFUNDED` | `refund` success, one row per PayPal refund |
| `PAYMENT.CAPTURE.REVERSED` | `dispute` failure (funds pulled back), one row per reversal |

- **Tenant:** `custom_id` on the capture; a refund names only its capture, which is looked up. The PayPal order must then exist under that shop's RLS.
- **Sweep:** missed captures are found by reading the PayPal order; money the order did not take (paid twice, or cancelled meanwhile) is refunded once through PayPal. An unpaid PayPal order has nothing to cancel, so it is only closed locally.
- **Disputes** move money only when PayPal reverses the capture. `CUSTOMER.DISPUTE.*` is not consumed: answer disputes in PayPal.
- **Currencies:** AUD BRL CAD CHF CNY CZK DKK EUR GBP HKD ILS JPY MXN MYR NOK NZD PHP PLN SEK SGD THB USD; anything else is 422. HUF and TWD are refused because PayPal takes them without decimals.
- **`PAYMENTS_CAPTURE=manual` does not apply:** PayPal always captures on approval.
- ⚠️ PayPal is told `NO_SHIPPING` (our checkout has the address), so PayPal's Seller Protection does not cover these sales. A shop selling for real should send the address (`SET_PROVIDED_ADDRESS`).

| Var | Notes |
|---|---|
| `PAYPAL_CLIENT_ID` | REST app client id. Public. |
| `PAYPAL_CLIENT_SECRET` | 🚩 Never commit it. |
| `PAYPAL_WEBHOOK_ID` | Id (not the URL) of the app's webhook on `https://<shop>/webhooks/paypal`. The server refuses to start without it |
| `PAYPAL_ENV` | `sandbox` (default) or `live`. Anything else: the server refuses to start |
| `PAYPAL_API_BASE` | Optional API base override (tests) |

Tests (`crates/payments/tests/paypal.rs`) run against a wiremock PayPal, never PayPal itself.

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

## Currency units and webhook ordering

- Major currencies only: `amount::stripe_currency` accepts currencies where Stripe's `amount` unit equals the ISO minor unit (USD, EUR, GBP, AUD, CAD, JPY, …). ISK, UGX and the three-decimal BHD/JOD/KWD/OMR/TND are refused (422) before any Stripe call.
- Stripe does not order webhooks. A `charge.refunded` or lost dispute that arrives before its intent's capture is stored with `payment_transactions.deferred_from_minor` (`applied: "deferred"`) and replayed to the order when the capture arrives (`replayed` in the webhook result).

## Not yet

- One PayPal account per installation, like Stripe. PayPal Pay Later and Venmo buttons.
- Refund and capture admin routes (`/admin/api/v1/payments/...`). Until they exist, use the Stripe or PayPal dashboard. Webhooks keep the ledger and the order in sync either way.
- Stripe Connect for each shop's own account. Today there is a single platform account.
- HUF and TWD charge as two-decimal (ISO matches); only Stripe payouts treat them as zero-decimal, which this crate does not create.
