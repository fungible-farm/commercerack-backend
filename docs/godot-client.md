# Godot client guide (App4.Dog)

## Is this a Shopify-like integration framework?

Yes, headless. A greenfield Rust commerce API (no Perl, no legacy compatibility) with two REST surfaces and a
published OpenAPI 3 spec:

| Surface | Auth | Use from a game |
|---|---|---|
| `/storefront/api/v1` | none (tenant via `X-Shop-Domain`), optional customer bearer | browse, cart, discount codes, checkout, Stripe PaymentIntent |
| `/admin/api/v1` | staff session / API key | **never in a client**: catalog, shipping, discounts, fulfilment (server or ops tools only) |
| `/openapi.json`, `/docs` | – | generate clients (`just openapi`) |

Multi-tenant (one DB, many shops), Stripe cards + Apple Pay + Google Pay, transactional email. It is not a hosted
SaaS or plugin platform: no app store, no outgoing webhooks yet (outbox exists). Full reference: `docs/api.md`.

## Option A: GDScript + `HTTPRequest` (start here)

`examples/godot-shop/` is a runnable Godot 4.3 project: autoload `Shop` (`shop_client.gd`, ~80 lines), optional
autoload `ShopAuth` (`zitadel_auth.gd`, Zitadel sign-in) + a demo scene that lists products, adds one, sets address + email, picks the cheapest rate, applies a code, checks out and
creates a PaymentIntent.

```sh
just up && CRK_OWNER_PASSWORD=… just demo-shop          # API on :8080, shop on domain localhost
CRK_OWNER_PASSWORD=… just giveaway-seed demo owner@example.com
GODOT=/path/to/godot just godot-shop                     # headless run, prints the order
```

Verified output (Godot 4.3 headless, local API, stripe-mock):

```text
App4.Dog IoT Tug Toy  USD 49.00
shipping: Shipping & handling USD 9.95
code: applied
order #1003 total USD 9.95 (pending)
payment intent: ready
```

Core of the client:

```gdscript
func call_api(method: int, path: String, body: Variant = null) -> Dictionary:
	var req := HTTPRequest.new(); add_child(req)
	var headers := PackedStringArray(["X-Shop-Domain: " + shop_domain, "Accept: application/json"])
	if body != null: headers.append("Content-Type: application/json")
	req.request(base_url + "/storefront/api/v1" + path, headers, method, JSON.stringify(body) if body != null else "")
	var res: Array = await req.request_completed   # [result, status, headers, body]
	req.queue_free()
	return {"ok": res[1] >= 200 and res[1] < 300, "status": res[1],
		"body": JSON.parse_string(res[3].get_string_from_utf8())}
```

### Sign-in (Zitadel, unified with app4.dog)

Autoload `ShopAuth` (`zitadel_auth.gd`) runs the OAuth device grant: the player scans a QR / enters a code on
their phone, already signed in to app4.dog via Zitadel's own session, and the game gets a Zitadel JWT that
`Shop` sends as `Authorization: Bearer` (refreshed before expiry). Signed-in orders attach to the same customer
as shop.app4.dog. Details + Zitadel app settings: `docs/zitadel-sso.md` §Clients.

```gdscript
ShopAuth.issuer = "https://auth.app4.dog"; ShopAuth.client_id = "…"; ShopAuth.project_id = "…"
ShopAuth.user_code.connect(func(code, uri, full): show_qr(full, code))
if (await ShopAuth.sign_in()).ok:
	var me := await Shop.me()   # 422 → email not verified at the IdP
```

Web export: the device grant works there too, but PKCE in the browser (e.g. `oidc-client-ts` via
`JavaScriptBridge`, as the Vue storefront does) reuses the Zitadel cookie without a code; desktop can also use
loopback PKCE. Neither is in the example.

Rules: money is `{amount_minor: int, currency}` (never float); keep the cart id (persist it in `user://`) and
re-`GET /carts/{id}` after every change, the server re-prices everything; treat 409 at checkout (stock or code
changed) as "refresh cart and retry".

## Option B: godot-rust (gdext) reusing the Rust core

