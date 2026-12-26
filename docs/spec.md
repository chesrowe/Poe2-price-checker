# PoE2 Price Check Overlay — Implementation Spec

Dec 11, 2026 · @Ches Rowe

## Overview

Build `poe2-pricer`, a small Windows desktop app in Rust. When the user presses a hotkey over an item in Path of Exile 2, it shows the item's market price in an always-on-top overlay. It copies the item's text the way the game allows, parses it, and prices it from poe.ninja (currency, uniques) or the official trade site search (everything else).

This spec is written for a coding agent. It fixes the architecture, data sources, wire formats and milestones. Exiled Exchange 2 (EE2, MIT-licensed, Electron/TypeScript) is the reference implementation: when this spec is silent on a parsing or query detail, match EE2's behavior.

**In scope (v1)**

- Windows 10/11 x64, game in Windowed Fullscreen or Windowed mode, English client
- One price-check hotkey; overlay panel near the cursor
- Pricing for currency/stackables, uniques, and rare/magic gear
- A headless CLI (`poe2-pricer check --file item.txt`) that runs the same pipeline without the game, so most work can be built and tested on any OS

**Out of scope (v1)**

- Linux/Proton, macOS, non-English clients
- Exclusive fullscreen
- Live search, whispers, buying, listing items, stash scanning, OCR, packaging or distribution (personal use only)
- Any interaction with the game beyond sending its own copy shortcut

## Hard constraints

These rules are non-negotiable.

1. **One keypress, one game action.** A hotkey press may send exactly one in-game action: the game's own copy-item shortcut (Ctrl+Alt+C). Never move the mouse, click, send more than one game command per press, or loop/repeat inputs. One exception (the user's choice, 2026-12-19): the loot filter's optional in-game reload pastes `/reloaditemfilter` into the chat once per newly written filter, right after a loading screen, with the game in front.
2. **No client access.** Never read or write game memory, inject code, hook DirectX, or modify game files. Game files may be read (e.g. for icons): the user decided this on 2026-12-11 and confirmed it on 2026-12-13 for this personal-use, undistributed app, knowing GGG's developer docs ban tools that "interact with the game or game files". Item data still comes only from the clipboard, and prices only over HTTPS.
3. **Only foreground PoE2.** Send the copy keystroke only when the foreground window's title is exactly `Path of Exile 2` (configurable).
4. **Respect server rate limits.** Parse GGG's `X-Rate-Limit-*` headers on every trade response and never send a request the current state forbids. On HTTP 429, stop all trade requests until `Retry-After` expires. Never retry in a loop.
5. **Identify the app.** Every HTTP request sends `User-Agent: poe2-pricer/<version> (contact: <email from config>)`. The app refuses to send trade requests until a contact email is configured.
6. **Be gentle with poe.ninja.** Use conditional requests (ETag), cache on disk, and refresh at most hourly.
7. **No password; the POESESSID only for live alerts.** The app never asks for a password. Searches and fetches run anonymously, except the Trader's (Path of Building's "Trade for these items"), which the trade site takes only signed in: they carry the user's GGG sign-in (PoB's OAuth client, with `account:trade`; the user chose this on 2026-12-16), as PoB's own Trader's do. Live search alerts (added 2026-12-12 at the user's request, for personal use, knowing GGG's terms don't allow sharing the session) use the POESESSID the user pastes into Settings or, since 2026-12-22 at the user's request, gets from the app's own login window (they log in on GGG's page; the app sees only the cookie): kept encrypted with Windows DPAPI, never in the config or logs, sent only to the trade site's live-search socket and, for the listings that socket announces as tokens, the fetch of each token (the site refuses a token fetched without the session it was sent to; the user allowed this on 2026-12-14), opened only when asked, never reopened by itself.

## Architecture

&#91;embedded content: price-check pipeline · capture, parse, three pricing paths\]

Everything after the clipboard poll is pure Rust with no game interaction, so it can be driven from the CLI with a saved item text. Only the four top-row steps need Windows and a running game.

## Item capture and parsing

The game copies an item's text to the clipboard when the user presses Ctrl+C over it. Ctrl+Alt+C copies the advanced description, which adds affix type, tier and roll ranges. The app always uses the advanced form because it says which section each mod belongs to.

