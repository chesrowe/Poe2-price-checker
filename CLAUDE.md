# CLAUDE.md: poe2-pricer

A Windows price-check overlay for Path of Exile 2, in Rust. A hotkey copies
the item under the cursor (the game's own Ctrl+Alt+C), the app parses it and
prices it from poe.ninja (currency, stackables, uniques) or the official trade
site's search (everything else), and shows the result in an always-on-top
panel. A CLI (`parse`, `query`, `check`) runs the same pipeline on any OS.

The full spec is `docs/spec.md`. Where it is silent, do what Exiled Exchange 2
(EE2, MIT, Electron/TypeScript) does.

## Hard rules (from the spec; never relax them)

1. **One keypress, one game action.** The only input sent to the game is one
   Ctrl+Alt+C per hotkey press. No mouse moves, clicks, repeats or retries.
   One exception, the user's choice on 2026-12-19 (as MrW Overlay does,
   knowing it is a macro by GGG's rules): with the loot filter's "Reload it
   in the game" on, a newly written filter is reloaded by pasting
   `/reloaditemfilter` into the chat (Enter, Ctrl+A, Ctrl+V, Enter) once,
   right after the next loading screen ends, only with the game in front
   (`gui/capture.rs` `send_chat_line`, `loot_filter::reload`).
2. **No client access.** No reading game memory, no injection, no DirectX
   hooks, no modifying game files. (Reading game files, e.g. for icons, is
   allowed: the user dropped that rule on 2026-12-11, and on 2026-12-13
   confirmed it stays, knowing GGG's developer docs ban tools that
   "interact with the game or game files": this is a personal-use app
   that isn't distributed. Don't raise it again or plan around it.)
3. **Send the keystroke only when the foreground window's title is exactly
   the configured title** (`window_title`, default `Path of Exile 2`).
4. **Trade rate limits come from the server.** Read `X-Rate-Limit-*` on every
   trade response. On a 429 or an active penalty, stop all requests of that
   policy until `Retry-After` expires. Never retry in a loop. A wait over 10 s
   is refused ("Rate limited, try again in Ns"), never queued.
5. **Every request names the app:** `User-Agent: poe2-pricer/<version>
   (contact: <email>)`. No request is sent until `contact_email` is set.
6. **Be gentle with poe.ninja.** Use ETags, keep answers on disk, refresh each
   one at most hourly, and send no more than about 30 requests an hour.
7. **No password; the POESESSID only for live alerts.** Never ask for a
   password. Live search alerts use the user's own POESESSID, which the
   user pastes into Settings (the user decided this on 2026-12-12 for this
   personal-use tool, knowing GGG's terms don't allow sharing it). It is
   stored encrypted with Windows DPAPI in its own file (`session.dat`),
   never in the config, a log, a test or a fixture; it is sent only to the
   trade site's live-search socket and with the fetch of each token that
   socket announces (the site refuses a token fetched without the session
   it was sent to: "Token is invalid"; the user allowed this on
   2026-12-14); live searches open only when the user asks, never reopen by
   themselves, and stop at a few at once. "Travel to Hideout" (the user
   allowed it on 2026-12-19, and again on 2026-12-22 knowing GGG had
   locked an account over another tool that did this) sends it too, only when the user presses
   Travel on an instant-buyout listing: one search for that listing, one
   fetch of it (the site gives the hideout token only to a signed-in
   fetch) and one press of the site's whisper endpoint; a second press
   (`continue`) only when the user presses "Travel anyway?". The session
   is pasted, or picked up by the login window (the user asked for it on
   2026-12-22; `gui/login.rs`): a WebView2 window of the app's own on
   pathofexile.com, where the user logs in on GGG's page. It never touches
   the user's own browsers' cookies, types or clicks nothing, and pretends
   to be no other browser; it opens when the user presses Travel and there
   is no session or the site no longer takes it, or from Settings, never in
   a loop, and Travel then takes a press of its own. Its profile (`browser`
   beside the cache) is deleted by "Forget". The PoB import signs in to GGG's
   account API with OAuth (PKCE) as Path of Building's public client
   (`pob`): GGG registers no new clients, and the user chose this on
   2026-12-15 knowing GGG's rules don't allow it. Its token is kept with
   DPAPI in `account.dat`, never in the config, a log, a test or a fixture,
   and is sent only to GGG's token endpoint and character API, and (with
   the `account:trade` scope) with the Trader's searches and fetches on the
   real trade site (the upgrade watch's weighted searches too: the same
   searches, at most 6 an hour): the site refuses a weighted search to anyone not signed
   in, and the user chose on 2026-12-16 that these go signed in, as PoB's
   own Trader's do. Never to a stand-in. Everything else (price checks'
   searches and fetches, the exchange) stays anonymous.
   "Ask Claude" uses the user's own Anthropic API key (each friend's their
   own, Ches 2026-12-26): kept with DPAPI in `claude.dat`, never in the
   config, a log, a test, a fixture or a bug report, sent only to
   Anthropic, and never handed to the tools' processes. Claude gets only
   the tools in `ask/tools.rs`; one that would change a build or a
   rotation, or send a report, waits for the player's press. No GitHub
   token is ever in the app: reports go through `relay/`.
