# Credits

What this app takes from other projects, and on what terms. The full licence
texts, with those of every library inside the program, are in
[THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt). The program carries both
files inside it: Settings, "Credits and licences".

The app itself is almost entirely written by Claude, Anthropic's AI, directed
by its owner.

## Code and data in the app

**[Path of Building Community for PoE2](https://github.com/PathOfBuildingCommunity/PathOfBuilding-PoE2)**
(MIT, Copyright (c) 2016 David Gowor)
- Every damage, defence and passive tree number is Path of Building's own
  calculation. The app downloads its own copy of Path of Building from its
  GitHub and runs it without its window; My character, the trade search and the
  optimizer are built on top of it.
- The code that runs it (`crates/pricer-app/src/pob_calc/driver.lua`) is adapted
  from its `HeadlessWrapper.lua` and `_SimpleGraphic.def.lua`.
- The limits on runes and soul cores (`data/pob/`) are made from its data.

**[Exiled Exchange 2](https://github.com/Kvan7/Exiled-Exchange-2)** by Kvan7,
built on **[Awakened PoE Trade](https://github.com/SnosMe/awakened-poe-trade)**
by SnosMe (MIT, Copyright (c) 2020 Alexander Drozdov)
- The item and mod lists in `data/en/`, copied unchanged.
- How items are read, which filters a search starts with, the totals for
  resistances and life, bulk offers and spotting fake prices all follow its rules.
- Many of the test items in `fixtures/items/`.

**[MrW Overlay](https://github.com/kadircelebi/mrw-overlay-poe2)** by kadircelebi
(MIT, Copyright (c) 2026 kadircelebi)
- The loot filter: its price rules, looks and self-check are ported from it.
- "Top mods": how a price check rates a rare's mods and picks the few to search by.
- Prices of valuable bases, read from the scan it publishes
  ([poe2-filtre-data](https://github.com/kadircelebi/poe2-filtre-data), which
  states no licence). Downloaded on your PC, never part of this project.

**[NeverSink's filter for PoE2](https://github.com/NeverSinkDev/NeverSink-Filter-for-PoE2)**
(MIT, Copyright (c) 2026 NeverSink)
- The loot filter the app writes is NeverSink's with price rules added on top. It
  is downloaded on your PC; one recorded copy is kept here for the tests.

## Data read from other sites

**[Craft of Exile](https://www.craftofexile.com/)**, with research by the
Prohibited Library community
- Which mods each base can roll, their weights, and which mod each essence adds,
  for the crafting simulator. The weights are the community's estimates.
- The site states no licence for its data. The app downloads it on your PC, at
  most once a day, and none of it is copied into this project.

**[poe.ninja](https://poe.ninja/)**: prices of currency, uniques and other goods,
and exchange rates.

**[poe2db](https://poe2db.tw/)**: the Runeshape reward list
(`crates/pricer-core/src/runeshape.rs`), and many facts about how the game works.
poe2db publishes its pages under
[CC BY-NC-SA 3.0](https://creativecommons.org/licenses/by-nc-sa/3.0/), so that
list is shared under the same terms, not under this project's own licence. It
was cut down to the names and amounts.

**[pobb.in](https://pobb.in/)**: build links.

## Libraries

- [LuaJIT](https://luajit.org/) (MIT, Mike Pall) runs Path of Building's code.
- [oozextract](https://github.com/lvlvllvlvllvlvl/oozextract) (MIT) and
  [texture2ddecoder](https://github.com/UniversalGameExtraction/texture2ddecoder)
  (MIT or Apache-2.0) unpack the game's files, read the way
  [poe_data_tools](https://github.com/adamthedash/poe_data_tools)
  (MIT or Apache-2.0) reads them.
- [egui](https://github.com/emilk/egui) (MIT or Apache-2.0) draws the windows. The
  fonts it brings are Ubuntu Light, Hack, Noto Emoji and emoji-icon-font.
- About 300 other Rust libraries, each named with its licence in
  [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).

## The game

Path of Exile 2, its art, text and data belong to Grinding Gear Games. The
pictures and fonts the app shows are read from your own installed game. The only
one kept here is a cropped screenshot of a Death Summary, for a test. This product isn't affiliated with or endorsed by Grinding Gear
Games in any way.
