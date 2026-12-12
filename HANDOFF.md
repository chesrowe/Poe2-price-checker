# Hand-off

Updated 2026-12-12 by the session on the user's Windows PC, which took over
from the session that built M0 to M4 in a Linux container. Read `CLAUDE.md`
first for the rules.

## Where things stand

| Milestone | State | Where |
| --- | --- | --- |
| M0 to M2 | done | `main` |
| M3 Rate limiter, clients, disk cache | done, live checks pass | `main` |
| M4 Router, price summary, `check` | done, live prices seen | `main` |
| M5 Hotkey + capture | works in game | `main` |
| M6 Overlay panel, tray, settings | works in game; some checks left | `main` |
| M6+ Currency icons from the game's files | works in game | `main` |
| M6+ Listing tooltips, `preview` harness, more listings | seen in `preview` pictures, not yet in game | `main` |
| M6+ EE2 features: seller dots, "×N", price fixing, item filters, pseudo totals, poe.ninja trends, collapse, bulk exchange | seen in mock `preview` pictures; fee rule, afk status, collapse and the exchange seen live | branch `ee2-features` |
| M6+ Sell-price estimate with confidence | seen in mock `preview` pictures, not live or in game | `better-estimate` (off `ee2-features`) |
| M6+ Item pictures in the panel's title | seen in mock `preview` pictures (art from this PC's install), not in game | `item-icons` (off `better-estimate`) |
| M6+ Better/worse mark on each listing | seen in mock `preview` pictures, not live or in game | `item-icons` |
| M6+ Market at a glance (button and window) | data live via `market`; window seen in `preview` pictures; button and window made and clicked, not seen on a screen | `item-icons` |
| M7 Polish, release build | not started | |

`gui-wip`, `currency-icons` and `listing-tooltips` were merged into `main`
and pushed (the last on 2026-12-12); CI passed on Ubuntu, Windows and MSRV
1.88 each time. `ee2-features` is local and not pushed: all tests pass,
clippy and fmt are clean, the cross-platform crates build on 1.88. It was
built on 2026-12-12 while the user was away, checked with the mock harness. What has been seen by
hand is ticked in `docs/manual-checks.md`.

### What changed (items 1-9 on `main`, 10-17 on `ee2-features`, 18 on `better-estimate`, 19 to 30 on `item-icons`)

1. The draft's compile errors, plus one clippy lint.
2. **Rate limiter** (`rate_limit.rs`): the server's extra hits were added to
   one shared timeline at "now", so a 300 s window's count filled the 10 s
   window and the second search of a check was refused for ~10 s. The
   extras now count only against the rule that reported them (as EE2).
   Trade responses' rate-limit headers are logged at debug.
3. **`securable` fallback** (`pricer.rs`): the spec's fallback to
   `available` under 5 results was missing; in this league instant buyout
   finds almost nothing, so most checks were empty. `TradeQuote.widened`
   marks it; CLI and panel print a line.
4. **Panel**: closing with the hotkey left the empty transparent window on
   screen (now `close()` always moves it off-screen); the fill is opaque;
   listing stripes span the panel.
5. **Currency icons from the game's files** (the user dropped the "no
   reading game files" rule): the `pricer-bundle` crate reads the Steam
   install's `Bundles2` (index by MurmurHash64A of the lowercased path,
   Oodle via `oozextract`, DDS via `ddsfile` + `texture2ddecoder`). The trade
   site's `data/static` list maps currency ids to their art paths (the image
   link's base64 segment names the `.dds`). `icons::update` writes
   `cache/icons/<id>.png` and re-extracts when the index changes; the worker
   runs it on every reload; the panel draws an icon after each amount. New
   key `game_dir`, new command `poe2-pricer icons`. Seen working in game.
   The standalone client's `Content.ggpk` isn't supported.
6. **Listing tooltips**: hovering a listing row shows the item: title,
   properties, mods coloured by kind with their tiers (`P8`, `S3`), corrupted,
   the seller's note and online state (`trade::ItemDetails`, carried on
   `price::Listing.details`). A tooltip taller than the panel grows the window.
   Fixture `fetch_recorded.json` is a real fetch, anonymised.
