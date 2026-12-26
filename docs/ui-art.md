# The game's art for the app's windows

Every window is made from the same pieces of the game's own interface:
buttons, tabs, title bars, frames, bars and icons. This page says how to use
them and how to find more. The list itself is
[`crates/pricer-app/src/ui_art.txt`](../crates/pricer-app/src/ui_art.txt):
one line a piece, with its name, where the game keeps it, its looks, its size
and what it suits. It is also what the app reads, so it can't fall behind.

**No pictures here.** The art is GGG's and this repository is public, so it
holds only paths. The app takes the pictures from the player's own game.

## Drawing a piece

All of it is in `gui/look.rs`, and all of it draws nothing without the game's
look (no install found, or `game_look` off): draw egui's plain widget then.

```rust
// An icon beside words, as large as the line.
look::art_icon(ui, "damage-fire", 20.0);

// A button: a plate with words, or a square plate with an icon on it.
let go = look::art_button(ui, "button-green", None, vec2(140.0, 36.0), "Search");
let copy = look::art_button(ui, "icon-button", Some("icon-copy"), vec2(36.0, 36.0), "Copy");
let pressed = go.unwrap_or_else(|| ui.button("Search")).clicked();

// Anything else over a rectangle: a tab, a frame, a title bar.
look::paint_piece(ui, "tab", "normal", rect, Color32::from_rgb(98, 82, 54));
look::paint_piece(ui, "frame-thin", "normal", rect, Color32::WHITE);
```

- Bars, tabs and frames keep their ends and corners at any size. A plain
  `picture` is stretched to the rectangle it is given: give it its own shape.
- Looks are `normal`, `hover` and `down` for what is pressed, `on` and `off`
  (`on-hover`, `off-hover`) for what stays chosen. Asked for a look it lacks,
  a piece is drawn in the nearest one it has.
- White and grey pieces (`tab`, `frame-plain`, `damage-bar-hit`) are made to
  be tinted.

## What to use for what

| For | Use |
| --- | --- |
| The windows' tabs | `tab`, tinted, with a `menu-...` icon |
| Tabs inside a tab | `tab-plain` |
| Going ahead, being noticed, throwing away | `button-green`, `button-orange`, `button-red`; any other: `button` |
| A button with only an icon | `icon-button` with an `icon-...` on it |
| A window's title | `title`, or `title-red` and its colours for a pop-up, over `frame-red` |
| A section or a list inside a window | `frame-thin`, `divider` |
| Damage, a resistance, an enemy's resistance | `damage-...`, `defence-...`, `enemy-...` |
| An item slot named in words | `slot-...`; drawn as a slot: `worn-...` |

Skills and enemy debuffs have pictures of their own (`gem_icons.rs`:
`skill_label`, `debuff_label`), and so do currency and items (`icons.rs`).
The price panel's header bars and separators, the close button and the
inventory were taken before this list (`game_ui.rs` names their files).

## The game's colours

From the game's `metadata/ui/uisettings.xml`, as red, green, blue.

| For | Colour |
| --- | --- |
| A title | 231, 180, 120 |
| PoE2's titles and button words | 186, 173, 134 |
| PoE2's body text | 136, 111, 81 |
| A value in a tooltip | 219, 217, 206 |
| A label in a tooltip | 147, 139, 124 |
| Words on a dark tab, on a light tab | 227, 205, 151; 59, 44, 27 |
| A tab's own colour | 98, 82, 54 |
| A border | 137, 100, 64 |
| Something wrong | 255, 55, 55 |
| Fire, cold, lightning, chaos | 214, 65, 25; 54, 100, 146; 255, 215, 0; 208, 32, 144 |
| Magic, rare, unique | 136, 136, 255; 255, 255, 119; 175, 96, 37 |
| Currency, gem, corrupted | 170, 158, 130; 27, 162, 155; 208, 94, 94 |

Its words are Fontin and Fontin SmallCaps (`art/2dart/fonts/`), which the app
already uses for everything.

## Finding more

1. `poe2-pricer game-files <words>` lists paths, and `--extract <path> --out
   x.png` takes one picture out.
2. To look through many, take them all out at once, on a PC with the game:
   `cargo run --release -p pricer-bundle --example ui_art -- <game folder>
   <out folder> crates/pricer-bundle/examples/ui_art/core.txt`. `core.txt` is
   some 6,000 pictures (the art for windows), `rest.txt` another 9,700 (old
   leagues, the shop). Keep what comes out of the repository.
3. Add a line to `ui_art.txt`. A test reads the list, and the app takes the
   new picture at its next start, because its file isn't in the cache yet.

What helps when looking:

- Names with `four` in them are Path of Exile 2's own look. Many others are
  the first game's, still in the files.
- `<folder>/4k/<name>` is the same picture as `<folder>/<name>` at twice the
  size: take the 4K one.
- The files are padded. The game's `art/uiimages1.txt` says which part of
  each is the picture, and `game_ui.rs` cuts by it.