Use when the game is already Rust-heavy. `anycommerce/wasm-api` (`anycommerce-wasm`) is a pure Rust crate
(`crate-type = ["cdylib", "rlib"]`; wasm-bindgen only on `wasm32`) with `Money` (format/parse/checked math),
quantity validation, cart summary and the checkout state machine (`checkout::apply(state, Event)`). Link it as an
rlib from a gdext extension; do the HTTP in Godot (`HTTPRequest`) or with `reqwest` (native only).

```toml
[dependencies]
godot = "0.5"   # 0.5.6 latest stable at time of writing
anycommerce-wasm = { git = "https://github.com/fungible-farm/anycommerce", branch = "…", package = "anycommerce-wasm" }
```

```rust
use godot::prelude::*;
use anycommerce_wasm::{Money, checkout};

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
struct ShopCore;

#[godot_api]
impl ShopCore {
    /// "USD", 995 → "$9.95" (same formatting as the web storefront)
    #[func]
    fn format_money(amount_minor: i64, currency: GString) -> GString {
        Money::new(amount_minor, currency.to_string()).format().map(|s| s.into()).unwrap_or_default()
    }
}
```

Expose only pure logic this way; the API stays the source of truth for prices, stock and discounts. Not compiled
in this repo (no gdext project here): treat the snippet as a sketch and pin the gdext version you build against.

## Web export caveats

- **CORS**: a web export calls the API from the page origin. Same-origin is simplest (serve the game from the
  storefront nginx origin, which proxies `/storefront`); otherwise add the game origin to `CRK_CORS_ORIGINS`.
  `X-Shop-Domain`, `Authorization`, `Content-Type` are allowed headers.
- Use HTTPS on both sides (mixed content is blocked).
- GDScript-only exports need nothing special. **gdext on web is experimental**: nightly Rust + `-Zbuild-std`,
  target `wasm32-unknown-emscripten`, emsdk matching the Godot templates (3.1.74 for 4.3+), feature
  `api-custom`, `experimental-wasm` (or `experimental-wasm-nothreads`), *Extensions Support* on at export;
  threaded builds need cross-origin isolation (COOP/COEP headers) on the host. Source:
  [godot-rust book, Export to Web](https://godot-rust.github.io/book/toolchain/export-web.html).
- `anycommerce-wasm` built by wasm-pack (`wasm32-unknown-unknown`) is a separate JS module: in a web export call it
  through `JavaScriptBridge`, or compile it into the gdext side module instead (emscripten target).

## Payment

The API creates the PaymentIntent (`client_secret`); the client must confirm it with Stripe:

| Platform | How |
|---|---|
| Web export | host page loads Stripe.js; GDScript passes `client_secret` via `JavaScriptBridge.eval`/callbacks to `stripe.confirmPayment` (Express Checkout Element for Apple/Google Pay, `docs/payments.md`) |
| Capacitor-wrapped web app | same Stripe.js flow in the WebView, or a native Stripe Capacitor plugin for Apple/Google Pay sheets |
| Native desktop/mobile Godot | no official Stripe SDK for Godot: open a web pay page in the browser/WebView, or a Godot Android/iOS plugin wrapping the Stripe SDKs |

Order becomes `paid` only via the signed Stripe webhook: poll `GET /carts/{id}/order` (or the customer's orders)
after confirmation. A zero total (100 % discount, free shipping) is `paid` at checkout with no intent.

## Capacitor (App4.Dog web app)

- The WebView origin is not the shop domain: always send `X-Shop-Domain` (the Vue client already does,
  `VITE_SHOP_DOMAIN`).
- Add the app origins to `CRK_CORS_ORIGINS`. Capacitor defaults: iOS `capacitor://localhost`, Android
  `https://localhost` (Capacitor 6+; `http://localhost` on older or `androidScheme: "http"`); custom
  `server.hostname` changes them. Alternatively use Capacitor's native HTTP plugin (`CapacitorHttp`), which bypasses
  browser CORS. Source: [Ionic CORS FAQ](https://ionicframework.com/docs/faq/cors).
- Apple Pay inside a WebView requires the payment method domain registered with Stripe and Apple's WKWebView
  rules; the native Stripe plugin path avoids both.
- Rate limits key on client IP: mobile carriers NAT many users behind one IPv4, so keep code/login limits generous
  (`CRK_RATE_CODES_PER_MIN`).

## Giveaway

See `docs/app4dog-giveaway.md` (free toy, shopper pays shipping & handling).