7. **More listings** (the user relaxed rule 8 on 2026-12-11): fetches of 10
   go on until the listings come from 10 sellers, at most 100 (EE2's ceiling);
   a failed later fetch keeps what was found.
8. **`poe2-pricer preview`**: prices an item text with the overlay's code,
   opens the panel, optionally forces listing N's tooltip (`--hover N`), saves
   egui's rendered frame as a PNG and quits. Lets a session look at the panel
   without the game. The window is now sized to the panel exactly (it was
   1 px wider and taller, with a transparent strip).
9. **Rate limits kept on disk** (`cache/trade/rate_limits.json`): back-to-back
   `preview` runs got a 429 with a 600 s Fetch penalty on 2026-12-11, because
   each new process started blind. Limiters are now saved after every trade
   response and restored at start, penalties included, per site.
10. **Seller dots and repeats** (`price::Listing.seller/instant/listed_times`):
    instant buyout is a listing with a `fee` (EE2's rule; 7 of 7 live
    instant-buyout listings had one), away is `account.online.status ==
    "afk"` (seen live in a bulk exchange answer). "×N" counts the account's
    listings at the shown price; with collapse on (item 16) the site sends
    one listing a seller, so "×N" shows only with it off.
11. **Price fixing** (`price::likely_price_fixed`): at least 8 listings and
    fewer than a quarter priced in exalted, divine or chaos. EE2's own rule
    looks at more listings than a check fetches, so this is adapted. The
    panel's button sets `PriceIn::ExaltedDivine` and searches.
12. **Item and trade filters** (`query::QueryPlan`): `item_base` (the base,
    toggled into `base_type`), `item_level`, `quality`, `gem_level`,
    `rune_sockets` (`MinFilter`), `corrupted` (`FlagFilter`, can be off),
    `listed` (`trade_filters.indexed`), `price_in`
    (`trade_filters.price.option`), plus the status dropdown. Defaults as
    EE2: item level on for plain and unidentified bases; quality on past 20%
    for non-rare gear, from 16% for gems; rune sockets off.
13. **Pseudo totals** (`pseudo.rs`): EE2's rules for total elemental and
    chaos resistance, life and mana (strength/intelligence count twice) and
    each attribute. Which totals start on is EE2's (`Rule.on`): elemental
    and chaos resistance and life; not mana or the attributes; not chaos
    resistance that comes only from runes. A total that starts on turns off
    the stats it sums (EE2 removes them; here they stay listed). One that
    starts off leaves its stats as they were, so a mana or strength roll is
    still searched by its own mod (EE2 would search neither). A search of
    totals alone that finds nothing drops the last total on retry. EE2's
    pruning of attribute and single-resistance groups isn't needed: there
    are no single-resistance totals here and the attribute ones start off.
14. **poe.ninja trends**: `sparkline` on exchange and unique lines; the panel
    shows the 7-day change with a small chart; `check` prints it.
15. **Harness**: `scripts/mock_sites.py` (both sites, scenarios, request log)
    and `scripts/preview_mock.py` (one PNG per item). On this PC the Python is
    sandboxed and can't see `%LOCALAPPDATA%`; copy the real stat lists out
    with Git Bash and pass `--lists`.
16. **Collapse listings** (`collapse_listings`, on by default as EE2's
    "api" mode; `QueryPlan.collapse`, "one a seller" in the panel): sends
    `trade_filters.collapse`. Live, the site keeps the total and returns one
    listing a seller, so a fetch of ten reaches ten sellers.
17. **Bulk exchange** (`bulk.rs`, `Pricer::bulk`, `Policy::Exchange`):
    `POST api/trade2/exchange/poe2/{league}` (EE2 leaves out `poe2`; this is
    the path that answered live) wanting the item's static-list id
    (`TradeTags`, every static category) for exalted, divine and chaos less
    the item itself. Offers of one trade only, grouped by what is paid,
    cheapest per item first, 8 shown a group (EE2). One request, sent only
    when asked: the panel's "Bulk offers" button on a poe.ninja-priced
    stackable, `check --bulk`, `preview --bulk`. Its own rate-limit policy
    (`trade-exchange-request-limit`, 5 per 15 s when seen). Answers reused
    for 5 minutes. `securable`/`available` ask for online sellers (the
    exchange has no instant buyout), as EE2 does.
18. **Sell-price estimate** (`estimate.rs`, `Summary.estimate`, which
    replaced `median_of_5`): listings that aren't real prices get
    `Listing.left_out` (token prices when price-fixed, the cheapest few
    under a 3x gap with 3 listings above it, currencies without a rate);
    the 10 cheapest left are weighed by seller state and age; "worth" is
    the weighted median, "sells fast at" the weighted lower quarter;
    confidence drops for few sellers, spread, stale or offline listings,
    `SearchFacts` (widened, relaxed: then "at least"), price fixing. All
    thresholds are constants at the top of `estimate.rs`, guessed, not
    tuned against real sales: the user should judge them in game.
19. **Item pictures** (`items::ItemIndex::art_for`, `items::art_in_listings`,
    `icons::ItemArt`, `ToUi::ItemArt`): EE2's `items.ndjson` has an icon
    link for 3,618 of 4,063 entries, and the link's base64 segment names
    the art (`trade::art_path`, which now takes full links too). 2,169 of
    the 2,178 files it names are in the install (2026-12-12). Runemastered
    and Runeforged bases (most of the 445 without a link) use the plain
    base's. Otherwise a listing with the same base (and unique name) lends
    its `icon`. The worker extracts beside the check (not aborted with it):
    the index is opened once for every art EE2 names, and again for one it
    doesn't. PNGs in `icons/items/`, cleared when `icons::update` sees a new
    index stamp. `preview` waits for the picture (or its absence).
20. **Better/worse marks** (`versus.rs`, `Listing.versus`, set in
    `Pricer::search_in`): each listing's mod texts are matched like the
    item's (`matching::match_mods`), pseudo totals worked out the same way
    (`pseudo::totals`), and DPS read from the fetch's `extended`. For each
    stat the plan has on, the item's rolls of that stat (kind ignored) are
    summed and compared with the listing's: better, worse, mixed or same
    (within 2%). A stat with only a maximum counts lower as better. The row
    shows the word, the tooltip a line a stat. `mock_sites.py` now lists
    copies of the priced item (`Mock.like`, set by `preview_mock.py`) with
    rolls the same, higher, lower, or mixed by turns.
21. **The estimate weighs likeness** (`Versus::likeness`): 1 / (1 + 3 x the
    compared rolls' average relative difference), better or worse alike,
    multiplies each listing's weight. Listings are now compared inside
    `price::summarize` (`SearchFacts.plan`). Confidence drops to medium
    when the counted listings' average likeness is 0.6 or less ("listings'
    rolls differ from yours"). In the mock, "worth" moved from 39.4 to 30 ex,
    the exact copies being the cheap listings there.
22. **Tier badges** (`panel::tier_badge`): `StatFilter.tier` as EE2's
    `FilterModifierTiers` draws it, T1 filled yellow, T2 outlined, the rest
    grey (EE2 hides those unless "always show tier" is on), none for
    `map.*` categories. The listing tooltip's `P1`/`S2` tiers are yellow
    too. Assumes tier 1 is the best in PoE2's copy, as EE2 does (the low
    dagger in `fetch_recorded.json` has P8 to P10, which fits).
23. **Empty affix filters** (`query::add_empty_affixes`): for a magic or
    rare item not corrupted, mirrored, unmodifiable, sanctified or
    unidentified, and not a waystone or tablet, one pseudo filter for open
    prefixes and one for open suffixes
    (`pseudo.pseudo_number_of_empty_prefix_mods` / `_suffix_mods`, in the
    live stat list), off, min 1. Room: magic 1, rare 3, rare jewel 2 (a
    guess: check a rare jewel in game). Only when the copy names affixes
    (the advanced copy does). EE2's third button, "any empty affix"
    (`pseudo_number_of_empty_affix_mods`), isn't added.
24. **Defence filters** (`QueryPlan.defences`, `query::at_quality_20`):
    magic and rare armour pieces (`armour.*`) get armour, evasion and
    energy shield filters, on, min the stat range below, sent as
    `equipment_filters` `ar`/`ev`/`es`. Values at 20% quality: value x (1 +
    max(q, 20)/100) / (1 + q/100), EE2's `propAt20Quality` simplified; a
    corrupted, mirrored, unmodifiable or sanctified item keeps its own.
    Live (`defences_at_quality_20`), the site's `extended.es` for ten
    chests matched this within 1. Listings are compared on `extended.ar`
    `/ev/es`. Not added: EE2's block and spirit filters (block off in EE2,
    spirit for weapons).
