"""Writes a release's notes from the pull requests merged since the last one.

    python scripts/release_notes.py --repo owner/name --until <sha> \
        [--since <tag>] [--tag <new tag>] [--out notes.md]

Each pull request merged into main in since..until (first parent: one
squash-merge commit per pull request) gives:
  - "What's changed": the bullets under its own "## What's changed" heading,
    written for someone using the app. A PR without one, or with "None"
    there, adds nothing to it.
  - "Technical changes": its title and number, always.
Needs `gh` signed in (GH_TOKEN in Actions) and the history fetched.
"""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys

HEADING = re.compile(r"^(#{1,6})\s+(.*?)\s*#*\s*$")
USER_HEADING = re.compile(r"what['’]?s\s+changed", re.IGNORECASE)
COMMENT = re.compile(r"<!--.*?-->", re.DOTALL)
NOTHING = re.compile(r"^[-*\s]*(none|nothing|n/?a)\b[.!]?\s*$", re.IGNORECASE)


def user_section(body: str) -> str:
    """The text under the body's "What's changed" heading, or ""."""
    lines = COMMENT.sub("", body or "").splitlines()
    out: list[str] = []
    level = None
    for line in lines:
        m = HEADING.match(line)
        if level is None:
            if m and USER_HEADING.fullmatch(m.group(2).strip()):
                level = len(m.group(1))
            continue
        if m and len(m.group(1)) <= level:
            break
        out.append(line.rstrip())
    text = "\n".join(out).strip()
    if not text or all(NOTHING.match(line) for line in text.splitlines() if line.strip()):
        return ""
    return text


def gh(path: str):
    raw = subprocess.run(
        ["gh", "api", "-H", "Accept: application/vnd.github+json", path],
        check=True,
        capture_output=True,
        text=True,
    ).stdout
    return json.loads(raw)


def merged_prs(repo: str, since: str | None, until: str) -> list[dict]:
    span = f"{since}..{until}" if since else until
    shas = subprocess.run(
        ["git", "rev-list", "--first-parent", "--reverse", span],
        check=True,
        capture_output=True,
        text=True,
    ).stdout.split()
    seen: set[int] = set()
    prs = []
    for sha in shas:
        for pr in gh(f"repos/{repo}/commits/{sha}/pulls"):
            if pr.get("merged_at") and pr["base"]["ref"] == "main" and pr["number"] not in seen:
                seen.add(pr["number"])
                prs.append(pr)
    return prs


def notes(repo: str, since: str | None, tag: str, prs: list[dict]) -> str:
    user = [s for s in (user_section(pr.get("body") or "") for pr in prs) if s]
    out = ["## What's changed", ""]
    out += user if user else ["Nothing you'd notice: only behind-the-scenes changes."]
    out += ["", "## Technical changes", ""]
    out += [f"- {pr['title']} (#{pr['number']})" for pr in prs] or ["- Version bump only."]
    if since:
        out += ["", f"**Full changelog**: https://github.com/{repo}/compare/{since}...{tag}"]
    return "\n".join(out) + "\n"


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--repo", required=True)
    ap.add_argument("--since", default="")
    ap.add_argument("--until", required=True)
    ap.add_argument("--tag", help="the new release's tag (default: --until)")
    ap.add_argument("--out")
    a = ap.parse_args()
    since = a.since or None
    text = notes(a.repo, since, a.tag or a.until, merged_prs(a.repo, since, a.until))
    if a.out:
        with open(a.out, "w", encoding="utf-8") as f:
            f.write(text)
    else:
        sys.stdout.write(text)
    return 0


if __name__ == "__main__":
    sys.exit(main())
