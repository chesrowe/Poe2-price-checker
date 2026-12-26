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
from preview_mock import POB_BUILD, REPO, app_pob, scratch_config  # noqa: E402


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


def pob_env(script: Path, pob_dir):
    """The environment naming the PoB a script runs on (`POE2_PRICER_POB_DIR`).
    Named rather than copied into the run's cache (it's 90 MB a script) or
    linked (an update tidies old copies away, and would reach the real
    cache's). A script with `"pob": false` runs without one, as the app is
    before it has fetched its first."""
    data = json.loads(script.read_text(encoding="utf-8"))
    without = isinstance(data, dict) and data.get("pob") is False
    # Emptied, not left out: the shell may have one set.
    return {"POE2_PRICER_POB_DIR": "" if without or pob_dir is None else str(Path(pob_dir).resolve())}


# The character the fixture build is given for a history: any hash does.
HISTORY_OF = "5fe31b26242a06e1c8bb51ec3dcf446354f0099f"


def seed_history(script: Path, out: Path, base_cmd, env):
    """A script's `"build_history"`: the fixture build as it was imported on
    several dates, `[{"at": <unix>, "change": [["was", "now"], ...]}, ...]`,
    each with the changes of those before it too. (A harness run is never
    signed in, so it can't import.) They go in through the app's own
    command, and the last is the build the run plays with. Its file, or
    None without a history."""
    data = json.loads(script.read_text(encoding="utf-8"))
    seeds = data.get("build_history") if isinstance(data, dict) else None
    if not seeds:
        return None
    xml = Path(POB_BUILD).read_text(encoding="utf-8").replace(
        '<Import exportParty="false"/>',
        f'<Import exportParty="false" lastCharacterHash="{HISTORY_OF}"/>')
    build = out / "history-build.xml"
    for seed in seeds:
        for was, now in seed.get("change", []):
            if was not in xml:
                sys.exit(f"{script.name}: the build has no {was!r} to change")
            xml = xml.replace(was, now)
        build.write_text(xml, encoding="utf-8")
        subprocess.run([*base_cmd, "build-history", "--file", str(build), "--add", str(build),
                        "--at", str(seed["at"])], env=env, check=True, capture_output=True)
    return build


DEFAULT_EXE = REPO / "target" / "release" / "poe2-pricer.exe"