25. **Market at a glance** (`pricer_core::market`, `Pricer::market`,
    `gui/market.rs`, the `market` command, `preview --market`): a tab for
    each poe.ninja exchange category (`market::TABS`; Ritual is "Omens"),
    rows dearest first in the display currency through `Rates`, the week's
    change and chart, and `KeyRates` (divine in exalted and chaos, exalted
    in chaos) from the Currency overview. A tab is fetched when shown and
    again after an hour. The "Market" button is its own small immediate
    viewport (transparent, on top, `WS_EX_NOACTIVATE` through `win::find`
    by title); a drag uses `StartDrag`, and `market::Drag` saves the place
    once the button has stayed put 0.7 s after a drag (never without one,
    so a window that sits a pixel off its place doesn't rewrite the
    config). The button shows only while the game or one of our windows is
    the foreground window (`win::game_or_ours_in_front`): a "front" thread
    looks every 250 ms and wakes the UI only when that changes; a hidden
    button's window is closed by egui and found again when it is back. The
    market window is a normal immediate viewport, like
    Settings; the tray has "Market at a glance". `CurrencyList` now takes
    every static category, so about 650 icons are extracted (3.6 s, once).
    `tracing-subscriber`'s `tracing-log` is on, so eframe's own errors
    reach the log file. Recorded fixtures `exchange_ritual.json` and
    `exchange_soul_cores.json` (live, 2026-12-12) feed the mock.