8. **Per price check:** at most three searches (the first; again as
   `available` if instant buyout finds fewer than 5; again without the
   lowest-tier mod if nothing matches). Then fetches of 10, in order, until
   the listings come from at least 10 sellers, never more than 100 listings
   (EE2's ceiling). The upgrade watch and the flip finder look only when the limits leave room
   for a whole check besides (`Limiter::spare_wait`): a check never waits
   for it. A refused or failed fetch ends the fetching; what was
   found is kept. (The user relaxed the old 20-listing cap on 2026-12-11.)
9. **No test reaches a live server by default.** Live checks are `#[ignore]`
   tests, run by hand with `--ignored`.
10. **If the trade site starts answering with HTML 403 challenge pages,
    report a clear error.** Don't spoof a browser.

## Privacy

The user's own email address must never appear in the repository, in a test,
in a default config or in a request, unless the user explicitly asks.
`contact_email` defaults to empty. Live tests read the contact from
`POE2_PRICER_CONTACT`. When running live checks yourself, use the contact the
user configured on their machine; if there is none, ask them.

## Layout

```text
crates/
  pricer-core/   pure: no I/O, no async, #![forbid(unsafe_code)]
    parse.rs, item.rs, numbers.rs      item text -> ParsedItem
    items.rs, stats.rs, data.rs        EE2's vendored item and stat lists (data/en/)
    matching.rs                        mod lines -> trade stat ids
    category.rs                        item -> trade category
    query.rs                           ParsedItem -> QueryPlan -> TradeRequest
    pseudo.rs                          pseudo totals (EE2's rules) over matched stats
    bulk.rs                            the bulk exchange's request and offers
    base.rs                            good-base detection for normal/magic items
    trade.rs, ninja.rs                 the two sites' JSON, read leniently
    route.rs                           poe.ninja exchange / unique / trade search
    free_search.rs                     a trade search by hand (`trade-search`): flags and
                                       a raw query -> the site's JSON; stats by their words
    stash_search.rs                    Stash search: text for the game's search box (250 characters),
                                       waystones and gear; each mod by its shortest telling words
    shop.rs                            My shop: the seller search, what each listing is worth,
                                       too cheap / too dear / sitting, what left and what sold
                                       (cache shop.json), how sales move the suggestions
    checkup.rs                         the Check-up: a build's facts -> what's wrong, worst first,
                                       each with its fix (facts only, never taste)
    sheet.rs                           the Character and Calcs windows: PoB's sidebar lines,
                                       its Calcs tab, breakdowns, its colour codes
    pob_config.rs                      the Configuration window: PoB's options as it shows them
    pob_skills.rs                      the Skills window: socket groups, gems, gems PoB knows
    pob_items.rs                       the Items window: slots, the build's items, PoB's uniques and bases found
    pob_tree.rs                        the passive tree window: PoB's layout, what's allocated
    price.rs                           currency Rates, listing Summary
    estimate.rs                        the sell-price estimate and its confidence
    hideout.rs                         Travel to Hideout: which listings, the press, its answer
    drivers.rs                         mods the dearer listings have
    filler.rs                          mods that rarely add to a price (start off)
    find.rs                            a drop-down's search: which rows match what's typed
    triage.rs                          a rare's first look: trash or worth a search, by tiers
    history.rs                         recent checks, kept between runs
    loot_filter/                       the loot filter (ported from MrW Overlay, MIT): NeverSink's
                                       file read (neversink.rs), settings, poe.ninja prices, the
                                       price rules (rules.rs), looks, the self-check (check.rs),
                                       exceptional bases' prices (exceptional.rs: MrW's published
                                       scan read, our own scan's search and sums), the in-game
                                       reload's timing (reload.rs)
    market.rs                          Market at a glance: tabs, boards, key rates
    runeshape.rs                       the Market's Runeshape Rewards: every reward of the game's
                                       page, its poe.ninja category, stacks priced whole
    kalguuran.rs                       the Market's Kalguuran gems: the search, the price, which is
                                       due, the kept scan (gui/gem_scan.rs looks one up a minute)
    alerts.rs                          price-move alerts on favourites
    ask/                               "Ask Claude": instructions.md (what Claude is told; frozen,
                                       so it stays cached), tools.rs (each tool -> the app's own
                                       command, or a Proposal to put to the player), compact.rs (its
                                       answer made short), cost.rs, report.rs (bug reports, what's
                                       taken out of them)
    links.rs                           poe2db and wiki links
    debuffs.rs                         enemy debuffs and the game's symbol for each (drawn
                                       beside the words); skills' icons are items::skill_art
    live.rs                            the live-search socket's messages
    waystone.rs                        the waystone check: mods to avoid / want
    map_effect.rs                      a waystone's mods on the character: each mod -> what PoB
                                       changes (Knobs), its answers -> "You in this map"
    versus.rs                          each listing's rolls against the item's
    flips.rs                           the flip finder: what rares, uniques and gems to look for,
                                       when a listing is a flip (several like it ask clearly more),
                                       what's kept (Watch, cache flips.json)
    currency_flips.rs                  gaps between the currency exchange's markets, and rates off
                                       their week (poe.ninja's page of an item, eight at most)
    client_log.rs                      Client.txt lines -> events; Session
    campaign.rs                        the campaign's missable rewards and quest items; Tracker
    road.rs                            the Road to 100: experience per level, the log's maps, deaths and
                                       omens joined with GGG's experience: pace, a death's cost, reminders
    death.rs                           the death journal: deaths, the Death Summary read out of a
                                       picture's words (checked: the kinds add up), what they share
    game_data.rs                       what's read from the game's tables (areas, exchange,
                                       gems' pictures)
    pob.rs                             Path of Building builds: gear worn; "vs your <slot>"
    pob_copy.rs                        the app's own PoB copy: PoB's manifest.xml, files kept,
                                       an update's plan, State (in use, previous, held back)
    optimize.rs                        the build optimizer: what's asked, its answer, its numbers
    long_search.rs                     the long search's state: best ten finds, the tally of
                                       new bests, workers' cursors (resume)
    next_buys.rs                       "Next five buys": a search's result in the order to buy it,
                                       nothing broken after any step (PoB behind the Bench trait)
    steps.rs                           the optimizer's steps in order and by name, and the groups
                                       it can be kept to ("Work on": passives, gear, gems, runes)
    rotation/                          the skill rotation: steps, PoB's numbers per step,
                                       a rotation as a code to send (share.rs),
                                       played out over time (play.rs: cooldowns, poison limit,
                                       Necrotic, deaths); mechanics/: one plug-in per mechanic
                                       (Darkness, traps, Impale, Plague Burst, Herald of Plague,
                                       Whispers, warcries' Rage...) behind the Mechanic trait's hooks
                                       (opening.rs: Opening Blows, by each enemy's life;
                                       storm.rs: storms that hit by themselves;
                                       withered.rs: Withered building up;
                                       lives.rs: enemies that die, averaged over a range of lives)
    maps.rs                            the map tracker: runs, the waystone that goes with one,
                                       averages by map and by mod
    boss_times.rs                      the boss timer: the clock, the kills timed by hand, the
                                       averages (map and pinnacle apart) a rotation can follow
    build_history.rs                   the build history: what a build file says of the character
                                       (Facts), what changed between two, which entry's numbers
                                       are worked out next (Ruler)
    boss_watch.rs                      the boss timer by itself: where the boss's bar and "Map
                                       Completed" are on any screen, the life left read off a
                                       picture, a fight followed from look to look
    build_compare.rs                   a build against itself with a search's changes: every
                                       stat now and after, rotations, what the score is
    pack_layout.rs                     where the enemies stand: preset layouts in metres,
                                       who's within a radius, area modifiers on a radius
    planner.rs                         PoE2's in-game Build Planner file (`*.build`, GGG's
                                       documented JSON): its shape, checks, file name
    trader.rs                          PoB's "Trade for these items": listings as PoB text,
                                       the weighted search's least weight, sort orders
    upgrade_watch.rs                   "Tell me about upgrades": what to look for next and how often,
                                       when a find is a real upgrade (refused), what's kept (Watch)
    account.rs                         GGG's account API: OAuth as PoB, characters, which one
    config.rs                          Config, its TOML, validation
    craft/                             the crafting simulator: the game's mods and
                                       bases (mod.rs), stat descriptions (desc.rs),
                                       Craft of Exile's pools and weights (coe.rs),
                                       pools (pool.rs), orbs, omens (omens.rs), Forgemarks
                                       and Bloodmarks (forge.rs), a
                                       checked item matched (item.rs), and back (priced.rs), Kit and
                                       Session (what a click: orbs, omens,
                                       essences); advisor.rs: "What should I do?": every
                                       craft played out many times, best average profit first,
                                       prices from a curve through a few real ones;
                                       advisor_words.rs: a craft as numbered steps, what it
                                       might give
  pricer-net/    the network
    rate_limit.rs                      header-driven Limiter (tokio time)
    trade.rs, ninja.rs                 HttpTradeClient, NinjaClient
    cache.rs, http.rs, error.rs        TtlCache, DiskCache, the client, NetError
    pricer.rs                          Pricer: one whole check
    account.rs                         AccountClient: GGG's token and character requests
    neversink.rs                       NeverSink's filter from GitHub (ETag, kept, 6-hourly)
    exceptional.rs                     MrW's published exceptional-base scan (a GitHub release,
                                       listed hourly at most, kept)
    coe.rs                             Craft of Exile's data: fetched at most daily,
                                       kept in the cache (never in the repo)
    pob_copy.rs                        PoB's files from raw.githubusercontent.com, SHA-1 checked
    claude.rs                          the chat with Claude: its API (the anthropic crate), the loop
                                       over tools (Hands), cost, errors in plain words
    report.rs                          a bug report sent to the relay (RELAY: empty until set up)
    pob_share.rs                       a build code shared on pobb.in / poe.ninja (PoB's Share)
  pricer-bundle/ reads the game's Steam install (Bundles2), read-only
    bundle.rs, index.rs                Oodle bundles; the index (path hash -> file,
                                       and every path: `game-files <words>`)
    dds.rs, locate.rs                  DDS -> RGBA -> PNG; finding the install
    client_log.rs                      finding and tailing logs/Client.txt
    examples/ui_art/                   takes many of the game's pictures out at once, to choose from
    dat.rs, tables.rs                  .datc64 tables; the layouts read, checked on known rows
    craft_tables.rs                    the simulator's tables (mods, bases, orbs' levels,
                                       omens and essences, stat descriptions)
    campaign_tables.rs                 the campaign's rewards, books and quest items
  pricer-app/    the program `poe2-pricer`
    main.rs, check.rs                  CLI
    logging.rs                         stderr and the log file; the socket's
                                       trace lines (the session) kept out
    game_log.rs                        `log`: the game's log, shown
    loot_filter.rs                     the loot filter written to the game's folder; `loot-filter`
    exceptional_scan.rs                exceptional bases' prices: MrW's or our own slow weekly
                                       scan (one search a minute), which to use, when to sweep
    ask.rs                             "Ask Claude"'s tools, run as the app's own commands in
                                       processes of their own; `ask`
    build_part.rs                      `build-part`: one part of the build as JSON (skills, items,
                                       stats, passives, configuration), for agents and the chat
    build_history.rs                   the build history's files (cache build-history/<character>/:
                                       each import that changed something, whole) and the numbers
                                       for them, worked out on a helper of its own while the
                                       History tab is open; `build-history`
    build_asks.rs                      a build window's asks to PoB and which answers it
                                       takes: one from before the build changed is dropped
                                       (`About`, `Hovers`); a new build window uses it
    free_memory.rs                     the memory the PC has left (the long search's workers)
    window_tabs.rs                     which of a window's tabs are on screen (lifted out,
                                       hotkeys); gui/shell.rs draws them
    clip_watch.rs                      which clipboard changes are the app's own (not priced)
    icons.rs                           currency and item icons: game files -> cache PNGs
    game_ui.rs                         the game's fonts and tooltip art -> cache `ui/`
    ui_art.rs, ui_art.txt              the list of the game's art for windows (buttons, tabs,
                                       frames, icons), by name: look there first when a window
                                       needs a picture, add a line for a new one (docs/ui-art.md)
    game_data.rs                       the game's tables -> cache game/data.json, applied
    craft_advisor.rs                   the crafting advisor between its sums and its screen: the item
                                       being crafted (known when copied again: Follow), what is
                                       asked of the trade site and when
    craft_data.rs                      the simulator's tables -> cache game/craft.json
    campaign.rs                        the campaign tracker: tables -> cache game/campaign.json,
                                       the log followed into cache campaign.json; `campaign`
    road.rs                            the Road to 100's files: GGG's experience kept (cache
                                       account_xp.json), the log followed into cache road.json; `road`
    deaths.rs                          the death journal's files (cache deaths/: journal.json, the
                                       pictures); `deaths`, `deaths --picture`
    maps.rs                            the map tracker's file (cache maps.json); `maps`
    boss_times.rs                      the boss timer's file (cache boss_times.json); `boss-times`,
                                       `boss-times --picture`
    recap.rs                           a picture of the screen (GDI) and Windows' own text reading
                                       (Windows.Media.Ocr) of the game's Death Summary in it,
                                       and of a boss's bar and "Map Completed"
    pob.rs                             the PoB build in use: found, read again when saved; `pob`,
                                       `pob-edit` (edits, undo, save: Calc::edit/undo/save)
    pob_copy.rs                        the app's own PoB copy (cache pob/<version>): fetched,
                                       checked by running it, switched to; `pob-update`
    pob_import.rs (Windows)            the character into the PoB build: GGG sign-in (as PoB),
                                       PoB's own import code in the helper; `pob-import`
    pob_calc/                          PoB's own DPS numbers: `pob-calc` helper, PoB's Lua
                                       on the built-in LuaJIT (mlua, vendored), driver.lua
                                       (adapted from PoB, MIT), native.rs and lua_utf8.lua
                                       (stand-ins for PoB's zlib and lua-utf8);
                                       calc.rs: Calc, one helper asked one thing at a time;
                                       service.rs: Service, the overlay's helpers and their queue;
                                       jobs.rs: what's asked (Job, TraderAsk) and answered;
                                       optimize.rs: the optimizer's runs;
                                       next_buys.rs: PoB for the order to buy in; plan.rs: unsaved
                                       changes kept beside a build; host.rs: PoB's Lua and the
                                       patches run in the helper; process.rs: starting it;
                                       rankings (Next passives) on a second helper,
                                       so no window waits minutes for them;
                                       the Trader's ops (PoB's TradeQueryGenerator);
                                       stopped.rs: why the helper ended, in plain words;
                                       tree_search.lua: the long search's whole passive
                                       trees (pure: guesses and proposes trees; driver.lua's
                                       deep_* has PoB work them out);
                                       coverage.lua: what the app reads of every notable,
                                       keystone, ascendancy passive and unique (for
                                       scripts/coverage.py);
                                       tests/: its tests, a file per subject (most need a clone
                                       of PoB and are `--ignored`);
                                       patches/*.lua: lines PoB doesn't read yet
                                       (ambush, Darkness, Shades, Necrotic Poison, Rage), each stepping aside
                                       once PoB reads them (`pob_patches_off`)
    gem_sockets.rs                     each build's skill gems' support sockets, noted by the
                                       import for the optimizer (cache pob-calc/gem-sockets.json),
                                       and what supports PoB doesn't know need
    planner.rs                         the build (plan included) sent to the game's
                                       Documents\...\BuildPlanner folder; `planner`
    trader.rs                          `trader`: the Trader from the command line
    upgrade_watch.rs                   one look of the upgrade watch: a search and a fetch into room
                                       the limits have to spare, scored and really worn by a helper of
                                       its own (cache upgrades.json); `upgrades`
    optimize.rs                        `optimize`: the build optimizer from the command line
    long_search.rs                     `optimize --long`: the long search (workers at low
                                       priority, paused while the game is in front
                                       unless `long_search_while_playing`, waiting while
                                       the PC is short of memory, kept
                                       in cache pob-calc/long/), `--status`, `--stop`
    shop.rs                            `shop`: an account's items for sale from the command line
    flips.rs                           `flips`: the flip finder's looks from the command line
    checkup.rs                         `checkup`: the Check-up from the command line; what's hidden
                                       in it (cache pob-calc/checkup-hidden.json), rewards missed
    rotation.rs                        `rotation`: the skill rotation from the command line;
                                       each build's rotation kept (cache pob-calc/rotations.json)
    trade_search.rs                    `trade-search`: a quick trade search by hand, for agents
    compare.rs                         `compare`: the build and named variants (pob-edit changes,
                                       own rotation) side by side, on a scratch copy; for agents
    waystone.rs                        `waystone`: what a waystone's mods do to the build
    paths.rs, config_file.rs           where files live; config load/save
    gui/ (Windows only)                hotkey, capture, panel, tray, settings,
                                       the Market window; app_windows.rs: what each window
                                       asks for and does with an answer, called every frame;
                                       shell.rs: a window around one screen or several as tabs
                                       (menu::Entry::TABBED): new screens go in one of these;
                                       placed.rs: windows kept where they were left; sheet.rs: the Character window
                                       (PoB's sidebar); stash_search.rs:
                                       the Market's Stash search tab; shop.rs: the Market's My
                                       shop tab (read, then priced an item each half
                                       minute, only while shown); flips.rs: the Market's Flips
                                       tab and its note; news_note.rs: when a background watch's
                                       note is up (the upgrade watch's too); calcs.rs: the Calcs window; checkup.rs:
                                       the Check-up window; pob_config.rs:
                                       the Configuration window; skills.rs: the Skills
                                       window (gem_icons.rs: gems'
                                       pictures, from the game's tables, and every skill's icon
                                       and enemy debuff's symbol wherever one is named:
                                       skill_label, debuff_label, Search::skill_row); items.rs:
                                       the Items window; tree.rs:
                                       the passive tree window (a painted canvas); build.rs:
                                       the Build window (notes, build code, share);
                                       build_history.rs: My character's History tab (charts, two dates
                                       compared);
                                       optimizer.rs: the build optimizer (its search on
                                       a helper of its own: pob_calc::OptimizeRun;
                                       optimizer_long.rs: its long searches (the strip, their finds'
                                       rows, the others kept);
                                       optimizer_compare.rs: "Compare with my build";
                                       optimizer_buys.rs: "Next five buys");
                                       no_build.rs: what a build window shows with no build;
                                       rotation.rs: the Skill rotation window
                                       (pack_grid.rs: its layout picker and grid picture);
                                       dropdown.rs: long drop-down lists with a search box;
                                       ask.rs: the Ask Claude window (the key's screen, the
                                       chat, the boxes that ask before a change or a report);
                                       menu.rs: the floating
                                       menu button and its list of windows; trader.rs:
                                       the Trader's window; upgrade_watch.rs: its strip
                                       "Tell me about upgrades", the finds and the note
                                       over the game (in town only); travel.rs: the Travel to
                                       Hideout buttons every window shares; login.rs: the
                                       login window (its own process, `login-window`) that
                                       renews the POESESSID; craft.rs:
                                       the crafting simulator (a tab of the Crafting window);
                                       advisor.rs: its "What should I do?" tab; the Progress
                                       window's tabs: road.rs: the Road to 100, with the omen's
                                       reminders, deaths.rs: the Death journal, with the
                                       note after a death, maps.rs: Maps, and boss_timer.rs: Boss times,
                                       with the hourglass over the game); campaign.rs:
                                       the Campaign tab; loot_filter.rs: the Loot
                                       filter, a tab of the Settings; look.rs:
                                       the game's look (game_look): `paint_piece`,
                                       `art_icon`, `art_button` draw the list's; clip.rs:
                                       the clipboard, every format, kept
                                       and put back around a copy
    assets/, build.rs                  the icon: poe2-pricer.ico, put into the exe
                                       on Windows (embed-resource), every size
                                       Windows asks for; the tray and windows
                                       load it from the exe (icon-32.png if not)
data/en/          EE2's stats.ndjson and items.ndjson (MIT; see data/SOURCE.md)
data/pob/         augment_limits.json: socketables' "Limited to" (from PoB's ModRunes.lua,
                  MIT; scripts/augment_limits.py)
fixtures/items/   item texts copied from the game (EE2's, plus a few hand-written)
fixtures/http/    poe.ninja answers (recorded), trade and GitHub answers (hand-written)
fixtures/http/lists/ the trade site's own mod and currency lists (recorded, whole), for the harness
fixtures/neversink/ NeverSink's Strict filter (recorded, MIT, its LICENSE beside it)
fixtures/boss_watch/ a boss's bar and the "Map Completed" notice (drawn)
fixtures/recap/   the game's Death Summary, cut from Ches's screenshot (recorded)
fixtures/pob/     a Path of Building build and a GGG character answer (hand-written),
                  PoB 0.26.0's manifest.xml (recorded)
docs/             spec.md, manual-checks.md; coverage.md: the running list of passives and
                  uniques the app counts, partly counts or misses (made by
                  scripts/coverage.py), coverage-notes.toml: what a person adds to it;
                  ui-art.md: the game's art for windows: how to use it, its colours
relay/            the bug report relay (a Cloudflare Worker holding the GitHub token;
                  not deployed yet: its README), `npm test`
scripts/          mock_sites.py: stand-in trade site and poe.ninja;
                  mock_claude.py: a stand-in Claude (told what to do in the question);
                  preview_mock.py: `preview` pictures against them;
                  harness_mock.py: a `harness` script against them;
                  harness_suite.py: every script in harness/, each
                  checked to pass, fail where it says, or be refused;
                  harness_times.json: how long each takes on GitHub, to
                  share them out evenly over its machines;
                  fake_client_log.py: lines in Client.txt's format;
                  draw_icon.py: draws the icon (Pillow), every size;
                  coverage.py: makes docs/coverage.md, and its page
                  (coverage_page.html);
                  package.ps1: the release zip;
                  release_notes.py: a release's notes from its PRs;
                  tested_key.py: a key for the checked-out code, so a release
                  can skip tests its PR already passed
```

`pricer-core` must stay free of I/O and async. Windows-only crates (eframe,
global-hotkey, tray-icon, windows, arboard, open) are dependencies of
`pricer-app` under `[target.'cfg(windows)'.dependencies]` only, so the
rest still builds on Linux (and `check`, `parse` and `query` run there).

## Commands

```sh
cargo test --workspace                                  # all tests (no network)
cargo clippy --workspace --all-targets -- -D warnings   # must be clean
cargo fmt --all -- --check                              # default rustfmt
cargo +1.94.1 check --workspace --all-targets           # MSRV (rust-version = 1.94.1, the anthropic crate's)
cargo run -p pricer-app -- check --file fixtures/items/ee2_rare_item.txt
cargo run --release -p pricer-app                       # the overlay (Windows)
cargo run --release -p pricer-app -- preview --file fixtures/items/ee2_unique_item.txt --out panel.png --hover 0
```

- **Looking at the panel yourself:** `preview` (Windows) prices an item with
  the overlay's code and saves the panel as a PNG (egui's rendered frame, so
  it works with the display asleep); `--hover N` opens listing N's tooltip.
  Each run sends real trade requests: space the runs out, and the limiter's
  state is kept in the cache (`trade/rate_limits.json`) between runs. Put
  the pictures in the scratchpad, not the repo. A `preview` or `harness`
  run on the user's own files (no `--config` / `--cache-dir`) keeps their
  config, recent checks and price-move marks in memory, never written.
  Offline (prefer it while iterating): `python scripts/preview_mock.py
  --out-dir <scratchpad> --lists <dir> item.txt...` runs both sites' stand-ins
  (`mock_sites.py`; scenarios `varied`, `fixed`, `regals`, `recorded`, `empty`) and saves
  a PNG per item, plus `requests.jsonl` with every request the app sent.
  `--lists` is a folder with GGG's `stats-*.json`/`static-*.json`:
  `fixtures/http/lists` (recorded 2026-12-13), or newer ones (copy them
  from `%LOCALAPPDATA%\poe2-pricer\cache\trade` with Git Bash: this
  machine's Python is sandboxed and can't see `%LOCALAPPDATA%`); without it
  few mods match.
