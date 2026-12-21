## Headless test: device grant → bearer on storefront → refresh → revoked refresh signs out.
## `just godot-sso-test` (starts tests/stub_idp.py). Exit code 0 = pass.
extends SceneTree

var failures := 0

func check(cond: bool, what: String) -> void:
	print(("ok   " if cond else "FAIL ") + what)
	if not cond:
		failures += 1

func _initialize() -> void:
	_run.call_deferred()

func _run() -> void:
	var base := "http://127.0.0.1:%s" % OS.get_environment("STUB_PORT")
	var auth: Node = root.get_node("ShopAuth")  # autoloads (project.godot) load under --script too
	auth.issuer = base + "/"  # trailing slash tolerated
	auth.client_id = "godot-app"
	auth.project_id = "p1"
	var shop: Node = root.get_node("Shop")
	shop.base_url = base
	shop.shop_domain = "shop.test"

	var codes := []
	auth.user_code.connect(func(c, _u, uc): codes.append([c, uc]))
	var r: Dictionary = await auth.sign_in()
	check(r.ok, "sign_in ok after authorization_pending (%s)" % r.error)
	check(codes == [["ABCD-EFGH", base + "/device?user_code=ABCD-EFGH"]], "user_code emitted once with QR uri")
	check(auth.access_token == "at1" and auth.refresh_token == "rt1", "tokens stored")

	# at1 expires within the 60 s skew → Shop refreshes to at2 before calling the API
	var me: Dictionary = await shop.me()
	check(me.ok and me.body.email == "rex@app4.dog", "storefront got refreshed Zitadel bearer (%s)" % me.status)
	check(auth.refresh_token == "rt2", "rotated refresh token kept")

	# Zitadel revoked the grant → invalid_grant → signed out, API falls back to guest
	var out := [false]
	auth.signed_out.connect(func(): out[0] = true)
	var rr: Dictionary = await auth.refresh()
	check(not rr.ok and rr.error == "invalid_grant", "revoked refresh rejected")
	check(out[0] and auth.access_token == "" and not auth.signed_in_now(), "signed out on invalid_grant")
	var anon: Dictionary = await shop.me()
	check(anon.status == 401, "no bearer after sign-out")

	# issuer mix-up: same server, but its discovery names a different issuer string
	var evil: Node = load("res://zitadel_auth.gd").new()
	evil.issuer = base.replace("127.0.0.1", "localhost")
	evil.client_id = "godot-app"
	root.add_child(evil)
	var e: Dictionary = await evil.sign_in()
	check(not e.ok and e.error == "issuer_mismatch", "issuer mismatch refused (%s)" % e.error)

	print("%d failure(s)" % failures)
	quit(1 if failures > 0 else 0)