26. **Search waits for a click** (`route::waits_for_search`,
    `wait_for_search`, on by default): EE2's `smartInitialSearch`, read in
    its `CheckedItem.vue` on 2026-12-12. A trade-searched item is searched
    at once only if it is unique, unidentified, a charm, or has no trade
    category; anything else (rare, magic, normal, gem) shows
    `Content::Planned`: its filters and a Search button, no trade request.
    The worker sends `ToUi::Planned` from `Pricer::plan`; Search runs
    `Pricer::search` as before (widening and the dropped-mod retry
    included), and the item's picture is then taken from a listing if EE2's
    list had none. `check` (CLI) always searches; `preview --search` presses
    Search, and `preview_mock.py` passes it unless `--wait`.
27. **Filler mods** (`filler.rs`, `StatFilter.filler`), asked for by the
    user (light radius as the example): a short list of stat templates
    with a reason each. `query::stat_filter` starts them off, so they
    don't narrow the search or count in versus/likeness; the panel adds a
    "filler" badge (reason on hover) and greys their tier badge; `query
    --plan` and `check` print the reason. A test holds every template to
    `stats.ndjson`. Left off the list on purpose: accuracy, mana
    regeneration, flask/charm charges, ailment threshold, stun and freeze
    buildup (some builds pay for them).
    `filler::of` also says how to remove one (`Filler.remove`): Annulment
    or Chaos with the Sinistral/Dextral Annulment/Erasure omen for its
    side (names from the trade site's static list), odds 1 in the
    removable mods (explicit, desecrated, crafted) on that side, Whittling
    + Chaos, the other lines of a hybrid, and nothing for a corrupted,
    mirrored, sanctified or unmodifiable item or a fractured, implicit,
    rune or enchant mod. The panel shows it on hover over the row's text
    or badge, and paints a faint red band under filler rows;
    `preview --hover-filler` forces the first one's tooltip. Each line is a
    `filler::Removal` whose `uses` are trade ids (checked against the live
    static list on 2026-12-12), drawn as their icons from the cache; notes
    (hybrid, can't be removed) are in the filler orange.
28. **Thin-market warning** (`price::Thin`, `NinjaPrice::thin`,
    `price::thin_traded`): a unique's poe.ninja `listingCount` under 5, or
    a stackable's `volumePrimaryValue / primaryValue` under 0.5. The
    volume comes in sixths of a unit in every recorded answer (an hourly
    average over a few hours, perhaps; undocumented), so 0.5 is one or two
    trades; that flagged 27 of 133 recorded exchange lines (soul cores,
    runes and uncut gems most). Shown under the price in the panel (with
    the button to check it), as `thin` in `check`, and as grey prices and
    "(rarely traded)" in Market at a glance (`market::Row.thin`). Also: a
    7-day change of 0.0% is grey, not green.
29. **Links out** (`links.rs`, `ParsedItem.copied`): poe2db and wiki
    links in the panel's title row for `links::subject` (a unique's name,
    gear's base, else the item's name), and Craft of Exile for gear that
    can be crafted on (`Action::CopyItemAndOpen` copies the item's text
    for its "Import item", as it has no base parameter). poe2db's form was
    checked by fetching (apostrophes dropped); the wiki's is standard
    MediaWiki but its bot challenge stopped the check. EE2 has no such
    links. `ParsedItem.copied` is `#[serde(skip)]`, so no snapshot moved.
30. **Waystone check** (`waystone.rs`, `waystone_avoid`/`waystone_want`):
    EE2's map check, simplified to two lists of mod templates (each line
    with numbers as `#`, `waystone::template`), so lines without a trade
    stat still match. One row a mod (a hybrid is marked if any line is
    listed); clicking its mark (`Mark::next`) sends
    `Action::MarkWaystone`, which `App::change_config` saves (also used for
    the Market button's place now). Starter lists from
    `stats.ndjson`'s waystone mods (a test holds them to it), trimmed on
    2026-12-12 to what current guides flag (sources in `waystone.rs`). Config lists
    longer than a line are written one item a line.
31. **Recent checks** (`history.rs`, `market::RECENT`): every finished
    check (poe.ninja's price, or a trade search's estimate/lowest) is
    recorded by `App::record` into `History` (50 kept, one per item text,
    newest first) and saved to `<cache>/history.json`. Shown as the last
    tab of Market at a glance, with "Check again" (`price_text`) and
    "Clear"; `preview --market Recent` draws it. `Money` is now
    `Deserialize` too.
32. **Price drivers** (`drivers.rs`, `Summary.drivers`): over the counted
    listings (6+), each stat the search didn't ask for (implicits, runes
    and enchants aside) that 2+ listings have and 2+ lack, with the median
    price of those with it at least 1.5x those without; top 4. A driver the
    item has (`on_item`, an index into `plan.stats`) gets "Search with it".
    `versus::listing_stats` is shared with `compare`. The mock's listings
    from the tenth carry "14% increased Cast Speed" so previews show one.
