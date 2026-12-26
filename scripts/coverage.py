"""The running list of what the app counts: every notable, keystone and
ascendancy passive, and every line a unique item can have.

Ches asked for it on 2026-12-26: "a running list of passives that we model
versus that we don't model. That way, as time goes on, we can kind of look at
that list and just model more and more", and the same for unique items.

    cargo build -p pricer-app
    python scripts/coverage.py --pob <PathOfBuilding-PoE2 clone or PoB copy>

writes docs/coverage.md. `--page FOLDER` also writes the page Ches reads
(the same list, searchable), `--json FILE` the facts, `--check` only says whether
docs/coverage.md is up to date (exit 1 if not). Run it after a patch that
makes a line count, and when a new PoB is out.

How a line gets its verdict:

* The app's own helper reads it (`pob-calc`, op `coverage`, coverage.lua):
  PoB's parser, then the app's patches. Nothing read, or words left over, is
  "not counted": PoB drops such a line whole.
* What was read must also be used. PoB's parser knows many mods none of its
  calculations asks for, so each mod's name is looked for in the code of
  PoB's calculations, the driver and the patches. This is a search for names,
  not a proof: on 2026-12-26 it was compared with the names really asked for
  at run time (PoB's mod store traced over 4 builds and about 320 skills), and
  every difference was read by hand; docs/coverage-notes.toml has the ones the
  search gets wrong.
* A line hanging on something only the Configuration window can say ("if
  you've consumed a Frenzy Charge Recently") is "when ticked": it counts, but
  as nothing until the box is ticked or the skill rotation sets it.
* docs/coverage-notes.toml names the lines with nothing to work out, and what
  to model first.

"Counted" means the app reads the line and its calculations use it; it isn't
a check of every number against the game.
"""

import argparse
import html
import json
import os
import re
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CALC = ROOT / "crates/pricer-app/src/pob_calc"
LIST = ROOT / "docs/coverage.md"
NOTES = ROOT / "docs/coverage-notes.toml"
PAGE = ROOT / "scripts/coverage_page.html"

COUNTED, TICKED, NOT, NOTHING = "counted", "ticked", "not", "nothing"

# PoB builds many names out of pieces (`damageType .. "Penetration"`). What a
# variable piece can be; anything else around a piece is another name.
VARIABLE = (
    "Physical Lightning Cold Fire Chaos Elemental NonChaos Life Mana EnergyShield Ward Spirit "
    "Rage Armour Evasion Str Dex Int Bleed Poison Ignite Shock Chill Freeze Electrocute "
    "Electrocution Scorch Brittle Sap Pin HeavyStun Stun Daze Bleeding Attack Spell Projectile "
    "Melee Max Min MainHand OffHand Darkness Deflection Block Charm Flask Totem Trap Mine Minion "
    "Accuracy Frenzy Power Endurance Taken Reflect Convert Gain As No Presence Surrounded 1 2 3"
).split() + ["Ring 1", "Ring 2", "Ring 3"]
ANY = "(?:" + "|".join(sorted(VARIABLE, key=len, reverse=True)) + ")*"
STRING = re.compile(r"""(?:"((?:[^"\\\n]|\\.)*)"|'((?:[^'\\\n]|\\.)*)')""")
# Making a mod isn't using it: the name a mod is made with doesn't count.
WRITES = re.compile(
    r"""(NewMod|ReplaceMod|createMod|ConvertMod|P\.mod|\bmod|\bflag)\(\s*(["'])[\w: ']+?\2"""
)


class Names:
    """The names a set of Lua sources speaks of, whole or built of pieces."""

    def __init__(self, sources, keep_writes=False):
        self.whole, pieces = set(), set()
        for text in sources:
            text = re.sub(r"--\[\[.*?\]\]", "", text, flags=re.S)
            text = re.sub(r"--[^\n]*", "", text)
            if not keep_writes:
                text = WRITES.sub(r"\1(", text)
            for m in STRING.finditer(text):
                s = m.group(1) if m.group(1) is not None else m.group(2)
                before, after = text[: m.start()].rstrip(), text[m.end() :].lstrip()
                if before.endswith("..") or after.startswith(".."):
                    pieces.add(s)
                else:
                    self.whole.add(s)
            # `conditions.X = true`, `condList.X`: a name with no quotes.
            self.whole.update(re.findall(r"(?:conditions|condList|multipliers|output)\.(\w+)", text))
        self.pieces = {p for p in pieces if re.fullmatch(r"[A-Za-z: ]{3,}", p)}
        self.known, self.bare = {}, None

    def __contains__(self, name):
        if name not in self.known:
            self.known[name] = self._look(name) or self._look(name.split(":", 1)[-1])
        return self.known[name]

    def sets(self, name):
        """Whether these sources can set the condition or multiplier `name`.
        Looser than being asked for: what PoB builds these from ("Using" ..
        a weapon, "AffectedBy" .. a buff, "AffinityItem" .. a tag) has no
        short list, and a wrong yes only leaves a line as counted."""
        if not self.bare:
            self.bare = {w.split(":", 1)[-1] for w in self.whole}
        return name in self.bare or any(
            len(p) > 4 and (name.startswith(p) or name.endswith(p))
            for p in (q.split(":", 1)[-1] for q in self.pieces)
        )

    def _look(self, name):
        if name in self.whole:
            return True
        here = [p for p in self.pieces if p in name]
        return any(re.fullmatch(ANY + p + ANY, name) for p in here) or any(
            re.fullmatch(ANY + p + ANY + q + ANY, name) for p in here for q in here
        )