- **Driving the overlay yourself:** `harness` (Windows, `gui/harness.rs`)
  runs a JSON script of steps against the real app: price, market,
  settings, wait, hover, click (by a widget's text, or role and nth), scroll,
  type, key, shot, tree (every widget: role, text, bounds; `.txt` to read),
  state (the app's state as JSON), and expect checks. Its panel shows on
  a monitor other than the user's main one, or off every screen
  (`--screen other`, the default; `off`; `main` to watch it), so runs on
  the user's PC stay out of their way. Input is injected into
  egui (`raw_input_hook`) and widgets are read from its AccessKit tree
  (`output_hook`); the Settings and Market are drawn in the panel. Offline:
  `python scripts/harness_mock.py --out-dir <scratchpad> --lists <dir>
  script.json`. Start a new screen with a `tree` step to see what can be
  targeted. Check what holds with `expect_*` steps, `expect_state` (a JSON
  pointer into the `state` dump) above all, not by reading pictures;
  `expect_log`, `config` (settings changed in the running app), `pob_plan`
  (a change to the PoB build's plan, as the editing windows will), `mock`
  (the stand-in answers 429s, challenge pages, errors, delays, no results)
  and `expect_requests` (what the app sent) cover the rest.
  **The suite:** `python scripts/harness_suite.py --out-dir <scratchpad>`
  runs every script in `scripts/harness/` (about a minute;
  `--no-pob` skips the ones needing PoB, `--no-game` the ones needing
  the game's files). Run it after changing the panel,
  the Settings, the Market or the harness, and add a script there for a
  new feature or a harness fix (`"fails"` for a check that must catch
  something). While the user's overlay runs from `target/release`, its exe
  is locked: build test copies with `CARGO_TARGET_DIR=target/harness` and
  pass `--exe target/harness/release/poe2-pricer.exe` (never stop the
  user's overlay). `scripts/fake_client_log.py --out <scratchpad>/Client.txt`
  feeds `log --follow --file`.
- **PoB's calculations**, run by hand where the app has run (its PoB copy
  fetched) and has a build:
  `cargo build -p pricer-app && cargo test -p pricer-app
  the_apps_pob_answers -- --ignored --nocapture`. The helper keeps
  PoB to `<cache>/pob-calc` (writes, its Settings.xml); never point it at
  the user's own PoB settings. On any system, against a clone of
  PathOfBuilding-PoE2: `cargo build -p pricer-app &&
  POE2_PRICER_POB_DIR=<clone> cargo test -p pricer-app --bin poe2-pricer
  a_copy_of_pobs_source -- --ignored --nocapture`.
- **What the app counts:** `docs/coverage.md` is the running list of passives
  and uniques, with what to model first. After a change that makes a line
  count, and when a new PoB is out: `cargo build -p pricer-app && python
  scripts/coverage.py --pob <clone>` (`--page FOLDER` for the page the user
  reads), commit the list with the change, and take finished picks out of
  `docs/coverage-notes.toml`. Its verdicts come from PoB's code, not from
  the game.
- **Live checks**, run by hand: `POE2_PRICER_CONTACT=you@example.com cargo
  test -p pricer-net --test live -- --ignored --nocapture`.
- **Snapshots** use insta. After an intended change, run
  `INSTA_UPDATE=always cargo test -p pricer-core`, then read every changed
  `.snap` file before committing.
- **Logs:** `POE2_PRICER_LOG=debug`. The overlay also writes
  `%LOCALAPPDATA%\poe2-pricer\logs\poe2-pricer.log`.
- **Mock servers in the CLI:** `POE2_PRICER_TRADE_URL` and
  `POE2_PRICER_NINJA_URL` point `check` at other servers (for tests);
  `POE2_PRICER_COE_URL` points the crafting simulator at a stand-in Craft
  of Exile (`mock_sites.py` serves one at `/coe/`); `POE2_PRICER_GITHUB_URL`
  points the "Updated to" notice's release notes and the loot filter's MrW
  scan (`/repos/kadircelebi/poe2-filtre-data/...`) at a stand-in GitHub API.
  `POE2_PRICER_POB_DIR` names a PoB to run instead of the app's own copy
  (a clone; not a setting), `POE2_PRICER_POB_BUILD` a build file or folder
  to use instead of the played character's. `POE2_PRICER_POB_RAW_URL` points the app's PoB copy at a stand-in
  raw.githubusercontent.com; `POE2_PRICER_LOGIN_URL` points a "live" harness
  run's login window at a stand-in login page (ignored outside one);
  `POE2_PRICER_CLAUDE_URL` points Ask Claude at a stand-in Claude
  (`mock_claude.py`, served at `/claude`), `POE2_PRICER_REPORT_URL` its bug
  reports at a stand-in relay (`/report`);
  `POE2_PRICER_SHARE_URL` points Share at a
  stand-in pobb.in (`mock_sites.py`'s `/share/`). `POE2_PRICER_NEVERSINK_URL`
  points the loot filter at a stand-in NeverSink (`/neversink/`), and
  `POE2_PRICER_FILTER_DIR` writes the filter there instead of the game's
  folder (harness runs write only there). `POE2_PRICER_CLIENT_LOG` names the game log the campaign tracker follows
  (the harness's `client_log` step appends to it).
- **Building on Windows** needs the MSVC build tools (Visual Studio Build
  Tools, "Desktop development with C++"): `ring`, the TLS crypto, compiles C.
- **Cross-checking Windows code from Linux:** use the `x86_64-pc-windows-gnu`
  target with MinGW. socket2 0.6.6 doesn't build for windows-gnu, so
  temporarily run `cargo update -p socket2 --precise 0.6.5` and restore
  `Cargo.lock` afterwards. Never commit that downgrade.

## How work is done

- **Milestones** (spec, "Milestones"): M0 to M7. Each ends with `cargo test
  --workspace` and clippy `-D warnings` passing. Then stop and report to the
  user before starting the next.
- **CI on pull requests** (back since 2026-12-24, at the user's OK, so builds
  no longer queue on their PC). `.github/workflows/ci.yml` checks every pull
  request (docs aside) on GitHub: fmt, clippy and tests on Linux and
  Windows, the MSRV, the harness suite on Windows (all but the scripts
  that need the game's files), the real overlay over a stand-in game (its
  hotkey and clipboard: `tests/standin_game.rs`), and the `--ignored` tests that run PoB itself
  (all but those needing a player's own build, and two slow ones of the
  long search that run weekly: run those by hand after changing it). So: open the pull request early, let GitHub do
  the Windows building and testing, and merge once it is green. Don't build
  on the user's PC for what CI covers. For what's left there (the `"game"`
  scripts, the user's own build, real monitors), download the pull request's
  ready-made exe instead of compiling:
  `gh run download <run id> -n poe2-pricer-test-exe -D target/ci` (under a
  `target` folder it never updates itself), then
  `python scripts/harness_suite.py --exe target/ci/poe2-pricer.exe ...`.
  A failed harness job keeps its pictures and dumps as `harness-output-N`.
  CI's PoB and Mesa are pinned in `ci.yml`: raise PoB's when a new one is out.
  **Keep it fast** (Ches, 2026-12-26): a push cancels the checks going on and
  starts them over, so push finished work, not each step of it. Merge `main`
  into a branch when they conflict or `main` changed what the branch builds
  on, not merely to be up to date: a push's checks already run on the branch
  merged with `main` as it is then, and a release tests the mix it publishes.
  The harness's parts are shared out by `scripts/harness_times.json`; when
  they end minutes apart, take new times (`harness_suite.py --times-from`).
  Releases are `.github/workflows/release.yml`'s: every push to `main` (docs
  aside) raises the patch version, commits that bump to `main`, and
  publishes a release; pull from `main` before branching. Don't bump the
  version in a PR unless you mean a minor or major release. Every PR body
  starts with a `## What's changed` section: bullets a user would care
  about, in plain words (or "None"); it becomes the release's "What's
  changed" (`scripts/release_notes.py`), and the PR's title goes under
  "Technical changes". Code outside `gui/` that only the overlay calls needs
  `#[cfg_attr(not(windows), allow(dead_code))]` to keep a Linux build clean.
- **Tests sit beside what they test.**
  - Parser and query changes get fixture snapshots.
  - Network code is tested against wiremock, never live.
  - A new item text goes in `fixtures/items/`, and its README says if it was
    hand-written.
- **Recorded vs hand-written data:** say which in the fixture folder's README.
  The trade API fixtures are hand-written because GGG answered the build
  container with 403.
- **Nobody has Path of Building installed** (Ches, 2026-12-23): it is ported
  into the app. No text, error, default or feature may expect a separate
  PoB; point to the app's own windows, and add there what's missing. Builds
  people do have in PoB's own folder keep loading (`pob.rs`).
- **Keep one source of truth.**
  - Currency conversion lives only in `price::Rates`.
  - Routing lives only in `route.rs` (the exchange category -> poe.ninja
    type table too).
  - Config keys and their comments live only in `config::KEYS`.
- **Commits:**
  - Stage files by name.
  - The message says what changed and what was checked (tests, clippy, live
    runs), and anything left unchecked.
  - Push only when the user asks; the user owns the repo
    (github.com/chesrowe/Poe2-price-checker).
- **The README and `docs/manual-checks.md`** are kept up to date with what a
  user can do and what needs checking by hand.
