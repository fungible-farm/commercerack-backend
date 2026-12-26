"""Code from others runs in CI and in the image at a fixed version: actions by commit, images by digest."""

import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WORKFLOWS = sorted((ROOT / ".github/workflows").glob("*.y*ml"))
ACTION = re.compile(r"^[\w.-]+/[\w./-]+@[0-9a-f]{40}$")
IMAGE = re.compile(r"@sha256:[0-9a-f]{64}$")


def values(path: Path, pattern: str) -> list[str]:
    return re.findall(pattern, path.read_text(), re.MULTILINE)


class Pins(unittest.TestCase):
    def test_actions_are_pinned_to_commits(self):
        used = [(p.name, u) for p in WORKFLOWS for u in values(p, r"^[\s-]*uses:\s*(\S+)")]
        self.assertTrue(used)
        self.assertEqual([u for u in used if not ACTION.match(u[1])], [])

    def test_images_are_pinned_to_digests(self):
        used = [(p.name, i) for p in WORKFLOWS for i in values(p, r"^\s*image:\s*(\S+)")]
        used += [("Dockerfile", i) for i in values(ROOT / "Dockerfile", r"^FROM\s+(\S+)")]
        self.assertTrue(used)
        self.assertEqual([i for i in used if not IMAGE.search(i[1])], [])


if __name__ == "__main__":
    unittest.main()
