# Manual checks

What the tests can't check: the live sites, and milestones M5 to M7 need Windows
and the game. Each check says what should happen; anything else is a bug to
report with the command's output. A ticked box was seen on 2026-12-11 on
Windows 11 in the "Conquerors of Wraeclast" league; a note says how far.

Ticks and notes dated 2026-12-15 are automated checks that passed that day
on the user's PC, in "Conquerors of Wraeclast". To run them again:

- the harness suite (Windows): `python scripts/harness_suite.py --out-dir
  <scratchpad>` (see CLAUDE.md for `--exe`,
  `--no-pob` and `--no-game`);
- the live tests: `POE2_PRICER_CONTACT=you@example.com
  POE2_PRICER_LEAGUE="Conquerors of Wraeclast" cargo test -p pricer-net
  --test live -- --ignored --nocapture`;
- the stand-in game test (Windows, with Path of Exile 2 closed; it presses
  keys and moves the foreground for about 15 s): `cargo test -p
  pricer-app --test standin_game -- --ignored --nocapture`;
- `python scripts/check_exe.py target/release/poe2-pricer.exe` and
  `python scripts/check_releases.py`.

An unticked box says what of it is automated, if anything, and what still
needs a person. The stand-in game test runs on GitHub on every pull request
since 2026-12-26 (CI's Windows `test` job), so it needn't be run by hand.

## Setup (once)

1. Install Rust (1.94.1 or newer) from <https://rustup.rs>, with the MSVC build tools it offers.
2. `git clone https://github.com/chesrowe/Poe2-price-checker` and `cd` into it.
3. `cargo run --release -p pricer-app -- config` writes the default config and
   prints its path (`%APPDATA%\poe2-pricer\config.toml`). Set `contact_email`
   in it: it goes in every request's User-Agent, as both sites ask.

## M3: the clients against the live sites

```bat
set POE2_PRICER_CONTACT=you@example.com
cargo test -p pricer-net --test live -- --ignored --nocapture
```

- [x] `poe_ninja_answers` lists poe.ninja's leagues.
- [x] `the_trade_site_searches_and_fetches` lists the trade leagues, the stat
      count, a search id and its link, and a few prices.
      (Its search in Standard found 0, so no prices were printed; the M4
      checks below fetched listings.)
- [x] `probe_search_paths` prints HTTP 200 for `api/trade2/search/poe2`.
      If only `api/trade2/search` answers 200, `SEARCH_PATH` in
      `crates/pricer-net/src/trade.rs` must change: report it.
      (Both answer 200; `SEARCH_PATH` stays.)
- [x] No HTTP 403 "challenge page" error. If one appears, open
      pathofexile.com/trade2 in a browser once and try again; report it if it stays.
- [ ] (2026-12-13) In game the user got a 429 on a fetch with Retry-After
      600 after about 16 checks in 5 minutes. From their log and
      `rate_limits.json`: in those 5 minutes the app sent 21 searches and 9
      fetches (the last 59 s before), far under every rule; the rules after
      the 429 were unchanged (no 600 s penalty in them). The site counted
      about 28 searches from that connection over the session that the app
      never sent (catch-up entries at 00:10:17 and 01:18:26), so something
      else used the trade site on that IP. Since then: a tenth spare under
      every rule, each request counted from its answer, a penalty told from
      pacing in the panel, a 429 logged with every limit the site sent, and
      a "trade search" log line per check with its requests. On 2026-12-14
      the user reported no rate limit since, playing with those changes. If it happens
      again: `Select-String -Path "$env:LOCALAPPDATA\poe2-pricer\logs\poe2-pricer.log"
      -Pattern "429|trade search"`.
      Partly automated: the handling of a 429 is checked (`net_rate_limited`
      script, and `a_second_check_run_keeps_the_first_runs_penalty` in
      `cli.rs`: a penalty is kept across runs), 2026-12-15. Whether it
      happens again in play needs the user.

## M4: `check` against the live sites

Save items from the game as text (hover an item, Ctrl+Alt+C, paste into a
file), or use the ones in `fixtures/items/`. `--league` is optional: without
it the config's league is used, else the current challenge league.

```bat
cargo run --release -p pricer-app -- check --file currency.txt --file unique.txt --file rare.txt --file rare.txt
```

- [x] A currency item (e.g. `fixtures/items/currency_exalted_stack.txt`)
      prints a poe.ninja price for one and for the stack, in exalted (divine
      once it is worth one). poe.ninja has prices for few leagues just now
      (only Early Access when this was built); in a league it doesn't price,
      the check says so and falls back to a trade search.
- [x] A unique prints poe.ninja's price, or a note that poe.ninja doesn't price
      it and a trade search by name.
- [x] A rare prints its stat filters, the number of matches, the lowest price
      and the median of the five lowest (now the estimate, below), a list of listings and a link that
      opens the same search on the trade site.
      (`ee2_rare_item.txt` matches nothing in this league; listings, lowest
      and median were seen for the unique and for items priced in game.)
- [x] The repeated rare prints `(0 requests sent)`.
- [ ] Prices look sensible next to the trade site's own results for the link.
      Not automated: a judgement, for a person.
- [x] When instant buyout (`securable`) finds fewer than 5, the check says
      "few instant-buyout listings; searched instant buyout and in person".

## M5: capture in game

- [x] With Path of Exile 2 focused, the hotkey over an item logs the parsed
      item within 300 ms. (170 to 270 ms; the game copies in about 21 ms.)
- [x] With another window focused, the hotkey sends nothing to it.
      ("hotkey ignored: the game isn't the foreground window" in the log.)
- [ ] What was on the clipboard before is back afterwards. (Not confirmed.)
      Since 2026-12-14 every format held in memory is kept, not only text:
      copy an image (or files in Explorer), price an item, then paste: the
      image (or files) should come back. The save and restore of text and a
      binary format was checked on this PC (`cargo test -p pricer-app
      text_and_binary_formats_come_back -- --ignored`).
      Automated (stand-in game test): text and a format of its
      own come back. An image or files from Explorer still need a person.
- [ ] Alt-Tab away right after pressing the hotkey: nothing is copied in the
      other window (since 2026-12-14 the window is checked again just before
      the keys go). Saving `Ctrl+Alt+C` as the hotkey is refused.
      Automated: the Alt-Tab race (stand-in game test);
      `Ctrl+Alt+C` refused as the hotkey (`settings_hotkey_refusals` script,
      2026-12-15).
- [x] In the game's trade market, the copy button under a listing's picture
      prices that item in the panel, with no hotkey (since 2026-12-16;
      confirmed in game by Ches the same day).
      Ctrl+C over an item in your inventory does too; text copied from the
      chat doesn't. With "Price items copied in the game" off in Settings,
      neither is priced. Automated: the stand-in game test copies an item
      from the game window by itself.
- [x] Gloves or a helmet with accuracy or attack speed find listings (they
      searched the weapons-only `(Local)` stat until 2026-12-14).
      (automated: live test
      `gloves_with_accuracy_and_attack_speed_find_gloves`, 2026-12-15: 6486
      found)
- [ ] Press Ctrl+D and keep Ctrl held, then press D again: the second press
      prices again (since 2026-12-14 a held Ctrl isn't let go by the copy).
      Holding Shift through the press says so and sends nothing.
      Automated (stand-in game test): Ctrl held through two
      presses, Shift held sends nothing.
- [ ] Press the hotkey and keep its main key (D) held for a second: the
      copy is sent after 300 ms anyway, with D still down, so the game sees
      Ctrl+Alt+D+C. Check that the game still copies the item (and does
      nothing else with D). Noted by the 2026-12-18 audit; not changed,
      since waiting longer would make every slow release feel sluggish.
- [x] A taken or mistyped hotkey in Settings isn't saved, and the old one
      still works.
      (automated: `settings_hotkey_refusals` script, 2026-12-15)
- [ ] A hotkey another program held when the app started: once that
      program lets it go, Save in Settings (nothing changed) registers it
      (2026-12-18 audit; before, only a restart did).

## M6: the overlay

- [x] The panel appears by the cursor, and the game keeps keyboard focus.
      (Since 2026-12-13 it opens at its saved place instead: see below.)
- [x] The panel is opaque, its corners see-through, and closing it leaves
      nothing behind on screen.
- [x] (Harness, 2026-12-13) The panel opens at `panel_x`/`panel_y`, a place
      off every screen is pulled onto the nearest (x 99999 -> 5277 on a
      screen ending at 6000), it stays through 9 s and the pointer coming
      and going, a second check reuses it, and only its x closes it. The old
      exe failed the place check (it opened by the cursor, x 216).
- [ ] In game: drag the panel by its title row (picture, name, or the room
      before the links): it follows, and the next check opens it where it
      was dropped (saved in the config). The harness can't drag a real
      window, so this is unchecked. (Since 2026-12-13 the app moves the
      window itself while the button is held, as for the Market button
      below; the log says "dragging" and "dropped".)
      Not automated: dragging a real window needs a person in game.
- [ ] In game: the hotkey over another item with the panel up prices it in
      the same panel (before, the hotkey closed it).
      Automated: a new check prices in the same panel
      (`panel_place_and_close` script, 2026-12-15); by the hotkey over a
      game window (stand-in game test).
- [x] Unticking a stat and pressing Search searches again.
      (automated: `filters_untick_searches_again` script, 2026-12-15)
- [ ] The tray menu's Settings, Reload data and Quit work.
      Not automated: tray menu clicks need a person.
- [ ] With monitors at different scaling, the panel is placed and sized
      right on each.
      Not automated: needs a person with monitors at different scaling.
- [x] With the cache's `icons` folder deleted, starting the overlay logs
      "currency icons extracted" and prices show currency icons.
- [ ] In game, the panel's title shows the item's picture for a rare, a
      unique, a gem and a currency (seen in mock `preview` pictures for ten
      fixtures on 2026-12-12, extracted from this PC's install).
      Not automated: a visual check in game.
- [ ] After a game patch, the icons are extracted again (the log says so).
      Not automated: needs a game patch and a person.
- [ ] A live alert's new listing is fetched and shown. On 2026-12-14 the
      alert opened but its listing was refused ("Token is invalid"): tokens
      were fetched without the session. Now each is fetched with it and
      `realm=poe2`, as other PoE2 live tools do; not yet seen working.
      Automated, failing: the live test in `gui/session.rs`
      (`a_live_alert_on_the_real_site_finds_and_fetches_a_listing`) gets
      HTTP 401 with an empty body from the socket handshake (2026-12-15).
      The same 401 came with no cookie, a made-up session, the session with
      POETOKEN or cf_clearance, and the browser's User-Agent; the same
      evening the user's own browser couldn't hold a live search on the
      trade site either ("Reconnecting... / Disconnected from server"), so
      live search looked down site-wide. Retest: once live search works in
      the browser, run the live test (and
      `which_handshake_the_live_socket_takes`, which tries those variants).
      A refused handshake now shows the site's own words when it gives any.
- [ ] Travel to Hideout, in game, with the POESESSID saved in Settings:
      "Travel" by an instant-buyout listing in a price check, in the
      Trader's picked listing and by a bought rare in the build optimizer's
      results takes the character to the seller's hideout. Automated
      against the stand-in only (`scripts/harness/travel_to_hideout.json`,
      `travel_needs_session.json`, the wiremock tests in
      `pricer-net/tests/trade.rs`): what the real site answers to the
      press (`{"success": true}`, and when it asks "Teleport anyway?") is
      taken from other tools that press it, not yet seen by this app. Also
      check: a listing sold meanwhile says "no longer has this listing";
      see the login window below for a lapsed session.
      Not automated: needs the game running and a person.
- [ ] **The login window** (Settings, "Log in to pathofexile.com"; or
      Travel with a lapsed session): it opens over the game on
      pathofexile.com, the title bar names the site shown, and once you've
      logged in (by email, and by Steam or Epic if you use them) it closes
      by itself, Settings says a session is saved, and Travel works on the
      next press. Pressing the button again should open and close it
      without asking you to log in. After "Forget" it asks again.
      `scripts/harness/travel_login.json` does this at a stand-in page; the
      real page's log-out link, which tells the app you're in, was seen
      only in recordings of the site, and Cloudflare's check needs a person.
- [ ] Live alerts on a second PC (the user had trouble on 2026-12-14; what
      happened not yet known). Since then: the socket tries the site's IPv6
      and IPv4 addresses together (it tried them one at a time, so a hung
      IPv6 route ran out the 15 s and blamed the session, while searches,
      through reqwest, worked); each stage has its own limit and message;
      a gone search says so (404); the log notes each alert's open,
      acceptance and end. Not handled: a PC that reaches the site only
      through a proxy (the socket connects directly). If it fails again:
      the alert's message in the Live tab, and
      `Select-String -Path "$env:LOCALAPPDATA\poe2-pricer\logs\poe2-pricer.log" -Pattern "live search|POESESSID"`.
      Not automated: needs the second PC. See the live alert test's 401
      above.
- [ ] The tray icon and the Market window's taskbar icon are sharp at your
      screen scaling (2026-12-14: they load the exe's icon at the size
      Windows asks, 24 and 48 px on this PC at 150%, from an .ico drawn at 18
      sizes; before, one 32 px picture was stretched). Explorer may show
      the old icon until its icon cache refreshes.
      Partly automated: `scripts/check_exe.py` finds every icon size Windows
      asks for in the exe (2026-12-15). Whether they look sharp needs a
      person.
- [x] (Harness and `preview`, 2026-12-14) The game's look: the fonts and
      the 4K tooltip art are extracted into the cache's `ui` folder from
      this PC's install; the title sits in the rarity's header bar (unique,
      rare, magic, normal and currency seen), sections parted by the
      rarity's separator, all text in Fontin SmallCaps; `game_look = false` gives the
      plain look back. Market at a glance: the currency header bar names
      the tab, and its sections are parted by the currency separator. The
      Settings: header bars for Settings, Live search alerts and Try an
      item, and the currency separators.
- [ ] The panel's close button is the game's own (`common/4k/buttonclose*`):
      normal, brighter under the pointer, darker while pressed; the plain
      x comes back with `game_look = false`.
- [ ] Settings, Market at a glance and the crafting simulator have our own
      title bar (no Windows frame): its name, the game's close button
      (closes the window as Windows' x did; Alt+F4 too), dragging the bar
      moves the window, a double-click maximizes and restores it, and each
      edge and corner resizes it (resize cursors over them).
- [ ] Market at a glance opens where it was last moved to (dragged by
      its title bar, or its top or left edge resized), also after closing
      it and after a restart (`market_window_x`/`_y`); a place on a monitor
      that is gone opens on the nearest one. It also opens at the size it
      was last resized to (`market_window_width`/`_height`). Minimizing or
      maximizing it doesn't change where it opens or its size.
- [ ] The menu button is the game's HUD menu button
      (`ingame/hud/4k/menu*`) inside its ornate gold surround (cut from
      `pbrtextures/hud/kbm/hud_l_front_albedo` at 822, 221, 122x68, the
      button at 10, 4 in it), as in the game's HUD: brighter hovered or
      while its list is open, darker pressed; three gold bars in a plain
      frame with `game_look = false`.
- [ ] Market at a glance's title bar has the game's options gear
      (`ingame/4k/hudoptionspanel*`) left of the close button: brighter
      hovered, grey pressed (a plain gear with `game_look = false`). A
      click opens the Settings in front of the game; with them open
      already (behind the game), it brings them to the front.
- [ ] The crafting simulator's orbs, omens and essences sit in the game's
      square slot (`ingame/cosmetics/4k/listslotfilled`): brighter hovered,
      dimmed when refused (their tooltip still shows), an active omen
      gold-edged; plain image buttons with `game_look = false`.
- [ ] UI scale (Settings, `ui_scale_pct`): at 150% and 75%, after Save,
      the panel, the Settings, Market at a glance, the Market button and
      the crafting window are drawn bigger / smaller, text sharp; the
      panel opens at the same place, the Market button stays where it was
      and can still be dragged (and its place is kept at another scale).
      Ctrl+ and Ctrl- no longer zoom. Partly automated:
      `scripts/harness/settings_ui_scale.json`.
- [ ] UI scale at 250-300% on a 1920-wide (or narrower) screen: the panel
      is no wider than the screen and scrolls across (bar along the bottom,
      Shift and the wheel); the Settings, Market, Trader, Campaign and
      crafting windows, made narrower than their rows, scroll across too.
      Partly automated: `scripts/harness/ui_scale_scrolls_across.json`.
- [ ] A rare's panel opens with "Search filters" closed; opened, it stays
      open through Search, and the next item opens with it closed
      (automated: `filters_closed_at_first` script).
- [ ] In game, the game's look on your screen's scaling: the header bar's
      ends meet its middle without a seam, and a long name shrinks to fit.
      Not automated: a visual check on your screen.
- [ ] With Game folder empty, Settings shows "found: <the install>" in grey
      in that field (or "no Steam install found" on a PC without one).
      Automated: the found line (`settings_game_folder_found` script,
      2026-12-15). Only its grey colour is left to see.
- [ ] Hovering a listing row in game shows that item's tooltip: properties,
      mods with tiers, note, seller online or offline. It closes when the
      mouse leaves the row, and a tall one is not cut off.
      Not in the suite: a harness run hovered a row and saw its tooltip
      (2026-12-13, below). Its look, closing as the mouse leaves and a tall
      one not cut off need a person in game.
- [x] `poe2-pricer preview --hover 0` saves a picture of the panel with the
      first listing's tooltip (seen 2026-12-11, display asleep too).
- [ ] With a tall panel near the screen's bottom (10 listings, item checked
      low on the screen), hovering the lowest rows grows the window up to
      hold the tooltip and it stays still: no shaking, no "(Not
      Responding)". Moving off the panel shrinks it back. (It shook and
      froze before 2026-12-12's fix.)
      Not automated: the window growing near the screen's edge needs a
      person.
- [x] Two `check` runs in a row: the second waits for, or refuses with, the
      limits the first used (`trade/rate_limits.json` in the cache).
      (automated: `a_second_check_run_keeps_the_first_runs_penalty` in
      `crates/pricer-app/tests/cli.rs`, 2026-12-15)
- [ ] With the overlay running, a `check` on the same cache folder (no
      `--cache-dir`) counts the overlay's recent requests, and a price check
      in the overlay right after counts the `check`'s (both read
      `trade/rate_limits.json` and `ninja/budget.json` before each request;
      neither file loses the other's hits). Added 2026-12-15.
      Not automated.
- [x] An instant-buyout search's listings all carry a `fee` (shown as
      "instant"): seen live on 2026-12-12, 7 of 7.
- [x] The API marks an away seller `"status": "afk"`: seen live in a bulk
      exchange answer on 2026-12-12 (`check --bulk` printed `afk`).
- [ ] A seller away (AFK) shows an orange dot in game.
      Not automated: a visual check in game.
- [x] The status, "listed" and "price" dropdowns open and fit inside the
      panel in game, and Search uses what they say.
      (automated: `filters_dropdowns` script, 2026-12-15)
- [x] The trade site takes pseudo totals: a rare ring searched by total
      elemental resistance and total life found 792 (live, 2026-12-12).
- [x] In the panel, unticking a total and ticking a mod it sums searches that.
      (automated: `filters_total_to_mod` script, 2026-12-15)
- [x] On a price-fixed search, "Exalted or divine only" searches again and
      the warning goes.
      (automated: `price_fixed_exalted_divine` script, 2026-12-15)
- [x] The same low prices on instant buyout are never called price fixing,
      and count. (automated: `instant_buyout_not_price_fixed` script)
- [x] `trade_filters.collapse` keeps one listing a seller: live on
      2026-12-12 the same ring search had the same total with and without
      it, 24 of the first 100 results differed, and the cheapest ten came
      from 10 sellers with it, 9 without (`collapse_by_account`).
- [x] Unticking "one a seller" and searching shows "×N" repeats again.
      (automated: `filters_one_a_seller_off` script, 2026-12-15)
- [x] The bulk exchange answers at `api/trade2/exchange/poe2/{league}` under
      its own limit (`trade-exchange-request-limit`, 5 per 15 s):
      `probe_exchange_paths`, and `check --bulk` on a Chaos Orb listed 38
      offers in exalted and divine (live, 2026-12-12).
- [ ] In game, "Bulk offers" on a currency shows the offers, its tabs switch
      between currencies, and hovering an offer shows the seller.
      Automated: `bulk_offers_tabs` script, being fixed.
- [ ] The "worth" estimate looks right next to the trade site's listings for
      a few items you know the price of: a rare, a unique, a gem. Listings
      marked "not counted" are ones you'd skip too.
      Not automated: a judgement, for a person.
- [ ] In game, the better/worse marks match what the listings' tooltips
      show next to your item (seen in mock `preview` pictures on
      2026-12-12, where listings copy the item with rolls changed).
      Not automated: a judgement in game.
- [x] The trade site compares armour pieces' energy shield at 20% quality:
      live on 2026-12-12 (`defences_at_quality_20`), ten chests at 2% to
      10% quality had `extended.es` equal to their energy shield / (1 +
      q/100) x 1.2, give or take 1 (170 ES at 10% is 185).
      Again on 2026-12-14, printing each chest's mods: the site ignores the
      item's own "increased Energy Shield" (302 ES at 5% with 101% increased
      is 345, quality alone; counting the mod would give 324). So the
      audit's "defence at 20% quality" finding was wrong: nothing to fix.
