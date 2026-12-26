r"""Stand-ins for the trade site and poe.ninja, so `poe2-pricer preview` and
`check` can run without sending GGG or poe.ninja anything. Most runs go
through `scripts/preview_mock.py`, which starts this for you.

    python scripts/mock_sites.py --port 8765 --scenario varied --results 20
    $env:POE2_PRICER_TRADE_URL = "http://127.0.0.1:8765"
    $env:POE2_PRICER_NINJA_URL = "http://127.0.0.1:8765"

The trade site serves its league list from `fixtures/http/trade`. The stat and
static lists come from `--lists DIR`, a trade cache folder holding GGG's own
answers (`stats-*.json`, `static-*.json`; the real one is
`%LOCALAPPDATA%\poe2-pricer\cache\trade`), so mods match as in game; without
it, from the cut-down fixtures, which match few mods. (A sandboxed Python, as
from the Microsoft Store, may not see `%LOCALAPPDATA%`: copy the folder out.)
It answers every search with RESULTS ids. What a fetch returns
depends on the scenario:

- `recorded`: the recorded (anonymised) fetch, cut to RESULTS.
- `varied`:   the recorded items with made-up listings: a seller listing the
              same item twice and three times at one price, sellers online,
              away and offline, instant buyouts (a `fee`), prices in exalts,
              a divine, an annul, ages from minutes to weeks.
- `fixed`:    like varied, but most listings ask 1 regal, in person: what
              price fixing looks like. A search with a currency filter gets
              varied ones.
- `regals`:   the same prices, all on instant buyout: real prices, however
              odd the currency, since anyone can buy at them.
- `empty`:    the search finds nothing.

When a run names the item being priced (`Mock.like`, which
`preview_mock.py` sets), the varied and fixed listings are that item instead,
its mod rolls changed by turns: the same, all higher, all lower, and the
first higher with the second lower, so the panel's better/worse marks show.

The bulk exchange answers with the recorded (anonymised) offers, turned into
offers of what was asked for, paid in turn in each currency the buyer has;
nothing in the `empty` scenario. A search with `collapse` on keeps one
listing a seller.

"Travel to Hideout": a search naming a seller (`trade_filters.account`),
as the app sends to find a listing again, finds the listings of that seller
handed out so far; a fetch with a session (a Cookie) gives each instant
buyout a made-up `hideout_token`; and `POST /api/trade2/whisper` answers
`{"success": true}` to a request with a session (401 without), or, with the
`travel` control set to `demand`, `{"success": false}` until the press says
`continue` (the site's "Teleport anyway?"). A session whose id starts with
`expired` is taken for none by fetches, as the real site takes a lapsed one.

The login window: `/my-account` sends anyone without the login page's cookie
to `/login`, whose form (sent by the page itself, there being nobody to type)
sets a POESESSID that pages can't read, and `/my-account` then has the
log-out link the app looks for. `/login` sets a visitor's POESESSID too, as
the real site does, so taking that one by mistake would show.

The Trader's searches: a weighted one finds made-up rares of the category
asked for, and one for a unique by name made-up copies of that unique.

The flip finder's searches for cheap rares (known by their "listed in the last
three days") find rings alone (FLIP_RINGS): a good one asking far too little
among poor ones. The search for its like that follows finds as good ones
asking what they are worth. poe.ninja's page of an exchange item (`details`)
is made up for a few (EXCHANGE_ITEMS): one with a gap between its markets,
one off its week's average.

A live search (`/api/trade2/live/...`, a WebSocket) accepts any session,
says `{"auth":true}`, announces three listings (`{"new":["L0","L1","L2"]}`)
and closes after a few seconds (a `live` control changes both). The log says whether a cookie came, never
what it was.

A harness script steers it while it runs, through its own API (never
logged, never faulted): `POST /__mock/set` changes the scenario, the number
of results, forgets the requests seen, or sets faults (a status such as 429
with Retry-After, a 403 challenge page, a delay; for requests whose path
holds a text, after letting some through, a number of times: see
`Mock.control`); `GET /__mock/requests` lists the requests seen.

poe.ninja serves `fixtures/http/ninja`: its leagues, the Currency, Runes,
UncutGems, Ritual (omens) and SoulCores exchange overviews, and empty answers
for the rest.

NeverSink's GitHub (POE2_PRICER_NEVERSINK_URL = <url>/neversink/) serves
the recorded `fixtures/neversink` Strict filter for any strictness asked,
with an ETag (a matching If-None-Match gets a 304).

`--log FILE` appends every request (method, path, body) to FILE as JSON
lines, so a run can be checked for what the app sent.
"""
import argparse
import base64
import copy
import datetime
import gzip
import hashlib
import re
import json
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import mock_claude

ROOT = Path(__file__).resolve().parent.parent / "fixtures" / "http"
# When the stand-in MrW scan was "taken": this run's start, so it's current.
MRW_STAMP = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")

# Craft of Exile's stand-in (POE2_PRICER_COE_URL = <url>/coe/): its page names
# the data file, as the site's does. The data is hand-written in the site's
# shape: Iron Ring's class, a few of the game's ring mods by their ids, with
# made-up weights (the real numbers are never kept in the repository).
COE_DATA_PATH = "json/poe2/9.9.9.9/data.json"
COE_PAGE = f'<script src="{COE_DATA_PATH}?v=1"></script>'
COE_RING_MODS = {
    **{f"Strength{n}": 1000 for n in range(1, 9)},
    **{f"Dexterity{n}": 1000 for n in range(1, 9)},
    **{f"IncreasedLife{n}": 1000 for n in range(1, 4)},
    **{f"IncreasedMana{n}": 800 for n in range(1, 4)},
    **{f"ColdResist{n}": 600 for n in range(1, 4)},
    **{f"FireResist{n}": 600 for n in range(1, 4)},
}


# Each stand-in mod's shown tags (by its id's start), for the Homogenising
# omens.
COE_TAGS = ["attribute", "life", "mana", "elemental", "cold", "fire", "resistance",
            "ulaman_mod", "kurgal_mod"]
COE_MOD_TAGS = {
    "Strength": ["attribute"], "Dexterity": ["attribute"],
    "IncreasedLife": ["life"], "IncreasedMana": ["mana"],
    "ColdResist": ["elemental", "cold", "resistance"],
    "FireResist": ["elemental", "fire", "resistance"],
}
# Each group's side, as the site gives it (1 prefix, 2 suffix); all of
# them the base's own (influence 6).
COE_MOD_TYPES = {"Strength": 2, "Dexterity": 2, "IncreasedLife": 1, "IncreasedMana": 1,
                 "ColdResist": 2, "FireResist": 2}