def run(script: Path, out: Path, *, scenario="varied", results=20, at=(200, 150),
        lists=None, config=None, timeout=600, exe=DEFAULT_EXE, screen="other",
        pob_dir=None):
    """Runs one script against the stand-in sites, its output in `out`:
    the finished process (returncode, stdout, stderr). `pob_dir` is the PoB
    it runs on (default: the app's own copy, `app_pob`)."""
    if not exe.exists():
        sys.exit(f"{exe} not found: run `cargo build --release -p pricer-app` first")
    out = out.resolve()
    if out == REPO or REPO in out.parents:
        sys.exit("put --out-dir outside the repository")
    cache = out / "cache"
    for name in ("ninja", "trade"):
        shutil.rmtree(cache / name, ignore_errors=True)
    (cache / "history.json").unlink(missing_ok=True)
    # "My shop" starts with nothing read and no sales.
    (cache / "shop.json").unlink(missing_ok=True)
    # Nor the flip finder with anything found or priced.
    (cache / "flips.json").unlink(missing_ok=True)
    # The campaign tracker starts from nothing, on a log of the run's own.
    (cache / "campaign.json").unlink(missing_ok=True)
    # The Road to 100 too.
    for name in ("road.json", "account_xp.json"):
        (cache / name).unlink(missing_ok=True)
    # And the death journal.
    shutil.rmtree(cache / "deaths", ignore_errors=True)
    # And kills timed by an earlier run: they'd count in this one's average.
    (cache / "boss_times.json").unlink(missing_ok=True)
    # The loot filter starts from its defaults, and writes only to the
    # run's own folder (never the game's).
    (out / "loot_filter.json").unlink(missing_ok=True)
    filters = out / "filters"
    shutil.rmtree(filters, ignore_errors=True)
    # Exceptional bases' prices (the stand-in MrW scan, our own) start over.
    shutil.rmtree(cache / "loot_filter", ignore_errors=True)
    # Skill rotations start from nothing too.
    (cache / "pob-calc" / "rotations.json").unlink(missing_ok=True)
    # And the build history.
    shutil.rmtree(cache / "build-history", ignore_errors=True)
    # The login window's browser profile sits beside the cache: a login kept
    # from the last run would skip the login page.
    shutil.rmtree(out / "browser", ignore_errors=True)
    # "Ask Claude" starts without a key.
    (out / "claude.dat").unlink(missing_ok=True)
    cache.mkdir(parents=True, exist_ok=True)
    client_log = out / "Client.txt"
    client_log.write_text("", encoding="utf-8")
    real = Path(os.environ.get("LOCALAPPDATA", "")) / "poe2-pricer" / "cache"
    for name in ("icons", "game"):
        if (real / name).is_dir() and not (cache / name).exists():
            shutil.copytree(real / name, cache / name)
    config_file = out / "config.toml"
    config_file.write_text(scratch_config(config), encoding="utf-8")
    log = out / "requests.jsonl"
    log.unlink(missing_ok=True)
    (out / "transcript.jsonl").unlink(missing_ok=True)

    server = mock_sites.start(results=results, scenario=scenario, log=log, lists=lists)
    like = first_item(script)
    if like:
        server.mock.like = like
    url = f"http://127.0.0.1:{server.server_port}"
    env = dict(os.environ, POE2_PRICER_TRADE_URL=url, POE2_PRICER_NINJA_URL=url,
               POE2_PRICER_COE_URL=f"{url}/coe/", POE2_PRICER_GITHUB_URL=url,
               POE2_PRICER_SHARE_URL=f"{url}/share/",
               POE2_PRICER_LOGIN_URL=url,
               POE2_PRICER_CLAUDE_URL=f"{url}/claude",
               POE2_PRICER_REPORT_URL=f"{url}/report",
               POE2_PRICER_CLIENT_LOG=str(client_log),
               POE2_PRICER_NEVERSINK_URL=f"{url}/neversink/",
               POE2_PRICER_FILTER_DIR=str(filters),
               POE2_PRICER_POB_BUILD=POB_BUILD, **pob_env(script, pob_dir or app_pob()))
    base_cmd = [str(exe), "--config", str(config_file), "--cache-dir", str(cache)]
    if build := seed_history(script, out, base_cmd, env):
        env["POE2_PRICER_POB_BUILD"] = build.as_posix()
    cmd = [*base_cmd, "harness",
           "--script", str(script.resolve()), "--out-dir", str(out), "--at", *map(str, at),
           "--screen", screen]
    try:
        return subprocess.run(cmd, env=env, capture_output=True, text=True, timeout=timeout)
    finally:
        server.shutdown()


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("script", type=Path, help="the harness script (JSON)")
    ap.add_argument("--out-dir", type=Path, required=True)
    ap.add_argument("--scenario", choices=mock_sites.SCENARIOS, default="varied")
    ap.add_argument("--results", type=int, default=20, help="listings a search finds")
    ap.add_argument("--at", type=int, nargs=2, default=[200, 150], metavar=("X", "Y"))
    ap.add_argument("--screen", choices=("other", "off", "main"), default="other",
                    help="where the panel shows: other (a monitor besides the main one, or off every screen), off, main")
    ap.add_argument("--lists", help="a trade cache folder with stats-*.json and static-*.json")
    ap.add_argument("--config", help="extra config lines (TOML) for the scratch config")
    ap.add_argument("--timeout", type=int, default=600, help="seconds for the whole run")
    ap.add_argument("--exe", type=Path, default=DEFAULT_EXE)
    ap.add_argument("--pob-dir", type=Path, help="the PoB to run on (default: the app's own copy)")
    a = ap.parse_args()

    done = run(a.script, a.out_dir, scenario=a.scenario, results=a.results, at=a.at,
               lists=a.lists, config=a.config, timeout=a.timeout, exe=a.exe, screen=a.screen,
               pob_dir=a.pob_dir)
    sys.stdout.write(done.stdout)
    if done.returncode != 0:
        sys.stderr.write(done.stderr)
    out = a.out_dir.resolve()
    print(f"transcript: {out / 'transcript.jsonl'}")
    print(f"requests: {out / 'requests.jsonl'}")
    sys.exit(done.returncode)


if __name__ == "__main__":
    main()
