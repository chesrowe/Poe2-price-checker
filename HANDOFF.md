# Hand-off: continuing on the user's Windows PC

Written 2026-12-11 by the Claude session that built M0 to M4 in a Linux
cloud container. That container could not run Windows programs or reach GGG's
trade site (HTTP 403). The next session runs on the user's own PC, where both
work. Read `CLAUDE.md` first for the rules.

## Where things stand

| Milestone | State | Where |
| --- | --- | --- |
| M0 Workspace, CI, vendored EE2 data, config | done, CI green | `main` |
| M1 Item parser, `parse` | done | `main` |
| M2 Stat matching, query builder, `query` | done | `main` |
| M3 Rate limiter, trade + poe.ninja clients, disk cache | done; **live trade check not yet run** | `main` |
| M4 Router, price summary, `check` | done; **live trade prices not yet seen** | `main` |
| M5 Hotkey + capture | **drafted, not compiled on Windows, never run** | branch `gui-wip` |
| M6 Overlay panel, tray, settings | **drafted, not compiled on Windows, never run** | branch `gui-wip` |
| M7 Polish, release build | not started | |

`main` at the time of writing: 131 tests pass, 3 ignored (live), and clippy,
fmt and the MSRV check are clean. CI passed on Ubuntu, Windows and MSRV.

## First steps on the PC

1. **Check the setup.** Rust 1.88 or newer and the MSVC build tools are
   needed (CLAUDE.md, "Commands"). Then `cargo test --workspace` on `main`
   should pass.
2. **Set the contact email.** `cargo run -p pricer-app -- config` prints the
   config's path. The user sets `contact_email` there; never write their email
   anywhere yourself.
3. **Run the live checks** (`docs/manual-checks.md`, sections M3 and M4). The
   most important result: `probe_search_paths` must print HTTP 200 for
   `api/trade2/search/poe2`. If only `api/trade2/search` works, change
   `SEARCH_PATH` in `crates/pricer-net/src/trade.rs`. Then
   `check --file fixtures/items/ee2_rare_item.txt` should print real listings.
4. **Switch to `gui-wip`** and fix the four known compile errors (below).
   Then get `cargo clippy --workspace --all-targets -- -D warnings` clean on
   Windows.
5. **Run the overlay:** `cargo run --release -p pricer-app`, with no
   arguments. Then work through the M5 and M6 checks in
   `docs/manual-checks.md` with the user, in game.
6. **Finish.** Merge `gui-wip` into `main` once it builds and behaves, and
   keep CI green on Linux (the GUI is `cfg(windows)` only).

## Known compile errors on `gui-wip`

Found by cross-checking for `x86_64-pc-windows-gnu`. Each is a one-line fix:

1. `gui/settings.rs` (about line 43): `CentralPanel::show_inside` is
   deprecated in egui 0.38 ("Renamed to `show`"). Use
   `egui::CentralPanel::default().show(ui, |ui| ...)`.
2. `gui/mod.rs`, `tray()`: muda's `MenuEvent::set_event_handler` takes
   `Option<Arc<dyn Fn(MenuEvent) + Send + Sync>>`. Wrap the closure in
   `std::sync::Arc::new(...)` (check the exact type in muda 0.22's
   `menu_event.rs`).
3. `gui/mod.rs`, `menu_event()`, the Settings branch:
   `self.settings.get_or_insert_with(|| Settings::new(&self.config()))`
   borrows `self` twice. Read the config into a local first.
4. Possibly more once those are fixed: the cross-check stopped at these.
   (A fifth error, an `unsafe { } < 0` parse error in `gui/capture.rs`, was
   already fixed.)

## How the GUI draft works (gui-wip)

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
- **The hotkey always closes an open panel,** as the spec says. So pricing a
  second item while the panel is up takes two presses. Ask the user whether
  they'd rather a new press price the new item.
- **Extra test paths:** "Price the clipboard" and the Settings test box are
  additions, for testing without the hotkey.

## Risks to check first on Windows

- **Focus:** does the panel appear without taking focus from the game? That
  depends on `with_active(false)`, `SWP_NOACTIVATE` and `WS_EX_NOACTIVATE`
  together.
- **Rendering:** does the transparent glow window render with see-through
  corners? Is the 1x1 offscreen idle window really invisible?
- **Waking up:** does eframe still run frames when woken by
  `request_repaint` from another thread while idle? If not, the panel never
  appears after a hotkey press.
- **Multi-monitor and DPI:** placement mixes physical cursor coordinates with
  egui's `pixels_per_point`. Check on monitors with different scaling.
- **The game's reaction:**
  - Does the game honour a synthesized Ctrl+Alt+C while the user still holds
    Ctrl?
  - Does it copy within 500 ms?
  - What happens when the item is copied in a non-English client? (The
    parser handles English only.)
- **Clipboard:** an image on the clipboard can't be restored, only text.
- **Console window:** the program is a console app, so double-clicking it
  also opens a console. That is useful while testing. For release (M7),
  consider `#![windows_subsystem = "windows"]` with `AttachConsole` for the
  CLI.

## Open items

- **poe.ninja has almost no PoE2 data** (December 2026): only "Early Access"
  has exchange prices, and unique overviews are empty everywhere. So most
  items fall back to trade searches. The code handles this; re-check when
  poe.ninja fills in.
- **The trade fixtures in `fixtures/http/trade/` are hand-written.** Once
  live calls work, replace them with recordings (no personal data: account
  names in listings are other players', so keep only a few, or anonymise
  them).
- **Lineage support gem routing guesses** that the gem's name contains an
  apostrophe, and stackables' poe.ninja categories are guessed from their
  names (`route.rs`, `BY_NAME`). Check against real items.
- **M7:**
  - errors and logs polish;
  - a release build that runs on a PC without Rust;
  - README setup, including the note that the game must run in Windowed
    Fullscreen (exclusive fullscreen can't be overlaid).