- [x] The trade site's physical DPS filter uses its 20%-quality number, as
      `extended.pdps` is (fifth audit, finding 5; the app now filters on
      it): one live search for a weapon under 20% quality with a minimum
      between its raw and its 20% value should find it.
      (automated: live test `the_physical_dps_filter_is_at_20_quality`,
      2026-12-15: a Plated Mace at 5% quality, 84.04 raw, 90.78 at 20%, was
      found with a minimum between)
- [ ] On Windows, `cargo test -p pricer-app` runs the Market's
      `another_league_drops_the_boards_and_flags_no_move` (fifth audit,
      finding 7; written and compiled for Windows, not run: Wine fails in
      the build container). In the overlay: star a row, change the league
      in Settings, and the Market's tabs show the new league's prices with
      no move flagged.
      The unit test is automated, but its run on Windows wasn't reported on
      2026-12-15. The overlay half needs a person.
- [x] A hotkey of `CommandOrCtrl+Alt+C` is refused by Settings and in
      `config.toml` (fifth audit, finding 2).
      (automated: `settings_hotkey_refusals` script, 2026-12-15, and
      `config.rs`'s unit tests)
- [ ] Fifth audit, findings 9 to 24 (each proven by a test first; these
      are what the tests can't reach):
  - [ ] Finding 9: a helmet with "reduced effect of Curses on you" (or a
        ring with "reduced Duration of Ailments on you") searches with a
        `min` the site honours: the search finds listings with as much or
        more. EE2's data said the wrong way round for 19 stats; the app
        corrects them in `stats.rs` (`LESS_IS_BETTER`).
        A live test covers it
        (`a_reduced_curse_effect_finds_as_much_or_more`); not in the
        2026-12-15 run.
  - [ ] Finding 10: a "+2 to Level of all Blink Skills" item searches for
        Blink (option 3), not for option 2: the trade site shows Blink in
        the filter it opens.
        A live test covers it (`a_blink_skill_level_finds_blink`); not in
        the 2026-12-15 run.
  - [x] Finding 18: write a new `hotkey` in `config.toml` by hand while
        the overlay runs, then save Settings: the new hotkey works at once
        (before, it needed a restart).
        (automated: `settings_hotkey_hand_edit` script, 2026-12-15)
  - [ ] Finding 19: copy a picture (or rich text from a browser), press the
        hotkey over empty ground (nothing copied): the picture can still be
        pasted afterwards.
        Automated (stand-in game test).
  - [ ] Finding 21: `log --follow` on a Client.txt the game is writing
        shows each line once, none cut in two at the start.
        Partly automated: `fake_client_log.py` lines are read once each; a
        Client.txt the game writes needs a person playing.
  - [ ] Finding 23: after a game patch, art the game no longer has is not
        looked for again on every start (one "icons" log line per patch).
        Not automated: needs a game patch.
  - [x] A rare with "+# to maximum Runic Ward" on armour searches for its
        local Runic Ward id (suspected item; the site's stat list must say
        "(Local)" for it).
        (automated: live test `runic_ward_on_armour_takes_its_local_id`,
        2026-12-15: the site has no local Runic Ward stat, so the ordinary
        id is right; not a bug)
- [x] "Reduced"/"less" stats the site words that way are stored positive:
      live on 2026-12-14 (`reduced_stats_are_counted_which_way_round`),
      `min 1` finds 2,781 helmets with "reduced Effect of Chill on you", 91
      Diamonds with "less maximum Life" and 9,812 waystones with "Players
      have #% less Recovery Rate"; `max -1` finds none of them. The app now
      sends all 20 such stats positive (EE2 marked 4).
- [x] A stat the game writes on two lines is matched whole: live on
      2026-12-14 (`a_two_line_unique_stat_finds_its_unique`), Gravebind
      Rope Cuffs rebuilt from a listing, every filter on: 0 found when its
      "20% increased Rarity ... / Your other Modifiers to Rarity ... do not
      apply" took the ordinary rarity id, 657 since.
- [x] An offline seller's listing reads (`"online": false`, seen in the
      same check): 2 of 5 fetched listings read before, 5 of 5 since.
- [ ] Ticking "Empty Suffix Modifiers" on a rare with an open suffix and
      pressing Search finds listings with room for a suffix (check one on
      the trade site).
      Partly automated: the empty suffix count is sent
      (`filters_empty_suffix` script, 2026-12-15). That the real site finds
      items with room needs a look on the trade site.
- [ ] In game, the tier badges on the stat filters match the tiers the
      game's advanced copy shows (Ctrl+Alt+C), with T1 the best roll.
      Not automated: needs a person in game.
- [ ] The confidence and its reason match what the listings show (few
      sellers, prices far apart, and so on).
      Not automated: a judgement, for a person.
- [ ] The confidence meter's bars and seller count under the price match the listings below it (a thin market shows few
      sellers and one bar; a spread-out one "prices vary"). The mock run
      (`price_confidence` script, 2026-12-15) showed one red bar and "10
      sellers, ... prices vary widely" for listings from 20 to 657 ex;
      real markets need a look by a person.
- [x] A rare waits for Search: a mock `preview --wait` showed its filters
      and a Search button, and the request log had no trade search or fetch
      for it (only the stat and static lists); the unique beside it was
      searched at once (2026-12-12).
- [x] In game: a rare shows its filters and Search, pressing Search finds
      listings, and a unique, a currency and a charm are still priced at once.
      (automated: `priced_at_once` and `price_and_search` scripts,
      2026-12-15)
- [ ] The gems on the Market's Runeshape Rewards tab fill on the real trade site, about
      one gem a minute, and its prices are near what the site shows for a
      few of them. (`market_runeshape_rewards` runs it on the stand-in.)
- [ ] In game: a Kalguuran skill gem and support gem ("Remnants of Kalguur",
      "Runic Infusion") are priced with no press of Search. (The panel's
      part is automated in `priced_at_once`, but from hand-written item
      texts: a real copy hasn't been seen.)
- [x] Filler mods start off and are marked: the wand fixture's light radius
      and attribute requirements show "filler" (grey tier badge) and are
      left out of its search; six request snapshots lost exactly their
      filler stat and nothing else (2026-12-12).
- [ ] A rare's first look ("Worth a search" / "Probably trash") agrees
      with what you'd do with it, over an evening of drops; say which
      verdicts were wrong (the panel's line and the item).
      Not automated: a judgement, for a person. The panel side is the
      `rare_first_look` script.
- [ ] The filler list matches what you'd skip when pricing by hand; say
      which mods to add or take off.
      Not automated: a judgement, for a person.
- [x] A filler row has a faint red band, and its tooltip names the omen
      and orb for its side with the odds, and the hybrid line that would go
      with it (mock `preview --hover-filler` of the wand, 2026-12-12).
- [ ] The omens do what the tooltip says in game (Dextral Annulment only
      removes a suffix, Dextral Erasure only a suffix for a Chaos Orb).
      Not automated: needs a person crafting in game.
- [x] The waystone check marks the recorded Tier 14 waystone's crit hybrid
      "avoid" (as one mod) in a mock preview (2026-12-12).
- [ ] Clicking a waystone mod's mark cycles none, avoid, want, and the
      change is in the config file and stays after a restart.
      Automated: `waystone_marks` script, being fixed. Staying after a
      restart is not in it.
- [ ] A waystone's panel says what the map does to you ("You in this map")
      and which mods hurt you most, and the numbers for a map without mods
      are the Character window's. Automated: `waystone_effect` script and
      `a_waystones_mods_change_the_build_and_leave_it_alone`. Whether the
      mods called out are the ones that feel worst is for a person.
- [ ] The starter lists suit your build; say which mods to add or drop.
      Not automated: a judgement, for a person.
- [x] Link forms: poe2db's `us/Name_With_Underscores` pages load for a
      currency, a base and a unique, and drop apostrophes
      (`Xopecs_Soul_Core_of_Power`; `%27` is a 404). The wiki blocked the
      automated check (a bot challenge), so its pages weren't confirmed
      (2026-12-12).
- [x] The panel's poe2db and wiki links open the right pages: the right
      pages open (`links_open` script) and load (live test
      `the_panels_links_load`: all 200, the wiki too), 2026-12-15.
- [ ] The title row's links (poe2db, wiki, Craft) brighten, underline and
      get a faint backdrop under the pointer. Needs a person's eye (the
      `links_open` script takes a picture of a hovered one).
- [x] Thin poe.ninja prices are flagged: live on 2026-12-12, Death
      Articulated (4 listings) and Xopec's Soul Core of Power (0.67 ex
      traded at 4 ex) showed the warning in `check` and `preview`; Divine
      Orbs in the recorded currency answer don't.
- [ ] The thresholds (fewer than 5 listings; under half a unit traded)
      flag the prices you'd distrust, and not ones you'd trust.
      Not automated: a judgement, for a person.
- [x] Bulk stock minimum: "min stock" and "Ask again" under the mock's
      bulk offers (preview, 2026-12-12); a minimum reaches the request
      (wiremock test).
- [x] On the real exchange, a minimum keeps to the bigger sellers.
      (automated: live test `a_bulk_minimum_keeps_to_bigger_sellers`,
      2026-12-15)
- [x] Unidentified uniques: a hand-written unidentified Gold Ring lists
      Andvarius, Perandus Seal and Ventor's Gamble with the mock's prices,
      and its search asks for unidentified rings (preview, 2026-12-12).
- [ ] A real unidentified unique: the list is right for its base, and the
      prices match poe.ninja.
      Partly automated: the list is the site's for each base (live test
      `an_unidentified_uniques_list_is_the_sites`, 2026-12-15, after
      refreshing EE2's item list). Prices against poe.ninja need a person.
- [x] Good bases: the normal Divine Crown is searched at once as a base
      and called good against the mock's listings; the magic maul shows
      "Price as a base" (preview, 2026-12-12).
- [ ] On real bases, the verdict matches what crafters pay (try a high
      item level base of a meta type, and a low one), and `good_base_min`
      sits right.
      Not automated: a judgement, for a person.
- [x] What moves the price: the wand against the mock's varied listings
      (the dearer ones carry cast speed) shows "#% increased Cast Speed,
      not on yours, 3.1x (4 of 10)" (preview, 2026-12-12).
- [ ] On real searches, the drivers make sense, and "Search with it" turns
      the filter on and searches.
      Partly automated: "Search with it" turns the filter on and searches
      (`drivers_search_with_it` script, 2026-12-15). Whether the drivers
      make sense is a judgement.
- [x] Packaging: `scripts/package.ps1` builds
      `dist\poe2-pricer-0.1.0-windows-x64.zip` (the exe and README)
      (2026-12-12).
- [x] The release workflow: a merge to `main` commits "Version x.y.z" and
      publishes release vx.y.z with the zip; a docs-only merge makes none.
      (automated: `scripts/check_releases.py`, 2026-12-15)
