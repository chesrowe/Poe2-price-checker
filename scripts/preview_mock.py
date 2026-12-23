"""Pictures of the overlay's panel for item texts, offline: starts the stand-in
sites (`mock_sites.py`), runs `poe2-pricer preview` for each item against
them with a scratch config and cache, and saves one PNG per item (Windows).

    cargo build --release -p pricer-app
    python scripts/preview_mock.py --out-dir <scratch> fixtures/items/ee2_rare_item.txt
    python scripts/preview_mock.py --out-dir <scratch> --scenario fixed --hover 2 item.txt
    python scripts/preview_mock.py --out-dir <scratch> --market Omens --market Currency

Each picture is `<out-dir>/<item>[-<scenario>][-hover<N>].png`, or
`market-<tab>.png` for each `--market` tab ("Market at a glance"). Every request
the app sent is in `<out-dir>/requests.jsonl` (one JSON object a line), so a
run can be checked for the search it made. The scratch cache is
`<out-dir>/cache`; the real cache's currency icons are copied into it (else the
app extracts them from the game). `--lists` names a folder with GGG's stat
list (see `mock_sites.py`); without it few mods match. Exits non-zero if any
preview fails.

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

REPO = Path(__file__).resolve().parent.parent
# The gear "vs your ..." compares with: the hand-written build, not
# whatever Path of Building build this machine has.
POB_BUILD = (REPO / "fixtures" / "pob" / "build.xml").as_posix()
CONFIG = """contact_email = "harness@example.invalid"
league = "Standard"
display_currency = "exalted"
"""


def app_pob():
    """The app's own PoB copy on this machine (its folder), or None. The
    scripts run on it because it's what users run; its version
    decides the numbers (0.27 no longer counts quest rewards kept in a
    build's Config, so life differs from 0.26's)."""
    copies = Path(os.environ.get("LOCALAPPDATA", "")) / "poe2-pricer" / "cache" / "pob"
    try:
        version = json.loads((copies / "state.json").read_text(encoding="utf-8")).get("in_use")
    except (OSError, ValueError):
        return None
    return copies / version if version and (copies / version / "Launch.lua").is_file() else None


def scratch_config(extra):
    """The scratch config: CONFIG, with `extra` TOML lines replacing its
    keys of the same name."""
    extra = extra or ""
    keys = {l.split("=")[0].strip() for l in extra.splitlines() if "=" in l}
    kept = [l for l in CONFIG.splitlines() if l.split("=")[0].strip() not in keys]
    return "\n".join(kept) + "\n" + extra + "\n"


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("items", nargs="*", type=Path, help="item text files")
    ap.add_argument("--market", action="append", default=[],
                    help="a Market at a glance tab to show (again for more)")
    ap.add_argument("--out-dir", type=Path, required=True)
    ap.add_argument("--scenario", choices=mock_sites.SCENARIOS, default="varied")
    ap.add_argument("--results", type=int, default=20, help="listings a search finds")
    ap.add_argument("--hover", type=int, help="show this listing's tooltip")
    ap.add_argument("--bulk", action="store_true", help="show a stackable's bulk offers too")
    ap.add_argument("--live", action="store_true",
                    help="press Live alert on the search and show the Live tab")
    ap.add_argument("--hover-filler", action="store_true",
                    help="show the first filler mod's tooltip, as if hovered")
    ap.add_argument("--wait", action="store_true",
                    help="don't press Search on items that wait for it (show their filters)")
    ap.add_argument("--at", type=int, nargs=2, default=[200, 150], metavar=("X", "Y"))
    ap.add_argument("--screen", choices=("other", "off", "main"), default="other",
                    help="where the panel shows: other (a monitor besides the main one, or off every screen), off, main")
    ap.add_argument("--lists", help="a trade cache folder with stats-*.json and static-*.json")
    ap.add_argument("--config", help="extra config lines (TOML) for the scratch config")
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
    cache.mkdir(parents=True, exist_ok=True)
    real_icons = Path(os.environ.get("LOCALAPPDATA", "")) / "poe2-pricer" / "cache" / "icons"
    if real_icons.is_dir() and not (cache / "icons").exists():
        shutil.copytree(real_icons, cache / "icons")
    config = out / "config.toml"
    config.write_text(scratch_config(a.config), encoding="utf-8")
    log = out / "requests.jsonl"
    log.unlink(missing_ok=True)

    server = mock_sites.start(results=a.results, scenario=a.scenario, log=log, lists=a.lists)
    url = f"http://127.0.0.1:{server.server_port}"
    env = dict(os.environ, POE2_PRICER_TRADE_URL=url, POE2_PRICER_NINJA_URL=url,
               POE2_PRICER_POB_DIR=str(app_pob() or ""), POE2_PRICER_POB_BUILD=POB_BUILD)

    failed = 0
    jobs = [(item, item.stem) for item in a.items]
    jobs += [(None, "market-" + tab.replace(" ", "")) for tab in a.market]
    if not jobs:
        sys.exit("give item files or --market tabs")
    for (item, name), tab in zip(jobs, [None] * len(a.items) + a.market):
        if a.scenario != "varied":
            name += f"-{a.scenario}"
        if a.hover is not None and item:
            name += f"-hover{a.hover}"
        if a.bulk and item:
            name += "-bulk"
        if a.wait and item:
            name += "-wait"
        if a.hover_filler and item:
            name += "-filler"
        if a.live and item:
            name += "-live"
        png = out / f"{name}.png"
        cmd = [str(a.exe), "--config", str(config), "--cache-dir", str(cache), "preview",
               "--out", str(png), "--at", *map(str, a.at),
               "--screen", a.screen]
        if item:
            server.mock.like = item.read_text(encoding="utf-8")
            cmd += ["--file", str(item)]
            if a.hover is not None:
                cmd += ["--hover", str(a.hover)]
            if a.bulk:
                cmd.append("--bulk")
            if not a.wait:
                cmd.append("--search")
            if a.hover_filler:
                cmd.append("--hover-filler")
            if a.live:
                cmd.append("--live")
        else:
            cmd += ["--market", tab]
        run = subprocess.run(cmd, env=env, capture_output=True, text=True, timeout=120)
        if run.returncode == 0 and png.exists():
            print(png)
        else:
            failed += 1
            print(f"FAILED {item or tab}: exit {run.returncode}\n{run.stderr.strip()}",
                  file=sys.stderr)
    server.shutdown()
    print(f"requests: {log}")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
