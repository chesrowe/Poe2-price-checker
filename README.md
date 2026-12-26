# poe2-pricer

An all-in-one overlay for **Path of Exile 2** on Windows. It began as a price
checker and now covers trading, your build, crafting, your loot filter and your
progress, in windows drawn over the game.

> **Built with AI.** This app is almost entirely written by Claude, Anthropic's
> AI, directed and tested in the game by one player. That goes for the code, the
> tests and this page. If you'd rather not use software made that way, this
> one isn't for you, and it's better you know before you download it.

This product isn't affiliated with or endorsed by Grinding Gear Games in any
way.

## What it does

**Trading**
- **Price check:** press a key over an item to see what it would likely sell
  for, how sure that is, and the listings behind it.
- **Market:** currency and item prices with charts, favourites and alerts.
- **My shop:** which of your own listings ask too little or too much.
- **Flips:** items and currency for sale well under their usual price.
- **Stash search:** tick what you want and get the text for the game's search box.

**Your character**, with Path of Building's own calculations built in
- **My character:** your gear, skills, passive tree and stats, with a Check-up
  that lists what's wrong and how to fix it.
- **Try before you buy:** what an item, gem or passive would do to your damage
  and survival.
- **Skill rotation:** the damage of your skills used in order, on bosses or packs.
- **Optimizer and trade search:** finds upgrades for your build within a budget,
  and can tell you when one comes up for sale.
- **Ask Claude:** a chat that answers using the app's tools (needs your own
  Anthropic key, which costs money to use).

**Playing**
- **Crafting simulator:** try orbs, essences and omens on an item before
  spending real ones.
- **Loot filter:** NeverSink's filter, highlighted by current prices.
- **Waystone check:** what a map's mods do to your character.
- **Progress:** missable campaign rewards, the road to level 100, a map tracker,
  a death journal and boss kill times.

[The full guide](docs/guide.md) explains each one in detail.

## Getting started

1. Download the zip from the
   [latest release](https://github.com/chesrowe/Poe2-price-checker/releases/latest),
   unzip it anywhere and run `poe2-pricer.exe`.
2. In Settings, enter a contact email (the trade site and poe.ninja ask tools
   for one) and save.
3. For the build features, press **Sign in** under "Character import".
4. Run the game in **Windowed Fullscreen**, hover an item and press **Ctrl+D**.

You don't need Path of Building installed. The app updates itself.

## Before you use it

- It never reads the game's memory or changes the game's own files. A price
  check presses the game's own copy key once, and nothing else.
- Three optional features go further than Grinding Gear Games' rules for tools
  allow: **Travel to Hideout**, the **character import's sign-in**, and the loot
  filter's **"Reload it in the game"**. Using them is at your own risk;
  [the guide](docs/guide.md) says what each one does.
- It never asks for your password. Logins happen on Grinding Gear Games' own page.

## Credits

This app stands on other people's work:

- **[Path of Building Community](https://github.com/PathOfBuildingCommunity/PathOfBuilding-PoE2)**:
  every build number. The app runs all of Path of Building behind its own windows.
- **[Exiled Exchange 2](https://github.com/Kvan7/Exiled-Exchange-2)**, itself built on
  [Awakened PoE Trade](https://github.com/SnosMe/awakened-poe-trade): the item
  and mod data, and how items are read and searched for.
- **[MrW Overlay](https://github.com/kadircelebi/mrw-overlay-poe2)**: the loot
  filter's price rules, and how a price check picks the mods that matter.
- **[Craft of Exile](https://www.craftofexile.com/)**, with the Prohibited
  Library's research: the crafting simulator's mod weights.
- **[NeverSink](https://github.com/NeverSinkDev/NeverSink-Filter-for-PoE2)**: the
  loot filter ours is built on.
- **[poe.ninja](https://poe.ninja/)**: market prices.
- **[poe2db](https://poe2db.tw/)**: game facts and the Runeshape reward list.

[CREDITS.md](CREDITS.md) says exactly what came from where and under which
licence. Path of Exile 2, its art and its data belong to Grinding Gear Games.

## For developers

Rust; everything but the overlay itself runs on any OS.
[Building and testing](docs/guide.md#building-and-testing),
[command line](docs/guide.md#command-line), [the original design](docs/spec.md),
[the project's rules](CLAUDE.md).