def pob_src(path):
    """The folder PoB runs from: a clone's `src`, or a copy itself."""
    path = Path(path).resolve()
    if (path / "src/Launch.lua").is_file():
        return path / "src"
    if (path / "Launch.lua").is_file():
        return path
    sys.exit(f"no Path of Building (PoE2) at {path}")


def pob_version(src):
    for manifest in (src / "manifest.xml", src.parent / "manifest.xml"):
        if manifest.is_file():
            found = re.search(r'<Version number="([^"]+)"', manifest.read_text(encoding="utf-8"))
            if found:
                return found.group(1)
    return "unknown"


def ask(exe, src):
    """The helper's own reading of every passive and unique."""
    asks = [{"op": "load", "new": True}, {"op": "coverage"}]
    with tempfile.TemporaryDirectory() as calc:
        env = dict(os.environ, POE2_PRICER_CALC_DIR=Path(calc).as_posix())
        # Every patch on, whatever this shell has set.
        env.pop("POE2_PRICER_PATCHES_OFF", None)
        run = subprocess.run(
            [str(exe), "pob-calc", "--pob-dir", str(src)],
            input="".join(json.dumps(a) + "\n" for a in asks),
            capture_output=True, encoding="utf-8", env=env, timeout=300,
        )
    answers = [json.loads(line) for line in run.stdout.splitlines()]
    if len(answers) != 3 or not all(a.get("ok") for a in answers):
        said = [a.get("error") for a in answers if not a.get("ok")]
        sys.exit(f"the helper didn't answer: {said or run.stderr[-800:]}")
    return answers[2]


class Judge:
    def __init__(self, src, notes):
        read = lambda p: p.read_text(encoding="utf-8")
        # What only shows numbers (the Calcs tab's layout, breakdowns) is left out.
        calcs = [read(p) for p in sorted((src / "Modules").glob("Calc*.lua"))
                 if p.stem not in ("CalcSections", "CalcBreakdown", "CalcFormat")]
        calcs += [read(src / f"Classes/{c}.lua") for c in ("PassiveSpec", "ModStore", "Item", "ItemsTab")]
        ours = [read(CALC / "driver.lua")] + [read(p) for p in sorted((CALC / "patches").glob("*.lua"))]
        options = read(src / "Modules/ConfigOptions.lua")
        skills = read(src / "Data/SkillStatMap.lua")
        self.used = Names(calcs + ours + [options])
        # A skill's own stats can hang on a condition a passive sets.
        self.skills = Names([skills] + [read(p) for p in sorted((src / "Data/Skills").glob("*.lua"))])
        # For what lines hang on, being set is what matters, so writes count.
        self.set_by_pob = Names(calcs, keep_writes=True)
        self.set_at_all = Names(calcs + ours + [options, skills], keep_writes=True)
        self.set_by_options = Names([options], keep_writes=True)
        many = lambda key: [re.compile(p, re.I) for p in notes.get(key, [])]
        self.nothing, self.empty_not = many("nothing"), many("empty_not_counted")
        self.fine = [re.compile(p) for p in notes.get("fine", [])]
        self.unused = set(notes.get("unused", []))

    def line(self, line):
        """(verdict, why) of one line."""
        text, read = line["text"].strip(), line["read"]
        if any(p.search(text) for p in self.nothing):
            return NOTHING, None
        if read in ("no", "part"):
            return NOT, "not read"
        if read == "empty":
            if any(p.search(text) for p in self.empty_not):
                return NOT, "not read"
            return COUNTED, None
        live = [m for m in line["mods"] if m not in self.unused
                and (m in self.used or ":" in m and m.split(":", 1)[1] in self.skills.whole)]
        if line["mods"] and not live and not all(any(p.search(m) for p in self.fine) for m in line["mods"]):
            return NOT, "read, but no calculation uses it"
        waits = False
        for need in line["needs"]:
            # "enemy/ActorCondition:Bleeding" -> its kind and name.
            kind, name = need.split("/")[-1].split(":", 1)
            if kind not in ("Condition", "ActorCondition", "Multiplier", "MultiplierThreshold"):
                continue
            if name == "nil" or "{" in name or name in line["mods"]:
                continue
            if not self.set_at_all.sets(name) and not any(m.endswith(":" + name) for m in line["mods"]):
                return NOT, "read, but nothing ever switches it on"
            if self.set_by_options.sets(name) and not self.set_by_pob.sets(name):
                waits = True
        return (TICKED, None) if waits else (COUNTED, None)


