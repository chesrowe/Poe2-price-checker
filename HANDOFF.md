# Hand-off

Updated 2026-12-11 by the session on the user's Windows PC, which took over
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
| M6+ Listing tooltips, `preview` harness, more listings | seen in `preview` pictures, not yet in game | branch `listing-tooltips` |
| M7 Polish, release build | not started | |

`gui-wip` and then `currency-icons` were merged into `main` and pushed on
2026-12-11; CI passed on Ubuntu, Windows and MSRV 1.88 both times.
`listing-tooltips` is local and not pushed: all tests pass, clippy and fmt
are clean, the cross-platform crates build on 1.88. What has been seen by
hand is ticked in `docs/manual-checks.md`.

### What this session changed (items 1-5 on `main`, 6-9 on `listing-tooltips`)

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

## Next steps

1. **The user checks the tooltips in game**, then merge `listing-tooltips`
   into `main` and push (ask first), and check CI.
2. **Features from EE2** the user may want (researched 2026-12-11): a status
   dot per row (online/afk/instant buyout), merging a seller's repeated
   listings into one row with "xN", more toggles (item level, quality,
   sockets, corrupted, class vs base), pseudo totals, listed-within and
   currency filters with the "price fixed" warning, poe.ninja trends, bulk
   exchange.
3. **The rest of M6** (`docs/manual-checks.md`): the other ways the panel
   closes, editing a filter and searching again, the tray menu, mixed-DPI
   monitors.
4. **Decisions for the user** (below), then M7.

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
- **Tray menu:** Price the clipboard, Settings..., Reload data (forgets the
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
