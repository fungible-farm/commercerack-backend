# App4.Dog: free IoT dog toy, shopper pays shipping & handling

Requirement: give a toy away; the shopper pays only shipping and handling (S&H).

## Verdict

Supported as of this branch. Before it, discount codes applied to the **whole cart**, so a "free toy" code was a
blank cheque on any product. Fix (`20261215000100_discount_products.sql`): discount codes take `product_ids`; the
code prices only those products' lines. With `kind: fixed, value: <toy price>` exactly **one toy** is free;
extra toys and other products are paid. Test: `giveaway_toy_free_shipping_charged` (`crates/api/tests/api.rs`,
fixture `crates/api/tests/fixtures/giveaway.json`).

Abuse limits (`20261220000100_discount_once_per_address.sql`): one toy per canonical email **and** per shipping
address; alias emails and a second inbox at the same address are refused, also when checkouts race.

| Need | Mechanism | Already existed? |
|---|---|---|
| Toy free | fixed discount = toy price, `product_ids: [toy]` | scoping is new |
| S&H charged | flat shipping rate "Shipping & handling"; discount → shipping order means `free_over_minor` sees the *discounted* subtotal (0), so S&H is never waived by a threshold | yes |
| Pay S&H by card / Apple Pay / Google Pay | order total = S&H (+ tax if `shipping_taxable`); `POST /payments/intents` charges `total − paid` | yes |
| One per person | `once_per_customer: true`, keyed on the **canonical** email (`email_key`: lowercase, `+tag` stripped, Gmail/Googlemail dots, via the `structured-email-address` crate). Redemptions recorded before that (raw email) are rewritten once at startup (`repo::backfill_once_keys`, marker `data_migrations`) | canonical key is new |
| One per household | `once_per_address: true`, keyed on `address_key` = `COUNTRY\|POSTCODE\|street line` (Unicode: NFKC, case-folded, look-alike letters mapped by UTS 39 skeleton, so non-Latin streets keep their letters; `Street`→`st` etc., name/line2/city ignored); own unique index. A street line with nothing left → code refused | new |
| Stock cap | `usage_limit` = toys available; row-locked, never exceeded | yes |
| Campaign window | `starts_at` / `ends_at` | yes |
| Unpaid orders release the toy | worker cancels unpaid orders after `CRK_ORDER_PENDING_TTL` (30m), gives the code use back | yes |

Why fixed, not 100 %: a 100 % code scoped to the toy would make *every* toy in the cart free. Fixed = one unit.

## Setup (admin API, exact calls)

Runnable: `just giveaway-seed <shop-handle> <owner-email>` (`scripts/giveaway-seed.sh`, env `CRK_OWNER_PASSWORD`).

```sh
A=https://api.internal/admin/api/v1
TOKEN=$(curl -s $A/auth/login -H 'content-type: application/json' \
  -d '{"shop":"app4dog","email":"ops@app4.dog","password":"…"}' | jq -r .token)
H=(-H "authorization: Bearer $TOKEN" -H 'content-type: application/json')

# 1. toy at its real price (keeps order/accounting honest; stock = giveaway quantity)
curl -s $A/products "${H[@]}" -d '{"title":"App4.Dog IoT Tug Toy","status":"active","options":[{"name":"Color","values":["Orange"]}],
  "variants":[{"sku":"A4D-TUG-OR","price_minor":4900,"options":["Orange"],"inventory_quantity":100,"weight_g":350}]}'   # → .id = TOY
# 2. S&H
curl -s $A/shipping_zones "${H[@]}" -d '{"name":"US","countries":["US"]}'                                             # → .id = ZONE
curl -s $A/shipping_rates "${H[@]}" -d '{"zone_id":"'$ZONE'","name":"Shipping & handling","kind":"flat","price_minor":995}'
# 3. the code
curl -s $A/discount_codes "${H[@]}" -d '{"code":"FREETOY","kind":"fixed","value":4900,"product_ids":["'$TOY'"],
  "once_per_customer":true,"once_per_address":true,"usage_limit":100,"ends_at":"2027-03-31T00:00:00Z"}'
```

Changing the toy price later? Update the code's `value` too (`PUT /discount_codes/{id}`), or the toy stops being
fully free (lower value) or the cap is just the toy line (higher value: capped at the toy lines' subtotal).

## Shopper flow (storefront API, header `X-Shop-Domain: shop.app4.dog`)

```text
POST  /storefront/api/v1/carts                                → {id}
POST  /storefront/api/v1/carts/{id}/lines            {variant_id: TOY_VARIANT, quantity: 1}
PATCH /storefront/api/v1/carts/{id}                  {email, shipping_address{…, country:"US"}}
GET   /storefront/api/v1/carts/{id}/shipping_rates   → [{rate_id, name:"Shipping & handling", price}]
PATCH /storefront/api/v1/carts/{id}                  {shipping_rate_id}
POST  /storefront/api/v1/carts/{id}/discount_codes   {code:"FREETOY"}   → totals {subtotal 4900, discount 4900, shipping 995, total 995}
POST  /storefront/api/v1/carts/{id}/checkout         → 201 Order {total 995, financial_status:"pending"}
POST  /storefront/api/v1/payments/intents            {order_id, cart_id} → {client_secret, amount_minor: 995}
      Stripe.js / native SDK confirms → webhook → order "paid" → worker emails confirmation
```

Verified: Godot example (`examples/godot-shop`) run headless against a local API + `stripe/stripe-mock`: order
`#1003 total USD 9.95 (pending)`, PaymentIntent `995`; a second run with the same email got
"discount code already used by this customer" and paid 58.95.

Error cases the client should show: 422 "discount code applies to no item in the cart" (no toy in cart),
"… already used by this customer", "… already used for this shipping address", "… usage limit reached"
(giveaway exhausted), "… has expired". The same two "already used" reasons come back as 409 from checkout when
two orders race; the unique indexes on `discount_redemptions` decide, so exactly one wins.

## Gaps / risks

- Alias emails (`rex+1@…`, `R.E.X@gmail.com`) collide with the original (tests: `once_keys.json`,
  `giveaway_toy_free_shipping_charged`). A second inbox at the same street address is caught by
  `once_per_address`. Residual: a new inbox **and** a different street address (e.g. a neighbour's) still
  works; stopping that needs identity (logged-in App4.Dog account / device attestation) in the game backend.
- `address_key` is heuristic (no geocoding): "1 Bark St" = "1, BARK street", but "One Bark St" differs.
  Legit households sharing an address get one toy, by design.
- No separate "handling fee" line: S&H is one shipping rate. Carrier-calculated rates are "not yet".
- Tax: if the zone has a tax rate with `shipping_taxable`, tax is charged on S&H. Intended in most US states; check.
- Stripe minimum charge (USD 0.50) is far below S&H; a 0 total (free S&H) would be marked paid at checkout without Stripe.
