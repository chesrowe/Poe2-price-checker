"""Checks the release workflow did what it says on main, through GitHub's API
(the `gh` CLI, signed in, or anonymous `curl`-free access through `gh api`):

- every "Version x.y.z" commit the workflow made has release vx.y.z, with
  poe2-pricer-x.y.z-windows-x64.zip;
- every push to main that changed more than docs is followed by such a
  commit before the next push, or is released as it is (a version with no
  tag yet);
- a push that changed only docs (`*.md`, `docs/`, `.github/release-notes/`)
  is not.

    python scripts/check_releases.py [--since 623ecf7]

Exits non-zero, saying what is wrong, if any of it doesn't hold.
"""
import argparse
import json
import re
import subprocess
import sys

REPO = "chesrowe/Poe2-price-checker"
BOT = "github-actions[bot]"
# The commit that added the workflow: releases are made from here on.
FIRST = "623ecf7"
VERSION = re.compile(r"^Version (\d+\.\d+\.\d+)$")


def api(path):
    done = subprocess.run(["gh", "api", path], capture_output=True, text=True)
    if done.returncode != 0:
        sys.exit(f"gh api {path}: {done.stderr.strip()}")
    return json.loads(done.stdout)


def docs_only(files):
    return all(f.endswith(".md") or f.startswith("docs/") or f.startswith(".github/release-notes/")
               or f == ".github/workflows/release-notes.yml" for f in files)


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--since", default=FIRST, help="the first commit to check (default: the workflow's)")
    a = ap.parse_args()

    commits = []
    for page in range(1, 20):
        batch = api(f"repos/{REPO}/commits?sha=main&per_page=100&page={page}")
        commits += batch
        if any(c["sha"].startswith(a.since) for c in batch) or len(batch) < 100:
            break
    start = next((i for i, c in enumerate(commits) if c["sha"].startswith(a.since)), None)
    if start is None:
        sys.exit(f"{a.since} isn't on main")
    commits = list(reversed(commits[: start + 1]))  # oldest first
    releases = {r["tag_name"]: r for r in api(f"repos/{REPO}/releases?per_page=100")}
    # A push whose version had no tag yet is released as it is, unbumped.
    tagged = {t["commit"]["sha"]: t["name"] for t in api(f"repos/{REPO}/tags?per_page=100")
              if t["name"] in releases}

    bad = []
    for i, c in enumerate(commits):
        sha, title = c["sha"][:7], c["commit"]["message"].splitlines()[0]
        author = (c.get("author") or {}).get("login") or c["commit"]["author"]["name"]
        version = VERSION.match(title)
        if version:
            tag = f"v{version.group(1)}"
            zip_name = f"poe2-pricer-{version.group(1)}-windows-x64.zip"
            r = releases.get(tag)
            assets = [x["name"] for x in r["assets"]] if r else []
            ok = r is not None and zip_name in assets
            print(f"{'ok ' if ok else 'BAD'} {sha} {title}: release {tag} {'with' if ok else 'without'} {zip_name}")
            if not ok:
                bad.append(sha)
            continue
        if author == BOT or "[bot]" in author:
            continue
        files = [f["filename"] for f in api(f"repos/{REPO}/commits/{c['sha']}").get("files", [])]
        later = commits[i + 1:]
        # The next push's commits: up to the next one not the bot's.
        bumped = None
        for n in later:
            t = n["commit"]["message"].splitlines()[0]
            if VERSION.match(t):
                bumped = t
                break
            if "[bot]" not in ((n.get("author") or {}).get("login") or ""):
                break
        if docs_only(files):
            ok = bumped is None
            note = "docs only: no release" if ok else f"docs only, but released ({bumped})"
        else:
            last = i == len(commits) - 1
            own = tagged.get(c["sha"])
            ok = bumped is not None or own is not None or last
            note = bumped or (f"released as it is ({own})" if own else None) or (
                "the newest push: its release may still be running" if last else "no release")
        print(f"{'ok ' if ok else 'BAD'} {sha} {title[:60]}: {note}")
        if not ok:
            bad.append(sha)
    print(f"\n{len(bad)} wrong" if bad else "\nall as the workflow says")
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
