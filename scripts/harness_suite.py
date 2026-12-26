"""Runs every harness script in `scripts/harness/` against the stand-in sites
and checks each ended as it says it should (Windows).

    cargo build --release -p pricer-app
    python scripts/harness_suite.py --out-dir <scratch> [name...]

A suite script is a harness script in its `{"steps": [...]}` form, with
keys of its own beside the steps:

    "about":    what it shows (printed when it doesn't end as it should)
    "needs":    ["pob"] (the app's own PoB copy: skipped with --no-pob) or
                ["game"] (the game's Steam install: skipped with --no-game)
    "fails":    {"step": 3, "with": "text"}: it must fail at that step, the
                failure's note holding the text (a check that must catch
                something)
    "refused":  "text": the harness must refuse the script before it runs,
                saying this
    "scenario": the stand-in's scenario (varied, fixed, regals, recorded, empty)
    "pob":      false: run without a PoB copy, as before the first is fetched
    "config":   extra config lines (TOML) for the scratch config

Without "fails" or "refused" a script must pass. Each script's pictures,
dumps and transcript go to `<out-dir>/<name>/`. Exits non-zero if any
script didn't end as it should. Put the out-dir outside the repository.
"""
import argparse
import json
import shutil
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from harness_mock import DEFAULT_EXE, run  # noqa: E402
from preview_mock import REPO, app_pob  # noqa: E402

SUITE = REPO / "scripts" / "harness"
# The trade site's own lists, recorded: without them few mods match.
LISTS = REPO / "fixtures" / "http" / "lists"


def transcript(out: Path):
    """The steps the run logged, in order."""
    path = out / "transcript.jsonl"
    if not path.exists():
        return []
    return [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines() if line]


def on_screen(out: Path) -> str:
    """The words on the screen where a script stopped, top to bottom. Printed
    because on GitHub the pictures are in a download, which an agent's
    machine may not reach, while the job's log always is."""
    path = out / "failed-tree.json"
    if not path.exists():
        return ""
    widgets = json.loads(path.read_text(encoding="utf-8"))
    shown = [w.get("label") or w.get("value") for w in widgets if w.get("bounds")]
    text = " | ".join(" ".join(t.split()) for t in shown if t and t.strip())
    return text if len(text) <= 4000 else text[:4000] + " ..."


def judge(meta: dict, done, steps: list) -> str | None:
    """Why the run didn't end as the script says, or None if it did."""
    failed = next((s for s in steps if not s.get("ok")), None)
    said = done.stdout + done.stderr
    if "refused" in meta:
        if done.returncode == 0 or steps:
            return "should have been refused, but ran"
        if meta["refused"] not in said:
            return f"refused, but not saying {meta['refused']!r}: {said.strip()[-300:]}"
        return None
    if "fails" in meta:
        want = meta["fails"]
        if failed is None:
            return f"should fail at step {want['step']}, but every step passed"
        if failed["step"] != want["step"] or want["with"] not in failed.get("note", ""):
            return (f"should fail at step {want['step']} with {want['with']!r}, "
                    f"failed at step {failed['step']}: {failed.get('note', '')}")
        return None
    if done.returncode != 0:
        if failed:
            return f"step {failed['step']} {failed.get('action')}: {failed.get('note', '')}"
        return f"exit {done.returncode}: {said.strip()[-300:]}"
    return None


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("names", nargs="*", help="only these scripts (file names without .json)")
    ap.add_argument("--out-dir", type=Path, required=True)
    ap.add_argument("--lists", default=LISTS,
                    help="a trade cache folder with stats-*.json and static-*.json (default: the recorded ones)")
    ap.add_argument("--shard", metavar="I/N",
                    help="run only the I-th of N parts of the suite (1/3, 2/3, 3/3 together run it all)")
    ap.add_argument("--no-pob", action="store_true", help="skip scripts that need PoB")
    ap.add_argument("--pob-dir", type=Path, help="the PoB to run on (default: the app's own copy)")
    ap.add_argument("--no-game", action="store_true", help="skip scripts that need the game's files")
    ap.add_argument("--exe", type=Path, default=DEFAULT_EXE)
    ap.add_argument("--screen", choices=("other", "off", "main"), default="other",
                    help="where the panel shows: other (a monitor besides the main one, or off every screen), off, main")
    a = ap.parse_args()

    out_root = a.out_dir.resolve()
    if out_root == REPO or REPO in out_root.parents:
        sys.exit("put --out-dir outside the repository")
    scripts = sorted(SUITE.glob("*.json"))
    if a.names:
        scripts = [s for s in scripts if s.stem in a.names]
        missing = set(a.names) - {s.stem for s in scripts}
        if missing:
            sys.exit(f"no such script: {', '.join(sorted(missing))}")

    if a.shard:
        part, parts = (int(n) for n in a.shard.split("/"))
        if not 1 <= part <= parts:
            sys.exit(f"--shard {a.shard}: there is no such part")
        # Every N-th script rather than a run of them: the slow ones (the
        # optimizer's) sit next to each other in the alphabet.
        scripts = scripts[part - 1::parts]

    # What's on the screen has signs (a gear, arrows) that a Windows console's
    # own code page lacks: printing one ended the whole run at the first
    # failure, with the scripts after it never run. Such a sign is escaped.
    sys.stdout.reconfigure(errors="backslashreplace")

    # Said up front: PoB's numbers, and so some checks, go by its version.
    pob = a.pob_dir or app_pob()
    print(f"PoB: {pob or 'no copy of the app found: give one with --pob-dir'}", flush=True)
    bad, skipped = [], []
    for script in scripts:
        meta = json.loads(script.read_text(encoding="utf-8"))
        needs = set(meta.get("needs", []))
        if "pob" in needs and a.no_pob:
            skipped.append((script.stem, "needs PoB"))
            continue
        if "game" in needs and a.no_game:
            skipped.append((script.stem, "needs the game's files"))
            continue
        out = out_root / script.stem
        # This run's output only: the folder is the suite's own.
        shutil.rmtree(out, ignore_errors=True)
        started = time.monotonic()
        done = run(script, out, scenario=meta.get("scenario", "varied"), lists=a.lists,
                   config=meta.get("config"), exe=a.exe, screen=a.screen, pob_dir=pob)
        why = judge(meta, done, transcript(out))
        took = time.monotonic() - started
        mark = "ok  " if why is None else "BAD "
        print(f"{mark} {script.stem:<28} {took:5.1f}s  {why or ''}".rstrip(), flush=True)
        if why is not None:
            bad.append(script.stem)
            print(f"     {meta.get('about', '')}")
            print(f"     output: {out}")
            if screen := on_screen(out):
                print(f"     on the screen: {screen}", flush=True)
    for name, why in skipped:
        print(f"skip {name:<28}        {why}")
    print(f"\n{len(scripts) - len(bad) - len(skipped)} as they should, "
          f"{len(bad)} not, {len(skipped)} skipped")
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
