## Zitadel sign-in for the game (autoload `ShopAuth`): OAuth 2.0 Device Authorization Grant (RFC 8628).
## No browser inside the game: the player opens `verification_uri` on a phone (QR) and enters `user_code`.
## The resulting Zitadel JWT access token is the storefront bearer as-is (backend docs/zitadel-sso.md).
## Every call returns `{ "ok": bool, "error": String }`; tokens live in memory only.
extends Node

## Shown to the player: render `user_code` + a QR of `verification_uri_complete`.
signal user_code(code: String, verification_uri: String, verification_uri_complete: String)
signal signed_in
signal signed_out

## Zitadel issuer, e.g. "https://auth.app4.dog" (must match the backend's CRK_OIDC_ISSUER / shop issuer).
@export var issuer := ""
## Zitadel *Native* app with grant types Device Code + Refresh Token and access token type JWT.
@export var client_id := ""
## Zitadel project id → `urn:zitadel:iam:org:project:id:<id>:aud` so `aud` contains the project.
@export var project_id := ""
## Refresh this many seconds before `exp`.
@export var refresh_skew_secs := 60

var access_token := ""
var refresh_token := ""
var expires_at := 0.0  # unix seconds
var _endpoints := {}

const DEVICE_GRANT := "urn:ietf:params:oauth:grant-type:device_code"

func scope() -> String:
	var s := "openid email profile offline_access"  # offline_access → refresh_token
	if project_id != "":
		s += " urn:zitadel:iam:org:project:id:%s:aud" % project_id
	return s

func signed_in_now() -> bool:
	return access_token != "" and Time.get_unix_time_from_system() < expires_at

## Device grant: request a code, emit `user_code`, poll the token endpoint until the player approves.
func sign_in() -> Dictionary:
	var d := await _discover()
	if not d.ok:
		return d
	var r := await _post_form(_endpoints.device_authorization_endpoint, {"client_id": client_id, "scope": scope()})
	if not r.ok:
		return {"ok": false, "error": _err(r)}
	var b: Dictionary = r.body
	user_code.emit(b.user_code, b.verification_uri, b.get("verification_uri_complete", b.verification_uri))
	var interval: float = max(float(b.get("interval", 5)), 1.0)
	var deadline := Time.get_unix_time_from_system() + float(b.get("expires_in", 300))
	while Time.get_unix_time_from_system() < deadline:
		await get_tree().create_timer(interval).timeout
		var t := await _post_form(_endpoints.token_endpoint, {
			"grant_type": DEVICE_GRANT, "device_code": b.device_code, "client_id": client_id})
		if t.ok:
			_store(t.body)
			signed_in.emit()
			return {"ok": true, "error": ""}
		match _err(t):
			"authorization_pending":
				pass
			"slow_down":
				interval += 5.0  # RFC 8628 §3.5
			var e:  # access_denied, expired_token, …
				return {"ok": false, "error": e}
	return {"ok": false, "error": "expired_token"}

## Access token for `Shop.call_api`, refreshed shortly before expiry; "" when signed out.
func fresh_token() -> String:
	if access_token == "":
		return ""
	if Time.get_unix_time_from_system() >= expires_at - refresh_skew_secs:
		var r := await refresh()
		if not r.ok:
			return ""
	return access_token

func refresh() -> Dictionary:
	if refresh_token == "":
		sign_out()
		return {"ok": false, "error": "no_refresh_token"}
	var d := await _discover()
	if not d.ok:
		return d
	var t := await _post_form(_endpoints.token_endpoint, {
		"grant_type": "refresh_token", "refresh_token": refresh_token, "client_id": client_id})
	if not t.ok:
		var e := _err(t)
		if e == "invalid_grant":  # revoked / user removed in Zitadel
			sign_out()
		return {"ok": false, "error": e}
	_store(t.body)
	return {"ok": true, "error": ""}

## Local sign-out. (Zitadel's global session ends via the web end_session; revoke refresh tokens there.)
func sign_out() -> void:
	access_token = ""
	refresh_token = ""
	expires_at = 0.0
	signed_out.emit()

func _store(b: Dictionary) -> void:
	access_token = b.access_token
	refresh_token = b.get("refresh_token", refresh_token)  # rotated tokens replace the old one
	expires_at = Time.get_unix_time_from_system() + float(b.get("expires_in", 3600))

func _discover() -> Dictionary:
	if not _endpoints.is_empty():
		return {"ok": true, "error": ""}
	var r := await _request(HTTPClient.METHOD_GET, issuer.trim_suffix("/") + "/.well-known/openid-configuration", "", [])
	if not r.ok or typeof(r.body) != TYPE_DICTIONARY or not r.body.has("device_authorization_endpoint"):
		return {"ok": false, "error": "discovery_failed"}
	if r.body.get("issuer", "") != issuer.trim_suffix("/"):  # mix-up defence, same check as the backend
		return {"ok": false, "error": "issuer_mismatch"}
	_endpoints = r.body
	return {"ok": true, "error": ""}

func _post_form(url: String, form: Dictionary) -> Dictionary:
	var parts := PackedStringArray()
	for k in form:
		parts.append("%s=%s" % [k, String(form[k]).uri_encode()])
	return await _request(HTTPClient.METHOD_POST, url, "&".join(parts), ["Content-Type: application/x-www-form-urlencoded"])

func _request(method: int, url: String, data: String, headers: Array) -> Dictionary:
	var req := HTTPRequest.new()
	add_child(req)
	headers.append("Accept: application/json")
	var err := req.request(url, PackedStringArray(headers), method, data)
	if err != OK:
		req.queue_free()
		return {"ok": false, "status": 0, "body": {"error": "transport"}}
	var res: Array = await req.request_completed
	req.queue_free()
	var text: String = (res[3] as PackedByteArray).get_string_from_utf8()
	var body: Variant = JSON.parse_string(text) if text != "" else null
	return {"ok": res[1] >= 200 and res[1] < 300, "status": res[1], "body": body}

static func _err(r: Dictionary) -> String:
	if typeof(r.body) == TYPE_DICTIONARY and r.body.has("error"):
		return str(r.body.error)
	return "http_%d" % r.status
