"""Every binary a workflow downloads with curl/wget is checksum-verified before use (review round 4 F7).

Run: python3 -m unittest discover -s scripts -p 'test_*.py'  (part of `just workflow-policy`)
"""

import pathlib
import re
import unittest

WORKFLOWS = pathlib.Path(__file__).resolve().parent.parent / ".github/workflows"
DOWNLOAD = re.compile(r"\b(curl|wget)\b[^\n]*https?://")
VERIFY = re.compile(r"\bsha(256|512)sum\b[^\n]*(-c|--check)\b")
DIGEST = re.compile(r"\b[0-9a-f]{64}(?:[0-9a-f]{64})?\b")


def unverified(text: str) -> list[str]:
    """`run:` blocks that download over HTTP(S) without a pinned digest checked by sha*sum -c."""
    bad = []
    for block in re.split(r"\n\s*- ", text):
        if DOWNLOAD.search(block) and not (VERIFY.search(block) and DIGEST.search(block)):
            bad.append(block.strip().splitlines()[0])
    return bad


class DownloadsArePinned(unittest.TestCase):
    def test_workflows_verify_downloads(self):
        for wf in sorted(WORKFLOWS.glob("*.yml")):
            with self.subTest(workflow=wf.name):
                self.assertEqual(unverified(wf.read_text()), [], wf.name)

    def test_checker_catches_unpinned_download(self):
        unpinned = "      - name: x\n        run: |\n          curl -fsSL -o /tmp/a.zip https://example.test/a.zip\n"
        self.assertEqual(len(unverified(unpinned)), 1)
        pinned = unpinned + "          echo \"" + "a" * 128 + "  /tmp/a.zip\" | sha512sum -c -\n"
        self.assertEqual(unverified(pinned), [])
        no_digest = unpinned + "          sha512sum -c sums.txt\n"
        self.assertEqual(len(unverified(no_digest)), 1, "digest must be pinned in the workflow")


if __name__ == "__main__":
    unittest.main()