### Capture sequence (on hotkey press)

1. Check the foreground window title. If it isn't PoE2, do nothing.
2. Read and remember the current clipboard text, then set the clipboard to empty.
3. Send Ctrl+Alt+C. Press only modifiers the user isn't already holding (check with `GetAsyncKeyState`), tap C, then release the added modifiers about 10 ms later. The game sometimes drops releases sent with no delay.
4. Poll the clipboard every 48 ms for up to 500 ms. Accept text that starts with ` Item Class:  ` or ` Rarity:  ` (uncut gems start with `Rarity:`).
5. If `restore_clipboard` is on (default on), write the saved text back.
6. On timeout, show a small "No item under cursor" toast and stop.

The default hotkey is Ctrl+D (EE2's default). These timings come from EE2's `HostClipboard.ts` and `Shortcuts.ts`.

### Clipboard text format

Sections are separated by a line of exactly `--------`. Example (advanced copy of a rare bow, from EE2's test fixtures):

```text
Item Class: Bows
Rarity: Rare
Oblivion Strike
Rider Bow
--------
Physical Damage: 36-61
Elemental Damage: 27-36 (fire), 9-13 (cold), 5-82 (lightning)
Critical Hit Chance: 5.00%
Attacks per Second: 1.20
--------
Requires: Level 51, 103 (augmented) Dex
--------
Item Level: 80
--------
{ Prefix Modifier "Shocking" (Tier: 4) — Damage, Elemental, Lightning, Attack }
Adds 5(1-5) to 82(62-89) Lightning Damage
{ Suffix Modifier "of Radiance" (Tier: 1) — Attack }
+57(41-60) to Accuracy Rating
15% increased Light Radius
```

### Parser requirements

Implement `parse(text: &str) -> Result<ParsedItem, ParseError>` as a pure function with no I/O.

- **Header section:** `Item Class: <class>`, `Rarity: <Normal|Magic|Rare|Unique|Currency|Gem|…>`, then 1–2 name lines. Rare and unique items have name + base type; normal items have only a base; magic items have a single line with affixes around the base, so resolve the base by longest match against the known base-type list.
- **Properties:** `Item Level: N`, `Stack Size: a/b` (thousands separators possible), `Quality: +N% (augmented)`, `Waystone Tier: N`, `Sockets: …`, armour/evasion/ES/spirit, weapon damage lines, `Requires: …`.
- **Flags:** standalone lines `Corrupted`, `Mirrored`, `Unidentified`, `Sanctified`.
- **Mod headers:** `{ Prefix Modifier "Name" (Tier: N) — tags }`, `{ Suffix Modifier … }`, `{ Implicit Modifier — … }`, `{ Unique Modifier — … }`, plus corruption-enhancement and desecrated variants. Each header applies to the lines below it until the next header or section break.
- **Roll ranges:** `5(1-5)` means value 5, range 1–5. Keep the value and range. Ranges may be negative or decimal.
- **Line suffixes:** strip and record `(implicit)`, `(rune)`, `(enchant)`, `(desecrated)`, `(crafted)`, `(fractured)`, `(augmented)`, and `  — Unscalable Value `.
- **Reminder text:** skip lines wrapped in parentheses.
- **Flavour text and unknown sections:** keep them as raw text. Never fail the whole parse because of an unknown line; collect it in `unparsed_lines`.

`ParsedItem` holds at least: `class`, `rarity`, `name`, `base_type`, `item_level`, `stack_size`, `quality`, `flags`, `mods: Vec<ParsedMod { kind: Explicit|Implicit|Rune|Enchant|Desecrated|Crafted|Fractured, affix: Option<Prefix|Suffix>, tier, lines, values: Vec<Roll> }>`, `properties`, `unparsed_lines`.

## Trade site API (trade2)

Base URL: `https://www.pathofexile.com`. These endpoints are the ones the official trade website calls. They can change without notice, so isolate them behind a `TradeClient` trait and keep the JSON types in one module.

| Purpose | Method + path | Notes |
| --- | --- | --- |
| Leagues | `GET /api/trade2/data/leagues` | `{ result: [{ id, text }] }`. Ids look like `Standard` or a challenge league name. Fetch at startup. |
| Stat ids | `GET /api/trade2/data/stats` | `{ result: [{ id: "explicit", entries: [{ id: "explicit.stat_123", text: "+# to maximum Life", type }] }] }`. Used to validate stat ids. Cache on disk for 24 h. |
| Item names | `GET /api/trade2/data/items` | Unique names and base types by category. Cache 24 h. |
| Search | `POST /api/trade2/search/poe2/{league}` | Body is `TradeRequest` (below). Returns `{ id, result: [string], total, inexact? }`. |
| Fetch | `GET /api/trade2/fetch/{id1,…,id10}?query={searchId}` | Up to 10 result ids per call. Returns `{ result: [FetchResult \| null] }`. |

Sources disagree on the search path: EE2 posts to `/api/trade2/search/{league}`, while other clients post to `/api/trade2/search/poe2/{league}`, which matches the website's own URL. At milestone M3, probe both once with a minimal query and keep whichever returns 200 as a single constant. URL-encode the league in paths. Send `Content-Type: application/json` and `Accept: application/json`. Responses with an `error` object (`{ code, message }`) are errors even on HTTP 200.

### Search request shape

```json
{
  "query": {
    "status": { "option": "securable" },
    "type": "Rider Bow",
    "stats": [{
      "type": "and",
      "filters": [
        { "id": "explicit.stat_<n>", "value": { "min": 52 } }
      ]
    }],
    "filters": {
      "type_filters": { "filters": { "rarity": { "option": "nonunique" } } },
      "misc_filters": { "filters": { "corrupted": { "option": "false" } } }
    }
  },
  "sort": { "price": "asc" }
}
```

- `status.option`: `securable` (instant buyout via merchant tabs) by default, falling back to `available` when the result count is under 5. Config can force `online` or `any`.
- `name` is set for uniques, `type` for base type.
- Filter groups used in v1: `type_filters` (rarity, category, ilvl, quality), `equipment_filters` (pdps, edps, dps, ar, ev, es, spirit, rune\_sockets), `req_filters`, `map_filters` (map\_tier), `misc_filters` (corrupted, identified, mirrored, sanctified, gem\_level), `trade_filters` (price, collapse).
- Copy the full field list from EE2's `TradeRequest` interface in `pathofexile-trade.ts`.

### Fetch result (fields used)

`result[i].listing.price = { amount, currency, type }`, `listing.indexed` (ISO time), `listing.account.name`, `item.ilvl`, `item.corrupted`, `item.explicitMods`, `item.implicitMods`. Skip `null` entries and entries with no price.

### Rate limiting

GGG returns rate-limit headers on every response:

```text
X-Rate-Limit-Policy: trade-search-request-limit
X-Rate-Limit-Rules: Ip
X-Rate-Limit-Ip: 8:10:60,15:60:120,60:300:1800
X-Rate-Limit-Ip-State: 1:10:0,1:60:0,1:300:0
```

(Values shown are illustrative only.) Each rule is `max_hits:period_secs:penalty_secs`. Each state is `current_hits:period_secs:active_penalty_secs`.

- Keep one limiter per policy (search, fetch). Initialize each conservatively at 1 request per 5 s (EE2's default) until the first response arrives.
- After every response, replace the local rules with the server's rules and seed hit counts from the state values.
- Before sending, compute the wait until every window has room. If the wait is over 10 s, don't queue: show "Rate limited, try again in Ns" in the overlay.
- If any state reports an active penalty, or on HTTP 429, block that policy until `Retry-After` (or the penalty) expires.
- Cache search+fetch results for 10 minutes (5 until 2026-12-19), keyed by the canonical request JSON, so repeated checks of the same item cost nothing.

### Request budget per price check

At most three searches: the first, again as `available` when an instant-buyout search finds fewer than 5, and again without the lowest-tier mod when nothing matches. Then fetch the results 10 at a time, in order, until they come from at least 10 distinct sellers, never more than 100 listings (EE2's ceiling). A refused or failed fetch ends the fetching and keeps what was found. (Relaxed on 2026-12-11 from one search and at most 20 listings.)

## Stat matching

Rare pricing needs each mod line mapped to a trade stat id, such as `+57 to Accuracy Rating` → `explicit.stat_<n>` with `min: 57`. This is the hardest part of the project, so don't build the mapping from scratch: vendor EE2's.

### Data source

Copy `renderer/public/data/en/stats.ndjson` (about 2,500 lines) and `items.ndjson` from the EE2 repo into `data/en/`. Keep EE2's MIT license text next to them in `data/LICENSE-EE2` and credit it in the README. Each `stats.ndjson` line is one stat:

```json
{"ref": "# Charm Slot", "better": 1,
 "matchers": [{"string": "# Charm Slots"}, {"string": "# Charm Slot", "value": 1}],
 "trade": {"ids": {"explicit": ["explicit.stat_2582079000", "explicit.stat_554899692"],
                   "rune": ["rune.stat_554899692"]}},
 "id": "num_charm_slots"}
```

- `matchers[].string` is a template where `#` stands for a number. Some matchers carry a fixed `value` or a `negate` flag for inverted wording ("reduced" vs "increased").
- `trade.ids` maps mod kind (explicit, implicit, rune, enchant, desecrated, fractured, pseudo) to candidate trade ids.
- `better` is 1 if higher is better, -1 if lower is better. Other fields seen in the file: dp (value is a decimal), matchers\[\].advanced (template only valid for the advanced copy), trade.option (option-style filter instead of min/max), trade.inverted, and fromAreaMods. Some entries have no trade ids; treat those as display-only.
- Embed these files with `include_str!` and parse them once at startup into an index keyed by the template string.

### Matching algorithm

1. For each mod's lines, replace every number (including roll-range notation like `5(1-5)`) with `#` and record the values.
2. Look up the template. If no match, retry with consecutive lines joined by `\n`, since some stats span 2–3 lines (EE2's `linesToStatStrings`).
3. Pick the trade id list for the mod's kind. If a kind has several ids (local vs global variants), prefer the one that exists in the live `/data/stats` response and applies to the item's class (local stats on weapons and armour).
4. Apply `negate` by flipping the sign of the value.
5. Lines that don't match go to `unmatched` and are shown greyed out in the overlay, never silently dropped.

### Default rare query

- Include every matched explicit and implicit mod, and fractured, desecrated and rune mods under their own kinds. A rune line that the socketables worked out from the item's rune lines add up to (`socketables::identify`) is listed but off: the same socketables can be bought and socketed into any listing, and the pdps filter's minimum is taken from the DPS without their local increased Physical Damage. A rune line no socketable explains stays on.
- Set `min` to the rolled value minus 10% (`stat_range_pct`, configurable) for `better = 1` stats. For `better = -1`, set `max` to the value plus 10%.
- Add `type` (base type) only if the user enables "match base" (off by default). Always add the item category.
- Top mods (since 2026-12-19, `quick_mods`, on by default; `pricer_core::quick`): for a magic or rare item that can still be changed (not corrupted, mirrored, sanctified, fractured or unidentified; not a waystone, tablet, relic, flask or charm), only the mods the price hangs on stay on: each mod's worth (0 to 10, a table of what buyers pay, from mrw-overlay-poe2) times its tier's share (1.0 at T1, a tenth less a tier, at least 0.4; 0.8 without a tier), the best 4 with a worth of 3.5 or more (else the best one). A weapon's DPS (worth 9) stands in for its damage lines, armour's best defence for its defence lines, and a pseudo total that starts on for its parts (worth its best part plus 0.3 of each other). The panel's "Search all mods" turns back to the list above, and "Search top mods" returns. Fewer filters find more listings, so rule 8's second and third searches are needed less often.
- Add `misc_filters.corrupted` matching the item.
- For weapons, add `equipment_filters.pdps` or `edps` at 90% of the item's own value when they're the dominant damage type. Compute DPS from the weapon lines.
- If the search returns 0 results, drop the lowest-tier mod and retry once, still within the rate budget.

The overlay lets the user toggle individual stats and re-run the search (see the overlay section).

## Bulk prices from poe.ninja

Currency, stackables and most uniques are priced from poe.ninja's documented economy API. It costs no trade requests and answers instantly from cache. Base URL: `https://poe.ninja`.

| Purpose | Path | Notes |
| --- | --- | --- |
| Leagues | `GET /poe2/api/economy/leagues` | Array of `{ id, name }`. The first entry is the current challenge league. |
| Exchange overview | `GET /poe2/api/economy/exchange/current/overview?league={id}&type={type}` | `type`: `Currency`, `Fragments`, `Abyss`, `UncutGems`, `LineageSupportGems`, `Essences`, `SoulCores`, `Idols`, `Runes`, `Ritual`, `Expedition`, `Delirium`, `Breach`, `Verisium`, `Forgemarks` (Forgemarks & Bloodmarks). Response: `lines[] { id, primaryValue, volumePrimaryValue, maxVolumeCurrency, maxVolumeRate, sparkline }` and `core { primary, secondary, rates, items }`. `core.items` maps ids to names. |
| Unique overview | `GET /poe2/api/economy/stash/current/item/overview?league={id}&type={type}` | `type`: `UniqueWeapons`, `UniqueArmours`, `UniqueAccessories`, `UniqueFlasks`, `UniqueCharms`, `UniqueJewels`, `UniqueSanctumRelics`, `UniqueTablets`, `PrecursorTablets`. Response: `lines[] { name, baseType, variant, corrupted, primaryValue, listingCount, … }`. |

### Rules

- poe.ninja says responses are HTTP-cached for about 5 minutes and PoE2 overviews refresh roughly hourly. Refresh each category at most once per 60 minutes, lazily (on first use after expiry), with `If-None-Match`.
- Persist responses and ETags under `%LOCALAPPDATA%\poe2-pricer\cache\ninja\` so restarts cost nothing.
- Map the trade league to the ninja league by `name`. If none matches (private league), disable ninja pricing and fall back to trade search.
- The API has no versioning or SLA. Deserialize leniently (`#[serde(default)]`, ignore unknown fields), and treat a schema failure as "ninja unavailable", not a crash.
- Keep total poe.ninja traffic under about 30 requests per hour.

### Currency normalization

Use `core.rates` from the `Currency` overview to convert any listing price into the display currency (Exalted Orb by default, with Divine Orb shown when the value is at least 1 div). The trade API returns currency short ids (`exalted`, `divine`, `chaos`, …). Map them through `core.items` and keep the table in one place.

## Overlay window and UI

Use `eframe`/`egui` 0.38 with one borderless, transparent, always-on-top viewport (`with_transparent(true)`, `with_decorations(false)`, `with_always_on_top()`, `with_taskbar(false)`). Exclusive fullscreen can't be overlaid; tell the user to use Windowed Fullscreen.

### Window behavior

- **Don't steal focus on show.** After creation, get the HWND through `raw-window-handle` and add `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW` with `SetWindowLongPtrW`. Show it with `SW_SHOWNOACTIVATE`. The game keeps keyboard focus until the user clicks the panel.
- **Position:** (the user changed this on 2026-12-13) open at a fixed place, `panel_x`/`panel_y`, kept on the monitor nearest it; the user moves it by dragging its title row, and the new place is saved.
- **Hide when:** (the user changed this on 2026-12-13) only its x is pressed. The hotkey over another item prices it in the same panel; leaving it, waiting and Esc don't close it. (Before: the hotkey again, leaving it after entering, 8 s with no hover, `overlay_timeout_secs`, or Esc.)
- **Idle state:** don't rely on `ViewportCommand::Visible(false)` to keep `update()` running. The capture/pricing pipeline runs off the UI thread and pushes results into shared state, then calls `ctx.request_repaint()`. If hidden viewports stop waking on Windows, fall back to a 1×1 transparent, mouse-passthrough window while idle.
- **Tray icon** (`tray-icon`): Settings, Reload data, Quit. Settings opens a normal, focusable window.

### Panel contents

| Item kind | Shows |
| --- | --- |
| Currency / stackable | Unit price and stack total in the display currency; volume; ninja "as of" age |
| Unique | Ninja price for the matching name + variant + corrupted state; listing count; button "Search exact rolls" that runs a trade search |
| Rare / magic / other | Stat list with a checkbox and editable min/max per stat (unmatched lines greyed); results summary; up to 20 listings |
| Error | One line: no item, unknown item, rate limited (with countdown), network error, API error message. A Search (or "Search exact rolls") that fails keeps the filters, listings or price shown and puts the line above them |

The results summary is: lowest price, an estimate (see the README: listings that aren't real prices left out, the rest weighed by how buyable and how fresh they are, a "worth" and a "sells fast at" price and a confidence), total match count, and inexact flag. (The median of the 5 lowest was replaced by the estimate on 2026-12-12.) Each listing row shows normalized price, original price and currency, listing age ("3h"), the seller's state (instant buyout, online, away, offline), item level, and corrupted marker. Collapse multiple listings from one account to its cheapest, noting how many it listed at that price ("×N"). Flag likely price fixing (most listings in lesser currencies; in-person listings only, as an instant buyout's price is one anyone can pay). Hovering a row shows the listed item.

An "Open on trade site" button opens `https://www.pathofexile.com/trade2/search/poe2/{league}/{searchId}` in the default browser (`open` crate). Editing a stat and pressing "Search" runs a new search within the rate budget.

## Crates, layout and config

Use a Cargo workspace with three crates, so parsing and networking build and test on Linux in CI. Only the app crate touches Windows APIs.

```text
poe2-pricer/
  Cargo.toml              # workspace, edition 2024
  data/en/stats.ndjson    # vendored from EE2 (MIT)
  data/en/items.ndjson
  data/LICENSE-EE2
  fixtures/items/*.txt    # clipboard samples
  crates/
    pricer-core/          # parse, stat index, query build, price summary. No I/O, no async.
    pricer-net/           # TradeClient, NinjaClient, header-driven rate limiter, disk cache
    pricer-app/           # bin "poe2-pricer": CLI + (cfg(windows)) hotkey, clipboard, overlay, tray
```

| Crate | Version | Used for |
| --- | --- | --- |
| eframe / egui | 0.38 | Overlay and settings UI |
| global-hotkey | 0.11 | Register the price-check hotkey |
| enigo | 0.6 | Send Ctrl+Alt+C |
| arboard | 3.7 | Clipboard read/write |
| windows | 0.101 | Foreground window title, `GetAsyncKeyState`, `GetCursorPos`, window styles |
| tray-icon | 0.28 | Tray menu |
| reqwest | 0.13 | HTTPS (rustls, json, gzip, cookies) |
| tokio | 1.x | Async runtime on a background thread |
| serde / serde\_json | 1.x | JSON |
| regex | 1.x | Number extraction in templates |
| toml | 1.x | Config file |
| directories | 6 | Config and cache paths |
| thiserror / anyhow | 2 / 1 | Library / app errors |
| tracing (+ subscriber) | 0.1 | Logs to `%LOCALAPPDATA%\poe2-pricer\logs` |
| clap | 4 | CLI |
| open | 5 | Open trade URL in browser |
| insta, wiremock | dev | Snapshot tests, HTTP mocks |

Versions are the latest on crates.io as of this spec's date; pin with `cargo add`. Add Cloudflare-friendly behavior only if needed: if trade requests start returning 403 HTML challenge pages, enable a reqwest cookie store and surface a clear error. Don't spoof a browser.

### Threads

- **Main:** eframe event loop. Register the global hotkey here (Windows requires the registering thread to pump messages).
- **Hotkey handler:** receives `GlobalHotKeyEvent`, runs capture (keystroke + clipboard poll) synchronously, then hands the text to the runtime.
- **Tokio runtime (background thread):** parsing, ninja lookups, trade search/fetch. Writes `UiState` into `Arc<Mutex<_>>` and calls `ctx.request_repaint()`.

Only one price check runs at a time. A new hotkey press cancels the previous check's pending fetches.

### CLI (works on any OS)

- `poe2-pricer parse --file item.txt` prints `ParsedItem` as JSON.
- `poe2-pricer query --file item.txt` prints the trade request JSON, with no network.
- `poe2-pricer check --file item.txt [--league NAME]` runs the full pipeline and prints the price summary.
- `poe2-pricer` with no args (Windows) starts the overlay.

### Config

The config file is `%APPDATA%\poe2-pricer\config.toml`. Create it with defaults on first run, and open settings if `contact_email` is empty.

```toml
contact_email = ""            # required; sent in User-Agent
league = ""                   # empty = first non-Standard trade league
hotkey = "Ctrl+D"
window_title = "Path of Exile 2"
restore_clipboard = true
stat_range_pct = 10
listing_status = "securable"  # securable | available | online | any
match_base_type = false
display_currency = "exalted"
```

## Milestones and acceptance criteria

Build in this order. Each milestone ends with `cargo test --workspace` and `cargo clippy --workspace -- -D warnings` passing. Stop and report after each one.

| # | Deliverable | Done when |
| --- | --- | --- |
| M0 | Workspace skeleton, CI (Linux + Windows), vendored data with license, config load/save | `cargo build` passes on both OSes; config round-trips |
| M1 | `pricer-core` parser + `parse` CLI | All fixtures parse with zero `unparsed_lines` except flavour text; snapshot tests pass |
| M2 | Stat index + query builder + `query` CLI | Rare fixtures produce the expected stat ids; snapshot of request JSON is stable; unmatched lines reported |
| M3 | `pricer-net`: rate limiter, trade client, ninja client, disk cache | Limiter unit tests pass under `tokio::time::pause`; wiremock tests cover 200, error body, 429 + Retry-After, ETag 304; one manual `check` against the live API succeeds |
| M4 | Router + price summary + `check` CLI | Currency, unique and rare fixtures each print a sensible price live; second identical check hits the cache (0 requests) |
| M5 | Windows capture: hotkey, foreground check, Ctrl+Alt+C, clipboard poll/restore | In-game, hotkey over an item logs the parsed item within 300 ms; nothing is sent when PoE2 isn't focused; clipboard content restored |
| M6 | Overlay panel, tray, settings window | Panel appears at cursor without stealing focus, shows results, hides by the rules above; stat toggles re-search |
| M7 | Polish: errors, logs, README with EE2 credit, release build | Release `.exe` runs from a clean machine; README covers setup and Windowed Fullscreen |

Milestones M5–M7 need a human on Windows with the game. The agent should finish M0–M4 headlessly, then hand over a checklist for manual verification.

## Testing strategy

No test may hit the live GGG or poe.ninja servers by default. Live checks are `#[ignore]` tests run by hand with `--ignored`.

- **Fixtures:** seed `fixtures/items/` from EE2's `renderer/specs/Parser/items.ts` (MIT); those cover rares with implicits, uniques, waystones, gems, augmented and fractured items. Add at least: a currency stack, a magic item, an unidentified item, a corrupted unique, and a multi-line stat.
- **Parser:** `insta` snapshot of `ParsedItem` per fixture. Property test: random line noise appended to a valid item never panics.
- **Stat matching:** a table test of about 30 hand-picked lines → expected trade ids, including a `negate` stat, a local weapon stat, a decimal stat and a multi-line stat.
- **Query builder:** snapshot the request JSON per rare fixture. Assert min values follow `stat_range_pct` and `better`.
- **Rate limiter:** with paused tokio time, feed header sequences and assert computed waits. Cover the multi-window rule (`8:10:60,15:60:120`), an active penalty in state, and 429 handling.
- **HTTP clients:** `wiremock` servers returning recorded JSON (save real responses once into `fixtures/http/`). Cover error bodies on HTTP 200, `null` fetch entries, unknown fields, and 304 Not Modified.
- **Windows capture (manual checklist):** hotkey with game focused vs. unfocused, item vs. empty slot, clipboard restore with text in clipboard, hotkey held down (must fire once), and game minimized.

## References

- [Exiled Exchange 2 source](https://github.com/Kvan7/Exiled-Exchange-2) (MIT). Key files: `main/src/shortcuts/HostClipboard.ts` and `Shortcuts.ts` (capture), `renderer/src/parser/Parser.ts` (parser), `renderer/src/parser/stat-translations.ts` (stat matching), `renderer/src/web/price-check/trade/pathofexile-trade.ts` (request types, search/fetch), `common.ts` (rate limiter), `renderer/public/data/en/stats.ndjson` (stat data)
- [Exiled Exchange 2 quick start](https://kvan7.github.io/Exiled-Exchange-2/quick-start), how the clipboard capture works
- [poe.ninja API docs](https://poe.ninja/docs/api): supported economy endpoints, caching and User-Agent rules
- [GGG developer docs](https://www.pathofexile.com/developer): rate-limit rules
- [GGG forum: Trade API rate-limit headers](https://pathofexile.com/forum/view-thread/2079853/filter-account-type/staff)
