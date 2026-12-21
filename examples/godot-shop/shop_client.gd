## CommerceRack storefront API client (autoload `Shop`). One HTTPRequest per call; every call returns
## `{ "ok": bool, "status": int, "body": Variant }`; errors carry `body.error.{code,message}`.
## Money is always `{amount_minor: int, currency: String}`: never floats.
extends Node

## API origin (no trailing slash). Web export: must be same-origin or listed in CRK_CORS_ORIGINS.
@export var base_url := "http://localhost:8080"
## Tenant: the shop's domain (X-Shop-Domain), e.g. "shop.app4.dog"; demo shop = "localhost".
@export var shop_domain := "localhost"
## Optional customer bearer: a `crk_` session (POST /auth/login) or a Zitadel JWT.
## When the `ShopAuth` autoload (zitadel_auth.gd) is signed in, its (auto-refreshed) token wins.
var token := ""

const SF := "/storefront/api/v1"

func call_api(method: int, path: String, body: Variant = null) -> Dictionary:
	var req := HTTPRequest.new()
	add_child(req)
	var headers := PackedStringArray(["X-Shop-Domain: " + shop_domain, "Accept: application/json"])
	var bearer := token
	var auth := get_node_or_null("/root/ShopAuth")
	if auth != null and auth.access_token != "":
		bearer = await auth.fresh_token()
	if bearer != "":
		headers.append("Authorization: Bearer " + bearer)
	var data := ""
	if body != null:
		headers.append("Content-Type: application/json")
		data = JSON.stringify(body)
	var err := req.request(base_url + SF + path, headers, method, data)
	if err != OK:
		req.queue_free()
		return {"ok": false, "status": 0, "body": {"error": {"code": "transport", "message": error_string(err)}}}
	var res: Array = await req.request_completed  # [result, status, headers, body]
	req.queue_free()
	var status: int = res[1]
	var text: String = (res[3] as PackedByteArray).get_string_from_utf8()
	var parsed: Variant = JSON.parse_string(text) if text != "" else null
	return {"ok": status >= 200 and status < 300, "status": status, "body": parsed}

# --- signed-in customer (Zitadel bearer or crk_ session) -----------------------
func me() -> Dictionary: return await call_api(HTTPClient.METHOD_GET, "/customers/me")  # 422: IdP email unverified

# --- catalog ---------------------------------------------------------------
func shop() -> Dictionary: return await call_api(HTTPClient.METHOD_GET, "/shop")
func products(q := "", after := "") -> Dictionary:
	var qs := "?limit=50"
	if q != "": qs += "&q=" + q.uri_encode()
	if after != "": qs += "&after=" + after
	return await call_api(HTTPClient.METHOD_GET, "/products" + qs)  # body: {items, next}
func product(handle: String) -> Dictionary: return await call_api(HTTPClient.METHOD_GET, "/products/" + handle.uri_encode())

# --- cart → checkout --------------------------------------------------------
func cart_create() -> Dictionary: return await call_api(HTTPClient.METHOD_POST, "/carts")
func cart_add(cart_id: String, variant_id: String, qty := 1) -> Dictionary:
	return await call_api(HTTPClient.METHOD_POST, "/carts/%s/lines" % cart_id, {"variant_id": variant_id, "quantity": qty})
## patch keys: email, shipping_address {first_name,last_name,line1,city,region,postal_code,country}, shipping_rate_id
func cart_update(cart_id: String, patch: Dictionary) -> Dictionary:
	return await call_api(HTTPClient.METHOD_PATCH, "/carts/" + cart_id, patch)
func shipping_rates(cart_id: String) -> Dictionary:
	return await call_api(HTTPClient.METHOD_GET, "/carts/%s/shipping_rates" % cart_id)  # [{rate_id,name,price}]
func apply_code(cart_id: String, code: String) -> Dictionary:
	return await call_api(HTTPClient.METHOD_POST, "/carts/%s/discount_codes" % cart_id, {"code": code})
func checkout(cart_id: String) -> Dictionary:
	return await call_api(HTTPClient.METHOD_POST, "/carts/%s/checkout" % cart_id)  # 201 Order
## Stripe PaymentIntent for what the order still owes → {client_secret, amount_minor, currency}.
## Confirm it with Stripe.js / a native Stripe SDK (docs/godot-client.md §Payment); 404 if payments are off.
## Guests prove ownership with the cart the order came from (an order id alone → 404);
## a signed-in player (Bearer token) may pass cart_id = "".
func payment_intent(order_id: String, cart_id: String) -> Dictionary:
	var body := {"order_id": order_id}
	if cart_id != "":
		body["cart_id"] = cart_id
	return await call_api(HTTPClient.METHOD_POST, "/payments/intents", body)

static func fmt(m: Dictionary) -> String:
	# display only; assumes 2-decimal currencies (JPY etc.: use the wasm core's Money::format)
	var a: int = m.get("amount_minor", 0)
	return "%s %d.%02d" % [m.get("currency", ""), a / 100, absi(a) % 100]
