# Payments: Stripe (cards, Apple Pay, Google Pay)

`crates/payments` (crate `commercerack-payments`) replaces the legacy `lib/ZPAY/*.pm` gateways with one
Stripe integration: **PaymentIntents** with `automatic_payment_methods`. The browser renders Stripe's
**Express Checkout Element** (Apple Pay, Google Pay, Link buttons) and/or **Payment Element** (card form).
One backend path serves every wallet. There is no separate Apple Pay or Google Pay integration.

Order state stays in the legacy **ZPAY 3-digit codes** (`ORDERS.ORDER_PAYMENT_STATUS`), so the Perl
stack and Rust can share the `orders` table during the port.

## Flow

```mermaid
sequenceDiagram
    participant B as Browser (anycommerce)
    participant P as commercerack-payments
    participant S as Stripe
    participant DB as Postgres
    B->>P: GET /v1/payments/config
    P-->>B: publishable_key, currency
    B->>P: POST /v1/payments/intents {mid, orderid}
    P->>DB: quote: orders.order_total (server-side amount)
    P->>S: create PaymentIntent (idempotency key crk-mid-orderid-amount)
    P->>DB: payments.stripe_intents (intent → order)
    P-->>B: client_secret
    B->>S: stripe.confirmPayment (card / Apple Pay / Google Pay)
    S->>P: POST /v1/payments/stripe/webhook (signed)
    P->>DB: de-dup event, ZPAY status forward-only, paid_gmt
```

## Routes

| Route | Body / result |
|---|---|
| `GET /healthz` | `ok` |
| `GET /v1/payments/config` | `{publishable_key, currency, capture}`. No secrets. |
| `POST /v1/payments/intents` | `{mid, orderid}` → `{intent_id, client_secret, amount, currency}`. 404 unknown order, 409 order already paid/returned/void, 422 total ≤ 0, 502 Stripe error |
| `POST /v1/payments/stripe/webhook` | Stripe event, verified with `Stripe-Signature` → `{result: updated\|duplicate\|stale\|unknown_intent\|ignored}`. 400 bad signature, 500 store error (Stripe retries) |

The legacy Perl callbacks were hardcoded to the dead `webapi.zoovy.com`. These are new paths.

🚩 The amount always comes from `orders.order_total`, never from the browser.

## Configuration (env)

| Var | Default | Notes |
|---|---|---|
| `STRIPE_SECRET_KEY` | required | `sk_test_…`. Use a restricted key in prod. Never commit it. |
| `STRIPE_PUBLISHABLE_KEY` | required | `pk_test_…` |
| `STRIPE_WEBHOOK_SECRET` | required | `whsec_…` (Dashboard endpoint or `stripe listen`) |
| `STRIPE_API_BASE` | Stripe | `http://localhost:12111` for stripe-mock |
| `PAYMENTS_CURRENCY` | `usd` | ⚠️ must be a 2-decimal currency; amounts are `order_total × 100` |
| `PAYMENTS_CAPTURE` | `automatic` | `manual` = authorize now (199), capture later (002) |
| `PAYMENTS_BIND` | `0.0.0.0:8080` | |
| `DATABASE_URL` | unset | Postgres; migrations auto-applied. Unset → in-memory store (dev only) |
| `RUST_LOG` | `info` | JSON logs |

Webhook events to enable on the Stripe endpoint: `payment_intent.succeeded`, `payment_intent.payment_failed`,
`payment_intent.processing`, `payment_intent.canceled`, `payment_intent.requires_action`,
`payment_intent.amount_capturable_updated`, `charge.refunded`, `charge.dispute.created`, `charge.dispute.closed`.

## Stripe → ZPAY status

Source: `crates/payments/src/status.rs`. Fixtures: `crates/payments/tests/fixtures/*.json`.

| Stripe | ZPAY | Meaning (`lib/ZPAY.pm`) |
|---|---|---|
| `succeeded` (automatic capture) | 001 | Paid, instant capture |
| `succeeded` (manual capture) | 002 | Paid, delayed capture |
| `requires_capture` | 199 | Pending capture |
| `processing` | 120 | Pending clearance |
| `requires_action` / `requires_confirmation` | 150 | Waiting (3DS etc.) |
| `requires_payment_method`, no error | 101 | Waiting for payment |
| decline `insufficient_funds` / `expired_card` / `incorrect_cvc` / `fraudulent` / `incorrect_number` / `processing_error` / other | 204 / 203 / 207 / 206 / 208 / 250 / 200 | Denied |
| `canceled` | 603 | Void, cancelled by gateway |
| `charge.refunded` | 303 | Returned, refund acknowledged |
| `charge.dispute.created` | 400 | Review |
| `charge.dispute.closed` (lost) | 301 | Returned by customer |

**Forward-only.** Stripe does not guarantee event order. The status only moves to a higher category:
open (1xx/2xx/9xx) → paid (0xx) → review (4xx) → returned or void (3xx/6xx), which are terminal.
A late `processing` never overwrites `succeeded`. Events are de-duplicated on `event.id`.