# Mods of other kinds a ring can have, by the game's ids: corruption
# enchantments (type 5) and what an Orb of Sacrifice upgrades them to
# (type 1000), desecrated mods (influence 1000, a lich's tag), and a
# Genesis Tree mod (influence 1009) that no orb may add.
COE_CORRUPTION = {
    "CorruptionStrength1": "CorruptionUpgradeStrength1",
    "CorruptionDexterity1": "CorruptionUpgradeDexterity1",
}
COE_DESECRATED = {
    "AbyssModArmourJewelleryUlamanSuffixStrengthAndDexterity": (2, "ulaman_mod"),
    "AbyssModArmourJewelleryKurgalSuffixDexterityAndIntelligence": (2, "kurgal_mod"),
    "AbyssModRingAmuletUlamanPrefixAttackDamageWhileLowLife": (1, "ulaman_mod"),
}
COE_GENESIS = ["GenesisTreeRingStrength"]


# A few essences and what each adds to rings (item class 5), by the game's
# ids, in the site's shape: Lesser and Perfect ones, and a Corrupted one.
COE_ESSENCES = {
    "CurrencyLesserEssenceAttribute": (0, ["Strength2", "Dexterity2", "Intelligence2"]),
    "CurrencyPerfectEssenceMana": (3, ["EssenceIncreasedManaPercent1"]),
    "CurrencyCorruptedEssenceBreach": (4, ["EssenceBreach"]),
}


def coe_data():
    def group(key):
        return next(i for i, kind in enumerate(COE_MOD_TAGS) if key.startswith(kind))
    mods = [{"id": i, "key": key, "group": group(key)} for i, key in enumerate(COE_RING_MODS)]
    weights = {str(i): w for i, w in enumerate(COE_RING_MODS.values())}
    groups = [
        {"id": i, "type": COE_MOD_TYPES[kind], "influence": 6,
         "tags": [COE_TAGS.index(t) for t in tags]}
        for i, (kind, tags) in enumerate(COE_MOD_TAGS.items())]
    keys = list(COE_RING_MODS)

    def more(key, group_id, weight=None):
        keys.append(key)
        mods.append({"id": len(keys) - 1, "key": key, "group": group_id})
        if weight is not None:
            weights[str(len(keys) - 1)] = weight
        return len(keys) - 1

    groups.append({"id": 50, "type": 5, "influence": 6, "tags": []})
    groups.append({"id": 51, "type": 1000, "influence": 6, "tags": []})
    upgrades = {}
    for enchant, upgrade in COE_CORRUPTION.items():
        from_id = more(enchant, 50, 1)
        upgrades[str(from_id)] = more(upgrade, 51)
    for n, (key, (side, lich)) in enumerate(COE_DESECRATED.items()):
        groups.append({"id": 60 + n, "type": side, "influence": 1000,
                       "tags": [COE_TAGS.index(lich)]})
        more(key, 60 + n, 1)
    groups.append({"id": 70, "type": 2, "influence": 1009, "tags": []})
    for key in COE_GENESIS:
        more(key, 70, 500)
    # The essences' own mods follow, with no group (no tags).
    for _, ess_mods in COE_ESSENCES.values():
        for key in ess_mods:
            if key not in keys:
                keys.append(key)
                mods.append({"id": len(keys) - 1, "key": key})
    # The Iron Ring, and (with the ring's pool, enough for the sockets'
    # script) a Divine Crown and a Silk Robe.
    items = [{"id": 1, "key": "Metadata/Items/Rings/FourRing1", "class": 33},
             {"id": 2, "key": "Metadata/Items/Armours/Helmets/FourHelmetStrInt5Endgame",
              "class": 33},
             {"id": 3, "key": "Metadata/Items/Armours/BodyArmours/FourBodyInt5", "class": 33}]
    essences = []
    by_essence = {}
    for n, (item, (kind, ess_mods)) in enumerate(COE_ESSENCES.items()):
        items.append({"id": 100 + n, "key": f"Metadata/Items/Currency/{item}"})
        essences.append({"id": n, "item": 100 + n, "type": kind})
        by_essence[str(n)] = {"5": [keys.index(k) for k in ess_mods]}
    return "coedata=" + json.dumps({
        "items": {"entries": items},
        "classes": {"entries": [{"id": 33, "class": 5, "group": 5}]},
        "essences": {"entries": essences, "byessences": by_essence},
        "mods": {"entries": mods, "corruption_upgrades": upgrades},
        "modgroups": {"entries": groups},
        "tags": {"entries": [{"id": i, "key": t, "label": i + 1} for i, t in enumerate(COE_TAGS)]},
        "classmods": {"33": weights},
    }) + ";"
SCENARIOS = ("recorded", "varied", "fixed", "regals", "empty")


def trade_list(name, lists):
    """The trade site's `name` list: from the `lists` folder, else the fixture."""
    found = sorted(Path(lists).glob(f"{name}-*.json")) if lists else []
    found = [p for p in found if not p.name.endswith(".meta.json")]
    if lists and not found:
        raise FileNotFoundError(f"no {name}-*.json in {lists}")
    return (found[-1] if found else ROOT / "trade" / f"{name}.json").read_bytes()

# poe.ninja's exchange categories with a fixture; others are empty.
EXCHANGE = {
    "Currency": "exchange_currency_more.json",
    "Runes": "exchange_runes.json",
    "UncutGems": "exchange_uncut_gems.json",
    "Ritual": "exchange_ritual.json",
    "SoulCores": "exchange_soul_cores.json",
}

# poe.ninja's unique overviews, hand-written: two of the Gold Ring's uniques,
# for an unidentified one's "could be" list. Others are empty.
UNIQUES = {
    "UniqueAccessories": {"core": {"primary": "divine"}, "lines": [
        {"name": "Andvarius", "baseType": "Gold Ring", "primaryValue": 2.5, "listingCount": 12},
        {"name": "Perandus Seal", "baseType": "Gold Ring", "primaryValue": 0.01,
         "listingCount": 40},
    ]},
}

