## Demo flow: list products → add the first variant → address + email → cheapest rate → (code) → checkout → intent.
extends Control

@export var giveaway_code := ""  # e.g. "FREETOY" (docs/app4dog-giveaway.md)
@export var email := "player@example.com"
@onready var out: RichTextLabel = $Out

func log_line(s: String) -> void:
	out.append_text(s + "\n")
	print(s)

func _ready() -> void:
	for a in OS.get_cmdline_user_args():  # godot --path . -- --code=FREETOY --email=… --api=http://… --shop=localhost
		if a.begins_with("--code="): giveaway_code = a.trim_prefix("--code=")
		if a.begins_with("--api="): Shop.base_url = a.trim_prefix("--api=")
		if a.begins_with("--email="): email = a.trim_prefix("--email=")
		if a.begins_with("--shop="): Shop.shop_domain = a.trim_prefix("--shop=")
		if a.begins_with("--issuer="): ShopAuth.issuer = a.trim_prefix("--issuer=")
		if a.begins_with("--client-id="): ShopAuth.client_id = a.trim_prefix("--client-id=")
		if a.begins_with("--project-id="): ShopAuth.project_id = a.trim_prefix("--project-id=")
	if ShopAuth.issuer != "":  # Zitadel device grant; else guest checkout
		ShopAuth.user_code.connect(func(code, uri, _full): log_line("sign in at %s with code %s" % [uri, code]))
		var s := await ShopAuth.sign_in()
		if not s.ok:
			return log_line("sign-in failed: %s" % s.error)
		var me := await Shop.me()
		if me.ok:
			email = me.body.email
		log_line("signed in as %s" % (email if me.ok else "? (%d)" % me.status))
	var r := await Shop.products()
	if not r.ok:
		return log_line("products failed: %s" % r.body)
	for p in r.body.items:
		log_line("%s  %s" % [p.title, Shop.fmt(p.variants[0].price)])
	if r.body.items.is_empty():
		return log_line("no products")
	var variant: String = r.body.items[0].variants[0].id
	var cart := await Shop.cart_create()
	var id: String = cart.body.id
	await Shop.cart_add(id, variant, 1)
	await Shop.cart_update(id, {"email": email, "shipping_address": {
		"first_name": "Rex", "last_name": "Dog", "line1": "1 Bark St", "city": "Austin",
		"region": "TX", "postal_code": "78701", "country": "US"}})
	var rates := await Shop.shipping_rates(id)
	if rates.ok and not rates.body.is_empty():
		var best: Dictionary = rates.body[0]
		for q in rates.body:
			if q.price.amount_minor < best.price.amount_minor:
				best = q
		await Shop.cart_update(id, {"shipping_rate_id": best.rate_id})
		log_line("shipping: %s %s" % [best.name, Shop.fmt(best.price)])
	if giveaway_code != "":
		var c := await Shop.apply_code(id, giveaway_code)
		log_line("code: %s" % ("applied" if c.ok else c.body.error.message))
	var o := await Shop.checkout(id)
	if not o.ok:
		return log_line("checkout failed: %s" % o.body)
	log_line("order #%d total %s (%s)" % [o.body.number, Shop.fmt(o.body.total), o.body.financial_status])
	if o.body.financial_status == "pending":
		var pi := await Shop.payment_intent(o.body.id, id)
		log_line("payment intent: %s" % ("ready" if pi.ok else str(pi.status)))
