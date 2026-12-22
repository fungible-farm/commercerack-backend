"""Stub Zitadel (device grant + refresh) and storefront /customers/me for tests/device_grant_test.gd.

Run: python3 -I stub_idp.py PORT. Stdlib only; test-only, never deploy.
Script: device code → 1× authorization_pending → at1 (expires_in=30 < skew 60, so the client refreshes at once
) → refresh rt1 → at2/rt2 → refresh rt2 → invalid_grant (revoked).
"""
import json
import sys
import urllib.parse
from http.server import BaseHTTPRequestHandler, HTTPServer

PORT = int(sys.argv[1])
ISS = f"http://127.0.0.1:{PORT}"
state = {"polls": 0}


class H(BaseHTTPRequestHandler):
    def log_message(self, *a):  # quiet
        pass

    def send(self, code, body):
        raw = json.dumps(body).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)

    def do_GET(self):
        if self.path == "/.well-known/openid-configuration":
            return self.send(200, {
                "issuer": ISS,
                "device_authorization_endpoint": ISS + "/oauth/v2/device_authorization",
                "token_endpoint": ISS + "/oauth/v2/token",
            })
        if self.path == "/storefront/api/v1/customers/me":
            ok = self.headers.get("Authorization") == "Bearer at2" and self.headers.get("X-Shop-Domain") == "shop.test"
            return self.send(200, {"email": "rex@app4.dog"}) if ok else self.send(401, {"error": {"code": "unauthorized"}})
        self.send(404, {})

    def do_POST(self):
        n = int(self.headers.get("Content-Length", 0))
        f = {k: v[0] for k, v in urllib.parse.parse_qs(self.rfile.read(n).decode()).items()}
        if f.get("client_id") != "godot-app":
            return self.send(400, {"error": "invalid_client"})
        if self.path == "/oauth/v2/device_authorization":
            if "urn:zitadel:iam:org:project:id:p1:aud" not in f.get("scope", "").split():
                return self.send(400, {"error": "invalid_scope"})
            return self.send(200, {
                "device_code": "dc1", "user_code": "ABCD-EFGH", "verification_uri": ISS + "/device",
                "verification_uri_complete": ISS + "/device?user_code=ABCD-EFGH", "interval": 1, "expires_in": 30,
            })
        if self.path == "/oauth/v2/token":
            g = f.get("grant_type")
            if g == "urn:ietf:params:oauth:grant-type:device_code" and f.get("device_code") == "dc1":
                state["polls"] += 1
                if state["polls"] == 1:
                    return self.send(400, {"error": "authorization_pending"})
                return self.send(200, {"access_token": "at1", "refresh_token": "rt1", "expires_in": 30, "token_type": "Bearer"})
            if g == "refresh_token" and f.get("refresh_token") == "rt1":
                return self.send(200, {"access_token": "at2", "refresh_token": "rt2", "expires_in": 3600, "token_type": "Bearer"})
            return self.send(400, {"error": "invalid_grant"})
        self.send(404, {})


HTTPServer(("127.0.0.1", PORT), H).serve_forever()
