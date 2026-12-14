#!/usr/bin/env python3
"""Policy check for .github/workflows/review.yml (review rounds 2 F5 and 3 R3-3). Exit 1 with reasons.

- every action and third-party tool is pinned (action @<sha>, npm @x.y.z, git checkout <sha>, npx #<sha>)
- least privilege: workflow `permissions: {}`, jobs at most `contents: read` + `pull-requests: read`,
  checkouts without credentials
- trigger: `workflow_dispatch` only, and the job runs only on the default branch (so this file and the
  scripts it runs are never the PR's); the dispatcher's repository permission is checked
- a job with ANTHROPIC_API_KEY never checks out PR code: checkouts pin `ref: ${{ github.sha }}`, no
  `repository:`, nothing names the PR head; the PR arrives through scripts/review_snapshot.py only
- ANTHROPIC_API_KEY only in the env of single steps (never job/workflow env). Such a step is either the
  leak check (scripts/review_leak_check.py from the base checkout) or the `claude -p` step, which runs no
  repository code, runs outside the workspace (`working-directory: ${{ runner.temp }}/review`), and passes
  `--setting-sources user`, `--strict-mcp-config`, `--tools`/`--allowedTools` within
  Read/Grep/Glob/Task/Skill and `--disallowedTools` with Bash; no `Bash(...)` rule at all
- the upload runs only if the leak check step succeeded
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
AGENT_TOOLS = {"Read", "Grep", "Glob", "Task", "Skill"}
PINNED_CHECKOUT_REF = "${{ github.sha }}"
DEFAULT_BRANCH_ONLY = "github.ref == format('refs/heads/{0}', github.event.repository.default_branch)"
LEAK_CHECK = re.compile(r"^python3 base/scripts/review_leak_check\.py \S+$")


def expand(run: str, env: dict) -> str:
    """`run` with workflow-level `${VAR}` / `$VAR` substituted and double quotes removed."""
    for k, v in env.items():
        run = run.replace("${" + k + "}", str(v)).replace("$" + k, str(v))
    return run.replace('"', "")


def flag(run: str, name: str) -> str | None:
    m = re.search(name + r'\s+"([^"]*)"', run)
    return m.group(1) if m else None


def check_claude_step(where: str, step: dict, errs: list[str]) -> None:
    run = str(step.get("run", ""))
    if "--setting-sources user " not in run + " " or re.search(r"--setting-sources user,", run):
        errs.append(f"{where}: claude must run with --setting-sources user (no PR settings/hooks)")
    if "--strict-mcp-config" not in run:
        errs.append(f"{where}: claude must run with --strict-mcp-config")
    for f in ("--tools", "--allowedTools"):
        v = flag(run, f)
        if v is None or not set(v.split(",")) <= AGENT_TOOLS:
            errs.append(f"{where}: {f} must be within {sorted(AGENT_TOOLS)} (got {v})")
    deny = (flag(run, "--disallowedTools") or "").split(",")
    for need in ("Bash", "Write", "Edit", "WebFetch", "Read(//proc/**)"):
        if need not in deny:
            errs.append(f"{where}: --disallowedTools lacks {need}")
    if "Bash(" in run:
        errs.append(f"{where}: agent Bash rule")
    if str(step.get("working-directory", "")) != "${{ runner.temp }}/review":
        errs.append(f"{where}: claude must run in the snapshot (working-directory: ${{{{ runner.temp }}}}/review)")


def check(path: str) -> list[str]:
    with open(path, encoding="utf-8") as f:
        wf = yaml.safe_load(f)
    errs: list[str] = []
    on = wf.get(True, wf.get("on"))  # YAML 1.1 reads `on` as True
    if not isinstance(on, dict) or set(on) != {"workflow_dispatch"}:
        errs.append(f"trigger must be workflow_dispatch only (got {on})")
    if wf.get("permissions") != {}:
        errs.append("workflow permissions must be {}")
    if KEY_VALUE.search(yaml.safe_dump(wf.get("env", {}))):
        errs.append("ANTHROPIC_API_KEY in workflow env")
    for name, job in wf["jobs"].items():
        perms = job.get("permissions")
        allowed = {"contents": "read", "pull-requests": "read"}
        if perms is None or any(allowed.get(k) != v for k, v in (perms or {}).items()):
            errs.append(f"{name}: permissions must be within contents/pull-requests: read (got {perms})")
        if KEY_VALUE.search(yaml.safe_dump(job.get("env", {}))):
            errs.append(f"{name}: ANTHROPIC_API_KEY in job env")
        steps = job.get("steps", [])
        has_key = any(KEY_VALUE.search(yaml.safe_dump(s.get("env", {}))) for s in steps)
        if has_key:
            if str(job.get("if", "")).strip() != DEFAULT_BRANCH_ONLY:
                errs.append(f"{name}: job with the key must be `if: {DEFAULT_BRANCH_ONLY}`")
            if "/permission" not in " ".join(str(s.get("run", "")) for s in steps):
                errs.append(f"{name}: does not check the dispatcher's repository permission")
            if "pull_request" in yaml.safe_dump(job) or "head_ref" in yaml.safe_dump(job):
                errs.append(f"{name}: job with the key refers to the PR head/event")
            if not any("review_snapshot.py" in str(s.get("run", "")) for s in steps):
                errs.append(f"{name}: PR content must arrive through scripts/review_snapshot.py")
        leak_ok = False
        for i, step in enumerate(steps):
            where = f"{name}.steps[{i}] {step.get('name', step.get('uses', ''))}"
            uses = step.get("uses")
            if uses:
                ref = uses.rsplit("@", 1)[-1]
                if not SHA.match(ref):
                    errs.append(f"{where}: action not pinned to a commit sha: {uses}")
                if uses.startswith("actions/checkout@"):
                    w = step.get("with", {}) or {}
                    if w.get("persist-credentials") is not False:
                        errs.append(f"{where}: checkout must set persist-credentials: false")
                    if has_key and (w.get("ref") != PINNED_CHECKOUT_REF or "repository" in w):
                        errs.append(f"{where}: job with the key may only check out the base (ref: {PINNED_CHECKOUT_REF})")
                if uses.startswith("actions/upload-artifact@") and has_key:
                    if "steps.leak.outcome == 'success'" not in str(step.get("if", "")):
                        errs.append(f"{where}: upload must require steps.leak.outcome == 'success'")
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
            if not KEY_VALUE.search(yaml.safe_dump(step.get("env", {}))):
                continue
            body = run.strip().replace('"', "").replace("${TMP}/out", "OUT")
            if LEAK_CHECK.match(body):
                leak_ok = step.get("id") == "leak"
                continue
            if RUNS_REPO_CODE.search(run):
                errs.append(f"{where}: step with ANTHROPIC_API_KEY runs repository code")
            if not run.lstrip().startswith("claude -p"):
                errs.append(f"{where}: a step with ANTHROPIC_API_KEY may only run `claude -p` or the leak check")
            check_claude_step(where, step, errs)
        if has_key and not leak_ok:
            errs.append(f"{name}: no leak check step (id: leak) running scripts/review_leak_check.py")
    return errs


def main(path: str) -> int:
    errs = check(path)
    for e in errs:
        print(f"review.yml: {e}", file=sys.stderr)
    return 1 if errs else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1] if len(sys.argv) > 1 else ".github/workflows/review.yml"))
