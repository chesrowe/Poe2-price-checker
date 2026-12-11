# Manual checks

What the build machine couldn't check: GGG's trade site refuses it (HTTP 403),
and milestones M5 to M7 need Windows and the game. Each check says what
should happen; anything else is a bug to report with the command's output.

## Setup (once)

1. Install Rust (1.88 or newer) from <https://rustup.rs>, with the MSVC build tools it offers.
2. `git clone https://github.com/chesrowe/Poe2-price-checker` and `cd` into it.
3. `cargo run --release -p pricer-app -- config` writes the default config and
   prints its path (`%APPDATA%\poe2-pricer\config.toml`). Set `contact_email`
   in it: it goes in every request's User-Agent, as both sites ask.

## M3: the clients against the live sites

```bat
set POE2_PRICER_CONTACT=you@example.com
cargo test -p pricer-net --test live -- --ignored --nocapture
```

- [ ] `poe_ninja_answers` lists poe.ninja's leagues.
- [ ] `the_trade_site_searches_and_fetches` lists the trade leagues, the stat
      count, a search id and its link, and a few prices.
- [ ] `probe_search_paths` prints HTTP 200 for `api/trade2/search/poe2`.
      If only `api/trade2/search` answers 200, `SEARCH_PATH` in
      `crates/pricer-net/src/trade.rs` must change: report it.
- [ ] No HTTP 403 "challenge page" error. If one appears, open
      pathofexile.com/trade2 in a browser once and try again; report it if it stays.

## M4: `check` against the live sites

Save items from the game as text (hover an item, Ctrl+Alt+C, paste into a
file), or use the ones in `fixtures/items/`. `--league` is optional: without
it the config's league is used, else the current challenge league.

```bat
cargo run --release -p pricer-app -- check --file currency.txt --file unique.txt --file rare.txt --file rare.txt
```

- [ ] A currency item (e.g. `fixtures/items/currency_exalted_stack.txt`)
      prints a poe.ninja price for one and for the stack, in exalted (divine
      once it is worth one). poe.ninja has prices for few leagues just now
      (only Early Access when this was built); in a league it doesn't price,
      the check says so and falls back to a trade search.
- [ ] A unique prints poe.ninja's price, or a note that poe.ninja doesn't price
      it and a trade search by name.
- [ ] A rare prints its stat filters, the number of matches, the lowest price
      and the median of the five lowest, a list of listings and a link that
      opens the same search on the trade site.
- [ ] The repeated rare prints `(0 requests sent)`.
- [ ] Prices look sensible next to the trade site's own results for the link.

## M5: capture in game (to come)

- [ ] With Path of Exile 2 focused, the hotkey over an item logs the parsed
      item within 300 ms.
- [ ] With another window focused, the hotkey sends nothing to it.
- [ ] What was on the clipboard before is back afterwards.

## M6: the overlay (to come)

- [ ] The panel appears by the cursor, and the game keeps keyboard focus.
- [ ] It hides on the hotkey again, on leaving it after entering it, after 8 s
      without a hover, and on Esc once clicked.
- [ ] Unticking a stat and pressing Search searches again.
- [ ] The tray menu's Settings, Reload data and Quit work.

## M7: release (to come)

- [ ] The release `.exe` runs on a PC without Rust installed.
- [ ] The README's setup steps work as written, Windowed Fullscreen included.