def judged(thing, judge):
    """`thing` with its lines' verdicts, and its own: counted, partly, not
    or nothing."""
    lines = []
    for line in thing["lines"]:
        text = line["text"].strip()
        verdict, why = judge.line(line)
        # PoB joins some lines before reading them, and the game's text wraps
        # others in the middle of a sentence: one effect, one line here.
        goes_on = line["read"] == "joined" or (text[:1].islower() and lines and lines[-1]["verdict"] == verdict)
        if goes_on and lines:
            lines[-1]["text"] += " " + text
            continue
        if text:
            lines.append({"text": text, "verdict": verdict, "why": why, "by": line["by"]})
    kinds = {line["verdict"] for line in lines} - {NOTHING}
    if not kinds:
        verdict = NOTHING
    elif NOT not in kinds:
        verdict = COUNTED
    elif kinds == {NOT}:
        verdict = NOT
    else:
        verdict = "partly"
    out = {k: thing[k] for k in ("name", "kind", "ascendancy", "class", "of", "base", "type") if thing.get(k)}
    return out | {"verdict": verdict, "lines": lines}


def picks(notes, things, key):
    """The notes' `first` or `working` entries, each with the passives and
    uniques that still have a line of it. One with none left is done."""
    out, done = [], []
    for entry in notes.get(key, []):
        patterns = [re.compile(p, re.I) for p in entry["match"]]
        who = []
        for thing in things:
            if any(l["verdict"] == NOT and any(p.search(l["text"]) for p in patterns) for l in thing["lines"]):
                if thing["name"] not in who:
                    who.append(thing["name"])
        (out if who else done).append({k: v for k, v in entry.items() if k != "match"} | {"who": who})
    return out, done


def tally(things):
    return {v: sum(t["verdict"] == v for t in things) for v in (COUNTED, "partly", NOT, NOTHING)}


def line_tally(things):
    lines = [l for t in things for l in t["lines"]]
    return {v: sum(l["verdict"] == v for l in lines) for v in (COUNTED, TICKED, NOT, NOTHING)}


GROUPS = (
    ("Keystones", lambda p: p["kind"] == "keystone"),
    ("Notables", lambda p: p["kind"] == "notable" and not p.get("ascendancy")),
    ("Ascendancy passives", lambda p: bool(p.get("ascendancy"))),
)


def label(thing):
    more = [thing.get("ascendancy"), thing.get("class") and thing["class"] + " only", thing.get("type")]
    more = [m for m in more if m]
    return thing["name"].strip() + (f" ({', '.join(more)})" if more else "")


