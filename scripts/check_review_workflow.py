#!/usr/bin/env python3
"""Policy check for .github/workflows/review.yml (review round 2 F5). Exit 1 with reasons on violation.

- every action and third-party tool is pinned (action @<sha>, npm @x.y.z, git checkout <sha>, npx #<sha>)
- least privilege: workflow `permissions: {}`, jobs at most `contents: read`, checkouts without credentials
- runs only for a maintainer: label `review`, same-repo PR, trusted author association, sender permission
- ANTHROPIC_API_KEY only in the env of single steps of the `review` job (never job/workflow env), and
  those steps run no repository code (no just/cargo/npm/npx/make/scripts) and give the agent no
  Bash beyond read-only git (and the pinned gauntlet scripts)
Usage: check_review_workflow.py [path]  (needs PyYAML)
"""

import re
import sys

import yaml

SHA = re.compile(r"^[0-9a-f]{40}$")
# the secret's value (a `secrets.X != ''` presence test exposes only a boolean)
KEY_VALUE = re.compile(r"\$\{\{\s*secrets\.ANTHROPIC_API_KEY\s*\}\}")
# commands that would execute code from the checked-out (PR) tree
RUNS_REPO_CODE = re.compile(r"(^|[\s;&|(])(just|cargo|make|npm|npx|node|bash|sh|\./|scripts/)\b")
ALLOWED_BASH = re.compile(
    r"^Bash\((git (diff|log|show|status|rev-parse|merge-base):\*|python3 \$\{?GAUNTLET_SCRIPTS\}?/:\*)\)$"
)


def expand(run: str, env: dict) -> str:
    """`run` with workflow-level `${VAR}` / `$VAR` substituted and double quotes removed."""
    for k, v in env.items():
        run = run.replace("${" + k + "}", str(v)).replace("$" + k, str(v))
    return run.replace('"', "")


def main(path: str) -> int:
    with open(path, encoding="utf-8") as f:
        wf = yaml.safe_load(f)
    errs: list[str] = []
    on = wf.get(True, wf.get("on"))  # YAML 1.1 reads `on` as True
    if "pull_request_target" in on:
        errs.append("pull_request_target hands secrets to fork PRs")
    if wf.get("permissions") != {}:
        errs.append("workflow permissions must be {}")
    if KEY_VALUE.search(yaml.safe_dump(wf.get("env", {}))):
        errs.append("ANTHROPIC_API_KEY in workflow env")
    jobs = wf["jobs"]
    gate = jobs.get("gate", {})
    cond = str(gate.get("if", ""))
    for need in (
        "github.event.label.name == 'review'",
        "github.event.pull_request.author_association",
        "github.event.pull_request.head.repo.full_name == github.repository",
    ):
        if need not in cond:
            errs.append(f"gate.if lacks {need}")
    gate_runs = " ".join(str(s.get("run", "")) for s in gate.get("steps", []))
    if "/permission" not in gate_runs:
        errs.append("gate does not check the label sender's repository permission")
    for name, job in jobs.items():
        perms = job.get("permissions")
        if perms is None or any(v != "read" or k != "contents" for k, v in (perms or {}).items()):
            errs.append(f"{name}: permissions must be {{}} or contents: read (got {perms})")
        if KEY_VALUE.search(yaml.safe_dump(job.get("env", {}))):
            errs.append(f"{name}: ANTHROPIC_API_KEY in job env")
        for i, step in enumerate(job.get("steps", [])):
            where = f"{name}.steps[{i}] {step.get('name', step.get('uses', ''))}"
            uses = step.get("uses")
            if uses:
                ref = uses.rsplit("@", 1)[-1]
                if not SHA.match(ref):
                    errs.append(f"{where}: action not pinned to a commit sha: {uses}")
                if uses.startswith("actions/checkout@") and step.get("with", {}).get(
                    "persist-credentials"
                ) is not False:
                    errs.append(f"{where}: checkout must set persist-credentials: false")
            run = str(step.get("run", ""))
            pinned = expand(run, wf.get("env", {}))
            for m in re.finditer(r"npm (?:i|install) (?:-g )?(\S+)", pinned):
                if not re.search(r"@\d+\.\d+\.\d+$", m.group(1)):
                    errs.append(f"{where}: npm package not pinned: {m.group(1)}")
            for m in re.finditer(r"github:[\w.-]+/[\w.-]+(#\S+)?", pinned):
                if not (m.group(1) and SHA.match(m.group(1)[1:])):
                    errs.append(f"{where}: npx github ref not pinned to a sha: {m.group(0)}")
            if "git clone" in pinned and not re.search(
                r"git -C \S+ checkout (--quiet )?(--detach )?[0-9a-f]{40}\b", pinned
            ):
                errs.append(f"{where}: git clone without checkout of a pinned sha")
            env = yaml.safe_dump(step.get("env", {}))
            if KEY_VALUE.search(env):
                if name != "review":
                    errs.append(f"{where}: ANTHROPIC_API_KEY outside the review job")
                if RUNS_REPO_CODE.search(run):
                    errs.append(f"{where}: step with ANTHROPIC_API_KEY runs repository code")
                for tool in re.findall(r"Bash\([^)]*\)", run):
                    if not ALLOWED_BASH.match(tool):
                        errs.append(f"{where}: agent may run {tool}")
    for e in errs:
        print(f"review.yml: {e}", file=sys.stderr)
    return 1 if errs else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1] if len(sys.argv) > 1 else ".github/workflows/review.yml"))