33. **Good bases** (`base.rs`, `TradeQuote.base`, `good_base_min`): a base
    search (`is_base_search`: base named, item level on, every mod, DPS and
    defence filter off) gets a `Verdict` (Good at `good_base_min` exalted
    or more, Ordinary, Unlisted), set against the estimate's fair price
    through `Rates`. Normal gear (not waystones or flasks) no longer waits
    for Search (`route::waits_for_search`). Magic items get "Price as a
    base" (`base::as_base`).
34. **Unidentified uniques** (`TradeQuote.could_be`, `Pricer::could_be`,
    `items::uniques_on`, `route::unique_types`): every unique on the base,
    priced from poe.ninja's unique overviews for its kind (hourly cache,
    as any other; a failure only drops the prices), dearest first. The
    search for an unidentified unique now sets `identified: false`.
    Fixture `unidentified_unique_ring.txt` is hand-written; the mock serves
    a small hand-written `UniqueAccessories` answer for it.
35. **All-attributes total** (`pseudo.rs`): EE2's "+# total to all
    Attributes" (`pseudo_total_all_attributes`, sums only "# to all
    Attributes", off) and its pruning (`prune_attributes`, in
    `query::add_totals` only, so listings' totals for `versus` keep all).
36. **Bulk stock minimum** (`Content::Ninja.min_stock`, `Pricer::bulk(item,
    minimum)`): a "min stock" field under the bulk offers (0 = any, not
    sent), "Ask again"; `check --bulk --min-stock N`. The exchange cache is
    keyed by the request body, so a new minimum is a new request.
