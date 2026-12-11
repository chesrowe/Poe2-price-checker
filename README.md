# poe2-pricer

A small Windows app that prices a Path of Exile 2 item when you press a hotkey
over it, in an always-on-top overlay. It copies the item's text with the game's
own shortcut, parses it, and prices it from poe.ninja (currency, uniques) or the
official trade site (everything else). Personal use only.

The full design is [`docs/spec.md`](docs/spec.md).

## Status

| Milestone | What | State |
| --- | --- | --- |
| M0 | Workspace, CI, vendored data, config | done |
| M1 | Item parser, `parse` command | done |
| M2 | Stat index, query builder, `query` command | done |
| M3 | Rate limiter, trade and poe.ninja clients, disk cache | done |
| M4 | Router, price summary, `check` command | next |
| M5–M7 | Windows capture, overlay, polish (need a person on Windows with the game) | |

## Building

Rust 1.88 or newer.

```sh
cargo build --release
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

Everything but the overlay builds and runs on any OS.

`cargo run -p pricer-core --example match_fixtures` lists how every fixture's
mod lines match trade stats, and which match none.

The parser's and query builder's snapshot tests use [insta](https://insta.rs): after an intended
change to the parsed output, run `INSTA_UPDATE=always cargo test -p pricer-core`
(or `cargo insta review`) and check the changed `.snap` files.

Network tests run against a local mock server (wiremock); none reaches the
real sites. The live checks are ignored tests, run by hand:

```sh
POE2_PRICER_CONTACT=you@example.com cargo test -p pricer-net --test live -- --ignored --nocapture
```

`probe_search_paths` among them says which of the two trade search paths the
site takes (`pricer_net::trade::SEARCH_PATH` should be the one that works).
The trade site's responses in `fixtures/http/trade/` are written by hand (the
site refused the build machine); poe.ninja's in `fixtures/http/ninja/` are recorded.

## Using it

```sh
poe2-pricer config                      # show the settings, writing the defaults on first run
poe2-pricer parse --file item.txt       # item text -> parsed item JSON (`-` reads stdin)
poe2-pricer query --file item.txt       # the trade search it would send; --plan shows every stat
poe2-pricer check --file item.txt       # price it (M4)
poe2-pricer                             # the overlay (Windows, M6)
```

Pass `--config <path>` to any command to use another config file.

### Config

`%APPDATA%\poe2-pricer\config.toml` on Windows (`~/.config/poe2-pricer/` elsewhere),
written with the defaults on first run. Set `contact_email` before using trade
searches: it goes in every request's User-Agent, and the app sends no trade
request without it. Cache and logs live under `%LOCALAPPDATA%\poe2-pricer\`.

| Key | Default | Meaning |
| --- | --- | --- |
| `contact_email` | `""` | Required for trade searches; sent in the User-Agent |
| `league` | `""` | Trade league; empty means the first non-Standard league |
| `hotkey` | `"Ctrl+D"` | The price-check hotkey |
| `window_title` | `"Path of Exile 2"` | The copy shortcut is sent only to this window |
| `restore_clipboard` | `true` | Put back what was on the clipboard |
| `stat_range_pct` | `10` | How far below each rolled value a stat filter starts |
| `listing_status` | `"securable"` | `securable`, `available`, `online` or `any` |
| `match_base_type` | `false` | Add the base type to rare searches |
| `display_currency` | `"exalted"` | Currency prices are shown in |
| `overlay_timeout_secs` | `8` | Seconds the overlay stays without a hover |

## Credits

The stat and item data in `data/en/` come from
[Exiled Exchange 2](https://github.com/Kvan7/Exiled-Exchange-2) (MIT, see
[`data/LICENSE-EE2`](data/LICENSE-EE2) and [`data/SOURCE.md`](data/SOURCE.md)),
which is also the reference this app's parsing and queries follow.