def markdown(facts):
    out = [
        "# What the app counts: passives and unique items",
        "",
        "Made by `scripts/coverage.py`; don't edit it by hand. What a person adds",
        "(what to model first, lines with nothing to work out) is in",
        "`docs/coverage-notes.toml`.",
        "",
        f"Path of Building {facts['pob']} with the app's patches.",
        "",
        "Counted means the app reads the line and its calculations use it. It isn't",
        "a check of every number against the game. Lines marked *when ticked* add",
        "nothing until their box in the Configuration window is ticked or the skill",
        "rotation sets it.",
        "",
        "| | Counted | Partly | Not counted | Nothing to count |",
        "|---|---:|---:|---:|---:|",
    ]
    groups = [(n, [p for p in facts["passives"] if f(p)]) for n, f in GROUPS] + [("Unique items", facts["uniques"])]
    for name, things in groups:
        t = tally(things)
        out.append(f"| {name} | {t[COUNTED]} | {t['partly']} | {t[NOT]} | {t[NOTHING]} |")
    out += ["", "| Lines | Counted | When ticked | Not counted | Nothing to count |", "|---|---:|---:|---:|---:|"]
    for name, things in (("Passives", facts["passives"]), ("Unique items", facts["uniques"])):
        t = line_tally(things)
        out.append(f"| {name} | {t[COUNTED]} | {t[TICKED]} | {t[NOT]} | {t[NOTHING]} |")
    out += ["", "## Model these first", ""]
    for i, e in enumerate(facts["first"], 1):
        out.append(f"{i}. **{e['title']}** ({e['effort']}, {e['kind']}). {e['why']} On: {', '.join(e['who'])}.")
    for e in facts["working"]:
        out.append(f"\nBeing worked on: **{e['title']}**. On: {', '.join(e['who'])}.")
    for name, things in groups:
        out += ["", f"## {name}"]
        for verdict, title in (("partly", "Partly counted"), (NOT, "Not counted")):
            some = [t for t in things if t["verdict"] == verdict]
            if some:
                out += ["", f"### {name}: {title.lower()} ({len(some)})", ""]
            for t in some:
                out.append(f"- **{label(t)}**")
                for l in t["lines"]:
                    if l["verdict"] == NOT:
                        out.append(f"  - {l['text']}" + (f" *({l['why']})*" if l["why"] != "not read" else ""))
        for verdict, title in ((COUNTED, "counted"), (NOTHING, "nothing to count")):
            some = [label(t) for t in things if t["verdict"] == verdict]
            if some:
                out += ["", f"### {name}: {title} ({len(some)})", "", "; ".join(some) + "."]
    return "\n".join(out) + "\n"


def page(facts, folder):
    """The page Ches reads: the template with the picks put in, and the list
    itself beside it (it is too long to sit inside a page people edit)."""
    # `</` can't end the script it is put in.
    head = json.dumps({k: facts[k] for k in ("pob", "date", "first", "working")}, ensure_ascii=False)
    folder.mkdir(parents=True, exist_ok=True)
    html = PAGE.read_text(encoding="utf-8").replace("/*DATA*/null", head.replace("</", "<\\/"))
    (folder / "index.html").write_text(html, encoding="utf-8", newline="\n")
    things = [
        {"n": label(t), "g": group, "v": t["verdict"], "l": [[l["text"], l["verdict"]] for l in t["lines"]]}
        for group, some in [
            *((n, [p for p in facts["passives"] if f(p)]) for n, f in GROUPS),
            ("Unique items", facts["uniques"]),
        ]
        for t in some
    ]
    rows = ",\n".join(json.dumps(t, ensure_ascii=False, separators=(",", ":")) for t in things)
    (folder / "things.json").write_text(f"[\n{rows}\n]\n", encoding="utf-8", newline="\n")


def main():
    args = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    args.add_argument("--pob", required=True, help="a PathOfBuilding-PoE2 clone, or a PoB folder")
    args.add_argument("--exe", help="the program (default: target/debug)")
    args.add_argument("--date", default="", help="shown on the page (e.g. 26 December 2026)")
    args.add_argument("--page", type=Path, help="a folder for the page (index.html, things.json)")
    args.add_argument("--json", type=Path)
    args.add_argument("--check", action="store_true")
    a = args.parse_args()
    exe = a.exe or ROOT / "target/debug" / ("poe2-pricer.exe" if os.name == "nt" else "poe2-pricer")
    src = pob_src(a.pob)
    notes = tomllib.loads(NOTES.read_text(encoding="utf-8"))
    read, judge = ask(exe, src), Judge(src, notes)
    facts = {"pob": pob_version(src), "date": a.date}
    for key in ("passives", "uniques"):
        facts[key] = [judged(t, judge) for t in read[key]]
    things = facts["passives"] + facts["uniques"]
    done = []
    for key in ("first", "working"):
        facts[key], over = picks(notes, things, key)
        done += over
    for e in done:
        print(f"done, take it out of {NOTES.name}: {e['title']}")
    text = markdown(facts)
    if a.json:
        a.json.write_text(json.dumps(facts, ensure_ascii=False, indent=1), encoding="utf-8")
    if a.page:
        page(facts, a.page)
    for key in ("passives", "uniques"):
        print(key, tally(facts[key]), "lines", line_tally(facts[key]))
    if a.check:
        same = LIST.is_file() and LIST.read_text(encoding="utf-8") == text
        print("up to date" if same else f"{LIST.name} is out of date")
        return 0 if same else 1
    LIST.write_text(text, encoding="utf-8", newline="\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