# The varied listings, in order: (seller, price, currency). A seller named
# twice in a row at one price is one listing shown "x2". Amounts are whole:
# the trade site takes no fractions (it rounds 4.5 divines off).
VARIED = [
    ("Ada", 20, "exalted"),
    ("Ada", 20, "exalted"),
    ("Bo", 24, "exalted"),
    ("Cy", 30, "exalted"),
    ("Cy", 30, "exalted"),
    ("Cy", 30, "exalted"),
    ("Dee", 1, "divine"),
    ("Eli", 45, "exalted"),
    ("Fen", 1, "annul"),
    ("Gus", 60, "exalted"),
    ("Hal", 75, "exalted"),
    ("Ivy", 90, "exalted"),
    ("Jo", 120, "exalted"),
    ("Kit", 150, "exalted"),
    ("Lu", 200, "exalted"),
]

# The account whose shop the "My shop" window reads, and what it has for
# sale to begin with: (which of the recorded items, hours up, price,
# currency). The first asks far less than the made-up listings do, the
# second far more. `control`'s `shop` says which of them are there.
SHOP_ACCOUNT = "Me#1234"
SHOP = [
    (0, 2, 1, "exalted"),
    (1, 5, 40, "divine"),
    (0, 100, 24, "exalted"),
]


# The flip finder's rings: (price in exalted, mods with their tiers). The
# hunt finds HUNTED, the search for the first one's like finds ALIKE.
GOOD_RING = [("+110 to maximum Life", "P1"), ("+42% to Fire Resistance", "S1"),
             ("18% increased Rarity of Items found", "S1")]
POOR_RING = [("+20 to maximum Life", "P9"), ("+8% to Fire Resistance", "S8")]
HUNTED = [(30, GOOD_RING), (31, POOR_RING), (32, POOR_RING)]
# (A divine is 3939 exalted in the fixtures.)
ALIKE = [(30, GOOD_RING)] + [(8000 + 500 * i, GOOD_RING) for i in range(6)]

# poe.ninja's page of an exchange item, by its details id: what one costs in
# each market (at the fixture's rates: see `ninja_item`), as a multiple of
# its price, and that rate's multiple of the week before.
EXCHANGE_ITEMS = {
    "chaos-orb": ("chaos", {"divine": (1.0, 1.0), "exalted": (1.0, 1.25)}),
    "divine-orb": ("divine", {"exalted": (1.0, 1.0)}),
    "perfect-chaos-orb": ("perfect-chaos-orb",
                          {"divine": (1.0, 1.0), "exalted": (0.85, 1.0)}),
}


def flip_ring(id_, i, price, mods, now):
    """A ring the flip finder finds, as the trade site gives one."""
    sold = listing(0, now, "varied")
    sold["price"] = {"type": "~price", "amount": price, "currency": "exalted"}
    sold["account"]["name"] = f"Ringer{i}#0001" if id_.startswith("F") or i else "Ringer0#0001"
    return {"id": id_, "listing": sold, "item": {
        "id": id_, "rarity": "Rare", "name": "Mock Loop", "typeLine": "Ruby Ring",
        "baseType": "Ruby Ring", "ilvl": 80, "identified": True, "frameType": 2,
        "explicitMods": [{"description": text, "mods": [{"name": text, "tier": tier}]}
                         for text, tier in mods]}}


