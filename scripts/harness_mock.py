"""Runs a harness script against the overlay offline: starts the stand-in
sites (`mock_sites.py`), then `poe2-pricer harness` against them with a
scratch config and cache (Windows).

    cargo build --release -p pricer-app
    python scripts/harness_mock.py --out-dir <scratch> --lists <dir> script.json

The script is a JSON array of steps (see `crates/pricer-app/src/gui/harness.rs`):
price an item, open the Market, wait, hover, click, type, take pictures, dump
the widgets and the app's state, check what shows. Pictures and dumps land in
`--out-dir`, with `transcript.jsonl` (one line a step) and `requests.jsonl`
(every request the app sent). Item paths in the script are from the script's
folder. The stand-in trade site answers searches with listings like the first
item the script prices. Exits non-zero if a step fails (then `failed.png`,
`failed-tree.json` and `failed-state.json` show where it stopped).

Put the out-dir outside the repository (the session's scratchpad).
"""
import argparse
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import mock_sites  # noqa: E402
from preview_mock import REPO, scratch_config  # noqa: E402


def first_item(script: Path):
    """The first item the script prices: the stand-in's listings look like it."""
    data = json.loads(script.read_text(encoding="utf-8"))
    steps = data["steps"] if isinstance(data, dict) else data
    for step in steps:
        if "price" in step:
            path = Path(step["price"])
            return (path if path.is_absolute() else script.parent / path).read_text(encoding="utf-8")
        if "price_text" in step:
            return step["price_text"]
    return None


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("script", type=Path, help="the harness script (JSON)")
    ap.add_argument("--out-dir", type=Path, required=True)
    ap.add_argument("--scenario", choices=mock_sites.SCENARIOS, default="varied")
    ap.add_argument("--results", type=int, default=20, help="listings a search finds")
    ap.add_argument("--at", type=int, nargs=2, default=[200, 150], metavar=("X", "Y"))
    ap.add_argument("--lists", help="a trade cache folder with stats-*.json and static-*.json")
    ap.add_argument("--config", help="extra config lines (TOML) for the scratch config")
    ap.add_argument("--timeout", type=int, default=600, help="seconds for the whole run")
    ap.add_argument("--exe", type=Path, default=REPO / "target" / "release" / "poe2-pricer.exe")
    a = ap.parse_args()

    if not a.exe.exists():
        sys.exit(f"{a.exe} not found: run `cargo build --release -p pricer-app` first")
    out = a.out_dir.resolve()
    if out == REPO or REPO in out.parents:
        sys.exit("put --out-dir outside the repository")
    cache = out / "cache"
    for name in ("ninja", "trade"):
        shutil.rmtree(cache / name, ignore_errors=True)
    (cache / "history.json").unlink(missing_ok=True)
    cache.mkdir(parents=True, exist_ok=True)
    real = Path(os.environ.get("LOCALAPPDATA", "")) / "poe2-pricer" / "cache"
    for name in ("icons", "game"):
        if (real / name).is_dir() and not (cache / name).exists():
            shutil.copytree(real / name, cache / name)
    config = out / "config.toml"
    config.write_text(scratch_config(a.config), encoding="utf-8")
    log = out / "requests.jsonl"
    log.unlink(missing_ok=True)

    server = mock_sites.start(results=a.results, scenario=a.scenario, log=log, lists=a.lists)
    like = first_item(a.script)
    if like:
        server.mock.like = like
    url = f"http://127.0.0.1:{server.server_port}"
    env = dict(os.environ, POE2_PRICER_TRADE_URL=url, POE2_PRICER_NINJA_URL=url)
    cmd = [str(a.exe), "--config", str(config), "--cache-dir", str(cache), "harness",
           "--script", str(a.script.resolve()), "--out-dir", str(out), "--at", *map(str, a.at)]
    try:
        run = subprocess.run(cmd, env=env, capture_output=True, text=True, timeout=a.timeout)
    finally:
        server.shutdown()
    sys.stdout.write(run.stdout)
    if run.returncode != 0:
        sys.stderr.write(run.stderr)
    print(f"transcript: {out / 'transcript.jsonl'}")
    print(f"requests: {log}")
    sys.exit(run.returncode)


if __name__ == "__main__":
    main()