## Schema

`migrations/20261209000100_payments_stripe.sql` creates the `payments` schema, which keeps the
`public` = `schema.sql` parity test intact:
- `payments.stripe_intents`: intent → `(mid, orderid)`, amount, currency, last status. `ORDERS.PAID_TXN`
  is `varchar(20)`, and Stripe ids do not fit in it.
- `payments.stripe_events`: webhook de-dup.

## Frontend (anycommerce)

Install `@stripe/stripe-js`. Use the Express Checkout Element for the wallet buttons. Add the Payment Element
too if you want a card form.

```js
import { loadStripe } from '@stripe/stripe-js';

const cfg = await (await fetch('/v1/payments/config')).json();
const stripe = await loadStripe(cfg.publishable_key);
const { client_secret } = await (await fetch('/v1/payments/intents', {
  method: 'POST', headers: { 'content-type': 'application/json' },
  body: JSON.stringify({ mid, orderid }),
})).json();

const elements = stripe.elements({ clientSecret: client_secret });
const express = elements.create('expressCheckout');      // Apple Pay, Google Pay, Link
express.mount('#express-checkout');
elements.create('payment').mount('#payment-element');    // optional card form

async function pay() {
  const { error } = await stripe.confirmPayment({
    elements, confirmParams: { return_url: `${location.origin}/order/${orderid}/status` },
  });
  if (error) showError(error.message); // the order status itself comes from the webhook, not from here
}
express.on('confirm', pay);
```

Wallet buttons only render on HTTPS, on a **registered domain**, and in a browser or device that has a wallet
set up. Apple Pay needs Safari or iOS. Google Pay needs Chrome with a saved card.

## Apple Pay and Google Pay setup (manual steps)

1. Dashboard → Settings → Payment methods: enable **Apple Pay** and **Google Pay**.
2. Register every storefront domain and subdomain (for example `shop.example.com` and `www.example.com`):
   `STRIPE_SECRET_KEY=sk_… just payments-register-domain shop.example.com`, or use Dashboard →
   Settings → Payment method domains. A live-mode registration also covers sandboxes. Stripe performs
   Apple merchant validation, so you need no Apple Merchant ID or CSR.
3. Local testing needs an HTTPS domain, for example from ngrok, registered in the sandbox.

## Local development

```sh
just payments-deps            # stripe-mock :12111 + postgres :55433
export DATABASE_URL=postgres://postgres:pw@127.0.0.1:55433/crk
just rust-ci                  # fmt, clippy pedantic, unit + route tests
just payments-test-int        # stripe-mock + Postgres integration tests
just payments-listen          # stripe CLI: forward test webhooks, prints whsec_…
just payments-run
```

Test cards: `4242 4242 4242 4242` succeeds, `4000 0000 0000 9995` declines with insufficient funds (→ 204).

## Legacy gateways (`lib/ZPAY/`)

Stripe supersedes these. They are listed here for removal, and none were deleted in this change.

| Module | Status of the provider/API | Recommendation |
|---|---|---|
| `FEEFIGHTERS` (Samurai) | Service shut down (2012) | Remove |
| `SKIPJACK` | Acquired by Elavon, API retired | Remove |
| `ECHO` | ECHO Inc. NVP API defunct | Remove |
| `PAYLEAP` | Stub (69 lines), provider defunct | Remove |
| `AMZPAY` | Amazon Simple Pay / FPS retired (2015) | Remove (Amazon Pay is available via Stripe) |
| `LINKPOINT` | First Data LinkPoint API EOL; bundled `lpperl` | Remove |
| `PAYPALWP` / `PAYPAL` | Website Payments Standard, NVP; callbacks point at dead zoovy hosts | Remove; PayPal is available as a Stripe payment method where supported |
| `PAYPALEC` | Classic Express Checkout NVP (deprecated) | Remove, or replace with Stripe PayPal |
| `PAYFLOW` | Payflow Pro is legacy but still operating | Remove unless a merchant depends on it |
| `AUTHORIZENET` | AIM API is deprecated; the company is active | Remove unless a merchant depends on it |
| `GIFTCARD`, `POINTS`, `MANUAL` | Internal tenders | Keep; port separately |
| `TESTING` | Test gateway (codes 030/130/230/330/430/630) | Replace with stripe-mock |
| Google Checkout (codes 011/111/311/411/611/911) | Shut down in 2013 | Remove the code paths |

## Known gaps

- ⚠️ Only the `ORDERS` status columns are updated. Perl `CART2` also keeps payment records in `ORDERS.YAML`.
  Until the cart is ported, the Perl UI shows the status code but no Stripe payment line.
- Single platform Stripe account. Per-merchant accounts (the legacy model stored gateway creds per merchant)
  → Stripe Connect, a later step.
- Zero-decimal currencies (JPY, KRW) are not supported (see `PAYMENTS_CURRENCY`).
- Refund and capture are not exposed as routes yet. Use the Dashboard. The webhooks keep the status in sync.