37. **Favourites and converter** (`market::{favourite_key, favourite,
    convert}`, `Row.divines`, `market_favourites`, gui `market::FAVOURITES`,
    `MarketUse::ToggleFavourite`): a drawn star on each row toggles a
    `Category:id` key in the config; the Favourites tab fetches each
    favourite's tab (one at a time, via `wanted`). The converter offers
    divine/exalted/chaos (from `KeyRates`) and every loaded row, valued in
    divines. `preview --market Favourites`.
38. **Price-move alerts** (`alerts.rs`, `alert_move_pct`, gui
    `Market::{recheck, seen}`): `Baselines` (key -> divines) in
    `<cache>/alerts.json`; a first sighting is a baseline, a move of the
    threshold either way is listed until "Seen". `Market::wanted` now also
    returns a stale favourite tab when alerts are on (window open or not),
    and the app wakes every 5 minutes (`ALERT_WAKE`) to let it; each tab is
    still asked at most hourly (STALE), within poe.ninja's budget. The
    Market button gets a red dot with the count.
39. **Live search alerts** (core `live.rs`, net `live.rs` + `Pricer::live`,
    gui `session.rs`, `market::{LiveAlert, LIVE}`, `Worker::live`): the
    user changed rule 7 on 2026-12-12 (CLAUDE.md, spec). The POESESSID is
    pasted in Settings and kept DPAPI-encrypted in `session.dat`
    (`Session` hides it in Debug). The socket
    (`wss://www.pathofexile.com/api/trade2/live/poe2/<league>/<search id>`,
    tokio-tungstenite over tokio-rustls with the platform verifier and
    ring) sends Cookie, the app's User-Agent and the site's Origin; it
    reads `{"auth":..}`, `{"new":[ids]}` and `{"result":"<token>"}` (fetched
    one at a time), pings every 25 s, gives up the handshake after 15 s,
    and never reopens by itself. A 403 HTML handshake is `Challenged`. At
    most 5 (`LIVE_MOST`). Not checked against the real site: the protocol
    comes from other tools' code (POEFlip, poe-trade-sniper's notes), and
    one says the socket may want Cloudflare cookies, which the app won't
    fake. `preview --live` works only against a stand-in; `mock_sites.py`
    answers the socket by hand.
    Audit fixes (2026-12-12): `Pricer` opens live sockets only at
    `trade::BASE_URL`, whatever `POE2_PRICER_TRADE_URL` says; only
    `preview --live` passes the stand-in (`Worker`'s `live_stand_in`).
    Each run of an alert's socket is numbered (`LiveAlert::{begin, stop}`)
    and news from an older run is dropped. Forget, or saving a different
    session, stops the alerts opened with the old one. A market tab that
    failed is asked for again after 15 minutes (`RETRY`), so one failure
    no longer ends a favourite's price-move alerts.
    Later rounds (four independent audits, same day):
    - Market: a tab once got keeps its board while refreshing and after a
      failed refresh (`Loaded::Got { asking, failed }`), so favourites and
      their moves don't blink out; the header's age adds the time since.
    - Live: the overlay refuses live alerts while `POE2_PRICER_TRADE_URL`
      names a stand-in; previews never load `session.dat`; the stand-in
      choice is `worker::{live_base, live_stand_in}` (tested). Forget
      drops the session and stops alerts even if the file can't be
      deleted. Missed listings are counted (`LiveAlert::missed`) and
      cleared on Reopen.
    - Recent checks: answers are matched to their item by check id
      (`App::checked_items`, the last 8), so late answers are kept.
      `QueryPlan::as_base` (set by `base::as_base`, not serialized) marks
      "Price as a base"; `base::prices_the_item` keeps such answers out
      while the mod filters are off, except for unidentified items
      (`identified == Some(false)`), whose base price is their own.
    - A board kept after a failed refresh has "Try again"
      (`Market::retry`). "Live alert" doesn't ask for the session when it
      would be refused (`live_refused` first). A blank
      `POE2_PRICER_*_URL` names no stand-in (`check::named`).
    - Tests: the App's decisions are free functions so they can be tested
      without a window: `live_refusal` (too many, stand-in, no session, in
      that order), `asks_for_session`, `replaces` (only a different
      session stops alerts), `history_entry`, `CheckedItems`,
      `market::board_age`. Live-socket tests answer fetches with generous
      rate limits (the limiter's cautious start made them take 18 s).
      The gui tests run only on Windows (the Windows CI job).
40. **Release, first run, updates**: `scripts/package.ps1` (zip of the exe
    and README in `dist/`, ignored), `.github/workflows/release.yml` (on a
    `v*` tag: test, package, draft release via softprops/action-gh-release;
    not run yet). First run: Settings opens with a welcome line when there's
    no contact. Tray "Check for updates": `pricer_net::update::latest` (one
    GET to api.github.com with the app's User-Agent, only when clicked; 404
    is "none", as a private repository answers) and
    `pricer_core::update::is_newer`; the note shows at the top of Settings.

## Next steps

1. **The user tries `ee2-features` and `better-estimate` in game** (`docs/manual-checks.md` lists
   what to look at), then merge into `main` and push (ask first), and check
   CI.
2. **EE2 features left**: none from the old list.
3. **Ideas from the 2026-12-12 research** (EE2's source, Sidekick,
   poe2scout, poe.ninja, player complaints), best first:
   Stash search and chat commands (EE2) send more keys than Ctrl+Alt+C,
   so they break rule 1; wealth tracking needs account access (rule 7).
4. **The rest of M6** (`docs/manual-checks.md`): the other ways the panel
   closes, editing a filter and searching again, the tray menu, mixed-DPI
   monitors.
5. **Decisions for the user** (below), then M7.

## Open decisions

- **The hotkey is swallowed system-wide.** `RegisterHotKey` takes Ctrl+D
  from every program while the overlay runs. EE2 listens without taking
  the key (a low-level keyboard hook). Options: tell users to pick an unused
  hotkey, or switch to a hook.

- **Clipboard restore** wasn't confirmed in game; the user called it minor.
- **The hotkey closes an open panel** (as the spec says), so a second item
  takes two presses. Ask whether a new press should price the new item.
- **The min/max chips** in the panel's filters (a muted "min"/"max" adds the
  bound on click) work but are not obvious.

## How the GUI works

- **Threads:**
  - **Main:** the eframe window. Its message loop also serves the global
    hotkey and the tray.
  - **`hotkey`:** blocks on `GlobalHotKeyEvent::receiver()`. On a press it
    runs `capture::capture`, then hands the parsed item to the worker.
  - **Worker:** a tokio runtime (`gui/worker.rs`) owning the `Pricer`. It
    runs one check at a time; a new one aborts the old. It sends `ToUi`
    messages over a channel and calls `ctx.request_repaint()`.
- **Capture** (`gui/capture.rs`):
  1. The foreground window's title must equal `window_title`; otherwise
     nothing is sent.
  2. Wait up to 300 ms for the hotkey's main key and Shift to be released.
  3. Send Ctrl+Alt+C with one `SendInput` call (6 key events).
  4. Poll `GetClipboardSequenceNumber` for up to 500 ms, then read the text
     with arboard.
  5. Put back the previous clipboard text, if `restore_clipboard` is on.
- **The panel window is never hidden.**
  - When idle it is 1x1 pixels at (-32000, -32000), so frames keep running.
    Showing it again goes through `SetWindowPos(SWP_NOACTIVATE)` (`win::place`)
    rather than `ViewportCommand::Visible`, which would activate it.
  - Its extended style gets `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW |
    WS_EX_TOPMOST` re-applied every frame (`win::set_styles`), because winit
    may rewrite the style.
  - On the first click, `WS_EX_NOACTIVATE` is removed and the panel activates
    itself, so Esc and editing work. On close, the keyboard goes back to the
    game.
- **Size and place:** the panel is measured each frame (`panel::WIDTH` 460
  points), converted to physical pixels with `pixels_per_point`, and placed
  16 px right of the cursor (left if there's no room), clamped to the game's
  monitor work area.
- **It closes when:**
  - the hotkey is pressed again;
  - the mouse leaves the panel after entering it (unless the panel was
    clicked);
  - `overlay_timeout_secs` pass without the mouse entering;
  - Esc is pressed;
  - the panel's x button is clicked.
- **Market at a glance:** see item 25. Screen grabs of the overlay's extra
  windows come out white while the display is asleep (any GL window does,
  even a bare eframe one), so look at them with `preview --market`.
- **Tray menu:** Price the clipboard, Market at a glance, Settings..., Reload data (forgets the
  trade league and stat lists), Open logs folder, Quit.
- **Settings window:** a normal window. It edits every config key, saves with
  `config_file::save`, and reloads the `Pricer`. A changed hotkey is
  registered again straight away. It opens by itself while `contact_email` is
  empty. It also has a **"Try an item"** box: paste item text, press "Price
  it", and the panel opens by the cursor. This tests everything except the
  capture, with no game needed.
- **Logs:** in overlay mode, at info level, to standard error and to
  `%LOCALAPPDATA%\poe2-pricer\logs\poe2-pricer.log`.

### Choices made, and where the draft departs from the spec

- **SendInput instead of enigo:** the keystroke is sent through the `windows`
  crate rather than enigo (which the spec lists), for exact control of the
  one keystroke. enigo isn't a dependency.
- **glow, not wgpu:** eframe 0.38 defaults to wgpu; glow was picked for the
  transparent window on Windows.
- **The hotkey always closes an open panel,** as the spec says (see "Open
  decisions").
- **Extra test paths:** "Price the clipboard" and the Settings test box are
  additions, for testing without the hotkey.

## Risks

Confirmed fine in game on 2026-12-11 (Windows 11, Windowed Fullscreen):
the panel appears on the first press without taking focus; the transparent
glow window has see-through corners and the idle window is invisible; the
game honours the synthesized Ctrl+Alt+C and copies in about 21 ms.

Still open:

- **Multi-monitor and DPI:** placement mixes physical cursor coordinates with
  egui's `pixels_per_point`. Check on monitors with different scaling.
- **A non-English client:** the parser handles English only.
- **Clipboard:** an image on the clipboard can't be restored, only text.
- **Console window:** the program is a console app, so double-clicking it
  also opens a console. That is useful while testing. For release (M7),
  consider `#![windows_subsystem = "windows"]` with `AttachConsole` for the
  CLI.

## Open items

- **poe.ninja's PoE2 data is thin** (December 2026): "Conquerors of
  Wraeclast" now has currency exchange prices, but uniques were not priced
  (The Eternal Spark fell back to a trade search). The code handles this;
  re-check when poe.ninja fills in.
- **The trade fixtures in `fixtures/http/trade/` are hand-written.** Live
  calls work now, so they can be replaced with recordings (no personal data:
  account names in listings are other players', so keep only a few, or
  anonymise them).
- **Lineage support gem routing guesses** that the gem's name contains an
  apostrophe, and stackables' poe.ninja categories are guessed from their
  names (`route.rs`, `BY_NAME`). Check against real items.
- **M7:**
  - errors and logs polish;
  - a release build that runs on a PC without Rust;
  - README setup, including the note that the game must run in Windowed
    Fullscreen (exclusive fullscreen can't be overlaid).