- [ ] "Check for updates" in the tray: with a newer release it offers the
      release page; on the newest it says so.
      Partly automated: the newest release is read (live test
      `the_newest_release_is_read`, 2026-12-15); the Settings' own "Check
      for updates" button against the stand-in GitHub
      (`scripts/harness/settings_check_updates.json`). The tray menu's
      click needs a person.
- [x] **Automatic updates** (once two releases carry the bare exe): run
      the older release's exe from a writable folder outside any `target`
      folder, with a contact email set. Within a minute (no panel or
      Settings open) it replaces itself and restarts: a panel says
      "Updated to version x.y.z." (its "What's new" opens the release) and
      closes after 20 s, the tray icon's tooltip shows the new version, the log says "update installed"
      then (in the new run) "updated", and `poe2-pricer.exe.old` is gone.
      With Settings open it waits, and restarts once it is closed.
      Seen 2026-12-15: the Google Drive copy updated itself from 0.1.4 to
      0.1.5 (Ches confirmed it worked).
- [ ] **Release notes in the "Updated to" panel**: after an automatic
      update the panel lists the "What's changed" bullets of each release
      since the old version (newest first) and stays up while the pointer
      is on it. The first update into this version (from one that didn't
      pass `--updated-from`) shows only the new release's own notes.
      Partly automated: `scripts/harness/update_notes.json` against the
      stand-in GitHub; the real restart needs a release after this one.
- [ ] "Update now" in Settings after "Check for updates" finds a newer
      release: it downloads, installs and restarts at once.
