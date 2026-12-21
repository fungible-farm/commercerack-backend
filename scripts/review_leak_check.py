#!/usr/bin/env python3
"""Fail if review output contains the API key in any recognisable form (review round 3 R3-3).

  K=<key> review_leak_check.py <file-or-dir>...

Looks for: the key, reversed; every 8-character window of its secret part (so any prefix or fragment
of >= 8 characters past the public `sk-ant-<kind>-` header, which documentation mentions); base64
(standard and URL-safe, all three alignments) and hex (both cases) of the key. Exit 1 and name the
files (never the match) on a hit.
"""

import base64
import os
import pathlib
import re
import sys

WINDOW = 8
PUBLIC_PREFIX = re.compile(r"^sk-ant-[a-z]+[0-9]*-")


def needles(key: str) -> set[str]:
    if not key:
        raise ValueError("empty key")
    secret = PUBLIC_PREFIX.sub("", key)
    out = {key, key[::-1]}
    for s in (secret, secret[::-1]):
        out |= {s[i : i + WINDOW] for i in range(max(1, len(s) - WINDOW + 1))}
    raw = key.encode()
    hx = raw.hex()
    out |= {hx, hx.upper()}
    for pad in range(3):
        for enc in (base64.b64encode, base64.urlsafe_b64encode):
            b = enc(b"\0" * pad + raw).decode().rstrip("=")
            # drop the characters that depend on the padding byte(s) and on what follows the key
            core = b[4 if pad else 0 : -4]
            if len(core) >= 16:
                out.add(core)
    return {n for n in out if len(n) >= min(WINDOW, len(key))}


def scan(paths: list[pathlib.Path], key: str) -> list[str]:
    ns = needles(key)
    hits = []
    for root in paths:
        files = [root] if root.is_file() else sorted(p for p in root.rglob("*") if p.is_file())
        for f in files:
            text = f.read_bytes().decode("utf-8", "replace")
            if any(n in text for n in ns):
                hits.append(str(f))
    return hits


def main(argv: list[str]) -> int:
    key = os.environ.get("K", "")
    if not key or len(argv) < 2:
        print("usage: K=<key> review_leak_check.py <path>...", file=sys.stderr)
        return 2
    hits = scan([pathlib.Path(p) for p in argv[1:] if pathlib.Path(p).exists()], key)
    for h in hits:
        print(f"::error::API key (or a fragment/encoding of it) found in {h}: not uploaded")
    return 1 if hits else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