def listing(i, now, scenario, priced_in=None):
    """The made-up `listing` part of result `i`."""
    if scenario in ("fixed", "regals") and not priced_in and i % 5 != 4:
        seller, amount, currency = f"Fixer{i}", 1, "regal"
    elif i < len(VARIED):
        seller, amount, currency = VARIED[i]
    else:
        seller, amount, currency = f"Seller{i}", 200 + 25 * i, "exalted"
    minutes = int(3 + 1.9 ** min(i, 16))
    indexed = now - datetime.timedelta(minutes=minutes)
    out = {
        "method": "psapi",
        "indexed": indexed.strftime("%Y-%m-%dT%H:%M:%SZ"),
        "stash": {"name": "Tab 1", "x": i % 12, "y": i // 12},
        "price": {"type": "~price", "amount": amount, "currency": currency},
        "account": {
            "name": f"{seller}#{i // 100:04d}",
            "lastCharacterName": f"{seller}Char",
            "language": "en_US",
            "realm": "poe2",
        },
        "whisper": "@x Hi, I would like to buy your item listed for {0}",
    }
    # Sellers by turns: instant buyout, online, away, offline.
    state = i % 4
    if scenario == "regals":
        state = 0
    elif currency == "regal" and state == 0:
        # A price fixer never sells on instant buyout: it would be bought.
        state = 1
    if state == 0:
        out["fee"] = 9
    if state in (0, 1):
        out["account"]["online"] = {"league": "Standard"}
    elif state == 2:
        out["account"]["online"] = {"league": "Standard", "status": "afk"}
    return out


# The Trader's made-up listings, by the category searched: base, and a word
# for the name.
WEIGHTED_BASES = {
    "accessory.ring": ("Ruby Ring", "Loop"),
    "accessory.amulet": ("Amber Amulet", "Charm"),
    "accessory.belt": ("Rawhide Belt", "Cord"),
    "armour.helmet": ("Leather Hood", "Visor"),
    "armour.chest": ("Leather Vest", "Coat"),
    "armour.gloves": ("Suede Bracers", "Grip"),
    "armour.boots": ("Leather Shoes", "Tread"),
    # What an off-hand can hold, a category each (the Trader's kinds).
    "armour.shield": ("Splintered Tower Shield", "Ward"),
    "armour.buckler": ("Leather Buckler", "Guard"),
    "armour.focus": ("Twig Focus", "Song"),
    "weapon.sceptre": ("Rattling Sceptre", "Call"),
    # Weapons (the build optimizer searches every slot; the fixture build
    # holds a crossbow): damage mods, not life, so one can do better.
    "weapon.crossbow": ("Elegant Crossbow", "Bolt"),
    "weapon.dagger": ("Engraved Knife", "Fang"),
    "weapon.onemace": ("Wooden Club", "Knock"),
    # The Trader's jewel sockets: every kind of jewel is one category.
    "jewel": ("Ruby", "Spark"),
}
WEAPON_CATEGORIES = {"weapon.crossbow", "weapon.dagger", "weapon.onemace"}

# Listings from this one on carry EXTRA_MOD as well.
DEARER_FROM = 9
EXTRA_MOD = "14% increased Cast Speed"

# How each listing's rolls differ from the priced item's, by turns: a factor
# for every mod line, or for the first and second.
ROLLS = [(1.0, 1.0), (1.15, 1.15), (0.8, 0.8), (1.2, 0.8)]


_ICONS = None


def item_icon(name, base):
    """The trade site's picture URL for a listed item, from EE2's item list
    (data/en/items.ndjson): the unique's own by its name, else its base's.
    The real site sends one with every item; the app reads the game's art
    path out of it for the listing tooltip's picture. None when the list
    has no picture for it (some bases are "%NOT_FOUND%")."""
    global _ICONS
    if _ICONS is None:
        _ICONS = {}
        path = Path(__file__).resolve().parent.parent / "data" / "en" / "items.ndjson"
        try:
            with open(path, encoding="utf-8") as f:
                for line in f:
                    entry = json.loads(line)
                    icon = entry.get("icon", "")
                    if icon.startswith("http"):
                        _ICONS.setdefault(entry["name"], icon)
        except OSError:
            pass
    return _ICONS.get(name) or _ICONS.get(base)


def like_item(text, i, dearer_mod=None):
    """The fields of a listed copy of the item `text` (the game's copy), its
    mod numbers scaled by `ROLLS[i % 4]`. With `dearer_mod`, the cheaper
    listings lack the item's own mods holding that text, so it is one of
    the item's mods that "moves the price"."""
    lines = [l.strip() for l in text.splitlines()]
    name, base = "", ""
    top = lines[: lines.index("--------")] if "--------" in lines else lines[:4]
    header = [l for l in top if l and not l.startswith(("Item Class:", "Rarity:"))]
    rarity = next((l.split(":", 1)[1].strip() for l in lines if l.startswith("Rarity:")), "")
    if rarity in ("Rare", "Unique") and len(header) >= 2:
        name, base = header[0], header[1]
    elif header:
        base = header[0]
    mods, in_mod = [], False
    for l in lines:
        if l.startswith("{"):
            in_mod = "Modifier" in l and "Implicit" not in l
            continue
        if l.startswith("--------") or not l:
            in_mod = False
            continue
        if in_mod:
            mods.append(re.sub(r"\([^)]*\)", "", l).replace("  ", " ").strip())
    first, rest = ROLLS[i % len(ROLLS)]

    def scale(line, factor):
        return re.sub(r"\d+(\.\d+)?", lambda m: f"{float(m.group()) * factor:g}"
                      if "." in m.group() else str(round(int(m.group()) * factor)), line)

    explicit = [scale(m, first if n == 0 else rest) for n, m in enumerate(mods)
                if not (dearer_mod and dearer_mod in m and i < DEARER_FROM)]
    # The dearer listings (from the tenth, 60 exalted up) have one mod more,
    # so the panel's "What moves the price" has something to show.
    if i >= DEARER_FROM and not any("Cast Speed" in m for m in mods):
        explicit.append(EXTRA_MOD)
    extended = {}
    # A weapon's damage per second, as the site works it out, scaled alike.
    # "1.27 (augmented)": the number alone.
    aps = next((float(re.findall(r"\d+(?:\.\d+)?", l)[0]) for l in lines
                if l.startswith("Attacks per Second:")), 0)
    for key, prop in (("pdps", "Physical Damage:"), ("edps", "Elemental Damage:")):
        ranges = [l for l in lines if l.startswith(prop)]
        if ranges and aps:
            pairs = re.findall(r"(\d+)-(\d+)", ranges[0])
            extended[key] = round(sum((int(a) + int(b)) / 2 for a, b in pairs) * aps * first, 1)
    # An armour piece's defences at 20% quality, as the site keeps them.
    quality = next((int(re.findall(r"\d+", l)[0]) for l in lines if l.startswith("Quality:")), 0)
    for key, prop in (("ar", "Armour:"), ("ev", "Evasion Rating:"), ("es", "Energy Shield:")):
        shown = next((l for l in lines if l.startswith(prop)), None)
        if shown:
            value = int(re.findall(r"\d+", shown)[0])
            extended[key] = round(value * (100 + max(quality, 20)) / (100 + quality) * first)
    listed = {"name": name, "typeLine": base, "baseType": base, "explicitMods": explicit,
              "implicitMods": [], "properties": [], "rarity": rarity or "Rare",
              "extended": extended}
    icon = item_icon(name, base)
    if icon:
        listed["icon"] = icon
    return listed


def unique_item(i, name, base):
    """A made-up listing of the unique `name` for the Trader's "Uniques too"
    (ids `U<i>.<name|base in hex>`: the fetch is told nothing but ids). Its
    mods aren't the real one's: life enough to outdo the mock's rares, so a
    script can see it ranked among them."""
    return {
        "rarity": "Unique", "name": name, "typeLine": base, "baseType": base,
        "ilvl": 80, "identified": True, "frameType": 3,
        "explicitMods": [f"+{150 - 10 * (i % 5)} to maximum Life"],
    }


class Mock:
    def __init__(self, results=20, scenario="varied", log=None, lists=None):
        if scenario not in SCENARIOS:
            raise ValueError(f"unknown scenario {scenario!r}")
        # Listings a search finds, kept while the scenario is `empty` (which
        # finds none: see `found`) so another scenario finds them again.
        self.results = results
        self.scenario = scenario
        self.log = Path(log) if log else None
        self.stats = trade_list("stats", lists)
        self.static = trade_list("static", lists)
        self.lock = threading.Lock()
        # The last search's currency filter (`trade_filters.price.option`).
        self.priced_in = None
        # The Trader's last weighted search's category (`armour.helmet`).
        self.weighted = None
        # The item text being priced: listings copy its mods (see the docstring).
        self.like = None
        # One of its mods only the dearer listings have (see `like_item`).
        self.dearer_mod = None
        # Every request the app sent, for `GET /__mock/requests`.
        self.seen = []
        # Answers to give instead (see `control`).
        self.faults = []
        # The live socket: how many listings it announces at once, and how
        # long it stays open after (see `control`).
        self.live = {"new": 3, "hold_ms": 5000, "tokens": 0}
        # Each seller's listings handed out so far, for "Travel to
        # Hideout"'s search for one listing (see the docstring).
        self.sellers = {}
        # The flip finder has looked for cheap rares: a search for a ring's
        # like is its next (see the docstring).
        self.hunted = False
        # Which of SHOP are for sale (see `control`).
        self.shop = list(range(len(SHOP)))
        # How the whisper endpoint answers: `done`, or `demand` (in demand
        # until the press says `continue`).
        self.travel = "done"

    def control(self, change):
        """`POST /__mock/set`, from a harness script's `mock` step: any of
        `scenario`, `results`, `forget` (true: the requests seen so far are
        forgotten) and `faults`, a list replacing the faults set before:
        `{"on": "/search", "method": "POST", "status": 429,
        "retry_after": 30, "html": false, "delay_ms": 0, "after": 0,
        "times": 1}`. A fault answers requests whose path holds `on` (and of
        `method`, if given), the first `after` of them let through, then
        `times` times (always if none), with `status` after
        `delay_ms`; a 429 says `retry_after` in Retry-After and the rate
        limit state; `html` sends a page instead of JSON (a challenge).
        `live`: `{"new": 3, "hold_ms": 5000, "tokens": 0}`, how many listings
        the next live sockets announce at once, how long each stays open
        after, and whether they come as the real site sends them now
        (`tokens: 1`: `{"result": [...]}`, each fetched alone with the
        session) or as ids (`{"new": [...]}`). `dearer_mod`: a text; the
        item's own mods holding it are left off the cheaper listings.
        `travel`: `done` or `demand`, how the whisper endpoint answers
        "Travel to Hideout". `shop`: which of SHOP (`[0, 2]`) are still for
        sale."""
        with self.lock:
            if "scenario" in change:
                if change["scenario"] not in SCENARIOS:
                    raise ValueError(f"unknown scenario {change['scenario']!r}")
                self.scenario = change["scenario"]
            if "results" in change:
                self.results = int(change["results"])
            if "shop" in change:
                self.shop = [int(i) for i in change["shop"]]
                if any(not 0 <= i < len(SHOP) for i in self.shop):
                    raise ValueError(f"the shop has items 0 to {len(SHOP) - 1}")
            if "travel" in change:
                if change["travel"] not in ("done", "demand"):
                    raise ValueError(f"unknown travel {change['travel']!r}")
                self.travel = change["travel"]
            if "dearer_mod" in change:
                self.dearer_mod = change["dearer_mod"] or None
            if change.get("forget"):
                self.seen = []
            if "live" in change:
                unknown = set(change["live"]) - {"new", "hold_ms", "tokens"}
                if unknown:
                    raise ValueError(f"live knows no {sorted(unknown)}")
                self.live.update({k: int(v) for k, v in change["live"].items()})
            if "faults" in change:
                faults = []
                for f in change["faults"]:
                    unknown = set(f) - {"on", "method", "status", "retry_after", "html",
                                        "delay_ms", "after", "times"}
                    if unknown or "on" not in f:
                        raise ValueError(f"a fault needs \"on\", and knows no {sorted(unknown)}")
                    faults.append(dict(f))
                self.faults = faults

    def found(self):
        """How many listings a search finds: none while the scenario is
        `empty`, else `results`."""
        return 0 if self.scenario == "empty" else self.results

    def fault_for(self, method, path):
        """The fault that answers this request, if any (one use taken)."""
        with self.lock:
            for f in self.faults:
                if f["on"] in path and f.get("method", method) == method:
                    if f.get("after", 0) > 0:
                        f["after"] -= 1
                        continue
                    if "times" in f:
                        if f["times"] <= 0:
                            continue
                        f["times"] -= 1
                    return dict(f)
        return None

    def note(self, method, path, body):
        try:
            body = json.loads(body) if body else None
        except ValueError:
            body = body.decode("utf-8", "replace") if isinstance(body, bytes) else body
        entry = {"method": method, "path": path, "body": body}
        with self.lock:
            self.seen.append(entry)
            if self.log:
                with self.log.open("a", encoding="utf-8") as f:
                    f.write(json.dumps(entry) + "\n")

    def weighted_item(self, i, category=None):
        """A made-up listing for the Trader's weighted search (ids `W<i>`,
        or `W<i>.<category>`): an item of the searched category, its mods
        growing with `i` the other way round to its weighted sum, so PoB's
        order differs. The category rides in the id because each search
        must answer with ids of its own: the app keeps fetched listings by
        id, so one id list for every search handed every slot the first
        slot's items (found by the build optimizer's harness script)."""
        category = category or self.weighted or "accessory.ring"
        base, kind = WEIGHTED_BASES.get(category, WEIGHTED_BASES["accessory.ring"])
        if category in WEAPON_CATEGORIES:
            mods = [
                f"{200 + 5 * (i % 7)}% increased Physical Damage",
                f"Adds {30 + i % 5} to {70 + i % 9} Physical Damage",
                "+7 to Level of all Attack Skills",
            ]
            return {
                "rarity": "Rare", "name": f"Mock {kind} {i}", "typeLine": base, "baseType": base,
                "ilvl": 80, "identified": True, "frameType": 2,
                "explicitMods": mods,
                "pseudoMods": [f"Sum: {200 - 3 * i}"],
            }
        if category == "jewel":
            # Jewels' own mods: life or resistance on one would be a listing
            # the real site never has.
            return {
                "rarity": "Rare", "name": f"Mock {kind} {i}", "typeLine": base, "baseType": base,
                "ilvl": 80, "identified": True, "frameType": 2,
                "explicitMods": [
                    f"{5 + i % 9}% increased Projectile Damage",
                    f"{2 + i % 3}% increased Attack Speed",
                ],
                "pseudoMods": [f"Sum: {200 - 3 * i}"],
            }
        life = 40 + 7 * (i % 9)
        res = 12 + 3 * (i % 7)
        mods = [f"+{life} to maximum Life", f"+{res}% to Fire Resistance"]
        if i % 3 == 0:
            mods.append(f"+{8 + i % 5} to Strength")
        return {
            "rarity": "Rare", "name": f"Mock {kind} {i}", "typeLine": base, "baseType": base,
            "ilvl": 80, "identified": True, "frameType": 2,
            "explicitMods": mods,
            "pseudoMods": [f"Sum: {200 - 3 * i}"],
        }

    def fetch(self, ids, session=False):
        """The listings `ids`; `session`: the fetch came with a session, so
        each instant buyout carries a made-up hideout token, as the real
        site's does only then."""
        out = self.fetch_listings(ids)
        with self.lock:
            for r in out["result"]:
                name = r["listing"].get("account", {}).get("name")
                if name:
                    known = self.sellers.setdefault(name, [])
                    if r["id"] not in known:
                        known.append(r["id"])
                if session and "fee" in r["listing"]:
                    r["listing"]["hideout_token"] = f"mock.{r['id']}.token"
        return out

    def fetch_listings(self, ids):
        recorded = json.loads((ROOT / "trade" / "fetch_recorded.json").read_bytes())
        if self.scenario == "recorded":
            return {"result": recorded["result"][: len(ids)]}
        now = datetime.datetime.now(datetime.timezone.utc)
        items = [r["item"] for r in recorded["result"]]
        out = []
        for id_ in ids:
            if id_.startswith("S"):
                which, hours, amount, currency = SHOP[int(id_[1:])]
                sold = listing(0, now, "varied")
                sold["indexed"] = (now - datetime.timedelta(hours=hours)).strftime(
                    "%Y-%m-%dT%H:%M:%SZ")
                sold["price"] = {"type": "~price", "amount": amount, "currency": currency}
                sold["account"]["name"] = SHOP_ACCOUNT
                out.append({"id": id_, "listing": sold,
                            "item": dict(copy.deepcopy(items[which]), id=id_)})
                continue
            if id_.startswith("U"):
                number, _, tag = id_[1:].partition(".")
                name, base = bytes.fromhex(tag).decode().split("|")
                i = int(number)
                out.append({"id": id_, "listing": listing(i, now, self.scenario),
                            "item": unique_item(i, name, base)})
                continue
            if id_[0] in "FG":
                i = int(id_[1:])
                price, mods = (HUNTED if id_[0] == "F" else ALIKE)[i]
                out.append(flip_ring(id_, i, price, mods, now))
                continue
            if id_.startswith("W"):
                number, _, category = id_[1:].partition(".")
                i = int(number)
                item = self.weighted_item(i, category or None)
                out.append({"id": id_, "listing": listing(i, now, self.scenario), "item": item})
                continue
            i = int(id_.lstrip("L"))
            item = copy.deepcopy(items[i % len(items)])
            if self.like:
                item.update(like_item(self.like, i, self.dearer_mod))
            item["id"] = id_
            out.append(
                {"id": id_, "listing": listing(i, now, self.scenario, self.priced_in), "item": item}
            )
        return {"result": out}

    def exchange(self, body):
        """The recorded bulk exchange answer, made to offer what was asked
        for, paid in what the buyer has (empty in the `empty` scenario)."""
        recorded = json.loads((ROOT / "trade" / "exchange_recorded.json").read_bytes())
        if self.scenario == "empty":
            return {"id": "mock", "result": {}, "total": 0}
        try:
            query = json.loads(body)["query"]
            want, have = query["want"][0], query["have"]
        except (ValueError, KeyError, IndexError):
            return {"error": {"code": 2, "message": "bad exchange query"}}
        results = {}
        for n, (key, r) in enumerate(recorded["result"].items()):
            offer = r["listing"]["offers"][0]
            offer["item"]["currency"] = want
            offer["exchange"]["currency"] = have[n % len(have)]
            results[key] = r
        return {"id": "mock-exchange", "result": results, "total": len(results)}

    def handler(mock):
        class Handler(BaseHTTPRequestHandler):
            def send(self, data, status=200, trade=True):
                if not isinstance(data, bytes):
                    data = json.dumps(data).encode()
                self.send_response(status)
                self.send_header("Content-Type", "application/json")
                if trade:
                    self.send_header("X-Rate-Limit-Policy", "mock")
                    self.send_header("X-Rate-Limit-Rules", "Ip")
                    self.send_header("X-Rate-Limit-Ip", "100:10:60")
                    self.send_header("X-Rate-Limit-Ip-State", "1:10:0")
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

            def faulted(self, method):
                """Answers with a fault set by a script, if one matches."""
                f = mock.fault_for(method, self.path)
                if not f:
                    return False
                time.sleep(f.get("delay_ms", 0) / 1000)
                status = f.get("status", 200)
                if status == 200:
                    return False  # only a delay
                if f.get("html"):
                    data = b"<!DOCTYPE html><html><head><title>Just a moment...</title></head></html>"
                    self.send_response(status)
                    self.send_header("Content-Type", "text/html; charset=UTF-8")
                    self.send_header("Content-Length", str(len(data)))
                    self.end_headers()
                    self.wfile.write(data)
                    return True
                data = json.dumps({"error": {"code": 3 if status == 429 else 1,
                                             "message": f"mock fault {status}"}}).encode()
                self.send_response(status)
                self.send_header("Content-Type", "application/json")
                self.send_header("X-Rate-Limit-Policy", "mock")
                self.send_header("X-Rate-Limit-Rules", "Ip")
                self.send_header("X-Rate-Limit-Ip", "100:10:60")
                if status == 429:
                    wait = int(f.get("retry_after", 60))
                    self.send_header("Retry-After", str(wait))
                    self.send_header("X-Rate-Limit-Ip-State", f"101:10:{wait}")
                else:
                    self.send_header("X-Rate-Limit-Ip-State", "1:10:0")
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)
                return True

            def mock_api(self, method):
                """The harness's own requests: never noted, never faulted."""
                p = self.path.split("?")[0]
                if method == "GET" and p == "/__mock/requests":
                    with mock.lock:
                        seen = list(mock.seen)
                    return self.send({"requests": seen}, trade=False)
                if method == "POST" and p == "/__mock/set":
                    body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
                    try:
                        mock.control(json.loads(body))
                    except (ValueError, TypeError, KeyError) as e:
                        return self.send({"error": str(e)}, 400, trade=False)
                    return self.send({"ok": True}, trade=False)
                return self.send({"error": "no such mock call"}, 404, trade=False)

            def query(self):
                if "?" not in self.path:
                    return {}
                pairs = self.path.split("?", 1)[1].split("&")
                return dict(p.split("=", 1) for p in pairs if "=" in p)

            def do_GET(self):
                p = self.path.split("?")[0]
                if p.startswith("/__mock/"):
                    return self.mock_api("GET")
                if "/api/trade2/live/" in p:
                    return self.live()
                # Whether a session came (a live listing's token fetch), never what.
                mock.note("GET", self.path,
                          b'{"cookie": "sent"}' if self.headers.get("Cookie") else b"")
                if self.faulted("GET"):
                    return
                if p.startswith("/poe2/api/economy/"):
                    return self.ninja(p)
                if p.endswith("/repos/chesrowe/Poe2-price-checker/releases/latest"):
                    latest = json.loads((ROOT / "github" / "releases.json").read_bytes())[0]
                    return self.send(json.dumps(latest).encode(), trade=False)
                if p.endswith("/repos/chesrowe/Poe2-price-checker/releases"):
                    return self.send((ROOT / "github" / "releases.json").read_bytes(),
                                     trade=False)
                if p.endswith("/repos/kadircelebi/poe2-filtre-data/releases/tags/data"):
                    return self.mrw_release()
                if p == "/mrw/exceptional-mock.json.gz":
                    return self.mrw_scan()
                if p.startswith("/neversink/"):
                    return self.neversink()
                if p == "/coe/":
                    return self.send(COE_PAGE.encode(), trade=False)
                if p == "/coe/" + COE_DATA_PATH:
                    return self.send(coe_data().encode(), trade=False)
                if p.endswith("/data/leagues"):
                    return self.send((ROOT / "trade" / "leagues.json").read_bytes())
                if p.endswith("/data/stats"):
                    return self.send(mock.stats)
                if p.endswith("/data/static"):
                    return self.send(mock.static)
                if "/fetch/" in p:
                    ids = p.rsplit("/", 1)[1].split(",")
                    return self.send(mock.fetch(ids, self.signed_in()))
                if p in ("/login", "/login/in", "/my-account"):
                    return self.login(p)
                self.send({"error": {"code": 1, "message": "not mocked"}}, 404)

            def signed_in(self):
                """Whether the request's session is one the site still
                takes. Never what it is."""
                cookie = self.headers.get("Cookie") or ""
                return bool(cookie) and "POESESSID=expired" not in cookie

            def login(self, p):
                """The login window's pages (see the docstring)."""
                logged_in = "POESESSID=mocklogin" in (self.headers.get("Cookie") or "")
                to = cookie = None
                page = ""
                if p == "/login/in":
                    to, cookie = "/my-account", "mocklogin1"
                elif p == "/my-account" and not logged_in:
                    to = "/login"
                elif p == "/my-account":
                    page = '<a href="/logout">Log Out</a>'
                else:
                    cookie = "expiredvisitor"
                    page = ('<form action="/login/in"><button>Log in</button></form>'
                            '<script>setTimeout(() => document.forms[0].submit(), 2000)'
                            '</script>')
                self.send_response(302 if to else 200)
                if to:
                    self.send_header("Location", to)
                if cookie:
                    self.send_header("Set-Cookie", f"POESESSID={cookie}; Path=/; "
                                                   "HttpOnly; Max-Age=86400")
                data = f"<!doctype html><title>Mock</title>{page}".encode()
                self.send_header("Content-Type", "text/html")
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

            def live(self):
                """A live search's socket: the WebSocket handshake by hand
                (the standard library has none), two text frames, a pause,
                then close."""
                mock.note("GET", self.path, json.dumps({
                    "cookie": "sent" if self.headers.get("Cookie") else "none",
                    "origin": self.headers.get("Origin"),
                    "user_agent": self.headers.get("User-Agent"),
                }))
                key = self.headers.get("Sec-WebSocket-Key", "")
                accept = base64.b64encode(hashlib.sha1(
                    (key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()).decode()
                self.protocol_version = "HTTP/1.1"  # a WebSocket wants 1.1
                self.send_response(101)
                self.send_header("Upgrade", "websocket")
                self.send_header("Connection", "Upgrade")
                self.send_header("Sec-WebSocket-Accept", accept)
                self.end_headers()

                def frame(text):
                    data = text.encode()
                    head = bytes([0x81, len(data)]) if len(data) < 126 else \
                        bytes([0x81, 126]) + len(data).to_bytes(2, "big")
                    self.wfile.write(head + data)
                    self.wfile.flush()

                with mock.lock:
                    live = dict(mock.live)
                frame('{"auth":true}')
                time.sleep(0.5)
                ids = [f"L{i}" for i in range(live["new"])]
                frame(json.dumps({"result": ids} if live["tokens"] else {"new": ids}))
                time.sleep(live["hold_ms"] / 1000)
                try:
                    self.wfile.write(bytes([0x88, 0]))
                except OSError:
                    pass  # the app closed it first (Stop)
                self.close_connection = True

            def mrw_release(self):
                """MrW Overlay's data release, as GitHub's API lists it: one
                scan file, served below."""
                host = self.headers.get("Host", "127.0.0.1")
                listing = {"assets": [{
                    "name": "exceptional-mock.json.gz", "size": 400,
                    "updated_at": MRW_STAMP,
                    "browser_download_url": f"http://{host}/mrw/exceptional-mock.json.gz"}]}
                return self.send(json.dumps(listing).encode(), trade=False)

            def mrw_scan(self):
                """The hand-written scan (fixtures/http/github), scanned
                "now" so the app counts it current, gzipped."""
                text = (ROOT / "github" / "mrw-exceptional.json").read_text()
                data = gzip.compress(text.replace("SCANNED_AT", MRW_STAMP).encode())
                self.send_response(200)
                self.send_header("Content-Type", "application/octet-stream")
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

            def neversink(self):
                """NeverSink's filter (the recorded Strict one, whatever
                strictness is asked), with an ETag as GitHub sends."""
                data = next((ROOT.parent / "neversink").glob("*.filter")).read_bytes()
                tag = '"' + hashlib.sha1(data).hexdigest() + '"'
                if self.headers.get("If-None-Match") == tag:
                    self.send_response(304)
                    self.send_header("ETag", tag)
                    self.send_header("Content-Length", "0")
                    self.end_headers()
                    return
                self.send_response(200)
                self.send_header("Content-Type", "text/plain; charset=utf-8")
                self.send_header("ETag", tag)
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

            def ninja_item(self, details_id):
                """The page of one of EXCHANGE_ITEMS, its rates worked out
                from the Currency fixture's prices."""
                if details_id not in EXCHANGE_ITEMS:
                    return self.send({"item": {}, "pairs": []}, trade=False)
                id_, markets = EXCHANGE_ITEMS[details_id]
                board = json.loads((ROOT / "ninja" / EXCHANGE["Currency"]).read_bytes())
                worth = {l["id"]: l["primaryValue"] for l in board["lines"]}
                item = next(i for i in board["items"] if i["id"] == id_)
                pairs = []
                for currency, (now, change) in markets.items():
                    rate = worth[id_] / worth[currency] * now
                    pairs.append({
                        "id": currency, "rate": rate, "volumePrimaryValue": 5000,
                        "history": [{"rate": rate}] + [{"rate": rate / change}] * 9,
                    })
                self.send({"item": item, "pairs": pairs}, trade=False)

            def ninja(self, p):
                if p.endswith("/leagues"):
                    return self.send((ROOT / "ninja" / "leagues.json").read_bytes(), trade=False)
                kind = self.query().get("type", "")
                if p.endswith("/exchange/current/details"):
                    return self.ninja_item(self.query().get("id", ""))
                if "/exchange/" in p:
                    name = EXCHANGE.get(kind, "exchange_currency_empty.json")
                    return self.send((ROOT / "ninja" / name).read_bytes(), trade=False)
                return self.send(UNIQUES.get(kind, {"lines": []}), trade=False)

            def do_POST(self):
                if self.path.startswith("/__mock/"):
                    return self.mock_api("POST")
                body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
                mock.note("POST", self.path, body)
                if self.faulted("POST"):
                    return
                if self.path == "/claude/v1/messages":
                    # Claude's API (POE2_PRICER_CLAUDE_URL = <url>/claude).
                    return mock_claude.handle(self, body)
                if self.path == "/report":
                    # The bug report relay (POE2_PRICER_REPORT_URL = <url>/report).
                    return self.send({"url": "https://github.com/mock/app/issues/1"},
                                     status=201, trade=False)
                if self.path == "/share/pob/":
                    # pobb.in's stand-in (POE2_PRICER_SHARE_URL = <url>/share/):
                    # a shared build's id.
                    return self.send(b"MockBuild1", trade=False)
                if "/exchange/" in self.path:
                    return self.send(mock.exchange(body))
                if self.path.endswith("/api/trade2/whisper"):
                    return self.whisper(body)
                collapse = False
                seller = None
                try:
                    filters = json.loads(body)["query"].get("filters", {})
                    trade = filters.get("trade_filters", {}).get("filters", {})
                    mock.priced_in = trade.get("price", {}).get("option")
                    collapse = trade.get("collapse", {}).get("option") == "true"
                    seller = trade.get("account", {}).get("input")
                except (ValueError, KeyError, AttributeError):
                    mock.priced_in = None
                if seller == SHOP_ACCOUNT:
                    ids = [f"S{i}" for i in mock.shop]
                    return self.send({"id": "mock-shop", "result": ids, "total": len(ids)})
                if seller:
                    # "Travel to Hideout" finding one listing again: the
                    # seller's listings handed out so far.
                    with mock.lock:
                        ids = list(mock.sellers.get(seller, []))
                    return self.send({"id": "mock-seller", "result": ids, "total": len(ids)})
                found = mock.found()
                if (rings := self.flips(body)) is not None:
                    return self.send({"id": "mock-flips", "result": rings,
                                      "total": len(rings)})
                try:
                    query = json.loads(body)["query"]
                    # The Trader looking a unique up by name. A price check
                    # of a unique asks by name too, and gets the usual
                    # listings: only the Trader's says "not mirrored".
                    misc = query.get("filters", {}).get("misc_filters", {}).get("filters", {})
                    if query.get("name") and misc.get("mirrored", {}).get("option") == "false":
                        tag = f"{query['name']}|{query['type']}".encode().hex()
                        ids = [f"U{i}.{tag}" for i in range(min(found, 7))]
                        return self.send({"id": f"mocku.{tag[:16]}", "result": ids,
                                          "total": len(ids)})
                    weighted = query["stats"][0].get("type") == "weight"
                except (ValueError, KeyError, IndexError, TypeError, AttributeError):
                    weighted = False
                if weighted:
                    # The Trader's search: items of the category asked for.
                    category = (query.get("filters", {}).get("type_filters", {})
                                .get("filters", {}).get("category", {}).get("option"))
                    mock.weighted = category
                    # Ids and a query id of this category's own (see
                    # weighted_item).
                    tag = f".{category}" if category else ""
                    ids = [f"W{i}{tag}" for i in range(found)]
                    return self.send({"id": f"mockw{tag}", "result": ids, "total": found})
                ids = [f"L{i}" for i in range(found)]
                if collapse:
                    # One listing a seller: the varied list's repeats go.
                    seen = set()
                    kept = []
                    for i in range(found):
                        seller = VARIED[i][0] if i < len(VARIED) else i
                        if mock.scenario != "varied" or seller not in seen:
                            kept.append(f"L{i}")
                        seen.add(seller)
                    ids = kept
                self.send({"id": "mock", "result": ids, "total": found})

            def flips(self, body):
                """The flip finder's rings, for its searches; None for any
                other search."""
                try:
                    filters = json.loads(body)["query"]["filters"]
                    trade = filters["trade_filters"]["filters"]
                    category = filters["type_filters"]["filters"]["category"]["option"]
                except (ValueError, KeyError, TypeError):
                    return None
                if trade.get("indexed", {}).get("option") == "3days":
                    mock.hunted = True
                    ring = category == "accessory.ring" and mock.found()
                    return [f"F{i}" for i in range(len(HUNTED))] if ring else []
                if mock.hunted and category == "accessory.ring":
                    return [f"G{i}" for i in range(len(ALIKE))]
                return None

            def whisper(self, body):
                """The whisper endpoint "Travel to Hideout" presses: 401
                without a session (the site's own envelope), else done or,
                with `travel: demand`, in demand until `continue`."""
                if not self.headers.get("Cookie"):
                    return self.send({"error": {"code": 8, "message": "Unauthorized"}}, 401)
                try:
                    press = json.loads(body)
                except ValueError:
                    press = {}
                if not str(press.get("token", "")).startswith("mock."):
                    return self.send({"error": {"code": 2, "message": "Invalid token"}}, 400)
                done = mock.travel == "done" or press.get("continue") is True
                self.send({"success": done})

            def log_message(self, *args):
                pass

        return Handler


def start(port=0, **kwargs):
    """Serves in a background thread; returns the server (`server_port`)."""
    mock = Mock(**kwargs)
    server = ThreadingHTTPServer(("127.0.0.1", port), mock.handler())
    server.mock = mock
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--port", type=int, default=8765)
    ap.add_argument("--results", type=int, default=20)
    ap.add_argument("--scenario", choices=SCENARIOS, default="varied")
    ap.add_argument("--log")
    ap.add_argument("--lists", help="a trade cache folder with stats-*.json and static-*.json")
    a = ap.parse_args()
    server = ThreadingHTTPServer(
        ("127.0.0.1", a.port), Mock(a.results, a.scenario, a.log, a.lists).handler()
    )
    print(f"serving on http://127.0.0.1:{server.server_port}", flush=True)
    server.serve_forever()


if __name__ == "__main__":
    main()