- [x] The updater on the Google Drive copy (`F:\Google Drive\My Drive\`):
      Drive's folder lets a running exe be renamed, or the log says why not.
      It does (2026-12-15, 0.1.4 to 0.1.5).
- [ ] A fresh machine: unzip, run, Settings opens with the welcome line.
      Partly automated: the exe needs no VC++ runtime
      (`scripts/check_exe.py`, 2026-12-15); a first start opens the Settings
      (stand-in game test). A real fresh PC is left.
- [x] Live alerts, offline: `preview --live` against the stand-in opens
      the socket with a cookie, the site's Origin and the app's User-Agent,
      and the three announced listings are fetched and listed in the Live
      tab (2026-12-12). wiremock and a local socket test the cookie, the
      fetch and a refused session.
- [ ] **The POESESSID guide** (Settings, "Or paste your POESESSID by
      hand"): follow its steps
      in your own browser (Chrome or Edge, and Firefox if you have it) and
      check each one matches what the browser shows; its button opens the
      pathofexile.com login page. The harness checks it is there and the
      button's link (`session_guide.json`), not the browsers.
- [ ] **Live alerts on the real site** (needs your POESESSID, so only you
      can run it): save it in Settings, search an item that gets listed
      often, press "Live alert", and watch the Live tab: the state goes to
      "live", new listings appear, Stop/Reopen work, and a bad session says
      so. If the site answers with a browser check, note it: the app
      reports it and does nothing more.
      Automated, failing: the live test in `gui/session.rs` gets HTTP 401
      with an empty body at the socket handshake (2026-12-15), while live
      search was failing in the browser too; retest when it works there.
- [x] Live alerts and the session, in the running overlay: with an alert
      live, "Forget" in Settings stops it ("stopped: the session was
      forgotten"), and saving a different session stops it too; "Reopen"
      then uses the new one. With `POE2_PRICER_TRADE_URL` set to a stand-in,
      "Live alert" ends at once saying live alerts are off for a stand-in.
      "Live alert" again on a search being watched shows the Live tab and
      leaves it running (its counts stay); on an ended one it reopens it.
      (automated: `live_alert_flow` script,
      2026-12-15)
- [x] Recent checks in the running overlay: price a rare and move the
      mouse away before the answer comes: it is still listed. Price a magic
      item, then "Price as a base": the list keeps the item's own price.
      (automated: `recent_checks` script, 2026-12-15)
- [x] A live alert whose new listings can't be fetched (several alerts
      firing at once, say) shows "N new listings couldn't be fetched" with
      the reason; Reopen clears it.
      (automated: `live_alert_fetch_fails` script, 2026-12-15)
- [ ] A Market tab whose hourly refresh fails (unplug the network) keeps
      its prices with "Couldn't refresh", and the favourites' price moves
      stay listed. With the network back, its "Try again" refreshes it at
      once.
      Not automated.
- [x] Price-move alerts: with marks seeded in `alerts.json`, the mock's
      Chaos Orb (-46%) and Omen of Light (+30%) are listed with "Seen";
      Tacati, unmoved, isn't (preview, 2026-12-12).
- [ ] Over a few hours of the overlay running, a favourite's tab is asked
      for about hourly (the log), the Market button's dot appears on a
      move, and "Seen" clears it.
      Not automated: needs hours of the overlay running.
- [ ] Since 2026-12-14 moves are measured in the display currency and tied
      to the league: on the first run the old marks start again (no alert);
      a day when only the divine moves flags nothing.
      Unit tests in `alerts.rs` cover both rules; seeing it in the running
      overlay is left.
- [ ] Edit `config.toml` by hand while the overlay runs (say `league`),
      then drag the Market button: the edit is still in the file.
      Partly automated: a hand edit is kept when the app saves a star
      (`config_hand_edit_kept` script, 2026-12-15). The drag needs a person.
- [x] A live alert on a busy search: with many new listings at once, the
      socket stays open (pings go on while they're fetched); past 20
      waiting, the rest are counted as not fetched.
      (automated: `live_alert_busy` script, 2026-12-15)
- [x] Favourites and converter: three starred rows from three tabs show
      in the Favourites tab, each tab fetched; stars drawn (the fonts have
      no star glyph); the converter shows 1 divine in exalted (preview,
      2026-12-12).
- [x] Clicking a star in the running overlay saves it, and the converter's
      drop-downs list the loaded rows.
      (automated: `market_star_and_converter` script, 2026-12-15)
- [ ] A long drop-down (the converter's currencies) opens with a search
      box that takes typing at once; rows not matching go, Enter picks the
      first, and the box is empty when the list opens again.
      (automated: `dropdown_search` script; reopening empty is by hand)
- [x] Recent checks: four mock checks (a rare, a unique, a currency stack,
      a waystone) appear newest first in the "Recent checks" tab with their
      prices, from `history.json` (preview, 2026-12-12).
- [x] "Check again" in the Recent checks tab prices the item anew, and the
      list survives a restart.
      (automated: `recent_checks` script, 2026-12-15)
- [x] Market at a glance's data: `market --tab Currency`, `Omens` and
      `"Soul Cores"` printed poe.ninja's prices, 1 divine = 49.8 exalted =
      20.7 chaos (live, 2026-12-12). poe.ninja's ids matched the trade
      site's for every omen, soul core, rune and currency recorded, so each
      row has its icon.
- [x] `log` read this machine's Client.txt (found in the Steam library on
      F:, 51.6 MB): areas with names and levels, level-ups, deaths, AFK,
      passives, NPC and boss speakers (all real NPCs in the last 2 MB),
      one player's local chat told apart from NPC speech, and "now" in
      Clearfell Encampment, act 1 (2026-12-13, the game closed).
- [ ] `log --follow` while playing: entering an area prints it and a new
      "now" line; a buyer's whisper prints as BUYER with the item, price
      and stash spot; leaving the game running for hours keeps up.
      Not automated: needs a person playing.
- [x] The game's data tables (`cargo test -p pricer-bundle --test live --
      --ignored`): 558 areas and 725 Currency Exchange items in 46
      categories, read in about a second (release) and cached; G1_4 is The
      Grelwood, act 1. `check` priced Architect's Orb (Currency), Breachlord
      Sac (Fragments), Crimson Iron (Forgemarks), Runic Alloy (Verisium) and
      Omen of Light (Omens) by the exchange's categories; Sacred Bloom and
      Starlit Ore aren't on poe.ninja and went to a trade search
      (2026-12-13).
- [ ] After the next patch: the tables are read again (the log says "read
      the game's data tables"), or, if GGG moved a column, the log says
      which table changed and prices still work.
      Not automated: needs a game patch.
- [x] The Forgemarks tab: `market --tab Forgemarks` listed poe.ninja's 17
      Forgemarks and Bloodmarks, and `check` priced a stack of Sovereign Iron
      from that board (live, 2026-12-13). Their icons in the window are
      unchecked.
- [x] The Market button's window is made where the config says, on top,
      without a taskbar entry and with `WS_EX_NOACTIVATE`; a click on it
      opens the "Market at a glance" window, whose UI runs (2026-12-12, by
      window messages, with the display asleep: nothing drawn could be seen).
- [x] The Market button shows only while the game (the window titled
      `window_title`) or one of the overlay's windows is in front: absent
      with the game not running, there with `window_title` set to the
      window in front (2026-12-12, overlay run twice).
- [ ] Switching from the game to another program hides the button within
      a quarter second, and switching back shows it.
      Automated (stand-in game test).
- [ ] In game: the Market button shows over the game, clicking it doesn't
      leave the game without the keyboard until the window opens, and the
      window's tabs, filter and charts work.
      Partly automated: the button over the game (stand-in game test); the Market's tabs and filter (`unique_links_market` script,
      2026-12-15). Charts and the keyboard in game need a person.
- [x] Dragging the button moves it (the user, in game, 2026-12-14, with
      579076b). Not reported: that it comes back there after a restart
      (`market_x`, `market_y` in the config). On 2026-12-13 the user found
      it didn't move at all: it asked Windows to move it (egui's
      `StartDrag`), which for a window that never takes the keyboard
      seemingly never began, and winit then ignores every later drag (its
      `dragging` flag is cleared only when a move ends). Now the app moves
      it itself, following the cursor while the button is held; the log
      says "dragging" when a drag starts and "dropped" where it ends. If it
      still doesn't move and the log has no "dragging", egui never saw the
      drag start. (The panel's title drag got the same fix; not reported yet.)
- [ ] The Settings window draws (it, and the market window, are extra
      windows like the panel; their drawing has only been seen in `preview`
      pictures, not on a screen).
      Automated (stand-in game test).
- [x] `harness` drives the panel offline (`harness_mock.py`, 2026-12-13):
      ticking mods, typing a minimum and pressing Search sent a search with
      them; hovering a listing showed its tooltip; poe2db was noted, not
      opened; the Market's filter narrowed Omens to Omen of Light; in the
      Settings drawn in the panel, Save session was refused (no
      `session.dat`) and Save wrote the scratch config.
- [x] The harness suite (`harness_suite.py`, 2026-12-13): all 19 scripts
      ended as they say, in about two minutes, including PoB's DPS against
      the installed PoB; its judge told right outcomes from wrong ones on
      hand-made cases. Through `mock` and `expect_requests`: a 429 sent one
      search and none during the wait (rule 4); a challenge page was a clear
      error (rule 10); no results made 2 searches (rule 8, at most 3); a
      failed second fetch kept the listings found (rule 8). Mutated scripts
      (a wrong request count, the config step removed, a log line never
      written, the delay removed) each failed.
- [x] `fake_client_log.py` lines read in `log`, and `log --follow` showed
      lines appended while it ran (2026-12-13).
- [ ] A harness run beside the running overlay: neither disturbs the other
      (the harness has no tray or hotkey, and never takes the keyboard).
      Not automated: needs a person to watch both.

- [x] "vs your <slot>" from a Path of Building build (2026-12-13): `pob`
      read the user's real build (14 items worn, 92 of 94 mod lines
      matched) and skipped a newer build with no gear; a test ring
      compared with both rings, with resistance caps from PoB's stats; in
      a mock harness run the panel showed it and the worn item's mods on
      hover, Settings named the build, and a build edited mid-run showed
      on the next price check.
- [ ] In game: wear something else, press Import from game, price an item of a
      changed slot: the panel shows the new gear.
      Partly automated: a build edited mid-run shows (`pob_gear` script).
      Re-importing in game needs a person.
      2026-12-15, Ches: re-imported without saving, and the panel kept
      the old dagger (the file was two days old). Since then the panel
      names the build and when it was saved ("..., saved in Path of
      Building 2 days ago"), so an unsaved import is easy to spot.
- [ ] Importing the character into PoB (`pob-import`, Settings' "Character
      import"): sign in once in the browser (GGG's page for PoB's
      client), then "Import now": the build is saved with the character's
      items, skills and tree, the old one is in `pob-import\backups`, and
      the next price check compares with the new gear. With the overlay
      running, an import happens at start and then every
      `pob_import_minutes` while the game is open, with no price check
      needed (the log's "imported the character" lines show it). Automated: the sign-in's redirect, the token and
      character requests and their 429 handling (stand-ins), PoB's import
      of a hand-written character (`the_installed_pob_imports_a_character`,
      ignored, with PoB installed). The real sign-in needs a person.
- [x] PoB's own DPS numbers (2026-12-13): `pob --item --dps` and a harness
      run against the installed PoB and the user's real build: a test ring
      came out at -6.8% Full DPS in Ring 1 and -3.8% in Ring 2, with PoB's
      full tooltip lines on hover; first answer about 4 s (PoB starting),
      the next item 43 ms. Nothing was written in PoB's install or the
      user's PoB folder. The live ignored test passes.
- [ ] The skill dropdown on your own build: pick another skill on a
      price check, the DPS line names it and changes; the next check keeps
      it; "the build's main skill" goes back; open the build in PoB after
      and its main skill is still yours (the app never saves the pick
      into the file, nor when an import saves the build). The harness's
      `pob_skill.json` covers the fixture build.
- [ ] In the running overlay: PoB starts in the background at launch (the
      log says "Path of Building's calculations are ready"), and the first
      price check's DPS line comes without the start-up wait.
      Not automated.
- [ ] In game: click the panel's ticks, Search and the Market tabs: the game
      keeps the keyboard (WASD or skills still work with the panel open);
      click a min box, type, click a tick: the keyboard is the game's again.
      (Before, any click on the panel took the keyboard until it closed.
      Checked in the harness only: it never moves the real foreground.)
      Partly automated: `panel_keyboard` script, 2026-12-15. The game
      keeping the keyboard needs a person in game.
- [x] A worthless item (2026-12-13, harness, the `fixed` stand-in): a
      Glass Shank of item level 3 says "Trash: ... Vendor it." with its
      1-regal listings counted; an item-level-80 rare with the same listings
      still says "likely price fixing". In game the user saw a level 1
      Basket Trap called price-fixed before this.
- [ ] In game: a campaign item (an act 1 drop) priced: "Trash" where
      the worth would be (no price there), no price-fixing line.
      Partly automated: `worthless_low_level` script, 2026-12-15. A real act
      1 drop needs a person.
- [x] After a PoB update (2026-12-13, 0.23.1 to 0.25.0, PoE2 1.0): the
      build loaded and the stats read as before, but trying an item on
      failed with PoB's own error ("Extra argument passed to new()"): 0.25
      builds objects as `new("Item"):Item(raw)`. The driver now uses that
      when the old form is refused, and reads the weapon set as 0.25 keeps
      it (a number; 1.0 added a third set). After the fix: the live ignored
      test passes, the suite passes, and a bow replaces the active set's
      crossbow. Check this again after each PoB update.
- [ ] Sixth audit, on Windows (written on Linux, not yet run): the suite
      passes with `net_rate_limited`, `net_challenge_page`,
      `net_server_error`, `net_failed_search_keeps_listings`,
      `net_exact_search_fails_keeps_ninja` and `market_contact_set_reasks`,
      and `cargo test -p pricer-app` passes the Windows unit tests
      `a_failed_search_keeps_the_filters_and_says_why`,
      `a_tab_that_failed_without_a_pricer_is_asked_again_once_one_is_made`
      and `the_main_key_is_found_in_every_spelling_global_hotkey_reads`.
      All of these scripts passed on 2026-12-15 except
      `net_exact_search_fails_keeps_ninja`, being fixed. The unit tests' run
      on Windows wasn't reported.
- [ ] In game, with the hotkey written `Ctrl+KeyD` (or `Ctrl+Digit1`,
      `Ctrl+Numpad1`): holding the hotkey a moment longer still copies the
      item, the same as `Ctrl+D`.
      Not automated in game: needs a person.

### Sockets

- [ ] (Harness, `sockets_runes`) An item's Sockets section names the runes
      worked out from its rune lines, prices them from poe.ninja, and their
      filters start off; an empty socket and a rune line no socketable adds
      are said so.
- [ ] In game, on 1.0 items: a few socketed items' runes, soul cores and
      idols are named right. The effects' values come from EE2's list
      (fetched 2026-12-15); a value 1.0 changed would leave its line
      "no socketable adds this". Needs a person (or copies of real items).

- [ ] In game: a socketable marked "Limited to: 1" (Panther Idol) can't
      be socketed while one is already worn in another item, as the app
      assumes (one per character, not per item; guides and PoB say so, not
      yet seen in game). The optimizer (PoB-source test
      `the_optimizer_keeps_socketables_to_their_limits`), the Items
      window's socket picker and the crafting simulator keep to it.
- [ ] The tree window's jewel picker greys out a second Timeless jewel
      ("Limited to: 1 Historic") and a fourth Grand Spectrum, with the
      reason on hover (PoB-source test `the_trees_jewels_say_their_limits`;
      the greying itself not yet in a harness script).

### The crafting simulator

- [ ] (Harness, `craft_base`) The window opened with no item finds Iron
      Ring and starts a Normal one; Put in build plans it in the fixture
      build. Needs the game and PoB.
- [ ] On your own character: an item crafted from a base and put in the
      build shows in the Items window, worn in its slot, and the Character
      window's numbers change as the simulator's PoB line said.
- [ ] (Harness, `craft_sockets`) Artificer's Orb adds a socket up to the
      class's limit; a socketable picked for a socket adds its line, one
      over it replaces it; Undo takes it back.
- [ ] In game: the socket limits per class (2 on two-handers and body
      armour, 1 on other weapons and armour) on 1.0 items.

- [x] (Harness, `craft_magic_ring`, 2026-12-15, with the whole suite: 51
      of 51) Craft on a priced magic ring opens the
      simulator with its mod matched (Strength1, +6); Augmentation's list,
      Undo, a rolled Regal and a Chaos (remove picked, add rolled) work, and
      Craft of Exile's stand-in is asked once for the page and once for the
      data. Needs the game's files.
- [ ] (Harness, `craft_omens`) Omens: a click makes one active and
      replaces its rival; Sinistral Coronation's Regal adds a prefix;
      Homogenising and Greater Exaltation are named in the history (two
      added); Greater Annulment removes two; Undo gives an omen back. The
      rules follow the game's text, and Craft of Exile's simulator where
      the text leaves room (Alchemy's fourth mod; Whittling with an Erasure
      takes the lowest of that side). Needs the game's files.
- [ ] (Harness, `craft_forge`) Reforging: a Greater Forgemark takes the
      picked suffix's place, a second one another; plain Gold is refused
      over item level 64; the bench turns each into a Fractured modifier of
      its side, after which nothing more can be marked; Undo goes back to
      the marks. Needs the game's files.
- [ ] In game: copy an item with a Forgemark or Bloodmark on it (Ctrl+Alt+C)
      and open it with Craft: the marks show as marks. The words they are
      known by are the trade site's (`Greater Forgemark (Weapons)`); no copy
      of a marked item was at hand. Not automated: needs a person.
- [ ] In game: an amulet marked with Rithva's vial becomes one of Rithva's
      modifiers and never Sevira's own (guides disagree). Not automated.
- [ ] (Harness, `craft_essences`) Essences: only the base's are shown;
      a Lesser essence makes the magic ring Rare and offers its mods the
      item can take, each as likely (of the Infinite: Dexterity or
      Intelligence, the ring having Strength); its mod is crafted; a
      second crafted mod is refused; a Perfect essence with Dextral
      Crystallisation removes a suffix, then adds its own crafted prefix.
      Needs the game's files.
- [x] (2026-12-15, `craft_real`) All 95 of Craft of Exile's essences and
      alloys are named in the game's files, and every mod they add is one
      of the game's.
- [ ] In game: one crafted modifier per item (0.5's rule) still holds in
      1.0, and a Perfect essence removes from its own side when that side
      is full (Craft of Exile's reading). Not automated: needs a person.
- [ ] In game: an omen does what the simulator does (Whittling takes the
      lowest-level modifier; Sinistral Alchemy gives three prefixes).
      Not automated: needs a person crafting in game.
- [ ] (Harness, `craft_price`, `craft_price_seeded`) Prices: the panel's price shows as the
      item's "As found" without a search of its own; after an
      Augmentation the crafted item is priced by one trade search once it
      rests; Undo and the same mod again ask nothing more. Needs the
      game's files.
- [ ] On real weapons and armour, a crafted item's worked-out damage,
      attack speed and defences match what the game shows after the same
      craft (within a point or so: the base is taken back out of the
      copy's rounded numbers). Not automated: needs a person crafting in
      game.
- [ ] (Harness, `craft_pob`, needs PoB and the game) Path of Building
      is asked about the item as opened, and again after each orb on the
      item as crafted (Magic, then Rare with its new mods); its "PoB,
      Ring 1" line shows under the item, with PoB's full list on hover.
- [ ] By hand: craft a mod your build wants (life on a ring, say) and
      check the DPS or life change matches what PoB shows when you paste
      the crafted item into it.
- [ ] In the overlay: Craft opens a window of its own ("Crafting
      simulator", on the taskbar with the app's icon), always on top; it
      loads within a few seconds the first time (the game's tables and
      Craft of Exile's file), at once after.
- [x] (2026-12-15, `craft_real`, ignored test: POE2_CRAFT_GAME_FILES,
      POE2_CRAFT_COE, POE2_CRAFT_ITEMS) Every one of Craft of Exile's 1,583
      pooled mods renders in full; the user's real 1.0 items open with every
      mod matched at the copy's tier. EE2's fixtures (older patches) keep 24
      mods unmatched: essence and desecrated ones, and values or bases that
      1.0 changed (crossbow attack speed, +7 projectile levels, bow flat
      crit, wand chaos damage). They show as "not in the base's pool".
- [ ] (Harness, `craft_chance`) Orb of Chance: on a Normal Iron Ring
      it lists the ring's uniques and Destroyed; a unique picked makes the
      item that unique (logged, named in the header); Undo takes it back;
      Destroyed leaves an item nothing can be used on, its price "nothing".
      Needs the game's files.
- [ ] In game: a unique that only drops from a boss isn't listed as
      chanceable (the list is every unique on the base; the game's files
      don't say which are boss-only). Not automated.
- [x] (Harness, `craft_vaal_desecrate`, 2026-12-16, with the whole suite: 76 of 76) Abyss and corruption: a Gnawed
      bone refuses a level 80 ring; a Preserved Collarbone adds an
      Unrevealed modifier (side picked); the Well of Souls rolls three
      options, the one picked is marked Desecrated; a Vaal Orb lists its
      outcomes (the enchantment at 25%), and an enchantment rolled
      corrupts the ring; Undo takes it back. The stand-in's Genesis Tree
      mod is never offered. Needs the game's files.
- [x] (2026-12-16, real 1.0 files and Craft of Exile's 1.0.0.1 data)
      Pools hold only the base's own affixes (a Gold Ring's had 95 mods of
      other mechanics before, a Stellar Amulet's 147); all 15 corrupting
      and desecrating currencies and all 26 omens are named in the game's
      files; 107 enchantment upgrades read.
- [ ] In game: a Vaal Orb's four outcomes look even, and an Omen of
      Corruption never gives "no change". Not automated: needs a person.
- [ ] In game: a revealed desecrated mod is one of the three the Well of
      Souls offered, and an Ancient bone offers only level 40 or more
      (Craft of Exile's reading). Not automated.
- [ ] By hand, with PoB installed: an Orb of Chance's unique shows its
      modifiers (PoB's lines, rolled) and a Vaal Orb's "values" outcome
      changes them.
- [ ] Real 1.0 endgame rares (weapons above all) open with every mod
      matched: needs copies from the game.
- [ ] Judgement: do the chances look like Craft of Exile's own simulator
      for the same item?

### The loot filter

- [ ] Open the Loot filter (a tab of Settings): its title bar, header bars and
      font are the game's; the looks (Divine Orb, Perfect Exalted Orb...)
      read like drops' labels on the ground.
- [ ] Tick "Write the filter": within a few seconds it says "Written" with
      the file `Documents\My Games\Path of Exile 2\poe2-pricer.filter`, and
      notes only if something is off.
- [ ] In the game, Options > Game > Item Filter lists "poe2-pricer"; pick it.
      The game takes it without an error (an error names a line: report it).
- [ ] In a map: a Divine Orb shows cyan with a beam and star; currency over
      the threshold in its category's colours; an Exalted Orb still shows;
      cheap currency (a Regal Orb at a 10 ex threshold) is hidden (Alt shows
      it). Switch to Dim: after the update and the next loading screen, it
      shows small and grey.
- [ ] Reload: after an update the window says "Reloads in the game after the
      next loading screen". Take a waypoint: about a second after the area
      shows, the chat opens, `/reloaditemfilter` is sent, the chat closes,
      and the window says "Reloaded in the game". Your clipboard is as it
      was, and if it held an item no price window opens for it. With the game in the background at that loading screen nothing
      is typed, and the next loading screen does it. Untick "Reload it in
      the game": nothing is typed.
- [ ] Set Waystones to "Tier 15 and up": lower waystones are hidden after the
      next loading screen.
- [ ] Set Unidentified rares to "Tier 5 and up": after the next loading
      screen, unidentified rares of a lower tier are hidden (Alt shows
      them), tier 5 ones show in gold, and a rare you identify and drop
      still shows. The game takes the filter without an error.
- [ ] Add a group "Worth at least 1 div": a drop worth a divine (if one
      drops) gets the purple look; add a hide group with a base you don't
      want: it is hidden.
- [ ] Currency: open "Currency orbs" and set Lesser Jeweller's Orb to Hide:
      after the next loading screen they stay hidden (Alt shows them). Set
      Essences to "Show all": a cheap essence shows in purple, without a
      beam or sound, even at Uber Strict.
- [ ] "Hide white and blue gear your character can't use" (Shadow,
      daggers): the window shows Class Shadow and Daggers lit "In your
      build"; in a map, white and blue armour pieces (and armour/evasion
      hybrids) and other weapons are hidden; evasion and energy shield
      pieces, rares and uniques still show. Equip a different weapon class
      in game and import the character: within seconds it is lit too and the filter written.
- [ ] Leave the app running past "Update every": the file's time changes.
- [ ] Valuable bases: after a write the window says "... prices from MrW's
      published scan". In the filter file, the "VALUABLE EXCEPTIONAL BASES"
      section lists bases with `Sockets >=` / `Quality >= 21` and item
      levels. A drop with extra sockets on a listed base gets the cyan look
      and beam.
- [ ] Our own scan (only when MrW's is missing or stale; to force it, run
      `poe2-pricer loot-filter --scan-bases` with the overlay closed): it
      prints "n/N priced" about once a minute, no rate-limit blocks appear in
      the log, and price checks still work meanwhile. Stopped (Ctrl+C) and
      run again, it carries on where it was.

### The menu button

- [ ] In game: one menu button shows over the game (no Market or
      Campaign buttons any more), where the old Market button was (an
      older config's `market_x`, `market_y` become `menu_x`, `menu_y`). A
      click opens the list below it without taking the keyboard from the
      game; each row opens its window and closes the list; a row whose
      window is open is lit and closes it; a click on the game (or
      anywhere else) closes the list; dragging the button moves it (and
      closes the list), and it comes back there after a restart.
      "Crafting simulator" is greyed until an item was opened in it.
      Unticking "Show the menu button" in Settings hides it. The red dot
      (favourites moved) shows on the button and on the Market row.
      Partly automated: the list's rows and what they open
      (`scripts/harness/menu_button.json`, in the panel); the button over
      the game (stand-in game test).
- [ ] Window hotkeys (Settings, "Window hotkeys"): with one set for the
      Market, pressing it in game opens and closes Market at a glance (the
      Settings' own key brings them to the front); the same keys typed in
      another program (the game not in front) reach that program. A key
      another program holds shows "could not be registered" under Save.
      Partly automated: refusing the price hotkey's keys, saving, and the
      key on its menu row (`scripts/harness/window_hotkeys.json`).

### Road to 100

- [ ] (Harness, `road`) A level-up in the log names the character, GGG's
      answers give the experience, two maps the pace; the omen ticked is
      used up by a death, which reminds on screen.
- [ ] In game, signed in: the percent is the game's own bar (hover it), and
      after a map or two back in the hideout it has moved within two
      minutes. How soon GGG's number follows the game isn't documented:
      `POE2_PRICER_LOG=debug` logs each answer and whether it moved.
- [ ] A death in a map with an omen active: the note says it was used up; one
      without says so. The bar's fall is the 2.5% or 10% the window says.
- [ ] A pinnacle boss's arena, where a death may cost nothing: the window
      counts it as a map's (not told apart yet).

### The death journal

Its list is a tab of Progress, beside the Road to 100.

- [ ] (Harness, `deaths`; Windows' text reading of a real summary at 4K,
      1440p and 1080p sizes, `recap.rs`'s tests) A death brings up one note
      with the omen's word in it; the picture's numbers get in the journal.
- [ ] In game: die in a map. The note comes up at the top of the game's
      screen and leaves the game the keyboard. Open the Death Summary, press
      F8: the note says the damage. F8 takes the game's own screenshot again
      once the note is gone.
- [ ] The same with the note's button instead of the key.
- [ ] Hover the ring under Attackers, then take the picture: whatever name
      the game shows should be in the journal as "Attackers" (what it looks
      like there wasn't known when this was written).
- [ ] Die and leave without a picture: the note goes, the death is listed.
- [ ] With the game's look on, each kind of damage in the note and in the
      journal has the symbol the game's own Death Summary draws for it.
- [ ] With HDR on, the picture is readable.

### The campaign tracker

- [ ] (Harness, `campaign_tracker`) Lines added to the game's log tick
      the rewards (Crone's cold resistance, the Hyena choice, the Crowbell
      book's points), the zone shows "(you are here)", a second player's
      level-ups (one told before they join) don't change the character, a tick by hand and its undo
      work, the Quest items tab ticks the Crowbell's book, and Hide done
      hides what's done and is kept in the config. Needs the game's files.
- [x] (2026-12-15, ignored test `the_installed_tables_read`,
      POE2_PRICER_TABLES) The 1.0 tables give 19 bonuses (the reward
      choices among them) and 13 books worth 25 weapon set points.
- [ ] On a real character: `poe2-pricer campaign` against your own
      Client.txt ticks what that character got. Not automated against
      every character: check it reads right for yours.
- [x] (2026-12-15, Ches's own log) Party members' level-ups come before
      they first join the area; the game never logs the player's own
      character name at login ("Connected to <x>.login..." only). The
      tracker keeps a name met joining or leaving out, and switches the
      character playing only after a login.
- [x] (2026-12-15, Ches's own log) In 1.0 the log no longer writes
      "<name> has received ..." for campaign bonuses (older leagues did);
      the books' "You have received N Weapon Set Passive Skill Points"
      still come.
- [x] (2026-12-15, Ches's RearFuker) In 1.0 a used bonus is a passive in
      GGG's character answer (`passives.hashes`, the PassiveSkills row's
      tree id: Candlemass' Essence 17386); `passives.quest_stats` holds
      only Broken Boss Faces. The ignored real-table test checks that
      character's hashes give the three act 1 bonuses.
- [ ] Signed in: after using a bonus item and changing zone, the bonus
      ticks within a couple of minutes (`campaign --ask` asks once).
- [ ] Signed in: after using a bonus without leaving the zone (the Clan
      Relics' stone), it ticks within 5 minutes, or on opening the
      Campaign window (at least 90 seconds after the last ask).
- [ ] Signed in: start the overlay after playing with it closed (a
      bonus used meanwhile): the bonus ticks within seconds of the start.
- [ ] Signed in: log in to the game with another character and enter a
      zone without levelling: within about 90 seconds the Campaign window
      shows that character (GGG's list says it was played last).
- [ ] Hide done stays ticked after the overlay restarts.
- [ ] Each act's quest items and where to find them read right to a
      player who knows the campaign. Needs a person.

### Folding windows

- [ ] Each window in the menu (Market, My character, Upgrades, Crafting
      simulator, Progress, Settings): the arrow beside the close button folds it to its title
      bar, with no strip under it on a monitor of another scale; the bar
      drags; the arrow or a double click opens it out to the size it had.
      Closed while folded (its x, the menu, its hotkey), it opens whole.
- [ ] The Market folded: its gear still opens the Settings. Settings folded:
      the gear, or the menu's Settings, opens them out.
- [ ] The build optimizer folded while it searches: the bar counts the time,
      then says "ready"; "Show on the tree" opens a folded passive tree out.
- [ ] A window left on a monitor of another scale than the main one opens at
      the size it was left at, several times over (it shrank each time).
- [ ] A window closed from the menu opens again where it was, not at a place
      of Windows' choosing.

### Windows with tabs (My character, Upgrades, Progress, Settings)

- [ ] (Harness, `window_tabs`) Upgrades opens from the menu on the
      Optimizer tab; a click changes tab; it opens again on the tab it was
      left on.
- [ ] The arrow on the current tab opens it in a window of its own beside
      Upgrades, which shows the other tab. Closing it, "Put back in
      Upgrades", or a click on its muted tab puts it back.
- [ ] Each tab's own hotkey (Settings) opens Upgrades on that tab, moves an
      open window to the tab, opens a folded one out, and closes the window
      when that tab is showing.
- [ ] A quick search started, then the other tab: the Optimizer tab says
      "working", then "ready", as does the menu's row with the window closed.
- [ ] My character: the stats stay beside every tab; the arrow puts them
      away and brings them back (still so after a restart), their edge drags,
      and the other arrow opens them in a window of their own. Their hotkey
      opens My character with them, and closes it when they are showing.
- [ ] A Check-up finding's button moves My character to the tab it is fixed
      on; "Show on the tree" in Upgrades opens My character on the tree.
- [ ] Settings changed but not saved, then the Loot filter tab and back: the
      changes are still there. The Settings' hotkey or menu row never closes
      them; their x drops what wasn't saved.
- [ ] The windows open again where they were left. A box typed in takes the
      keyboard; a click elsewhere in the window, changing tab or closing the
      window gives it back to the game.

- [ ] (Harness, `real_windows`; its art needs the game's files and Path of
      Building) The windows wear the game's art: its title bar with the name
      in the middle, its tabs with a picture each and the open one light, a
      frame with corners round the tab, the symbols beside the defences.
- [ ] My character's Items: the worn items lie as in the game's inventory;
      hovering one shows PoB's tooltip, a click lights its row in the list.
      A window too narrow for both shows the list alone.
- [ ] A window folded to its bar: the name isn't cut off or under the
      buttons.

### Next passives

- [ ] (Harness, `passives`) Beside the passive tree, the list shows the
      fixture build's reachable passives, small ones once ticked; Plan
      makes the plan. Needs PoB.
- [ ] (Harness, `passives_closed`) Closed while they are worked out, the
      passives are finished all the same, and are there when it opens.
      Needs PoB.
- [ ] Passive tree window, ranked by a skill rotation: the arrow beside the
      close button folds it to its title bar, which counts the seconds and
      then says "ready"; the bar drags, has no resize edges, and the arrow
      (or a double click) opens it out to the size it had, also from the
      bottom of the screen. Closed instead, the menu's row says "working",
      then "ready".
- [ ] Passive tree window on your own build, wide enough: the list sits
      to the right of the tree; clicking a row's name centres the tree on
      that passive; Plan lights it and the way to it, and the list is
      worked out again.
- [ ] `poe2-pricer passives` on your own build: the top passives read
      like PoB's own tree tooltips ("Allocating this node and all nodes
      leading to it") for the same build and skill, and the time printed
      is bearable.
- [ ] In game, with the overlay running: P opens the game's tree and no
      window of the app.

### Character window (PoB's sidebar)

- [ ] With the game open and Next passives ranking by a skill rotation
      (the passive tree window says it is working), open the Character
      window: its numbers come within a few seconds. A second
      `poe2-pricer.exe pob-calc` runs in Task Manager meanwhile, and ends
      about a minute after the ranking does.
- [ ] (Harness, `sheet`) On the fixture build the window shows Level 90
      Ranger, Total Life 1,248 (PoB 0.27) and PoB's requirement warnings; a level-1
      plan shows at once, and Drop plan in the window takes it back;
      hovering Total Life shows PoB's breakdown (1096 from levels, then each source).
      Needs PoB.
- [ ] (Harness, `sheet`) With Fire damage and ignite planned, Elemental DPS
      shows under the hit and ignite lines, says "hits ... + ignite ..."
      with ignite's symbol, and its hover splits the hits by element.
- [ ] Hover a few stats on your own character (DPS, a resistance, life,
      evasion): each breakdown matches what hovering the same stat in
      PoB's sidebar shows.
- [ ] In game, on your own character: the window's stats and colours match
      PoB's sidebar for the same build and skill (open the build in PoB),
      and switching characters switches the window to theirs.

- [ ] (Harness, `sheet_minion`) On the fixture build with Raise Zombie
      planned and picked: the window names the minion and its skill and
      shows PoB's Minion lines; dropping the plan takes them away. Needs PoB.
- [ ] On a summoner character: the minion and minion-skill lists match
      PoB's sidebar, and picking another minion skill changes the
      window's minion DPS as PoB does.

### My shop (a Market tab)

- [ ] (Harness, `shop`) With nobody signed in it asks whose shop; then the
      made-up shop's three items come up judged, an item that left is asked
      about, and a reading that failed takes nothing for gone.
- [ ] Signed in to GGG, nothing typed: your own shop comes up, with every
      item you have for sale and nobody else's.
- [ ] Each item's picture, price and tab are right; "Compare" opens a
      search with things like it.
- [ ] Sell or take out an item, wait a few minutes, "Read again": the
      tab asks whether it sold.
- [ ] Price checks made while it works through the shop still answer.

### Stash search (a Market tab)

- [ ] (Harness, `stash_search`) From the waystone check's button, the
      search for 40% item rarity is copied, a mod added to the ones avoided
      is in the search and the config, and the gear page's any and all.
- [ ] In game, paste the waystone search over a tab of waystones: exactly
      the ones with that much item rarity and no mod you avoid light up.
- [ ] The same at a vendor with movement speed 10% or more.

### Check-up window

- [ ] (Harness, `checkup`) On the fixture build: Strength short comes
      first, Hide and Show again move a finding, a plan with enough
      Strength takes it off, and its button opens the passive tree. Needs
      PoB.
- [ ] On your own character, just imported: nothing in the list is wrong
      or made up (each can be seen in game), and "Fine" names nothing that
      isn't.
- [ ] A gem it says could be higher takes that level in game with the
      attributes you have now, and with no Spirit left no buff's empty
      support socket is listed.
- [ ] Swap a ring for one without an attribute you need, import: the
      attribute comes first, with the gems it switches off.
- [ ] The campaign rewards it lists are the ones Progress's Campaign tab shows
      as missed for that character.

### Calcs window (PoB's Calcs tab)

- [ ] (Harness, `calcs`) On the fixture build: Skill Hit Damage in
      Offence, Life's Total Base 1,248; hovering it shows its sources
      (Strength...); a plan's level shows at once. Needs PoB.
- [ ] On your own character: the boxes and numbers match PoB's Calcs tab
      for the same skill, and hovering a few numbers matches PoB's hover.

### Skill rotation window

- [ ] (Harness, `rotation`) On the fixture build: steps added from the
      build's skills, the rotation worked out (a cycle, rows per step),
      "+" uses a step twice in a row, a condition left for the next step,
      the enemies standing in a tight clump (6 enemies, the grid picture,
      Spacing, each step's reach), Remove drops a step; Settings unfolds
      a step's card and picks it for the grid, The fight and Breakdown
      unfold. Needs PoB.
- [ ] (Harness, `rotation_named`) Several rotations for one build: New
      makes an empty "Rotation 2", Rename shows its name box and it's
      renamed, the first is picked back with its steps, Delete drops the
      other.
- [ ] (Harness, `rotation_share`) Copy rotation and Paste rotation: one
      pasted back beside the first, one whose skill the build lacks, and
      codes that are cut, missing or newer.
- [ ] (Harness, `rotation_distance`) A step's own "Distance to enemy": set
      in its Settings, it's named on the folded card, changes that step's
      numbers and no other's, goes with a copied code, and "As in
      Configuration" puts it back.
- [ ] Copy rotation with the real clipboard (the harness has its own):
      the code pastes into Discord, and copied back from the sent message
      it pastes into the app; no price window opens with the game in front.
- [ ] Layout (2026-12-21): the result is at the top and in sight with the
      window at its usual size; each step is an indented card, its
      settings folded with a line saying what's set; clicking a card (or
      anything on it) edges it in gold and the grid shows that step's
      area (or, with none, the enemies it reaches) and numbers; the grid
      shows even for Boss alone. Rename takes
      typing at once, from the real keyboard, not only the harness.
- [ ] Switch characters in game: the window shows the new character's own
      rotations, and switching back shows the first one's again.
- [ ] On your own character (Shroud, Viper Strike, Pestilent Volley,
      Viper's Bite): Viper Strike after Shroud is ticked Ambushing, Viper's
      Bite turns poison Necrotic; a step's hit per use matches PoB's
      Average Damage for that skill with the same settings.
- [ ] Not yet checked against the game: the cycle's length (attack times,
      Shroud's cooldown), Necrotic stacks and re-inflicted poisons, and
      how many enemies Pestilent Volley's gas spreads poison to (and for
      how long).
- [ ] Not yet checked against the game (skill rotation audit,
      2026-12-18): with the Assassin's "Cannot inflict non-Necrotic Poison
      on targets already inflicted with non-Necrotic Poison", each poison
      (and each re-inflicted Necrotic one) deals one poison's average
      damage, not the strongest of many (Viper Strike's poison DPS on the
      Character window fell by about half). A dummy's damage over a minute
      of Viper Strike alone should be near the rotation's "used alone".
- [ ] The Duelist's Cyclone (2026-12-24): a rotation of Engage (leaves
      "enemy Parried"), Gladiator's Prowess and Cyclone has rows for
      Cyclone's blood waves and sand disks and for the explosions. Not
      checked against the game: how often one sand disk hits an enemy
      beside you (3 is a guess), that both stances last through a weapon
      swap, and that one Engage with Greentusk Parries and gives Frenzy
      Charges by itself.
- [ ] Viper's Bite's serpent (2026-12-19): on your own character, a
      rotation with Viper Strike then Viper's Bite has a row "Viper's Bite
      (its serpent, ...: 2 hits)"; with a pack, "Viper's Bite's serpent
      reaches" shows and changes the pack DPS. Not yet checked against
      the game: that the serpent hits twice, that its poisons are
      Necrotic, how often it comes (10% of the enemy's Ailment Threshold
      by PoB's table), and how many of a pack it reaches. The Virulent
      Burst row has 4 uses after an Ambush with Viper Strike at gem level
      10 to 19 (the 4 shown over the skill in game). In a Shroud cycle
      (Shroud, ambushing Viper Strike, then Viper Strike / Viper's Bite
      pairs) every Bite lures the serpent (Ches, from play): check that
      the serpent row has 2 uses per Bite. Confirmed in game 2026-12-21:
      every Bite after a Viper Strike lures it (after an Ambush too); a
      Bite after a Bite lures it while the enemy is still heavily
      Poisoned; its poison is Necrotic on every enemy in its 1.8 m bite.
- [ ] The serpent's growing bite (2026-12-21): "5% more area for each
      enemy it has killed in this area, up to 50%". In the Skill rotation
      window with a layout and "Enemies die", a note says how many the
      serpent killed and how much more area it reached. Not checked in
      game: whether a kill by its poison (not only its two hits) counts.
- [ ] A rotation against a boss (2026-12-22): in the Skill rotation window,
      "The fight" > "Fighting:" set to "Boss (unique)" or "Rare monster"
      raises the DPS of a build with Honed Blade over "Normal monster", the
      fold's summary says "against: boss (unique)", and Next passives ranked
      by that rotation offers passives against Rare and Unique enemies.
      Not checked against the game: a rare has a normal monster's armour
      and resistances here (Path of Building has none of its own for it).
- [ ] How long bosses last (2026-12-25): with the rotation goal in the
      build optimizer, "My bosses die in about" ticked and its number
      dragged or typed (the keys must not reach the game) shows the same
      number in the Skill rotation window's "The fight", for that rotation
      only. A longer poison duration then gains less than with it off.
- [ ] The map tracker (2026-12-26): Progress's Maps lists the
      log's older maps at once, with believable times. In game, a waystone
      price checked in the hideout shows as "Next map", and as the map's own
      once inside; one checked in a map doesn't. After a few maps signed in
      to GGG, the XP an hour is close to the Road to 100's (how soon GGG's
      number follows a map isn't known: late ones land on the next map).
- [ ] The boss timer (2026-12-26): in game, a click on the hourglass and
      the key both start and stop it, the game keeps the keyboard, the time
      is easy to read over a fight, a drag moves it and it stays there, and
      it's gone with the game out of front. A pinnacle boss's kill says
      "Pinnacle". Dying or leaving while it runs says "not counted".
- [ ] The boss timer by itself (2026-12-26): with "Boss timer runs
      by itself (new)" on, a map boss's fight starts at the first hit (not
      while it talks) and stops at the kill, and is listed once "Map
      Completed" shows. Compare three with a recording: each within half a
      second. Another unique killed in the map isn't listed. The game runs
      as smoothly as with it off, and the log has no "a look at the boss's
      bar is slow". With HDR on, too.
- [ ] Opening Blows (2026-12-22): in the Skill rotation window with
      "Enemies die", a clicked step's "Worked out with" says "Opening
      Blow" or "Opening Blow on N% of enemies hit", and Next passives ranked by
      that rotation gives First Approach a gain. Not checked against the
      game: the life an enemy must have left (65% normal, 80% magic, 90%
      rare, 95% unique, from poe2k.com's and wikily.gg's glossaries).
- [ ] Poisons inflicted recently (2026-12-23): Next passives ranked by a
      rotation that poisons a boss gives Escalating Toxins a large gain
      (it was about nothing), and the tree's tooltip for it agrees. Not
      checked against the game: that Necrotic Poisons count, that a pack's
      count enemy by enemy, and that Lethal Venom's re-inflicted ones,
      turned ones (Viper's Bite) and spread ones (gas clouds, Herald of
      Plague) don't.
- [ ] Poisons on the enemy and Combo (2026-12-24): `poe2-pricer gems`
      for Viper's Bite, `--by RotationDPS`, gives Arakaali's
      Lust a large gain on a rotation that keeps several Poisons on the
      enemy, and Culmination II a gain with Viper Strikes between the
      Bites (both were nothing). Not checked against the game: that
      Poisons past the limit count for Arakaali's Lust, that a melee
      attack builds one Combo however many enemies it hits, and that
      triggered attacks (Virulent Burst, the serpent) build none. Not
      counted: skills that need a set Combo to be used (Tempest Bell,
      Combo Finisher), and lines for more Combo or keeping it across
      weapon sets.
- [ ] Rage from warcries (2026-12-25): with Raging Cry on a warcry in the
      rotation, the steps after it show "N Rage on average" and deal about
      1% more for each, and the Calcs window's Rage Loss Delay and Inherent
      Rage Loss read 4 s and 5 a second, as the game's character sheet
      does. Not checked against the game: whether Echoing Cry's echoes
      grant Rage too (not counted). Not counted either: Rage from anything
      but a warcry, and being hit holding it up. The optimizer and the gem
      suggestions show no gain for adding a first Raging Cry.
- [ ] Tough enemy and one target alone (2026-12-21): in the Skill rotation
      window with Boss + adds and "Enemies die", "The boss is tougher"
      with x5 draws the boss large and yellow, says "The boss dies N s
      after its pack stands", and the pack dies less often; "On one target
      alone: ... DPS" shows under the pack's numbers on any pack layout,
      with "Enemies die" also how often that one enemy dies alone. Not
      checked against the game: the life a rare or a boss really has over
      a normal monster (the x is your pick), and that damage "against Rare
      or Unique enemies" doesn't count on the tough one (Path of Building
      works every hit out against a map monster).
- [ ] Enemies die, Bursting Plague (2026-12-20): in the Skill rotation
      window, "Enemies die" with a pack of 5 shows "A pack of 5 dies every
      N s" and a life box (Path of Building's normal monster at its enemy
      level until you type one). With Bursting Plague on Viper Strike, a
      "Plague Burst (when an enemy dies ...)" row appears and the pack dies
      sooner; with "Enemies die" off, a note says to tick it. Not yet
      checked against the game: that Plague builds from a supported
      skill's poison while it is on the enemy (its damage per second,
      after Viper's Bite turns it Necrotic too), up to 20% of the enemy's
      life; that the burst reaches the whole pack around it; and how much
      it deals against a normal monster (its hit at 20% of the enemy's
      life is worked out by PoB, armour included).
- [ ] Enemies die, averaged over their life (2026-12-22): with "Enemies
      die" on, the line beside "A pack of 5 dies every N s" gives the life
      as an average and a range ("33.0k life on average (16.5k to 49.4k)"),
      and hovering it says why. In Next passives by such a rotation, no
      passive gains far more than its own damage (First Approach by
      "Mapping" read +45% before).
- [ ] Pack layout (2026-12-20): in the Skill rotation window, "Where the
      enemies stand" offers Boss alone, Tight clump, Loose pack, Line and
      Boss + adds; the picture shows 1 m squares, you in blue, the enemies,
      the main target ringed and the area of the step whose card was
      clicked; Spacing stretches the pack and fewer enemies are reached; a
      rotation saved before the grid shows "N enemies on one spot" with
      the same numbers as before. On your own character, check that each
      step's radius (hover the pack DPS) matches Path of Building's "Area
      of Effect radius" for that skill, and that more area reaches more of
      a loose pack. Not yet checked against the game: whether Pestilent
      Volley's cloud spreads poison to enemies it reaches as it grows;
      Herald of Plague's spread range (Path of Building's 1.5 m, whether
      area modifiers grow it) and which poisons it copies (taken as every
      poison on the dying enemy); Whispers of the Damned's share of each
      linked enemy's poison damage (25%, 10% less per linked enemy, at
      most 50% less) and its empowerment, which isn't modelled.
- [ ] Trap swap (2026-12-19): with a trap in weapon set 2 and a Poison Trap
      socketed for set 2 (`pob-edit` `{"kind":"group","group":N,
      "weapon_sets":[2]}`), a rotation Shroud, Poison Trap (or Shrapnel
      Trap), Viper Strike+ambush, ... shows the trap row under "in
      Stealth", a note on weapon swapping, and the trap's damage. Not yet
      checked against the game: the weapon swap time, that stored trap
      uses come back one at a time, that traps go off when Stealth ends,
      Poison Trap's gas poison (one per enemy, held for the 8 s cloud),
      and Shrapnel Trap's Impales Extracted by the Viper Strikes and Bites.
- [ ] Traps set before a boss wakes (2026-12-26; the window is covered by
      `rotation_opener`). Not yet checked against the game: that a trap
      thrown from weapon set 2 keeps that set's bonuses after you swap back
      (compare one trap's damage thrown with and without trap passives in
      set 2; an eighth trap staying down proves nothing, as the limit is
      only looked at when a trap is thrown), that of two Poison Trap clouds
      the stronger counts, and that a Rearmed trap goes off again soon
      enough to count in a short fight.
- [ ] Impale (2026-12-19): not yet checked against the game: how many
      of Ethereal Knives' fan hit one enemy, that each attack hit
      Extracts one Impale, Spectral Impales' 60% explosion and the 20%
      poison eruption on the pack, and how long an Impale lasts (taken
      as until Extracted).
- [ ] Necrosectomy (2026-12-26): not yet checked against the game: whether
      its Impale Magnitude counts the Necrotic Poisons on the enemy when
      the Impale is inflicted (as taken) or when it is Extracted.
- [ ] Withered building up (2026-12-26): not yet checked against the game:
      that Withering Presence doesn't Wither a boss while it is immune, that
      its first stack comes after half its time on average, and that at 10
      stacks a new one replaces the one soonest to run out.
- [ ] Belmund's Bane (2026-12-26): not yet checked against the game: that a
      Strike with it never Extracts (its hits "can inflict Impale"), and
      that Batwing Brume's storm, which cannot Impale, Extracts one Impale
      a hit. Impale strength (Torturer's Thrill) is taken as fixed when the
      Impale is inflicted.
- [ ] Perfect Crime (2026-12-26): not yet checked against the game: one
      Shade at a time (the nearest) takes its 20% of each hit until its
      Life is gone.
- [ ] PoB gap patches (2026-12-19), checked against a clone of PoB 0.26
      by ignored tests only. Check in game: Viper Strike's poison count with
      two daggers (2 stacks); Find Weakness's crit with "Is the enemy
      Critically Weak" ticked; Elusive Shade's deflect while in Stealth;
      the Killstreak milestones' numbers (15% more Evasion/ES at 25, 8%
      Skill Speed at 250, taken from community pages); Jagged Edge's
      shards (one per Impale extracted, damage per shard); Ghost Dance's
      ES regeneration (2% of Evasion a second after losing a shroud).
- [ ] With Soul Collector: the Character window's "in town, before a
      Killstreak" lines match the game's Energy Shield and Evasion in the
      hideout, and the numbers above them match in a map from a Killstreak
      of 25.
- [ ] Wearing Cospri's Will (or another unique that grants a Spirit skill):
      after "Re-import character", the skill is in the Skills window once,
      with its supports, and Unreserved Spirit is what the game shows.
- [ ] Dagger implicits (2026-12-19), checked against a clone of PoB 0.26
      by an ignored test only: with "Damage of Ambushing Hits with this
      weapon is Lucky" (Engraved Knife, Ornate Knife), an ambush Viper
      Strike's poison is stronger, not only its hit (the debuff's damage
      after an ambush vs a Mail Breaker of similar damage); "Ambushing Hits
      with this weapon inflict Bleeding" (Obsidian Dagger, Midnight Dirk)
      Bleeds on every ambush, and whether the Assassin's poison lines let
      it. Armour Break on ambush (Mail Breaker) is still not read.
- [ ] Unique patches (2026-12-20), checked against a clone of PoB 0.26
      by ignored tests only. Check in game: Corrupted Blood from an
      Ambushing Bloodletting Dagger / Viper's Pledge hit (counted as X% more
      of that hit, paid out at once; in game later hits pay it out, up to
      half the enemy's Life); Fidelio's Lucky Deflect after Stealth breaks;
      that Sorrowshroud keeps you at your Shade Limit; that gaining
      Killstreak counts as an "On-Kill Effect" for Killjoy, and Grip of
      Kulemak's double Power for Killstreak.
- [ ] Patch 1.0.1 (2026-12-24), checked against clones of PoB 0.27 and
      0.28 by ignored tests only. Check in game: that Herald of Plague's
      "Spread to 5 enemies" goes to the nearest ones, and what it does with
      fewer than 5 near (taken as one copy each); that only one of
      Multitrap's traps goes off under a boss (they land apart); Soul
      Collector's 30% increased Damage from a Killstreak of 150.
- [ ] On your own character with a rotation kept: the Skills window's
      support list offers "Skill rotation DPS" under "Rank by" for a skill
      the rotation uses, and its order matches `poe2-pricer gems --by
      RotationDPS`.

### `compare` (command line, for agents)

- [x] (Linux, a clone of PoB's source, 2026-12-19) Ignored test
      `variants_on_a_copy_of_pobs_source_leave_nothing_behind`: a variant's
      edits show, the next starts from the base, nothing is written (build,
      plan, backup). By hand: a plan on the build is included (and left as
      it was), `--saved` leaves it out, `--variants -` reads stdin.
- [ ] On Ches's PC, his build: a variant's rotation DPS matches what
      `pob-edit` on a copy, then `rotation` on that copy, gave before.

### `trade-search` (command line, for agents)

- [ ] `poe2-pricer trade-search --name <a unique> --corrupted --sockets 3`
  against the real site lists corrupted 3-socket copies, cheapest first,
  and its link opens the same search on the trade site.
- [ ] A misspelt `--name` is refused with close names offered.
- [ ] `--stat "maximum Life=80"` finds the stat by its words; words in
  several stats are refused with their ids listed.

### Configuration window (PoB's Configuration tab)

- [ ] (Harness, `pob_config`) On the fixture build with a plan open:
      "Find" with "blind" shows "Is the enemy Blinded?"; ticking it joins
      the plan, shows "Effect of Blind"; "+100 to maximum Life" in Custom
      Modifiers joins the plan too and PoB reads it; dropping the plan
      takes both back off.
      Needs PoB.
- [ ] On your own character: the sections and options match PoB's
      Configuration tab for the same skill; ticking "Is the enemy
      Poisoned?" (or Blinded) changes the DPS on the Character window as
      it does in PoB, and the tick is still there after a restart and
      after switching characters and back (each keeps their own).
- [ ] In game: typing in the Configuration window's Find or Custom
      Modifiers box types there (the window takes the keyboard), and a
      click on a tick after gives the keyboard back to the game.
- [ ] (Harness, `pob_patches`) On the fixture build with a plan open: a
      Custom Modifiers line "50% increased Damage with Ambushing Skills"
      is read and listed under the ambush patch; "Is the hit Ambushing?"
      can be ticked; turning the patch off is kept in `pob_patches_off`
      and leaves the line unread; on again, read again. Needs PoB.
- [ ] On your own character (an ambush Shadow): ticking "Is the hit
      Ambushing?" raises the DPS by the build's ambush lines and the
      Darkness expended (2% more each, 30 plus Maximum Darkness), and the
      patches list shows the tree's and gear's "with Ambushing Skills"
      and "Maximum Darkness" lines. An open plan survives turning a patch
      off and on.
- [ ] Darkness, against the game (2026-12-20): with no Conceal, Dark
      Fortune or Grim Bargain, does the Darkness bar stay empty (the
      rotation then gives ambushes no Darkness damage)? With Conceal on
      Shroud, does each Shroud give 10? With Dark Torture on Viper Strike
      and 30 Darkness, does a strike out of Stealth Empower the next melee
      attacks (count as Ambushing), and does it expend the 30 (the bar
      empties) for its damage? The rotation assumes all three.
- [ ] Necrotic Poison, against the game: with Viper Strike's poisons and
      "Are your Poisons Necrotic (Viper's Bite)?" ticked, the Poison DPS
      has no stack limit (the Calcs window's poison stacks are all
      counted); compare one number with the game (the poison total on a
      target after a few Viper Strikes then a Viper's Bite).

- [ ] Glory, against the game: a Glory skill (a Banner, Hammer of the
      Gods, or Meginord's Pride on a melee attack) is ready as often in
      the game as the rotation has it, against a boss (Power 20) and a
      normal monster (1). Zerphi's Infamy on a Mana-cost skill can't be
      used. The Power values (1, 2, 5, 20) and the half-second rule come
      from poe2db, not GGG.

- [ ] Withered, against the game: with Withering Presence on, the
      enemy's Withered stacks in the game (the debuff count) match the
      patch's (about its duration over its frequency: 6 s / 1.62 s at gem
      level 10, so 3 to 4), and poison ticks harder by 5% a stack.

### Skills window (PoB's Skills tab)

- [ ] (Harness, `gem_icons`) On the fixture build: Fragmentation Rounds'
      picture is asked for, extracted from the game's files and shown.
      Needs PoB and the game.
- [ ] On your own character: every gem in Skills, the support list and
      the optimizer's results has the picture the game shows for it
      (Viper Strike, Viper's Bite and the newer supports too).

- [ ] (Harness, `skills_rows`) On the fixture build: the main group's
      row is open at first, a click on it closes it and another opens it,
      Collapse all and Expand all work. With the game's files the rows
      are the game's skill menu art (`row_art`).
- [ ] (Harness, `skills_weapon_sets`) On the fixture build: "Set 1"
      unticked leaves the main skill on set 2, whose box is then greyed
      out, and its row says "Set 2"; ticked again, both. The crossbow's own
      attack says why its boxes are greyed out. Needs PoB.
- [ ] On your own character: untick a skill's set in the Skills window,
      Save plan, import the character: it's still off that set, also after
      a support gem of it was changed in the game.
- [ ] On your own character: each row's supports sit in the sockets
      beside its skill gem, in the game's order and colours; the titles
      fit their name boxes.

- [ ] (Harness, `skills`) On the fixture build: Fragmentation Rounds'
      group is the main one; "brutality i" found and clicked adds Brutality
      I as a plan, its tick turns it off, and Drop plan takes it out.
      Needs PoB.
- [ ] On your own character: the groups and gems match PoB's Skills tab;
      adding a support changes the Character window's DPS as PoB does;
      typing a gem's name works in game (the window takes the keyboard
      while typing); Save plan writes it into the build (PoB shows it).

### Items window (PoB's Items tab)

- [ ] (Harness, `items`) On the fixture build: the slots' items; hovering
      Doom Loop shows PoB's tooltip ("Removing this item from Ring 1...");
      Take off on the gloves joins a plan, Drop plan puts them back.
      Needs PoB.
- [ ] On your own character: the slots match PoB's Items tab; an item
      copied in game and pasted (Ctrl+V works while the box is typed in)
      goes on in the slot picked, and the Character window shows the
      change; hovering a "Wear..." item shows what it would change.
- [ ] (Harness, `items_finder`) On the fixture build: the finder finds
      Andvarius, hovering it gives PoB's tooltip ("Equipping this item in
      Ring..."), Wear plans it in Ring 1, dropping the plan takes it back;
      Bases switches lists. Needs PoB.
- [ ] On your own character: a unique found and worn changes the
      Character window's numbers as PoB's tooltip said; a base added shows
      in PoB's Items tab as a Normal item once the plan is saved.
- [ ] (Harness, `items_edit`) On the fixture build: Edit on the gloves
      fills the editor with PoB's text; the edited text's tooltip shows on
      Save's hover; Save keeps them worn as "Harness Grip"; Remove from
      build takes them off; Drop plan puts them back. Needs PoB.
- [ ] (Harness, `items_mods`) On the fixture build: a typed line's roll
      shows at 25%; the Add modifier list offers Prefix and Suffix; Add
      puts a prefix into the text; Save plans it; Drop plan takes it back.
      Needs PoB.
- [ ] (Harness, `items_sockets`) On the fixture build: PoB gives the
      gloves' socket limit; + adds an empty socket, - takes it away; Save
      plans it, Drop plan takes it back. Needs PoB.
- [ ] (Harness, `items_anoint`) On the fixture build: gloves can't be
      anointed; retyped as a Crimson Amulet they can, with the game's
      recipes; Flamekeeper picked writes "Allocates Flamekeeper", Remove anoint
      takes it off; Save plans it, Drop plan takes it back. Needs PoB and
      the game.
- [ ] On your own character, an amulet with no anoint: the optimizer with
      only Anoints ticked and a budget on the Amulet finds an anoint within
      it, with its price; with a budget of next to nothing it says what the
      cheapest costs. (Harness, `optimizer_anoints`: with no amulet worn it
      says that, not "Nothing it tried gains".)
- [ ] On your own character: the optimizer with only Jewels ticked
      tries unique jewels in your sockets; with Jewels and Passives ticked
      and points to spend, a radius jewel (yours or a unique) can go in a
      socket the tree doesn't have yet ("Allocate Jewel Socket N (+k on the
      way), for the jewel below", then the jewel), and Put in plan gives
      the DPS it said; with only Socketables ticked it
      changes runes or soul cores in your gear, and Put in plan gives the
      DPS it said. A radius jewel's reached passives are ringed on the
      tree in the jewel's colour. With only Flasks and charms ticked, a
      unique charm it picks is ticked active in the plan.
- [ ] On your own character: the optimizer with only Jewels ticked, when it
      picks a unique whose copies differ (Pale Sovereign's Demand,
      Megalomaniac): the row names its mods, shows a price and a seller,
      and "Open on trade site" shows a listing with those mods. With a
      Jewels budget under that price it is left out, and a note says what
      it costs. (PoB-source test
      `the_optimizer_says_and_prices_the_copy_of_a_unique_it_means`; not
      yet tried on the live trade site.)
- [ ] On your own character: the optimizer with Jewels (and Passives)
      ticked, when it picks a Heart of the Well: the row names only mods
      that help you, never "increased Critical Hit Chance" (no Heart can
      roll it), and "Open on trade site" shows a Heart with them at the
      price said. (PoB-source test
      `the_optimizer_tries_only_copies_of_a_unique_that_can_exist`; not
      yet tried on the live trade site.)
- [ ] On your own character: your amulet's anoint shows in the editor; a
      notable's three emotions match the game's anointing window; the
      optimizer with only Anoints ticked names an anoint and Put in plan
      gives the DPS it said.
- [ ] On your own character: a worn item's runes show in its sockets; a
      rune picked changes Save's tooltip as PoB's Items tab does; a
      unique's variant picked changes its lines.
- [ ] On your own character, a unique with two variant picks (a belt with
      "Has Alt Variant", or Atziri's Splendour's two groups): each list
      shows the pick PoB shows, and changing one changes Save's tooltip.
- [ ] (Harness, `skills_remove_group`, `skills_same_skill`) Removing a
      group leaves no other group open or holding its label; a group whose
      skill an earlier group has says the numbers are that group's, with no
      "Use" button. Needs PoB.
- [ ] On your own character: a roll slider moved changes the number in
      Save's tooltip; an essence or desecrated mod added shows in the
      tooltip as PoB shows it.
- [ ] On your own character: an item edited (a mod's roll changed) and
      saved changes the Character window as PoB's tooltip said; typing in
      the editor doesn't reach the game.

### Passive tree window (PoB's tree)

- [ ] Signed in, after spending a point in game (and changing zone):
      "Re-import character" shows it on the tree, with "Imported ..."
      under the button. With a planned passive the button reads "Drop plan
      and re-import" and does both.
- [ ] (Harness, `pob_tree`) On the fixture build: the tree is laid out
      with nothing allocated; Fast Acting Toxins found and shown, hovered
      for PoB's tooltip (16 points to node); a click plans 16 passives,
      "Send to in-game planner" writes them (to the stand-in folder), Drop
      plan takes them back; Power DPS colours passives; a planned
      socket with a jewel equipped shows in Jewels, and Empty takes it
      out. Needs PoB.
- [ ] In game, on your own character: plan a passive in the tree window
      and press "Send to in-game planner" there; the game's passive tree,
      under Build Planner (top left), highlights it.
- [ ] On a character with jewels: each socketed jewel shows on its
      socket with its radius ring where PoB draws one; hovering the socket
      gives the jewel's tooltip; moving a jewel to another socket changes
      the numbers as PoB's Items tab does.
- [ ] The tree's art: each passive shows its icon and frame as in PoB;
      allocated ones have the lit frame, the way to a hovered one the
      highlighted frame; zooming out far turns them into circles.
- [ ] With PoB 0.27 (its tree art is packed texture arrays, no longer
      WebP sheets): the same, the icons the right ones (lightning on
      Shock Chance), quest rewards (Uhtred's Boon...) in their round
      bonus frames; Next passives never lists a quest reward.
- [ ] On your own character: Power Rotation DPS lights the small
      passives that add damage, and not a notable whose tooltip says
      "No changes from allocating this node" (A Debt to Darkness on a
      build its Darkness does nothing for); Next passives leaves it out.
- [ ] On your own character, Next passives ranked by a skill rotation: a
      passive's tooltip gives that rotation's DPS, the same change as its
      row in the list, and no single skill's DPS; "Numbers for" names the
      rotation, and picking a skill there goes back to that skill's. A
      rotation changed in its window is taken in once the pointer is back
      over the tree.
- [ ] On your own character: the allocated passives match PoB's tree;
      dragging and the mouse wheel move and zoom smoothly; a planned
      passive changes the Character window's numbers as PoB does;
      attribute passives get what "Attributes give" says, and a
      right-click switches an allocated one; typing in Find works in
      game.

### Build window (notes, build code, share)

- [ ] (Harness, `build_window`) On the fixture build: its notes; Build
      code makes PoB's code; Share on the pobb.in stand-in gives its link;
      notes saved during a plan go with the plan. Needs PoB.
- [ ] On your own character: the code pasted into Path of Building's
      Import (Import from code) gives the same build; Share on pobb.in and
      on poe.ninja each give a link that opens the build there; notes
      saved show in PoB's Notes tab.
- [ ] (Harness, `optimizer_planner`) "Send to in-game planner" in the
      optimizer puts its changes in the plan and writes "<build>
      (optimizer).build"; the Build window's writes "<build>.build" (both
      to the stand-in folder); "Clear from in-game planner" removes both,
      and the optimizer's "Remove" then finds nothing. Needs PoB.
- [ ] In game, on your own character: "Send to in-game planner" in the
      Build window, then the passive tree's "Build Planner" (top left)
      lists the build without restarting the game; picked, it highlights
      the build's passives (ascendancy too), and attribute passives say
      which attribute. Its skills list your gems with their supports, and
      each gear slot shows its unique (or the rare's base and mods).
- [ ] In game: after an optimizer search, "Send to in-game planner" there;
      "<build> (optimizer)" in the Build Planner highlights the passives
      "Show on tree" rings in green. Sending again updates it in place
      (no second entry). Weapon-set passives (if the build has any) show
      under their set.
- [ ] In game: "Remove from in-game planner" (optimizer) and "Clear from
      in-game planner" (Build window) take the builds off the game's list
      (with the game running); a poe.ninja build there stays. Note what the
      game does if the removed build was the one picked.

### Build history (My character's History tab)

- [ ] (Harness, `build_history`) Three imports of the fixture build: each
      has its numbers and what changed; two dates clicked show the changes
      and the stats they moved. Needs PoB.
- [ ] On your own character: an import after a level or a new item adds a
      line (one with nothing new doesn't); the time is your clock's; the
      damage of the newest is what the Skill rotation window says.
- [ ] In game: with the tab open while numbers are being worked out, the
      game stays smooth; closing the tab stops it.

### Build optimizer

- [ ] (Harness, `optimizer`) On the fixture build: goals and PoB's count
      of unspent points; Start shows a best so far while it runs, Stop
      keeps it, "Put in plan" makes the plan. Needs PoB.
- [ ] (Harness, `optimizer_skip`) "Skip support gems" while gems are
      searched goes on to the passives without stopping; gems show struck
      out, and the ending names them as skipped. Needs PoB.
- [ ] On your own character: Start with passives ticked, and while
      its card says it's on Passives, "Skip passives": the search moves on (or
      finishes) within a second or so, keeping the passives found so far.
- [ ] (Harness, `optimizer_focus`, `optimizer_focus_long`) "Work on"
      keeps a quick and a long search to one kind of change, says what it
      gained, and "Auto" goes back to every step. Needs PoB.
- [ ] On your own character, a long search with everything ticked: "Work
      on: Passives" for a while, then Gear, then Auto. Each switch shows
      within half a minute (longer in the middle of a whole-tree step), the
      best never goes down, and its row has both the passives and the gear.
- [ ] (Harness, `optimizer_rotation`) Every rotation made in the Skill
      rotation window is offered as "Skill rotation DPS", picking one
      leaves that window's pick alone, and a search for it finds passives.
      Needs PoB.
- [ ] On your own character with a rotation picked: "Skill rotation DPS",
      Start; "Put in plan", then the Skill rotation window shows the DPS
      the optimizer said.
- [ ] On your own character: pick Poison DPS, Start, close the window, play
      on; reopen it later and the search is still going (or done). Stop
      keeps the best so far. "Put in plan", then the Character window shows
      the same Poison DPS the optimizer said. The game stays smooth while
      it runs (it uses one core).
- [ ] (Harness, `optimizer_keep_searching`) A finished quick search offers
      "Keep searching from here": a long search starts from its answer, and
      the two share one list, each build a row with its DPS and EHP change
      as two numbers. Needs PoB.
- [ ] On your own character, with a long search running: open the
      optimizer. The strip at the top shows its best and "Stop", its finds
      are listed, and a quick search of another set-up runs beside it.
- [ ] On your own character, goal Poison DPS: "Compare with my build" on a
      find that lowers one of your rotations, then hide it: the find's row
      says "Lowers" and which, with the percent.
- [ ] (Harness, `optimizer_long`) "Keep searching" in the set-up's last
      step starts a long search with it, folds
      the set-up to one line with Edit, shows it running in the strip, and
      the best builds found as rows, one open at a time, on the game's
      inventory; "Put in plan"
      puts a find in while it keeps running; Stop stops it and Continue
      is offered. "Send to in-game planner" on a find, and in the passive
      tree window while the find is shown, writes "<build>
      (optimizer).build" with a plan open or not. Needs PoB.
- [ ] On your own character, goal your bossing rotation: "Next five buys"
      under a search's result and under a long search's find. The steps
      come one after another, the item tooltips compare with what you
      wear, a Lineage gem has its price, and a price check meanwhile takes
      no longer than usual. Buy the first step in game: no requirement
      turns red and no resistance drops under its cap. (Harness,
      `optimizer_next_buys`: uniques on the fixture build.)
- [ ] On your own character: "Compare with my build" on a long search's
      find, one from before this version too: its rotations' DPS are what
      the Skill rotation window says now and with the find in the plan, and
      its stats what the Character window says. A find made before your
      build changed says only its passives are compared.
- [ ] In game, on your own character: "Send to in-game planner" on a long
      search's find; "<build> (optimizer)" in the game's Build Planner has
      the passives "Show on tree" rings in green, and the find's items.
- [ ] On your own PC, with the game open and little memory left: a running
      long search says "Your PC is short of free memory" instead of ending,
      and goes on by itself once there is room (close the game). Its finds
      and the time searched are still there. (The restart itself is
      checked by `a_long_search_goes_on_when_its_helper_stops`, by hand.)
- [ ] (Harness, `optimizer_long_clear`) Start over asks, then searches
      again from nothing; Clear on the running search asks, stops it and
      its set-up is back; Cancel leaves it; with two set-ups' searches
      running, Clear all stops and forgets both. Needs PoB.
- [ ] (Harness, `optimizer_trees`) "Search whole passive trees" (with "Keep
      searching" picked) is on; with only Passives ticked the search goes to whole
      passive trees, says how many it weighed, and finds one better than
      the optimizer's own answer; unticked, it's another set-up. Needs PoB.
- [ ] On your own character, in the build optimizer: the long searches
      you had, from before the two tabs became one too, are under "Other long
      searches" with their finds, and Continue goes on with them; Edit, move
      the slider, and the button says "Start searching" (a new search beside
      the old ones); move it back and it says "Continue searching".
- [ ] On your own character, goal Damage: a long search started for one
      skill, then another skill picked in the set-up: the button says
      Start, not Continue, and each search's card names its own skill.
- [ ] On your own character, a long search with Passives ticked, refunds
      allowed and your skill rotation as the goal: the first finds come
      from "whole passive trees" within some minutes; the gains are against
      your build as it is, before and after the quick answer is in.
- [ ] On your own character: a long search with only Passives ticked and 20
      refunds allowed: a find from "whole passive trees", put in the plan,
      shows in the Character or Skill rotation window the number its row
      said, and the tree's points and refunds are within what you set.
- [ ] On your own character, a search with refunds allowed: the note under
      the result names the passives it leaves alone because the app can't
      count them, and none of them is among the refunds. In the game, with
      the plan followed, every skill that reserves Spirit is still on.
- [ ] With a long search's finds showing: each find's inventory lights
      the slots it changes, hovering one compares with what's worn, and
      the inventory sits beside the find's other changes in a wide window,
      above them in a narrow one.
- [ ] Under a find's "other changes", every passive has the icon the
      passive tree shows for it; hovering one says what it gives, one that
      stands for several ("×4") each kind with its count, and one with "+2
      on the way" those two as well. An anoint shows its notable the same.
- [ ] A find that allocates a jewel socket names the jewel for it on that
      row ("Allocate Jewel Socket, for <jewel>"), with its picture, and its
      mods on hover; the same with only the Passives tab of a quick answer.
- [ ] (Harness, `optimizer_slots`) Weapon 1 set to "Only these: Bow",
      then "Any kind", then "The kind worn" shows in the set-up's state.
- [ ] On your own character: main hand "Only these: Dagger", off-hand
      "Any kind": the optimizer and the long search try shields, foci,
      sceptres and other one-handed weapons in the off-hand, never
      anything but a dagger in the main hand; the setting is still there
      after a restart, and not on another build.
- [ ] (Harness, `optimizer_balance`) The slider from "Full EHP" to "Full
      DPS" starts at 75% DPS, moves, says the trade in words, and the
      results show DPS and EHP, on top and on each change.
- [ ] (Harness, `optimizer_life_regen`) "Look for life regen too" under
      the slider is off, ticks, says what regenerates, leeches and is
      spent now, and the results show life/s.
- [ ] The same tick with the slider at full DPS says it isn't counted.
- [ ] In game, on a build that pays life for its skill (Blood Magic) or
      runs Berserk: the "While attacking" sum's sign matches your life while you
      hit a boss without being hit.
- [ ] On your own character (goal: your skill rotation): the slider all
      the way right, in the middle and all the way left: each step left
      ends with more EHP and less DPS; the slider's place is kept for this
      build only; a long search started with it at 50 names its goal "…
      50%, EHP 50%" and is its own search beside one started elsewhere.
- [ ] With a long search started from the window running, let the overlay
      update itself (or quit and start it again): the search keeps
      running (the strip says running, `optimize --long --status` agrees).
- [ ] On your own character: start a long search for Poison DPS over your
      skill rotation, play: the game stays smooth (it pauses while the
      game is in front), and the strip says "paused" then "running" when you
      alt-tab out. Leave it overnight: hours searched, finds
      above the optimizer's own answer, and the tally. Restart the PC,
      Continue: it goes on with the same stage and counts.
- [ ] With a long search paused by the game, tick "Keep searching while I
      play" under "Keep searching" and go back to the game: the strip says
      running and its calculations rise while you play, and the game stays
      smooth. Untick it: with the game in front it's paused again within
      about half a minute.
- [ ] On your own character: with a long search running, level up (or
      take a passive) and let the app import the character: about 10
      minutes later "Each new best" says the build changed, the
      optimizer's own answer is the new build's, and the search keeps
      running (no Continue needed).
- [ ] On your own character: a long search's find put in the plan shows,
      in the Character window, the number its row said.
- [ ] (Harness, `optimizer_always`) A notable found by its words goes on
      "Passives to always have", the search takes it first, and × takes it
      off. Needs PoB.
- [ ] On your own character: each unique picked shows a poe.ninja price
      close to what the trade site asks; with 50 ex on a slot, nothing
      dearer is picked for it (unique, bought rare, or item and its runes
      together). Add the stealth movement speed passives: a search with
      refunds never refunds them. Close and reopen the app: the list, the
      slots left alone and their budgets are still there.
- [ ] (Harness, `optimizer_slots`) The set-up's inventory: a slot clicked
      shows its settings; unticked it reads "Off" and nothing goes in it;
      a right-click on a slot does the same, and another brings it back;
      "Up to" writes its budget on it; "Up to this each" and "Any price"
      set every slot at once. Needs PoB.
- [ ] On your own character with a Bejewelled sword (if you have one): the
      search puts no rune in it.
- [ ] On your own character: the summary's "Mana attacking nonstop" line
      is about how long you can keep attacking in game; with "Mana may not
      run out sooner" ticked the after is no shorter than the before.
- [ ] On your own character: with "Stun protection may not drop" ticked, a
      plan followed in game doesn't get you stunned more often; unticked,
      the summary's "Stuns" line says what a plan gave up.
- [ ] On your own character while short of an attribute: a result's first
      changes make up for it ("to meet requirements"), and with the plan
      followed in game no gem or item is switched off.
- [ ] On a Master at Arms with every passive point spent: "Spend" counts no
      more points than the game shows unspent.
- [ ] (Harness, `optimizer`) "Show on tree" shows the search's tree in the
      passive tree window; "Back to your build" shows the build's again.
- [ ] (Harness, `optimizer_weapon_sets`) "Weapon set 2 too" shows set 2's
      goal, skill and the share slider; a search reports each change for
      both sets and set 2's numbers on their own line. Needs PoB.
- [ ] On your own character with "Weapon set 2 too" (set 1 your mapping
      skill, set 2 your boss skill): passives marked "(weapon set 1)" or
      "(weapon set 2)" after "Put in plan" show in PoB's tree in that set's
      colour, and the points PoB counts aren't over what you have. Swap
      weapons in game after making the changes: each set's DPS matches
      what the optimizer said for it.
- [ ] On a character with a skill kept to weapon set 2 only (its group's
      set 1 box off in PoB's Skills tab, a Duelist's Cyclone, say): the
      optimizer with that skill and "Weapon set 2 too" off tries weapons
      in "weapon set 2's main hand", never set 1's; with the skill
      rotation goal and both sets on, the "Right now" rotation DPS
      matches the Skill rotation window's.
- [ ] On your own character: after a search with refunds, "Show on tree"
      rings the passives to take in green and to refund in red, matching
      the moves listed; clicking a passive there changes nothing. Put it
      beside the game's tree and copy it.
- [ ] (Harness, `optimizer_inventory`) A search of uniques alone shows the
      fixture build's gear in the game's inventory panel, the picked
      unique lit green in its slot. Needs PoB and the game.
- [ ] (Harness, `optimizer`) Once a search runs the set-up folds to one
      line, the progress line names what it's trying, Stop's banner says
      it was stopped, each change shows what it added "of start", the
      Passives tab lists the passives alone, unticking the passives makes
      it "Put 0 changes in plan", and after "Put in plan" Save plan and
      Drop plan show by the results. Needs PoB.
- [ ] On your own character: the set-up is easy to read without help
      (goal sentence, toggles, Rules folded to a true one-line summary);
      a search left to finish says "Finished" and the round it ended on;
      the step numbers add up to the whole gain; untick a unique, put the
      rest in plan, and the Character window shows the build without it.
- [ ] (Harness, `optimizer_buy_rares`) A search of rares alone on the
      fixture build, buying (the default): PoB's weighted search goes to
      the stand-in once a slot, its listings are fetched and tried, and
      the search ends by itself with a note on each slot's listings.
      Needs PoB.
- [ ] On your own character, signed in with trade access: a search of
      rares alone, buying. It takes about a minute, not minutes a slot;
      each rare bought says its price and seller, "Open on trade site"
      opens that listing, a budget leaves out dearer ones, and "Put in
      plan" gives the DPS the search said. Signed out, it says the trade
      site needs the sign-in and buys none.
- [ ] (Harness, `optimizer_rares`) A search of crafted rares alone on the
      fixture build ("craft from bases") lists a rare with its mods, lit in its slot; its card's "Find
      similar on trade" sends the panel's search at once, and "Open on
      trade site" opens it. Needs PoB.
- [ ] On your own character: a search of rares alone. Each rare's mods
      could roll together in game (three prefixes, three suffixes at
      most, none of one family twice) and its level requirement is yours
      or less; "Find similar on trade" with a mod or two unticked opens
      the panel with a search for rares like it without those mods; "Put in plan" gives the DPS the search said.
- [ ] On your own character: the inventory matches the game's (same
      slots, same pictures), sockets show the runes and soul cores you
      have in them, and hovering a lit slot names the unique, its price
      and what it replaces.

### The optimizer's support gems

- [ ] With a support gem Path of Building doesn't know yet socketed (its
      name is in the import's line in Settings), the Character window's
      attributes required match the game's sheet, and it warns when you're
      short of one.
- [ ] After a character import, `pob-calc\gem-sockets.json` in the cache
      gives each skill gem as many sockets as the game's Skills panel shows
      support sockets for it (full and empty).
- [ ] With "Skill rotation DPS" as the goal, Support gems rows name the
      skill each goes on, with its icon; a skill with an empty support
      socket gets a gem "in an empty socket", one with none only swaps.
- [ ] (By hand, `the_optimizer_fills_empty_support_sockets_on_a_rotations_skills`)
      The same on the fixture build, never more gems than sockets, and the
      edits make the DPS the search said.

### The skill gem planner (`poe2-pricer gems`)

- [ ] (Harness, `optimizer`, `skills`) The build optimizer has no tabs, and
      a group in the Skills window no "Compare supports".
- [ ] (By hand, `the_installed_pob_plans_support_gems`) PoB says what the
      fixture skill's Brutality I adds, tries Brutality's family only in
      its place, and keeps nothing.
- [ ] `poe2-pricer gems` on your own build: the top gems' DPS changes
      match PoB's own gem list sorted by DPS (hover a gem in PoB's
      support slot) for the same skill, and the time printed is bearable.

### The app's own copy of Path of Building

- [ ] A PC (or Windows user) where Path of Building was never installed: after
      the contact email is saved, Settings shows the build calculations being
      fetched at once; the Character window says there's no build yet and its
      button opens the sign-in; signed in, the character is imported into
      `%APPDATA%\poe2-pricer\builds` and no Path of Building folder appears
      in Documents.
- [ ] With no PoB copy yet (no `pob` folder in the cache), start
      the overlay: a minute or two later the cache has `pob\<version>` and
      `pob\state.json`, and Settings' "Build calculations" reads "version <version>". The panel's "vs your" lines
      still come (from the copy now; the log says which folder).
- [ ] Settings, "Build calculations", "Update" when already on the newest:
      the note says "The build calculations are the newest (<version>)". "Go
      back" shows only with an earlier version kept, and goes back to it.
- [ ] A config with `pob_dir`, `pob_character` or `pob_build` still in it (from before
      they were removed): no word about it, the app's own copy is used,
      the character being played is followed, and a build named isn't touched.
- [ ] `poe2-pricer pob-update` prints the files' count, then "Build
      calculations <v> are ready" or "are the newest"; `--back` after a second
      version goes back.
- [ ] Rename `PathOfBuilding-PoE2`'s Launch.lua in a stand-in (or set
      `POE2_PRICER_POB_RAW_URL` to one serving a broken release): the new
      version is held back with a reason, the old one stays in use.
- [ ] The real thing, by hand: `POE2_PRICER_CONTACT=<contact> cargo test
      -p pricer-app --bin poe2-pricer the_real_latest_pob -- --ignored
      --nocapture` fetches PoB's newest release and passes its checks.

### The build follows the character playing

- [ ] Signed in, play character A (who has a build), then log in as B (who
      has none): within a few seconds of B's first zone the app imports B
      into a new `B.xml` in the builds folder; A's build is unchanged (its
      modified time too). The panel's "vs your" lines now say B's build.
- [ ] Back to A: the app imports A into A's own build (the backup in
      `pob-import\backups`), and the panel uses it again.
- [ ] A Configuration setting changed in PoB on A's build survives the
      next import.

### A plan on the PoB build

- [ ] `pob-edit --file <build> '{"kind":"level","level":1}'` (no --save):
      price a ring in the overlay: the panel says "planned changes not
      saved" and PoB's numbers are the level-1 ones. The file is unchanged.
- [ ] Restart the overlay: still there. Drop plan: the numbers go back.
- [ ] With a plan open, the 15-minute import doesn't run (the log says
      nothing about importing); Save plan writes it (a backup in
      `pob-calc\backups`) and the import runs again at its time.

### Editing the PoB build (`pob-edit`)

- [ ] On a copy of a real build (`--file`): `pob-edit '{"kind":"level","level":1}'
      undo --save` writes a file PoB opens with the same passives, gems,
      items and settings as before (diff it against the backup in
      `pob-calc\backups`: only attribute order and PoB's own defaults may
      differ).
- [ ] A passive next to the tree (an id from `passives`), a Configuration
      setting, a gem's level, `unequip` and `equip`, each printing PoB's
      lines; `undo` as many times lands on the starting numbers.
- [ ] Save over a file saved meanwhile in PoB: refused, unless `--anyway`.
- [x] On every pull request since 2026-12-26 (ci.yml's `pob` job); by hand on
      any system: `POE2_PRICER_POB_DIR=<clone> cargo test -p
      pricer-app --bin poe2-pricer a_copy_of_pobs_source_edits -- --ignored
      --nocapture` (after `cargo build -p pricer-app`).

### Told about upgrades (the strip at the top of Trade for items)

- [ ] (Harness, `upgrades`) Ticked with a budget, one search and one fetch
      find crossbows for the fixture build, listed with price, changes and
      Travel; the x puts one away.
- [ ] (Harness, `upgrades_note`) Found while the log says map, the note
      waits for the hideout.
- [ ] Signed in to GGG, with a real budget: within a few looks the status
      line names slots ("Last looked at Ring 1") and no error.
- [ ] While it is on, price checks answer as fast as before, and never say
      "Rate limited" for its sake.
- [ ] A look that starts Path of Building while you play: no stutter. With
      less than 2 GB of memory free the line says it is waiting for memory.
- [ ] A find's note over the game in the hideout: the keyboard stays with
      the game, "Travel to hideout" works, and the item, once bought and
      imported, gains about what the note said.

### Ask Claude

The harness scripts `ask` and `ask_changes` run the window against a stand-in
Claude. What needs a person, and a real key (it costs money):

- [ ] The key page opens in the browser, and a new key pasted into the window
      works. After a restart of the app it is still there.
- [ ] "What should I fix first on my character?" is answered from the Check-up,
      with skills' icons in the text, and the cost shown is close to what
      Anthropic's usage page says.
- [ ] Ask for a better ring for 5 divine: it searches the trade site and the
      prices it names are on it.
- [ ] Ask it to change a support gem: the box shows the change and its effect;
      after Yes the Skills tab of My character shows it as planned.
- [ ] Typing in the window over the game, Enter to send, and clicking back into
      the game all work.
- [ ] The bug report service, once set up (`relay/README.md`): a report arrives
      as an issue labelled `from-app`.

### Flips (the Market's Flips tab)

- [ ] On the real trade site: with a limit set, an evening's looks find rares
      whose "others ask" really are as good or worse, and the note comes up
      in town only. Not automated: the stand-in has one made-up ring.
- [ ] `poe2-pricer flips --spend "5 divine" --looks 30`: a kind of rare gets
      stricter until its cheapest ask half a divine or more, then its best
      are priced; the asks printed show how near each came.
- [ ] A price check pressed during a look is never refused for it.
- [ ] Judgement: do the finds sell for about what "sell for" says?
- [ ] The Currency list's gaps are there on the exchange in the game, and
      what the gold fee leaves of them.

### The Trader (Path of Building's "Trade for these items")

- [ ] (Harness, `trader`) The Trader lists the fixture build's slots;
      "Find best" on a ring slot gets PoB's weighted search (sent with
      `"type":"weight"` and sorted on it), the stand-in's rings come back
      scored by PoB, best first, and the total adds them up. Needs PoB.
- [ ] (Harness, `trader`) "Open" by the picked listing sends one search
      for that listing alone (with its seller) and opens its page.
- [ ] On the live site: "Open" by a picked listing opens a trade page
      showing that very listing (seller, price and mods match).
- [ ] `poe2-pricer trader --slot Helmet` on your own build: PoB weighs
      the slot's mods (the count and time printed) and prints its search.
- [ ] A sign-in from before the Trader: Settings > Character
      import says it can't search the trade site; after signing out and
      in again (GGG's page asks for trade too) the note is gone.
- [ ] `poe2-pricer trader --slot Helmet --search`, signed in: the live
      trade site takes the weighted search (every mod PoB weighs), and the listings' scores read like PoB's
      own Trader's for the same build and weights.
- [ ] With a skill rotation kept for the build: "Add a stat" offers
      "Skill rotation DPS", and a "Rotation" pick appears beside it (with
      a note when its enemies die); with it as the only weight, "Find
      best" on a ring weighs mods that raise the rotation (slower than
      Full DPS), and each listing's tooltip has "+N% Skill rotation DPS".
      Without a rotation, "Find best" says to make one in the Skill
      rotation window. `poe2-pricer trader --slot "Ring 1" --weights
      "RotationDPS:1"` does the same from the command line.
- [ ] On a build with other weapons in weapon set II: the Trader shows
      "Weapon set I / II"; II lists "Weapon 1 Swap" / "Weapon 2 Swap"
      with set II's weapons, "Find best" there scores by set II's skill,
      and PoB's own Items tab is still on the set it was on afterwards.
- [ ] Take the weapon out of set I, import the character, put it back and
      import again: skills that use it are on set I again (the Trader
      doesn't say the build has them on set II only).
- [ ] (Harness, `trader_weapon_sets`) With the main skill's group ticked
      for weapon set II only and the build on set I, the Trader opens on
      II with set II's weapons and says the build has the skill on II
      only; picking I gives I's weapons and a skill used there.
- [ ] (Harness, `trader_jewels`) Allocated jewel sockets are listed as
      "Jewel 1", "Jewel 2" with the notable each is near; "Find best"
      finds jewels, scored in the socket; the kind picked beside a socket
      clears its row; with none allocated the window says so.
- [ ] (Harness, `trader_off_hand`) With a one-handed weapon worn, the
      off-hand's row has a drop-down of what fits beside it (Shield,
      Buckler, Focus, Sceptre, a second weapon), on the kind worn; "Every
      kind" searches the first four in turn and ranks them together.
- [ ] (Harness, `trader_uniques`) "Find best" on a ring looks up three
      uniques by name after the rares and ranks them together; with
      "Uniques too" unticked it doesn't.
- [ ] On the live site: "Find best" on the body armour lists uniques among
      the rares, each with its price; with a most to pay, none above it.
- [ ] On the live site, signed in: "Every kind" on the off-hand finds
      shields, bucklers, focuses and sceptres, and if the site holds one
      back the row says which kinds weren't searched and keeps the rest.
- [ ] In the optimizer, "Any kind" on Weapon 2 with Rares bought from the
      trade site: it looks at more than the kind worn (its notes name the
      kinds searched when there are more than five).
- [ ] On the live site: "Find best" on a jewel socket finds jewels for
      Regular and, picked beside it, only Time-Lost jewels for Time-Lost;
      Megalomaniac finds Megalomaniacs whose notables suit the build.
- [ ] (Harness, `trader_stat_search`, `trader_required`) "Add a stat"
      and "Add a mod" take typing at once and list only what matches;
      Enter adds the first; a required mod goes with the next search.
- [ ] "Highest level" shows your character's level from the build, and
      stays at a level you typed when the build changes.
- [ ] In the window: "Put in build" on a listing saves the build with it
      worn (PoB shows it there after opening the build again), and the
      old file is in the cache's `pob-calc/backups`.

## M7: release (to come)

- [x] The release `.exe` runs on a PC without Rust installed.
      (automated: `scripts/check_exe.py`, 2026-12-15: it loads only DLLs
      Windows has, no VC++ runtime)
- [ ] The README's setup steps work as written, Windowed Fullscreen included.
      Not automated: needs a person on a fresh PC.

## Still needs a person

- In game: dragging the panel, the hotkey's feel, the game keeping the
  keyboard, tier badges, the AFK dot, the Market button's charts.
- Looks: the game's look at your scaling, item pictures, sharp icons,
  the tall panel growing near the screen's edge.
- The crafting simulator against Craft of Exile's own (its chances).
- The backtest (`backtest run`) on a fresh sample, after any change to
  the ratings, the search or the estimate: the scores should not get
  worse. First sample (2026-12-19, 180 two-handed swords, 180 daggers):
  top mods 85% priced, rank 0.34, bias -1.00; all mods 24%, rank -0.02.
- Judgement: prices and the estimate, the filler and waystone lists,
  thresholds, good bases, drivers, better/worse marks, confidence.
- The tray menu (Settings, Reload data, Quit, Check for updates).
- Monitors at different scaling (DPI); a second PC; a fresh PC.
- After a game patch or a PoB re-import; hours of running.
- Live alerts on the real site: retest once live search works in the
  browser (on 2026-12-15 both the app and the browser were refused).
- Being fixed: the `bulk_offers_tabs`, `waystone_marks` and
  `net_exact_search_fails_keeps_ninja` scripts.
- Skills' icons and debuffs' symbols (2026-12-21): look over the Skill
  rotation, Character, Calcs, Configuration, optimizer and Trader windows
  on your build: each skill named has its skill-bar icon, each enemy
  debuff (Poisoned, Necrotic Poison, Hindered...) the game's symbol, and
  none is the wrong picture. After a game patch, that they're still there
  (a renamed picture leaves only the words).
