# Item fixtures

Clipboard text of items, as the game's advanced copy (Ctrl+Alt+C) gives it.

- `ee2_*.txt` are copied unchanged from Exiled Exchange 2's parser tests
  (`renderer/specs/Parser/items.ts`, MIT, commit `cca30662`): real copies,
  except one edit: `ee2_meta_skill_gem.txt` was Mirage Archer, which left
  EE2's item list (and the game's) in the 2026-12-15 refresh, so its name
  line now says Cast on Freeze (still a meta gem); the rest is unchanged.
- `currency_exalted_stack.txt`, `unique_corrupted_headhunter.txt` and
  `rare_jewel_multiline_stat.txt` are **hand-written** to cover a currency
  stack, a corrupted unique with flavour text and a stat that spans two lines.
  `unidentified_unique_ring.txt` (an unidentified unique Gold Ring) and
  `unique_andvarius.txt` (one the stand-in poe.ninja prices, for the harness)
  are hand-written too.
  `rare_blood_mantle_cuirass.txt` is hand-written from a screenshot of the
  user's game (2026-12-19; the mods' names are made up, their lines, tiers
  and ranges are the item's): an item the full search priced at 42.5 ex
  while thousands sell at 1 ex, the case for top mods (`pricer_core::quick`).
  `rare_ruby_ring.txt` and `rare_cultist_gauntlets.txt` are hand-written for
  the harness suite (`scripts/harness/`): a ring and gloves to set against
  the gear of `fixtures/pob/build.xml`.
  `magic_low_level_dagger.txt` (a Glass Shank of Success, item level 3) is
  hand-written from a screenshot of the user's game: a campaign item the
  panel should call worthless, not price-fixed.
  `rare_es_chest_low_quality.txt` (a Silk Robe at 5% quality with 80% local
  increased Energy Shield) is hand-written for the energy shield filter at
  20% quality: the trade site scales by quality alone, ignoring the item's
  own "increased" (checked live on 2026-12-14), so its minimum is 319.
  `craft_magic_iron_ring.txt` (an Iron Ring "of the Brute", +6 Strength)
  is hand-written for the crafting simulator's harness script: its mod is
  the game's 1.0 Strength1 (5 to 8).
  `craft_normal_iron_ring.txt` (a Normal Iron Ring) is hand-written from
  it for the Orb of Chance's harness script.
  `waystone_dangerous.txt` is hand-written from `ee2_rare_map.txt`, with one
  of each kind of mod the waystone check works out (`map_effect`).
  Their layout follows the real copies, but they should be replaced with real
  copies from the game when someone is at it (M5's checklist).
- `kalguuran_skill_gem.txt` and `kalguuran_support_gem.txt` are
  **hand-written** (no real copy of a Kalguuran gem was at hand).
