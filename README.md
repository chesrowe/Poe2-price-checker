# poe2-pricer

A Windows overlay for Path of Exile 2, in Rust. It started as a price
checker (press a hotkey over an item and see what it's worth) and has grown
into a companion for the whole game: the market, crafting, your character's
Path of Building numbers and the campaign, each in a window drawn over the
game in the game's own look. A command line runs the same code on any OS.
Personal use only.

This product isn't affiliated with or endorsed by Grinding Gear Games in any
way.

The original design is [`docs/spec.md`](docs/spec.md); what needs checking by
hand is in [`docs/manual-checks.md`](docs/manual-checks.md).

## What it does

- **[Price checks](#the-price-panel).** Hover an item and press the hotkey
  (Ctrl+D), or use the copy button in the game's trade market. Currency,
  stackables and uniques are priced from poe.ninja at once; everything else
  from the official trade site, with editable search filters as Exiled
  Exchange 2 builds them. The panel gives
  [an estimate of what it would sell for](#how-a-price-is-worked-out), not
  just the cheapest asking price: likely mistakes are left out, a
  better item on sale caps it, and a confidence meter says how much to
  trust it. It also marks filler mods, rates rares and bases before any
  search, names the mods that move the price, works out socketed runes and
  soul cores, flags waystone mods to avoid, compares each listing's rolls
  with yours, and keeps your recent checks. "Travel" by an instant-buyout
  listing takes you to the seller's hideout to buy it.
- **[Market at a glance](#market-at-a-glance).** Every poe.ninja exchange
  category in tabs, with weekly charts, a search over all of them,
  favourites, a currency converter and alerts when a favourite's price
  moves.
- **[Loot filter](#loot-filter).** NeverSink's filter with poe.ninja's
  prices on top: drops worth your threshold stand out, cheaper ones are
  hidden or dimmed, with your own show/hide groups and value tiers, kept
  up to date while the app runs.
- **[What should I do with this item?](#crafting-what-should-i-do).** Bring
  an item to the Crafting window and it tells you, one numbered step at a
  time, what to use on it to make the most money within what you want to
  spend, and reads each roll from your price check key.
- **[Crafting simulator](#crafting-simulator).** Open any normal, magic or
  rare item from its price check, or start from any base, and craft on it: orbs of every tier,
  omens, essences, corruption, sockets and desecration, with the game's own
  modifier tiers and levels and Craft of Exile's weights. Pick each outcome
  or roll it, undo, and see what the result would sell for.
- **[Path of Building, built in](#path-of-building).** The app runs PoB's
  own calculations from its own kept-updated copy (no install needed) on
  the character you're playing, imported from your GGG account and
  switched automatically when you change character. That gives every
  price check "what it does to your DPS and life in each slot", plus
  windows for your character sheet (PoB's sidebar), its Calcs tab
  (every number broken down), its Configuration (enemy poisoned,
  bleeding, blinded, your charges and buffs...), its Skills tab (try
  gems as a plan) and its Items tab (try other gear as a plan), where to spend your
  next passive points, which support gems to use, and PoB's "Trade for
  these items" (weighted searches for upgrades, put into your build), and
  told when an upgrade within your budget is for sale.
  Planned changes are kept as a plan until you save or drop them. The
  **Check-up** window goes through all of it for you and lists what's
  wrong with your character, worst first, with how to fix each.
- **[My shop](#my-shop).** Everything you have for sale, checked against
  today's prices: what asks too little, too much or has sat too long, and
  what to ask instead.
- **[Ask Claude](#ask-claude).** A chat with an AI that looks at your
  character, tries changes and checks prices with the app's own tools. Needs
  an Anthropic key of your own.
- **[Flips](#flips).** Told when something is for sale well under what others
  ask for much the same item, and which currency costs less in one market
  than another pays for it.
- **[Stash search](#stash-search).** Tick what you want, such as waystones
  with at least 40% item rarity, and get the text that makes the game's
  own search box light them up, in your stash or at a vendor.
- **[Road to 100](#road-to-100).** Your XP an hour, the maps to your next
  level, what a death would cost you in minutes of play, and a reminder
  when no Omen of Amelioration is active.
- **[Death journal](#death-journal).** Every death, with when and where,
  and what killed you: after a death, one key takes a picture of the game's
  Death Summary and the app reads the numbers off it.
- **[Campaign tracker](#campaign-tracker-and-the-games-log).** Every
  missable permanent reward and quest item, act by act, ticked by itself
  from the game's log.
- **Looks like the game.** Fonts, tooltip frames, item pictures and
  currency icons are read from your game install (read-only). Wherever a
  window names a skill, the skill's own icon from the game's skill bar is
  drawn beside it, and an enemy debuff (Poisoned, Necrotic Poison, Shocked,
  Withered, Hindered...) gets the game's symbol for it. Every
  window has a [menu button](#the-menu-button-and-window-hotkeys) and
  optional hotkey of its own.
- **Updates itself** from GitHub releases, and shows what changed.

What it never does: it sends the game nothing but one Ctrl+Alt+C per
hotkey press, never reads the game's memory or hooks it, waits out the
trade site's rate limits as the site states them, and asks for no
password. The full rules are in [`CLAUDE.md`](CLAUDE.md) and the spec.

## Status

The original milestones (parser, queries, rate limiter, poe.ninja and
trade clients, hotkey, overlay panel) are all done and in daily use in the
game; everything listed above works today. Live search alerts are built
but [hidden](#live-search-alerts) while the trade site refuses live search
connections. The Path of Building work is ongoing: the aim is to bring
essentially all of PoB into the app, in its own windows, on the character
being played.

## Installing

Unzip `poe2-pricer-<version>-windows-x64.zip` (from a release, or made with
`pwsh scripts\package.ps1`, which builds it into `dist\`) anywhere and run
`poe2-pricer.exe`. The first run opens Settings: set a contact email (both
sites ask every tool for one) and save. For the build windows and the DPS
numbers, also press Sign in under "Character import": the app imports the
character you're playing and makes their build. Nothing else needs
installing, Path of Building included: the app fetches its own copy.

**Updates install themselves.** A minute after start, and then every 30
minutes, the app asks GitHub for the newest release (once the contact email is
set). If there is a newer one, it downloads that release's
`poe2-pricer-<version>-windows-x64.exe`, checks its size and SHA-256 against
what GitHub publishes, and puts it in place of the running exe (the old one
is kept as `poe2-pricer.exe.old` until the next start deletes it). It then
restarts into the new version as soon as no price panel, Settings or Market
window is open and no live alert is running. When it starts again, a small panel
says "Updated to version x.y.z." and lists what changed: the "What's
changed" bullets of every release since the version you had, newest first
(one request to GitHub; without a contact email it shows only a "What's
new" link). It stays up for 90 seconds once the notes are in, and as long
as the pointer is on it; its x closes it, and "Release notes on GitHub"
opens the full notes. "Check for updates", in Settings or the tray
icon's menu, asks at once, and Settings then offers "Update now". Turn the
automatic updates off with "Install updates by themselves" in Settings
(`auto_update = false`). A build run from a Cargo `target` folder is never
replaced: git and cargo update those. The folder holding the exe must be
writable for an update to install.

Releases are made by GitHub Actions (`release.yml`): every push to `main`
that changes more than docs raises the patch version (committing the bump
to `main`), tests and builds the overlay on Windows, and publishes release
`v<version>` with the zip and the bare exe (the one the updater installs). Its notes come from the merged pull requests:
"What's changed" gathers each PR's own `## What's changed` section (what a
user notices), and "Technical changes" lists every PR. To release a minor
or major version, bump `version` in `Cargo.toml` in a pull request (that
version is released as it is), or use "Run workflow" on the Actions tab
and pick the part to raise.

## Using it

### The price panel

Run the game in Windowed Fullscreen (nothing can be drawn over
exclusive fullscreen), hover an item and press the hotkey. The panel opens at
its place (drag its title row, the item's picture or name, to move it; the
place is kept) without taking the keyboard from the game. It stays until
you press its x: pressing the hotkey over another item prices that one in
the same panel. In the game's own trade market, the copy button under a
listing's picture prices that item too, with no hotkey: whenever the game
puts an item's text on the clipboard by itself while it's in front (that
button, or Ctrl+C over an item), the panel prices it
(`price_copied_items`, "Price items copied in the game" in Settings; the
clipboard is only read). Clicking it (a tick, a
button, a tab) keeps it open when the pointer leaves, and still leaves the
game the keyboard; only typing in a box (a min or max) takes it, and it goes
back to the game as soon as you click anything that isn't a box. As in EE2 ("smart initial search"), a rare or magic item or a gem
isn't searched straight away: the panel shows its Search filters and a Search
button, so a glance at one costs no trade requests. Uniques, unidentified
items, charms, normal bases and Kalguuran gems (skills and supports: "Remnants of Kalguur", "Runic Infusion") are searched at once, and poe.ninja's prices (currency,
stackables, most uniques) show at once as before. `wait_for_search = false`
searches everything at once; the `check` command always searches.

The filters sit in a "Search filters" section, closed for each item checked
(open it to change them; it stays open while you search that item again).
Above the stats, the section has the item's own filters: its base (off: the
whole item class), item level, quality, rune sockets, gem level and
corruption, each with a checkbox and a minimum. Below them are the listing
status (instant buyout, instant or in person, seller online, any), how
recently it was listed, and the currency of the price. Change any and press
Search. Rares and other gear search pseudo totals where they have them, in
place of the mods they add up, which are listed unticked below them. As in
EE2, total elemental and chaos resistance and total life start ticked; total
mana and the attribute totals are listed unticked (their mods stay ticked),
and so is chaos resistance from a rune alone. "+# total to all Attributes"
adds up "to all Attributes" mods; as in EE2, an item with all three single
attribute totals keeps it only when the three are equal (then the three go). A poe.ninja price shows its change over the last
7 days, with a small chart. For currency, runes and other stackables,
"Bulk offers" asks the trade site's bulk exchange (one request, only when
pressed): what sellers ask in exalted, divine and chaos, cheapest per item
first, with the size of one trade, their stock and whether they are online.
"min stock" under them (EE2's stack-size filter) keeps to sellers with at
least that many; "Ask again" asks with it (`check --bulk --min-stock N`). The tray icon's menu has "Price the clipboard", the app's windows
(all but the crafting simulator), Settings, Reload data, the logs folder,
Check for updates and Quit; Settings also has a box to price pasted item text without the
game.

Filler mods are marked "filler" in the panel and start off in the search:
light radius, attribute requirements, low life or mana per enemy killed
(under 29 life or 15 mana: tiers 5 to 8 of 8; better rolls are real
sustain while mapping and are searched like any mod), flat
stun threshold, flat thorns damage, knockback, and shorter freeze, shock,
chill, ignite, poison or bleeding on you. They rarely add to a price, and
searching for them only narrows the listings (an item with a better mod in
that slot would be missed). They don't lower a price either: what they cost
is the affix slot. Their rows have a faint red band, and hovering one (or
its mark) says why, and which omen and currency could take it off: an Orb
of Annulment with an Omen of Sinistral (prefix) or Dextral (suffix)
Annulment, and on a rare also a Chaos Orb with the matching Erasure omen, or
a Chaos Orb with an Omen of Whittling. It gives the odds (1 in the number of removable mods
on that side), with each omen's and orb's icon from the game's files,
warns when the mod shares its slot with another line (a
hybrid, which would go too), and says when nothing can remove it (a
corrupted or mirrored item, a unique, a fractured mod, an implicit, a
rune's).
Tick the filter to search for it anyway. Their tier badges are grey, as a
top roll of one is worth no more.
The list is `pricer_core::filler`, kept short: mods some builds pay for
(accuracy, mana regeneration, charges, ailment threshold) aren't on it.

**Top mods.** A magic or rare item that can still be changed is searched by
the few mods its price hangs on, not by all of them (`quick_mods`, on by
default; the idea and its table come from mrw-overlay-poe2, MIT). Each mod
gets a worth out of 10, what buyers pay for it at its best tier (+skill
levels, extra projectiles and movement speed 10, spirit 9, rarity 8, a
resistance 5.5, strength 3.5, light radius 1...), less a tenth for each
tier below T1. The best four worth 3.5 or more are ticked (the best one
alone if none is). A weapon's DPS counts as one of them and stands in for
its damage lines; an armour piece's best defence stands in for its defence
lines; a pseudo total (resistances, life) is worth its best part plus a
third of each other. Everything else stays listed, unticked. Fewer mods
find more listings, so the price rests on more of them and the second and
third searches (below) are needed less often, which keeps clear of the
trade site's rate limit. "Search all mods" searches again with every mod
that isn't filler, as before; "Search top mods" goes back. Every mod in
the Search filters shows its worth beside it (gold from 7, grey under 3.5),
and a line above them, "Searching by:", names what a top-mods search asks
for, with each mod's worth, so they show without opening the filters. Corrupted,
mirrored, sanctified, fractured and unidentified items, uniques, waystones,
flasks and charms keep the full search.

A magic or rare armour piece gets armour, evasion and energy shield
filters, on, at 20% quality as the trade site compares them (EE2's rule: a
lower quality is scaled up to 20, never down, and a corrupted item keeps its
own). A weapon's physical DPS filter is at 20% quality the same way, each end
of its damage scaled and rounded, as the site's own number is (elemental DPS
is as it is). A magic or rare item that can still be crafted on (not corrupted,
mirrored, sanctified or unidentified) gets "N Empty Prefix Modifiers" and
"N Empty Suffix Modifiers" filters for the room it has (EE2's "has empty
prefix/suffix"): off at first, ticked they find listings with at least one
open. Each stat filter shows its mod's tier as EE2 does: "T1" (the best)
filled yellow, "T2" outlined yellow, lower tiers grey; waystones and tablets
show none. Hover a listing to see that item: its properties, its mods with
their tiers (`P8` a prefix of tier 8, `S3` a suffix; tiers 1 and 2 in
yellow), the seller's note and whether they are online.

Each listing row has a dot by its age: blue for an instant buyout, green for
a seller online, orange for one away (AFK), red for one offline. Searches ask
the trade site for one listing a seller (EE2's "collapse listings"), so each
fetch reaches more sellers; untick "one a seller" (or set
`collapse_listings = false`) to see repeats, where "×3" means the seller
listed it three times at that price. When most listings are in person and
ask a token price in some lesser currency, one worth less than a divine
(price fixing), a red line says so, with a button that searches exalted and
divine prices only. Instant buyouts are never called price fixing: anyone
can buy them at the price they ask.

**Travel to Hideout:** an instant-buyout listing has a "Travel" button at
the end of its row (and so do the Trader's picked listing and the build
optimizer's bought rares). It does what the trade site's own "Travel to
Hideout" does: your character, in the running game on the same account, is
sent to the seller's hideout, where you buy the item from their shop. The
trade site does this only for a logged-in account. The first press opens a
small browser window on pathofexile.com: log in there, and it closes by
itself. The app never sees your password, only the session (POESESSID) the
site gives once you're in. When the site stops taking that session, the
next press opens the window again; if the site still remembers you there,
it closes without asking. Then press Travel once more. Settings has the
same "Log in to pathofexile.com" button, under "pathofexile.com session".
The window needs Microsoft Edge WebView2, which Windows 11 has.
GGG's terms don't allow giving the session to tools, and
GGG has reportedly locked an account over a tool that travelled this way:
your account, your call. Each press sends three requests, all with the
session: a search for that listing alone, a fetch of it (the site gives
the travel token only to a logged-in fetch) and the press itself. Price
checks' own searches stay anonymous. When the site says the item is in
demand, the button turns into "Travel anyway?", as the site's page asks;
only that second press travels anyway. A listing that has sold meanwhile
says so ("search again").

An item with rune sockets gets a "Sockets" section: how many it has, how
many are empty, and which runes, soul cores, idols or abyssal eyes sit in
them, each with poe.ninja's price of one (hover a name for what it does in
that item). The game's copy names no socketable, only the lines they add
(with the same stat from several summed into one), so they are worked out
from those lines: the fewest socketables that add up to them exactly, the
same one repeated before a mix ("likely" when another set fits as well),
and never more of one than the game allows: most named runes, soul cores
and idols say "Limited to: 1", which is per character (two Panther Idols
can't be worn at all), and some share a limit ("1 Ancient Augment"); the
list is Path of Building's (`data/pob/augment_limits.json`). The build
optimizer, the Items window's socket picker and the crafting simulator
keep to the same limits: one already worn elsewhere is greyed out, with
the reason on hover. The tree window's jewel picker does the same for
jewels "Limited to" a number (Grand Spectrum's 3; every Timeless jewel
sharing "1 Historic"), which Path of Building would switch off. Those rune lines' filters start off, since the same socketables can be
bought and socketed into any listing, and a weapon's physical DPS minimum
leaves out their "increased Physical Damage" (a listing without them
lacks it); a rune line no socketable explains is
said so and stays a search term. `check` prints the same as `sockets:` and
`socketed:` lines. The list of socketables and their effects is EE2's
(`data/en/items.ndjson`).

**First look at rares:** before any trade request, a rare piece of gear
(weapon, armour, jewellery) gets a verdict from its mods' ratings (the
same ones top mods searches by): "Worth a search" (green) or "Probably
trash" (red), and why ("+241 total maximum Life (6.5), defence mods
(3.5)", "rated 6.4, under the 10 a search needs: ..."). The mods top mods
would search (rated 3.5 or more, the best four) are added up: a total of
10 or more, or one mod rated 6.5 or more, is worth a search. Each weapon
damage line counts on its own here, not the weapon's DPS. +3 skill levels
or 30% movement speed is a search at any rating; boots under 25% movement
speed are trash unless three rated mods carry them (`pricer_core::triage`).
It needs the advanced copy the hotkey makes (tiers); once searched it
stays, small, beside the price. `check` prints it as `first look:`.

**Good bases:** a normal item is priced at once as a base: its base type at
your item level or more, with no mods, among normal listings only (a magic
or rare one on that base asks more for its mods). The panel says "Good base: worth
about 39 ex to crafters" (green) when that is `good_base_min` exalted or
more, "Ordinary base (about 3 ex): fine to vendor" when less, and "Nobody
lists this base at this item level" when no one does. A magic item gets a
"Price as a base" button that runs the same search, mods off.

**Unidentified uniques:** an unidentified unique lists the uniques it could
be (every unique on its base, from EE2's item list) with poe.ninja's price
for each, dearest first ("not on poe.ninja" when it has none), above the
usual search, which now looks for unidentified ones: what it sells for as
it is. `check` prints them as `could be:` lines.

**What moves the price:** after a trade search, the panel names up to four
mods the dearer listings have and the cheaper ones don't, with how much
more those listings ask ("Listings with it ask 3.1x as much (4 of 10)").
It compares the median asking price of the listings with each mod against
those without, over the listings already fetched (no extra request), and
needs at least six. A mod your item has but the search left out is marked
"yours", with "Search with it" to turn its filter on and search again; one
it lacks ("not on yours") explains why some listings cost more. It's a
lead, not proof: a mod can ride along with what really sets the price.
`check` prints them as `driver:` lines.

**Thin markets:** a poe.ninja price that stands on little trading gets a
warning under it: a unique with fewer than 5 listings ("Only 4 listings on
poe.ninja: the price may be off"), or a stackable traded less than half a
unit in poe.ninja's window (its volume divided by its price; "Rarely traded
lately"). Hover it for the button that checks what sellers ask now: "Search
exact rolls" for a unique, "Bulk offers" for a stackable. In Market at a
glance, such rows' prices are grey.

**Waystone check:** a waystone's panel starts with its mods, marked "avoid"
(red) or "want" (green) from two lists in the config, and a summary ("2
mods to avoid"). Which mods are dangerous depends on your build, so the
lists are yours: click a mod's mark to move it (none, avoid, want), and the
change is saved. A hybrid is marked as one mod. The starting lists,
checked against current guides (Maxroll, Exiled Bench, ExpCarry and the
official forum), avoid less recovery of life and energy shield, -max
player resistances, Temporal Chains, elemental penetration and more
monster crit chance, and want more rare monsters. In the config they're `waystone_avoid` and
`waystone_want`: each mod line with its numbers as `#`.

**You in this map:** with your character in the app, the waystone check also
shows what the map does to you, by Path of Building's calculation: the biggest
physical, elemental and chaos hits you survive in a map without mods and in
this one, your effective hit pool, life regeneration, leech and energy shield
recharge when they change, how many monster hits crit, and how much longer
kills take. Under each mod is what it does on its own, and the few that hurt
your character most say "Hurts you". A hit is measured as the monster would
deal it without the map's mods. It never says whether to run the map: what a
particular monster hits for isn't known. Mods with no number say so in words:
curses (the waystone doesn't say how strong; for Elemental Weakness you see
your spare resistance), ground effects, extra projectiles, monster speed,
poison and bleeding, "Armoured" and "Evasive". A broken armour line says
what's left with all your armour broken, and isn't in the total. From the
command line: `poe2-pricer waystone --file item.txt`.

**Links out:** the panel's title row links the item to poe2db (mods, tiers
and weights) and the Path of Exile 2 wiki: a unique's own page, gear's base,
a currency's or gem's own. Each link lights up under the pointer.

**Recent checks:** the last 50 items you priced, newest first, are kept
(in `history.json` in the cache folder, so they last between runs) and
listed in Market at a glance's last tab, "Recent checks": when, what, and
the price found (the estimate and its fair price, poe.ninja's price, or the
lowest listing). "Check again" prices one anew; "Clear" forgets them all.
Checking an item again replaces its old entry. A price that comes after its
panel closed is still kept. "Price as a base" on a magic item isn't kept
as the item's price (it is the base's); an item with no mods to search by,
such as an unidentified one, is kept at its base's price.

**UI scale:** "UI scale" in Settings (`ui_scale_pct`, 50 to 300 percent)
draws the panel, the Settings, Market at a glance, the menu button, and the
crafting simulator bigger or smaller, text, buttons and pictures alike, on
top of Windows' own display scaling. It applies when you press Save. The
menu button stays where you put it; a window already open keeps its size
until you resize it. What is wider than its window then scrolls across (a
scroll bar along the bottom, or Shift and the wheel), and the panel is never
wider than the screen it is on.

### How a price is worked out

How `check` prices an item: currency, stackables, uncut gems and lineage
supports come from poe.ninja's exchange overviews, and uniques from its unique
overviews, when poe.ninja tracks the league and has the item. Everything else,
and anything poe.ninja lacks, is a trade search (filters as above, defaults as
Exiled Exchange 2 sets them): one search, then fetches of 10
listings until they come from 10 sellers (at most 100 listings). An
instant-buyout search that finds fewer than 5 is sent again as "instant buyout
and in person", and a search that finds nothing is tried once more without its
lowest-tier mod (a stat summed from two mods then asks only for the other
mod's share; mods without a tier, an implicit too, go before a pseudo total,
and a retry that would leave only the base's implicit isn't sent).
Listing prices are converted with poe.ninja's currency rates into
`display_currency` (divines once a price is worth one), and each seller is
shown once, at their cheapest. A repeated check within 10 minutes sends nothing.

Each listing is marked against your item's rolls, over the stats the search
used: **better** (some higher, none lower), **worse**, **mixed** or **same**
(within 2%). Its tooltip lists each stat, theirs against yours; a stat rolled
twice (two "+# to Armour" mods) is compared as one total, as are pseudo
totals and weapon DPS. A cheap listing marked "worse" is cheap for a reason.

The headline is an estimate of what the item would sell for, since the
trade site shows asking prices, not sales:
- **Listings that aren't real prices are left out** (dimmed, "not
  counted", the reason in their tooltip): in-person token prices in a lesser
  currency when most listings look price-fixed (an instant buyout counts in
  any currency); the cheapest few when the next one
  up is at least three times dearer (likely a mistake), as long as three
  listings stay above and they were listed under an hour ago (a cheap
  listing that has stayed up longer is what the market asks, and counts);
  and a currency poe.ninja has no rate for.
- **A better item on sale caps the price:** a listing on instant buyout
  whose rolls are at least yours on every stat searched, up for at least
  an hour, is never left out (anyone can buy it now), and the estimate is never above its
  price: nobody pays more for yours. The line under the price then says
  "a better one on sale for ...".
- **A worthless item isn't price fixing:** a low-level item (item level
  under 45, not a unique) whose listings mostly ask the least anyone asks
  (2 exalted or less) is called worthless ("Vendor it"), and those cheap
  listings are its price, counted, not left out. So is any item, at any
  level, that at least three sellers (and a third of the listings) offer
  for one Transmutation or Augmentation, or less: nobody wants it. Price
  fixing is an in-person listing's token amount of a dearer currency (a
  regal, an annul).
- **Worth an exalted or less is worthless too:** in the endgame an item
  whose estimate is 1 exalted or less never actually sells, so the panel
  says so ("Vendor it"). Not when the estimate is only "at least" (a stat
  was dropped to find listings).
- **A worthless item shows no price:** where the worth would be, the panel
  says "Trash" (and `check` says `worth: Trash`); the lowest asking
  price and the reason stay below it.
- **The ten cheapest that are left are weighed:** instant buyout counts
  most, then a seller online, away, offline; a listing from today counts
  more than one weeks old; and a listing whose rolls are like yours counts
  more than one far from them, better or worse (20% off on average counts
  about 0.6 as much, 50% off 0.4).
- **"worth"** is their weighted median; **"sells fast at"** is their
  weighted lower quarter, about the second-cheapest.
- **The confidence** (high, medium, low) falls with fewer than six sellers,
  prices far apart, mostly old or offline listings, listings mostly unlike
  yours, a search widened to
  in-person listings, price fixing, or a stat dropped to find anything (then
  the item is worth "at least" that, as the listings are lesser items). It
  shows under the price as a meter (one bar low, three high), with how many
  sellers it rests on ("7 sellers"; "6 sellers, all asking 45 ex" when
  they all ask the same), so a thin market is plain at a glance. (Not a
  range of asking prices: items sell at the low end, and a range would
  read as what sells.) The main reason shows beside it,
  the rest on hover. `check` prints the same line.
The trade site's rate limits, as its answers state them, are kept in the
cache's `trade/rate_limits.json`, so a `check` or `preview` run straight after
another knows what the last one used, and a penalty the site gave is waited out
by the next run too. Programs running at once on one cache folder (a `check`
while the overlay runs) read it before every request, so each counts the
other's requests and stops at the other's 429; poe.ninja's hourly budget
(`ninja/budget.json`) is shared the same way. A 429 on a fetch stops live
alerts' fetches too, and the other way round: the site counts them as one. The app keeps a tenth under each of the site's limits (at
least one request), so a request counted differently (the trade website opened
in a browser counts against the same limits) can't earn a penalty, which lasts
minutes. Each request counts from when its answer came, not when it was sent,
so a slow answer can't make the next request early. The log has a "trade
search" line per check with the requests it sent. Two waits can show: "Rate limited, try again in N s" is the app pacing
itself (nothing was sent, the site is fine); "The trade site blocked requests
... nothing is sent for N s" is the site's own penalty, logged with everything
the site said about its limits. A Search that is refused or fails says so
above the filters, which stay as you left them (with the listings found
before, or poe.ninja's price after "Search exact rolls"), so Search can be
pressed again once the wait is over.

### The menu button and window hotkeys

While the game is in front (or one of the overlay's
own windows is), the overlay shows one small button on top of the game, the
game's own menu button (three bars); it hides when you switch to another
program. Drag it anywhere (where it is left is saved in the config). It
doesn't take the keyboard from the game. A click opens a list of the app's
windows: Market at a glance, My character, Upgrades, Crafting,
Progress, Ask Claude and Settings. A row opens its window, or closes it when it is open (the row is
lit then); a click anywhere else closes the list. Untick "Show the menu
button" in Settings (`menu_button`) to hide it. Each window can also have
its own hotkey (Settings, "Window hotkeys", e.g. Ctrl+M for the Market):
it opens and closes that window, and shows on its row. The app takes these
keys only while the game or one of its windows is in front, so they don't
reach the game then but work as usual in other programs; one that is the
price hotkey's or another window's is refused. The tray's menu opens the
same windows.

**Windows with tabs:** screens that belong together share one window.
My character has everything about the character you're playing: Check-up,
Items, Skills, Passive tree, Skill rotation, Configuration, Calcs,
History, and Notes and share, with the character's stats beside whichever is shown.
Upgrades has Optimizer and Trade for items. Progress has the campaign and
what the game's log tells of your maps, deaths and bosses. Settings has the
loot filter beside the app's settings. The menu opens a window on
the tab it was left on; a tab's own hotkey opens it on that tab, moves an
open window to it, and closes the window when that tab is showing. The
small arrow on the current tab lifts it out into a window of its own, to
see both at once; closing that window (or its "Put back" button) puts the
tab back. A search goes on while you look at another tab or close the
window: its tab and the menu's row say "working", then "ready".

### Market at a glance

"Market at a glance" in the menu button's list (or
the tray's) opens a window with the rates between divine, exalted
and chaos, and a tab for each poe.ninja exchange category: Currency, Omens,
Soul Cores, Runes, Essences, Abyss, Forgemarks (Forgemarks & Bloodmarks),
Breach, Delirium, Expedition, Fragments, Idols, Uncut Gems and Verisium, plus one for Runeshape rewards (below). Each lists what one of an item is worth,
dearest first, with its icon, its change over the week and a small chart of
it, and a box filters by name. A tab asks poe.ninja once when first shown and
again when its answer is an hour old (answers are kept on disk, as for
prices). The tray's "Market at a glance" opens it too. The gear in the window's title bar (the game's own options icon)
opens the Settings, so they are a click away without leaving the game.

**Favourites and the converter:** every row in Market at a glance has a
star; starred rows (from any tab) are listed together in the first tab,
"Favourites", and kept in the config (`market_favourites`). Under the key
rates, a converter turns an amount of one thing into another: any two of
the main currencies and the rows of the tabs loaded so far ("3 Omen of
Light = 384 exalted"), with "swap". It uses the prices already fetched, so
it costs no request.

**Searching long lists:** any drop-down list of 12 or more choices (the
converter's currencies, Path of Building's options, the build's items,
skills, runes and jewels, the optimizer's goals, the Trader's listings)
opens with a search box at the top. Just start typing: only the rows with
every word typed stay (in any order, ignoring case and punctuation, so
"hinekoras" finds "Hinekora's Lock"), and Enter picks the first one.

**Uncut gems by kind:** the Uncut Gems tab lists spirit, skill and support
gems apart, each under its heading and dearest first within it.

**Runeshape rewards:** the Runeshape Rewards tab prices what the game's
Runeshape Combinations page offers (Sagas, currency, runes, alloys and
fluxes, uncut gems, Kalguuran gems) in one list, dearest first, so you can
see which is worth making. Rewards are named as the page names them, and a
stack is priced whole ("10x Divine Orb"). The buttons above the list show
one kind alone. Random uniques and random currency are left out, having no
one price, and rewards poe.ninja doesn't list are named under "with no price
on poe.ninja".

poe.ninja lists only Olroth's two of the Kalguuran skills and supports
("Rain of Blades", "Runic Infusion"), so the app looks the others up on the
trade site itself: one gem a minute in the background, from when you first
open the tab (about half an hour for all of them). For an hour after you
last had the tab open, prices over three hours old are looked up again, the
dearest first; otherwise once a day, for as long as you have opened the tab
in the last week or starred one of its gems. A price still waiting its turn
says how old it is ("17h old"). A price is the cheapest instant buyout's, at any gem level; it
is greyed when few are on sale or the next one asks far more, so it may be
off. Prices are kept between runs.

**Search:** the box under the tabs searches every tab at once: type part of
a name ("omen", "rune") and the rows of every tab that hold it are listed,
each with the tab it is on, then any recent checks that match. Tabs not
loaded yet are asked of poe.ninja one at a time while you search (each at
most hourly, as when you open it). Clicking a tab, or emptying the box,
goes back to that tab.

A Market at a glance tab keeps its last prices while it is refreshed
("refreshing...") and when a refresh fails (it says so, and asks again
later), so favourites and their price moves don't blink out.

**Price-move alerts:** the overlay keeps each favourite's price as of when
you last looked (`alerts.json` in the cache folder) and, while it runs,
looks at your favourites' tabs again every hour (one poe.ninja request a
tab an hour, the same answers the window uses). A favourite that moved
`alert_move_pct` percent or more either way (default 15; 0 turns alerts
and the hourly look off) is listed at the top of Market at a glance,
"Price moves since you last looked", and the menu button (and its Market
row) shows how many in a red dot. "Seen" clears them: today's prices become the new mark. A
newly starred row starts from its price then. Prices are measured in your
display currency, so the divine's own moves don't flag every favourite, and
a new league starts every mark again (so does the first run of this
version: marks saved before it had no currency).

### My shop

The Market window's **My shop** tab lists everything you have for sale on
the trade site, the ones worth changing first:

- **Too cheap, too dear, or sitting too long** (up three days or more and
  still above what buys fast), each with a price to ask instead. The price
  is changed in the game, in your shop tab: the app only looks.
- **Compare** opens the trade search the item was priced by, and **Price
  again** prices it now.
- An item the trade site won't search for says why, and the others go on.
  "Worth roughly" means the prices found are few, far apart, or cut short
  (the site stops counting at 10,000 matches); "Can't tell" means they are
  too rough to call your price good or bad.
- **Did these sell?** When an item leaves your shop, the tab asks. A
  **Sold** is kept as a real sale; from five sales on, the prices suggested
  here move towards what your items really go for. (The price panel's own
  numbers don't change.)

It finds your shop by the account you're signed in to GGG with (Settings,
"Character import"), or asks for your account name, like `Name#1234`. The
search is a public one, so it needs no password or session, and works while
you're offline. An item just put up can take a few minutes to show.

It is slow on purpose, as it shares the trade site's limits with your price
checks: only while the tab is open, the shop is read at most every 15
minutes by itself, and one item is priced each half minute, the dearest
first, each good for 12 hours.

### Flips

The Market window's **Flips** tab finds things to buy and sell on.

**Items to buy.** Tick "Tell me when something is for sale too cheap", set the
most you'd spend on one item and the least it must make (1 divine to begin
with). While the game is open, the app looks at the trade site every minute
or two, mostly at rares, since those are priced by eye and easy to get wrong;
now and then at a unique or a lineage support gem. A note comes up at the top
of the game's screen when it finds one, in town or your hideout only, with
**Travel to hideout** on it.

- Only instant buyouts are looked at, and a find counts only when several
  similar items from other sellers ask clearly more. What they ask is shown
  beside it: point at a price to see that item's mods, and at the find to see
  its own, before you travel.
- "Sell for" is a little under the next cheapest one.
- For its first hour or two it is mostly learning how good a ring, a belt or
  a bow has to be before anyone pays for it, so finds are fewer at first (and
  again after you change the limits).
- Plain bases and consumables are left out: bots buy those within seconds.
- Your own price checks always come first: a look is only made when the trade
  site's limits have room to spare for it.
- **x** puts a find away; the rest stay listed for two hours.

**Currency exchange.** What costs less in one currency than another pays for
it (such as an omen bought with exalted and sold for divines), and what
trades well off its average for the week. A gap that is only there because the
divine has just risen or fallen isn't listed. The rates are poe.ninja's, up to an
hour old: check them on the exchange in the game, which also takes a fee in
gold.

For agents: `poe2-pricer flips --spend "5 divine" --looks 4 [--json]` and
`poe2-pricer flips --currency`.

### Stash search

The Market window's **Stash search** tab writes text for the search box the
game has over your stash and over a vendor's window. Pick what you want,
press **Copy**, click the box in game and press Ctrl+V: what matches lights
up. The app never types it into the game itself.

- **Waystones:** the lowest tier, and the least Item Rarity, Pack Size,
  Monster Rarity, Monster Effectiveness and Waystone Drop Chance ("any"
  leaves one out). It starts at 40% item rarity.
  - **Leave out the ones with a mod you avoid** and **Only the ones with at
    least one mod you want** go by the marks of the price panel's waystone
    check. Add to or take from either list here or there; it is the same
    list. The panel's "Find waystones in your stash..." opens this page.
- **Gear and vendors:** movement speed, life, resistances, attributes, skill
  levels and more, each with the least you'd take, and whether an item needs
  any one of them or all.

The game takes 250 characters. The app shortens the words it searches by
when they'd be too many, and says so if it still doesn't fit. A mod is
looked for by itself: the box can't add up two resistances. Unidentified
waystones show no mods, so avoiding a mod doesn't leave them out.

### Loot filter

The **Loot filter** tab of Settings sets up a loot filter for the game:
[NeverSink's filter](https://github.com/NeverSinkDev/NeverSink-Filter-for-PoE2)
at the level you pick (Soft to Uber Plus Strict), with price rules of the
app's written on top from poe.ninja's prices. The rules are ported from
[MrW Overlay](https://github.com/kadircelebi/mrw-overlay-poe2)'s loot filter.

- **Worth at least** (default 10 ex, or in chaos or divines): currency,
  omens, runes, soul cores, essences and every other stackable worth that
  much get a strong highlight in their category's colours (a gold border and
  star for anything worth a divine), as do unidentified uniques whose base
  can be a unique worth it. A stack of something cheap is highlighted once
  the stack is worth it (20 splinters). Divine Orbs always get their own
  spotlight. Cheaper drops are **hidden**, **dimmed** (small and grey), or
  left to NeverSink. Exalted Orbs are never hidden for their price (hide
  them in Currency below if you like), and a unique's base is hidden only when every unique on
  it has a few listings on poe.ninja.
- **Valuable bases:** normal, magic and rare gear with extra sockets or
  21%+ quality ("exceptional") worth more than the threshold gets a cyan
  highlight with a beam; cheap ones are hidden or dimmed with the rest (only
  on a recent price with enough listings), and unpriced ones are shown.
  Their prices come from the scan MrW Overlay's servers publish every 6 hours
  (checked at most hourly, no trade searches of yours). When that is
  missing or days old, the app runs its own scan instead, at most once a
  week, one trade search and one fetch a minute in the background (a couple
  of hours), and the window shows its progress.
- **Currency:** every kind (currency orbs, essences, runes, soul cores,
  omens, catalysts, distillates, fragments...) can be set to **By price**
  (the threshold decides), **Show all** (cheap ones shown too, in their
  kind's colours, even where NeverSink's stricter levels hide them) or
  **Hide all** (valuable ones too). Open a kind to set single currencies
  the same way (Lesser Jeweller's Orb: Hide; **Default** follows its
  kind); a single one's choice beats its kind's. The list fills in once the filter has been written. Gold has
  its own switch.
- **Drops:** unidentified rares from a tier, rare jewels, waystones from a
  tier, uncut gems and uncut support gems from a level (each "Off" leaves it
  to NeverSink, "Hide all" hides them, and a tier or level hides everything
  below it; a low-tier rare still shows if it has extra sockets, 21%+
  quality or something else worth a look, and identified rares are left to
  NeverSink), gear with quality, pinnacle keys,
  NeverSink's exotic bases and mods kept above every hide, and a strict
  "hide every other normal, magic and rare equipment" (exceptional bases with
  extra sockets or quality are still shown).
- **Your character's gear:** "Hide white and blue gear your character
  can't use" hides normal and magic armour of a defence your class doesn't
  use (a Shadow keeps evasion and energy shield bases, so armour and its
  hybrids go) and weapons you don't wield. It follows the character you're
  playing: the class and the weapons in its build (every
  weapon set), read again when they change, so it works for any class
  and switches with the character you play. Tick more weapons to keep (a
  trap you mean to use): each character keeps its own. Or switch
  following off and pick a class. Rares,
  uniques, valuable or exceptional bases and anything your groups or lists
  show are never hidden by it.
- **Your groups** (up to 12): show or hide items by name (a base, a unique,
  `Utility Belt|nonunique` to leave Mageblood alone, `Simulacrum
  Splinter|x15` for stacks of 15), or "Worth at least" a second, higher
  threshold with a look of its own (1 divine and up, say).
- **Lists:** always show (plainly, never hidden) and chance bases (normal
  ones shown, for an Orb of Chance).

Each look is shown as the game would draw that drop's label. Tick **Write
the filter** and it is written to `Documents\My Games\Path of Exile 2\
<name>.filter` (default `poe2-pricer`), and again every few hours (Update
every, default 4) and a moment after any change, while the app runs. Then,
in the game, pick it once in Options > Game > Item Filter. With **Reload it
in the game** on (the default), the app makes the game read each new filter:
once the next loading screen ends, while the game is in front, it types
`/reloaditemfilter` into the chat (as MrW Overlay does). This is the only
input the app sends the game besides the price check's copy keys; switch it
off to reload by hand (pick the filter again in the Options).

Unlike MrW Overlay's, currency and unique prices come only from poe.ninja
(the app's own answers, kept an hour), and there are no colour or sound
pickers yet. NeverSink's file is fetched from GitHub at most every 6
hours (an unchanged one costs a small "not modified" answer), and kept, so
an update still works if GitHub doesn't answer. Before the file is written,
every item and class name in the app's rules is checked against NeverSink's
own (the game refuses a whole filter that names an item it doesn't know),
and any it wouldn't know is left out and named in the window. The settings
are kept in `loot_filter.json` beside the config; `poe2-pricer loot-filter`
writes the filter once from the command line (`--out` to write elsewhere;
`--scan-bases` runs the app's own valuable-base scan first, in the
foreground).

### Live search alerts

They are hidden for now: on 2026-12-15 the trade site's
live search refused every connection, the browser's too. They come back
when `LIVE_ALERTS` in `crates/pricer-app/src/gui/mod.rs` is set to `true`;
what follows is how they work then.

After a trade search, "Live alert" in the panel
watches it for new listings, which appear in Market at a glance's "Live"
tab (newest first: price, item, seller; the menu button's dot counts
them). The trade site only does this for a logged-in account, so it needs
your **POESESSID** (the session cookie of pathofexile.com). In Settings'
"pathofexile.com session", "Log in to pathofexile.com" opens a small
browser window that gets it once you've logged in. It is a browser of the
app's own (its profile is the `browser` folder beside the cache folder): it
never reads your Chrome's, Edge's or Firefox's. Or paste it by hand: "Or
paste your POESESSID by hand" walks through finding it (log in, F12, the
cookie's value). Anyone with it can
act as you on pathofexile.com, and GGG's terms don't allow giving it to
tools; it's your account and your call. It is stored encrypted for your
Windows account (DPAPI, `session.dat` beside the cache folder), never in
the config or the logs, and sent only to the trade site's live search (the
socket, and the fetch of each listing it announces, which the site refuses
without the session that received it) and with Travel to Hideout's
presses; "Forget" deletes it, with the login window's own login, and stops the alerts opened with it (so does saving a
different session; "Reopen" uses the new one). "Live alert" again on a
search being watched just shows it (on an ended one, it reopens it). At
most 5 alerts run at once. Listings an alert couldn't fetch (rate limited,
say) are counted on it, with the reason. While `POE2_PRICER_TRADE_URL`
points the app at a stand-in trade site, live alerts are refused: searches
then aren't on pathofexile.com. A socket that closes or fails isn't
reopened by itself: "Reopen" does. The socket connects as searches do (the site's IPv6
and IPv4 addresses tried together, so a PC with a broken IPv6 route still
connects); each stage, reaching the site, securing the connection and the
site accepting the search, has its own time limit and says which one failed.
The log has a line when an alert opens, is accepted and ends (with why),
never the session. A POESESSID can be pasted as the cookie
(`POESESSID=...`) or in quotes; one saved on another PC or Windows account
can't be opened here (DPAPI), and Settings says so. If the site answers with a browser
check (Cloudflare), the alert says so; the app doesn't pretend to be a
browser. New listings are fetched like a search's, under the same rate
limits.

### Crafting: what should I do?

The Crafting window (its row in the menu, or "Craft" on an item's price
panel) opens on "What should I do?". With it on screen, hover a piece of
gear in the game and press your price check key: it comes there, and the
app shows

- the craft that makes the most money on average, as numbered steps:
  activate this omen, use this orb, press the price check key. Each step has
  its picture, what it does and what it costs;
- how much it makes on average, and how often it loses money;
- "What you might get": how often, and whether to keep going or sell then;
- "Other ways": the next best crafts. Click one to see its steps.

When nothing pays, it says to sell the item as it is.

Do the steps in the game, then press the price check key on the item. The
app knows the item it is crafting by its base and item level, so it opens no
price check: it reads the new modifiers and shows the next step. (Or click
what you got in the list.) Any other item is price checked as usual. "Bring
another item" puts this one away.

"Spend at most" is the most one item's crafting may cost altogether, never
passed. It tries orbs of every tier, essences and alloys, bones and their
reveal, reforging materials, and the omens that go with them, from
poe.ninja's prices. Not tried: Vaal, Divine and Fracturing Orbs, Orbs of
Chance, and the omens the simulator doesn't have (the Blessed,
Sanctification, Catalysing Exaltation, Chance, the Ancients).

What items sell for is estimated: up to six real trade searches, one each
half minute, for the results that matter the most, and a curve between
them. The steps show at once and may change as those come in. The chances
are Craft of Exile's estimates: the game keeps the real ones secret.

### Crafting simulator

The "Craft by hand" tab. A Normal, Magic or Rare item's panel has "Craft"
in its title row. Opened from the menu with no item, or with "New from a
base...", the window finds any of the game's bases by name or class and
starts on a Normal item of it, at the item level picked. "Put in build"
puts the item as crafted into your Path of Building build, worn in its
slot, as a plan (every PoB number in the app shows it until you save or
drop it in the Items window). The item is drawn like
the game's item tooltip (its name in the rarity's header bar, the mods
centred under the advanced copy's `{ Prefix Modifier "..." (Tier: N) }`
lines, crafted and fractured mods in the game's colours), its prefixes
and suffixes matched to the game's mods (tier, range and rolls), with
how many prefix and suffix slots are taken and which are open. Use an orb
(shown as their pictures from the game, named on hover: Transmutation,
Augmentation, Regal, Alchemy, Exalted, Chaos, Annulment,
Divine, Fracturing, and the Greater and Perfect ones with the game's own
minimum modifier levels; one button per orb, its tier picked with the
three diamonds under it or the mouse wheel over it): where the game would roll, the window lists
every modifier the orb could add, with its tier, level, range and chance,
and you pick the outcome or press Roll. A removed or fractured modifier is
picked the same way (Roll takes each as equally likely); a Divine Orb lets
you set each value. Undo and Start over take steps back.

An Orb of Chance (on a Normal item) lists the uniques made on its base,
with their pictures, and Destroyed: you pick which happened (the game
keeps the odds on its servers, so there is no Roll). A unique is shown by
its name and priced by poe.ninja like any unique. Its
modifiers are rolled from Path of Building's own list of
uniques (the current version's lines), so a later Vaal Orb has something
to change. A destroyed item takes nothing more; Undo brings it back.

**Corruption.** A Vaal Orb lists its outcomes with their chances (Craft of
Exile's): no change, one to three modifiers replaced (picked or rolled, as
by Chaos Orbs), a corruption enchantment added (the base's own, by Craft
of Exile's weights), or a socket past the item's limit (quality on wands,
staves and sceptres; nothing on jewellery). On a unique, the replaced
modifiers become every value rolled again within 78% to 122%. An Omen of
Corruption takes "no change" away. An Architect's Orb on a corrupted item
either destroys it or adds a corruption enchantment, even odds. An Orb of
Sacrifice for the item's slot upgrades one of its enchantments (at
random) and removes a modifier (picked or rolled). Corruption enchantments
show above the modifiers in the game's enchant colour.

**Sockets.** The item opens with the rune sockets it was checked with and
the runes, soul cores and idols worked out from its rune lines (as the
price panel's Sockets section names them). An Artificer's Orb adds a rune
socket, up to two on two-handed weapons and body armour and one on other
weapons and armour (none on jewellery); a Vaal Orb's goes past that. Under
the orbs, a drop-down per socket puts a socketable that does something in
the item into it, over what's there (the game destroys it); a corrupted
item still takes them. Their lines show under the item's facts, the same
stat from several summed, and the crafted item's copy, price and Path of
Building numbers use them. The socket limits and EE2's socketable values
aren't checked against the game's files yet.

**Desecration.** The bones for the item's slot (Jawbones for weapons and
quivers, Ribs for armour, Collarbones for jewellery; Gnawed, Preserved,
Ancient, and the Altered Collarbone) add an Unrevealed modifier to a Rare
item, removing one first when the side is full: you pick the side when
both are open, or roll it. Gnawed bones take items of level 64 at most,
Ancient ones offer only modifiers of level 40 or more. The Abyssal Lord's
Marks on an item are replaced the same way. Then "Reveal at the Well of
Souls" rolls the three options the game shows (a desecrated modifier,
then the base's own, by Craft of Exile's weights) and you pick one; it
stays marked Desecrated. The desecration omens work too: Sovereign,
Liege and Blackblooded (that lich's modifier offered), Abyssal Echoes
(roll the options once more), Light (Annulment takes only a desecrated
modifier), Putrefaction (all modifiers Unrevealed, item corrupted), and
Sinistral and Dextral Necromancy (the side).

**Reforging.** The materials for the item's slot (Iron and Resin for
weapons and quivers, Hide and Thread for armour and belts, Gold and Oil for
amulets and rings) mark a modifier you pick on a Rare item, as many as you
like. "Reforge at the bench" then turns every mark into a Fractured
modifier on the same side, picked from a list with its chances or rolled:
level 35 or more for Greater marks, 50 or more for Perfect ones, a tier up
for an Upgrading one. A Bloodvial marks one suffix, which becomes one of
that vial's Bloodforged modifiers. Item level limits and the
once-only rule (nothing can be marked once a modifier is Fractured) are the
game's. **The chances aren't known:** a Forgemark is taken to pick as orbs
do (Craft of Exile's estimates) and a Bloodmark evenly. Which Bloodforged
modifiers a base takes comes from the app's Path of Building copy. Jewels
aren't simulated.

Greater and Perfect currency follows the game's own rule: it adds
modifiers of its level or higher, but a kind of modifier with nothing that
high can still roll its best tier, and it can't be used on an item below
its level.

Omens sit under the orbs, as their pictures with the game's own text on
hover: click one to make it active (the other side's omen of the same orb
gives way), and it changes the next orb of its kind, then is used up. All
fifteen that change these orbs are there: Whittling, Sinistral and Dextral
Erasure (Chaos); Sinistral and Dextral Alchemy (the most prefixes or
suffixes, then one of the other side); Sinistral, Dextral and Homogenising
Coronation (Regal); Greater, Sinistral, Dextral and Homogenising
Exaltation (Exalted); Greater, Sinistral and Dextral Annulment.
Homogenising adds only a modifier sharing a type (Attribute, Life,
Elemental...) with one on the item, by Craft of Exile's tags. An omen that
would leave the orb nothing to do (Sinistral Exaltation with the prefixes
full) is refused and stays active; Undo gives back the omens an orb used.

Essences and alloys sit under the omens: only those that can be used on
the base are shown, as their pictures with the game's text and what each
adds on hover (greyed out, with the reason, when the item can't take
one). Lesser, normal and Greater essences make a Magic item Rare and add
their modifier; Perfect and Corrupted essences and alloys remove a
modifier from a Rare item first (of the added modifier's side when that
side is full; an Omen of Sinistral or Dextral Crystallisation picks the
side), then add theirs. Where an essence has several modifiers for the
base (Essence of the Infinite on a ring: Strength, Dexterity or
Intelligence), you pick or roll, each as likely, among those the item can
take. An essence's modifier is crafted, and an item holds one crafted
modifier at most; Essence of the Breach's is fractured too. Which
modifier each essence adds comes from Craft of Exile; the names and text
from the game's files.

With your character imported (as for the panel's "PoB" lines),
the simulator shows under the item what Path of Building's own
calculation says it would do to your build in each slot it fits, against
what you wear there: the DPS change and life, energy shield and effective
hit pool, the full list on hover. It's worked out again after every orb,
on the item as crafted (its copy text, as the game would give it, with
the new rarity and modifiers), so you can see a craft help or hurt before
spending the currency.

The game's files don't say which modifiers each base can roll, or how
often: those are [Craft of Exile](https://www.craftofexile.com/)'s
community estimates (with the Prohibited Library's research), which the app
fetches from Craft of Exile on your PC, at most once a day, and keeps in
the cache (`coe/`); they are never part of this repository or its
releases. Everything else (tiers, ranges, levels, families, the
modifiers' wording, the orbs' levels) is read from the game's own files,
kept as `game/craft.json`, the omens' and essences' names and text too.
Craft of Exile's groups also say which modifiers come from other mechanics
(desecration, corruption, the Genesis Tree, Breach): orbs never add those.

Under the item, the window shows what it is worth: "As found" is the
panel's price for the item as it came, and "Crafted" prices the item as
the simulator has made it, with the price check's own trade search (and
how much more or less that is, when both are in one currency). Its
damage, attack speed and defences are worked out again from the
modifiers that change them, as the game adds them up, so a search on DPS
or armour follows the craft. The crafted item is priced once you stop
using orbs for a couple of seconds (never halfway through an orb), and
each state of it only once: Undo, or rolling the same thing again, shows
the price it had without asking the trade site again.

### Path of Building

Path of Building is built in: the app runs its own copy, makes your
character's build and has a window for each part of it. You never need to
install or open Path of Building.

**Your gear:** the panel compares the item with what
your character's build wears in its slot (both rings for a ring):
"vs your Gloves (Grim Grasp): +40 armour · +30 life · -30% fire res (uncaps
you by 10%)". Life, mana, each resistance, the attributes, spirit, movement
speed and an armour piece's defences are added up from both items' mods;
PoB's own numbers for the character say when a lost resistance drops below
its cap, or an attribute below what the gear needs. Hover the worn item's
name for its mods. Weapon damage isn't added up here ("no change to life,
resistances or attributes" says only that): the PoB line below has it.
The build comes from importing your character (below), and is read again
whenever it changes, so the next price check shows your new gear. Below the
comparison, "Poison Shadow, last saved 2 days ago" names the build and how
old it is. Settings shows which build is in use; `poe2-pricer pob` lists
its gear.

**Where builds are kept:** in the app's own folder
(`%APPDATA%\poe2-pricer\builds`). If you have builds in Path of Building's
folder (`Documents\Path of Building (PoE2)\Builds`), they are used too, and
new ones are made beside them. PoB's own settings (which hold its
sign-in) are never opened.

**Importing your character, by itself:** in Settings, under "Character
import", press Sign in: GGG's sign-in page opens in your browser. A build
window opened with no build yet has the same button. From then on the app imports your
character into the build it uses, as PoB's Import tab does ("Import items
and skills" and "Import passive tree and jewels", old items and skills
cleared), with PoB's own import code run without its window, and saves the
build. It does that when the overlay starts and then every
`pob_import_minutes` (15) while the game is open; "Import now" in Settings, or
"Import from game" beside the build's name in the price panel, does it at
once (the panel then compares with the new gear). The
character is the one you're playing (as the game's
log tells), else the one the build was last imported from, else the one
you played last. The build is that character's own: each character has a
build of their own, and the app follows the one you play. Switch
characters in the game and the app imports the new one at once into their
build (the newest one imported from them, in the folders above), or makes them one, `<name>.xml` in
that folder, when they have none; another character's build is never
written over. Each build keeps its own Configuration (PoB's settings for
the enemy, buffs, conditions), which an import leaves alone. The build as
it was is kept in the cache
(`pob-import\backups`, the last 10 of each build); if you also keep the build open in a separate PoB, reopen it
there (it would save its own copy over the import otherwise).
`poe2-pricer pob-import` does the same in a terminal (`--sign-in`,
`--sign-out`, `--character`, `--items-only`). GGG takes no new API apps, so
the sign-in uses Path of Building's own GGG client, which GGG's rules don't
allow other tools to do; it asks only for your account's name and
characters, is kept encrypted for your Windows account (`account.dat`
beside the cache, never in the config or the logs), and Sign out forgets
it. Each import is two requests to GGG's API (the character list and the
character), which tells the app its limits; a 429 stops them until it ends.

**DPS, from Path of Building itself:** the panel also
shows what PoB's own calculation says the item does in each slot it could
go in: "PoB, Ring 1, for Lightning Arrow: -6.8% DPS (253,606 -> 236,280) ·
+23 Total Life (+1.2%)", for the main skill your build has selected (Full
DPS when the build uses it; for a skill PoB gives no DPS, such as Viper
Strike, its Combined Total Damage, poison included: "+33.8% damage"),
named on the line. When the build has more than one skill, a dropdown
above the lines ("PoB's numbers for [skill]") picks the skill the numbers
are for; the choice is kept for later checks (`pob_skill`), and "the
build's main skill" goes back to the build's own. Your build file
isn't changed. "DPS unchanged" for a
weapon usually means that skill's damage doesn't come from the weapon
(Thorns, say): pick your attack in the dropdown. Hover the line for every change PoB lists, as its item
tooltip does. The app runs Path of Building without its window, in a
helper process (`poe2-pricer pob-calc`, started when the overlay starts),
with the LuaJIT built into the app (none of PoB's DLLs is loaded).

**The app's own copy of PoB:** PoB doesn't need to be installed. The app
keeps its own copy in its cache (`pob\<version>`), fetched from PoB's
GitHub (raw.githubusercontent.com, PoB's own update source, with the app's
User-Agent): about 1,500 files (90 MB) the first time, as soon as
the contact email is set (even with "Install updates" off, since the build
windows need it), and only the changed files after that. With the
app's own update check (every 30 minutes, while "Install updates" is on)
it asks once for PoB's newest release; a new one is fetched beside the
version in use, checked by running it (a build loaded, an item compared,
next passives and support gems worked out), and used from then on only if
every check passes. One that fails is held back (the Settings say why) and
the version in use stays; with none in use yet, the version this release
of the app was made with is taken instead. The version before is kept: Settings,
"Build calculations", has **Update** (fetch and check the newest now, even
one held back) and **Go back** (use the version before). `poe2-pricer
pob-update` does the same from the terminal (`--now`, `--back`). A PoB
installed on the PC is never used: its version could differ, and its numbers
with it. For tests, `POE2_PRICER_POB_DIR` names another PoB to run (a clone
of PathOfBuilding-PoE2). The same helper runs on Linux, so `pob --dps`, `passives` and `gems` work there
too. The helper is offline (PoB's network library is
never loaded), keeps PoB's settings in the app's cache folder (your own PoB
settings, which hold its sign-in, are never read), and lets PoB write files
only there. The first answer takes a few seconds while PoB starts; later
ones a fraction of a second. Until the first copy is in, or if a PoB update
changes what the app uses, the panel says so and the rest works as before.
`poe2-pricer pob-edit` edits the build in PoB's memory as PoB's own tabs
do (allocate or unallocate a passive, a Configuration setting, a gem's
level, quality or whether it's on, a skill group on or off, an item worn or
taken off, the character's level), printing PoB's lines for what each
change does; `"undo"` and `"redo"` step back and forward across them all.
Nothing is written to the build without `--save`; the old file is kept in
the cache (`pob-calc\backups`), and a file changed meanwhile (PoB saved it,
an import) isn't written over unless `--anyway`. Changes not saved are the
build's **plan**: kept (in the cache's `pob-calc\plans`) until saved or
dropped (`--drop`), through a switch to another character's build and back,
and through a restart. PoB's numbers everywhere in the app (the price
panel, the Character window, Next passives, the optimizer, the Trader) include the plan, and the
price panel says so under the build's gear, with **Save plan** and **Drop
plan**. While a build has a plan, the automatic import leaves it alone
("Import now" still imports into the file; saving the plan after that is
refused unless forced), and the Trader's "Put in build" waits until it's
saved or dropped.
`poe2-pricer pob --item item.txt --dps` prints the same in the terminal
(`--skill "<name>"` for another of the build's skills).

**Character (PoB's sidebar):** beside My character's tabs (the arrow
puts it away; the other one opens it in a window of its own), Path of Building's stats for the
character you're playing, as PoB's own sidebar lists them and in its
colours: level, class and ascendancy, passive points used (hover for the
level and act PoB estimates), DPS, attributes, EHP and max hits, life,
mana, spirit, defences, resistances, and PoB's warnings (requirements not
met...). Hover a stat for PoB's own breakdown of it, as hovering it in
PoB shows (its Calcs tab): the formula (base, increased, more, total) and
a table of every modifier with where it comes from (which item, passive,
quest, gem). The numbers are for the skill picked on the price panel (or the
build's main skill). One line is the app's own: **Elemental DPS**, the Fire,
Cold and Lightning part of the skill's damage per second, shown whenever it
deals any. The small line under it says what it's made of (hits, ignite,
burning ground, the skill's own damage over time), and hovering it splits
the hits by element; poison, bleeding, impale and culling aren't in it.
The numbers include the build's plan, with **Save plan** and
**Drop plan** there too. It follows the build in use: when you switch
characters, save in PoB, import or change the plan, it's worked out again.
For a minion skill, the window also lists PoB's minion stats, and lets you
pick which minion (for skills with a choice) and which of its skills PoB
works out, as PoB's sidebar does. That pick is a plan change, kept in the
skill's gem when saved. Optional hotkey: `sheet_hotkey`.

**Check-up (what's wrong, and how to fix it):** the first tab of "My character" in
the menu button's list or the tray goes over the character you're playing
and lists what's wrong, worst first:

- **Fix first:** too little Strength, Dexterity or Intelligence (with the
  gems and items it switches off, and the cheapest way out: often one
  attribute passive set to another attribute), a resistance well under its
  cap, a skill none of your weapons can use, a gear slot with nothing in it,
  a skill you can't pay for.
- **Worth fixing:** passive or ascendancy points not spent, support gems
  that do nothing, empty support, rune, jewel, charm and flask slots (a
  support socket on a skill that reserves Spirit only if you have some
  left), Spirit left over, an amulet with no anoint, campaign rewards you
  went past.
- **Small improvements:** gems well below what your level and attributes
  allow (the gem's own level, and beside it the one the game shows with your
  bonuses), quality under 20%, items that could have another rune socket,
  free weapon set passives. (Quality, sockets and anoints only from level 65.)

Each has a button that opens the window to fix it in, and **Hide**, for
what you mean to be so (kept for that build; "Show" at the bottom brings
them back). The last line says what was looked at and is fine. It goes by
the character as last imported, with the build's plan on top. The support
sockets are known only for an imported character. It names only
things that are off, empty or under a limit, never how your build should be
played. Optional hotkey: `checkup_hotkey`.

**Build history (how you grew):** My character's **History** tab.
Every import that finds something new on your character (a level, an item, a
gem, a passive) is kept, and the tab charts your damage per second and your
toughness (PoB's effective hit pool) over the days, with your level beneath.
Click two dates, on a chart or in the list, to see what changed between
them: levels, items, gems, passives, and every stat they moved.

"Damage by" picks what the damage is of: one of your skill rotations (a
boss one at first, if you have one) or the main skill alone. Every build,
old ones too, is counted by today's rules (today's rotation, Configuration
and Path of Building), so that only your character moves the lines. That
takes a while with a rotation, so the numbers fill in while the tab is
open, the last of each day first; a hollow point is waiting for its new
number. The history starts with your first import after updating; nothing
in it is ever deleted, and your own builds are only read. It is kept in the
cache's `build-history` folder, about 10 KB an entry. For scripts,
`poe2-pricer build-history` prints it as JSON (`--work` works the numbers
out, `--compare FROM TO` compares two entries, `--add build.xml` puts an
older build in).

**Calcs (PoB's Calcs tab):** My character's Calcs tab opens Path of Building's Calcs tab for the character you're
playing: every box PoB shows for your skill (Skill Hit Damage, attack
rate, crits, accuracy, ailments, attributes, life, mana, spirit, energy
shield, resistances, armour, evasion, block, flasks...), in its three
columns (Offence, Attributes and pools, Defences), with PoB's own numbers
for the skill picked on the price panel and the build's plan. Hover a
number for PoB's breakdown of it. Optional hotkey: `calcs_hotkey`.

**Skill rotation:** My character's Skill rotation tab: list the skills you use in order (say Shroud, Viper Strike, Pestilent Volley,
Viper's Bite) and get the damage per second of the whole rotation, with
what each step adds. The window shows the result first (with a pack, the
pack's DPS, then the main target's, how fast a pack dies and the same
rotation on one target alone), the pack's grid under it, then each step
on a card of its own: its skill, times in a row, Up, Down and Remove,
and its settings folded under "Settings" with a line saying what's set.
Click a card to show that step on the grid: its area, the enemies it
reaches and its numbers. Where the enemies stand, whether they die,
what fills a cooldown and the serpent are under "The fight"; each
step's share and each skill used alone are under "Breakdown". Conditions carry from step to step: Shroud (and the
Assassin's Bloodstalker) leaves
Stealth until your next attack, so that attack is Ambushing and breaks
it (Stealth broken recently, 4 s); any step can leave more ("Then:":
enemy Hindered, Blinded, Maimed, Opening Blow... until the next attack,
for some seconds, or from the next attack on). Path of Building works
out each use under the conditions on at that moment, and whether the
enemy is Poisoned then (or always, or never); Viper's Bite turns
poisons Necrotic. Ambushing, Stealth, Stealth broken recently, "a
Damaging Ailment inflicted in the past 8 seconds", "crit recently" (a
Critical Hit in the last 4 seconds is more likely than not, from each
hit's crit chance: so "if you haven't dealt a Critical Hit Recently",
like Moment of Truth, counts only for a build that rarely crits), how
many Poisons you inflicted in the last 4 seconds (on any enemy, Necrotic
ones too, not those a skill turns or spreads: what Escalating Toxins
lengthens your poisons by, up to 10), how many Poisons are on the enemy
hit (what Arakaali's Lust deals more damage by, and what "targets that
are not Poisoned" asks), the Combo a melee skill has built (one from each
other melee attack you use, up to 10, all expended when it's used, lost
after 6 seconds without gaining any or on a weapon swap: what Culmination
deals more damage by), the Rage your warcries grant (Raging Cry: by the
Power of the enemies in reach, held for 4 seconds, then lost at 5 a
second; a Rage number typed in the Configuration stands instead) and
Necrotic poisons are the rotation's to decide: each step is worked out with them off unless
the step or an earlier one turns them on, whatever your build's
Configuration has ticked (other conditions, such as enemy Maimed, stay as
the build has them). The result shows what each step was used under. The rotation is then
played out over time: cooldowns (while one runs, the last step's skill is
used, or one you pick, or nothing; a filler with a cooldown of its own is
used again as soon as it's up; "If the enemy isn't Poisoned" picks another
skill for when its poisons have run out, say Viper Strike to poison it
again before more Viper's Bites), the poison limit (the strongest
count), Necrotic Poison (no limit), poisons re-inflicted as Necrotic when
they expire, and "can't inflict a second non-Necrotic poison". A poison
the limit picks from counts as the strongest of those overlapping then
(PoB's own rule, at the overlap the rotation plays out); one that always
counts (Necrotic, re-inflicted, or the only one allowed on) counts one
poison's average damage. The enemy counts as Poisoned when it more likely
than not is, and Cloud of Vipers' vipers bite one after another while
the gas cloud lasts. An Ambushing Viper Strike Empowers as many melee
attacks to trigger Virulent Burst as its gem says (3, 4 from gem level
10, 5 from 20). A Viper's Bite on a Poisoned enemy lures its serpent
(as in game, on every Bite after a Viper Strike, and on a Bite after a
Bite while the enemy is still heavily Poisoned; tick "Serpent only on a
heavily Poisoned enemy" for the gem's rule: all the poison on it,
Necrotic too, at least 10% of the enemy's Ailment Threshold as PoB has
it for the Configuration's enemy, a boss by default): PoB's "Serpent"
part of the skill, hitting twice (as it emerges and as its jaws shut),
each hit leaving a Necrotic Poison on every enemy within its 1.8 m bite
(the whole pack on one spot unless "Viper's Bite's serpent reaches"
says fewer). On a layout with enemies dying, its bite grows 5% in area
for each enemy it has killed, up to 50% (the gem's text; a kill by its
poison counts as its kill). An Empowered Viper's Bite's Virulent Burst lands
with its hit, so the Bite turns the burst's poison too (else, with
Lethal Venom, the burst's weak poison would block the next Viper
Strike's). A Viper's Bite step itself is its "Strike" part. The Duelist's
stances: Gladiator's Prowess goes off with its blood explosion and sand
disks and leaves you in Blood and Sand Stance (it is taken to have a Frenzy
Charge every time), and a Cyclone after it sends out blood waves and sand
disks for the first 6 s of the channel (each disk is taken to hit an enemy
3 times as it flies past, a guess). "enemy Parried" as something a step
leaves (Engage with Greentusk in the off hand) counts only on the enemies
that step hit. Intimidate leaves the enemy Intimidated for 8 s and its next
two melee attacks set off its Shockwave. Impale, as
PoE2 has it (PoB has none): a skill that Impales (Ethereal Knives: every
knife that hits, all of the fan unless "Projectiles hitting one enemy"
says fewer) leaves Impales storing 30% of its hit's physical damage
(times its Impale magnitude, Necrosectomy's increase counted for the
Necrotic Poisons on the enemy as the Impale lands), at most 20 on an enemy;
each later attack
hit that can't Impale Extracts the strongest for that damage (counted to
the Impaling skill), which is part of that hit, so its Poison grows with
it. Spectral Impales (Ethereal Knives from Stealth, its
"Stealth" part) explode for 60% on the pack too, and an Impale Extracted
from a Poisoned enemy erupts for 20% on the pack and leaves each a
Festering Wound (2% more from Poison, 8 s, up to 20). Belmund's Bane
Impales 5 times a hit, and its Strikes then Extract none; the storm of the
Batwing Brume it grants hits by itself every 0.33 s while you use other
skills, and Extracts one a hit. Withered builds up during the fight, from
Withering Presence and from hits (Blighted Blade, Instilled Venom), up to
10, instead of counting in full from the first second. Weapon sets: a step
whose skill is only in your other weapon set (a trap in weapon set 2:
its Shrapnel Trap, or a Poison Trap socketed for that set) swaps weapons
first, which takes PoB's weapon swap time (0.25 s base). Traps: a trap
step takes the throw's time and the trap's damage; a skill's stored uses
(Shrapnel Trap 4, Poison Trap 3) go in a row and come back one cooldown
at a time; a trap thrown in Stealth doesn't break it and goes off when
Stealth ends (after the ambushing hit), else as it lands; it reaches the
whole pack. Poison Trap's gas cloud keeps one Necrotic Poison on each
enemy while the cloud lasts (8 s), a new cloud's replacing it (one from
gas clouds at a time, as Pestilent Volley's spread). It shows
the DPS once ailments have built up, the first cycle's, each step's hit
and ailment DPS and uses per cycle, and each skill used alone for
comparison. A step can be used several times in a row, or marked
"Triggered" (Virulent Burst: it takes no time). Its "Distance to enemy",
in its Settings, says how far away you use it (Ethereal Knives thrown from
7 m, then Viper Strike up close), so Longshot, Close Combat and your
accuracy count as they do there; what the step sets off is worked out from
the same place. Left "As in Configuration", it's the Configuration's own
"Distance to enemy" (2 m unless you set it). "Where the enemies
stand" puts the enemies on a grid in metres, you at its centre: Boss
alone, Tight clump, Loose pack, Line or Boss + adds, with a Spacing slider
that spreads or squeezes them. The grid under the result shows (1 m
squares) you in blue, the enemies in red, the main target (the enemy
nearest you) ringed, and the area of the step whose card was clicked. Each step reaches the enemies within its area round the main target,
using Path of Building's radius with your area modifiers counted, so
increased Area of Effect makes a difference. Pestilent Volley's gas
spreads the main target's strongest poison as Necrotic to the enemies
inside its cloud, Plague Burst reaches the enemies round the one that
dies, Herald of Plague spreads each of its poisons to the 3 to 7 nearest
(by the gem's level, as in patch 1.0.1), and Whispers of the Damned links the enemies
round you and shares part of each one's poison damage with the others.
When the main target dies, the nearest enemy left takes over. The pack's
DPS shows beside the main target's, and hovering it shows how many
enemies each step reached. A rotation kept before the grid keeps its
"N enemies on one spot", reached by count as before. PoB's numbers are for one target; a skill part PoB doesn't
model (Pestilent Volley's own poison) counts only what PoB has. "Enemies
die" gives each enemy a life (PoB's normal monster at its enemy level, or
the life you type): an enemy drops when the rotation's damage reaches it,
a fresh pack stands in the same places once the whole pack is dead, and the window
says how often a pack dies ("A pack of 5 dies every 3.20 s"). That's the
number for mapping. A kill takes whole uses of a skill, so at any one life
a little more damage does nothing or saves a whole use: every number is
averaged over enemies with half to one and a half times that life, and so
are the scores of everything ranked by the rotation (Next passives, the
tree's Power and tooltips, the optimizer, the Trader). An
enemy too tough to die within half an hour of play is played at its own
life alone. With it on, "The boss is tougher" (on Boss + adds; "One
enemy (a rare) is tougher" on other layouts) gives the enemy nearest you
some times the others' life (5 to start; the game doesn't publish rare or
boss life, so you pick it): the rest die fast and it's left standing, and
the window says how long it takes to die. On a pack, a line below the
pack's numbers shows the same rotation on that one enemy alone ("On one
target alone: ... DPS", and with enemies dying how often it dies), so
pack and single target read side by side; the picture draws the tough one
large and yellow. Bursting Plague counts only with it on: the supported
skill's poisons build Plague on each enemy they're on (their damage per
second, up to 20% of its life), and an enemy that dies with Plague bursts
for physical damage equal to it on the enemies round it (PoB works the
burst out with every modifier of the build, its crits and the enemy's
armour; 0.1 s cooldown). The enemies are worked out as map monsters, not a
boss, unless "Fighting:" (in "The fight") says otherwise: a normal
monster, a rare, a boss (at your own level) or a pinnacle boss (level 82,
more armour and resistances). Damage against Rare and Unique enemies
(Honed Blade) counts for all but the normal monster, so a rotation
fighting a boss, picked beside "Rank by: Skill rotation DPS" in Next
passives, ranks passives for single rare and unique enemies. With
"Enemies die" on, a hit counts as an Opening Blow (First Approach) while
the enemy it lands on still has 65% of its life (a rare 90%, a boss 95%),
each enemy by its own; a step's "Worked out with" says how many were. Against an
enemy that never dies nothing counts as one: a boss is under 95% within a
few hits. With "Enemies die" off, "My bosses die in about ... seconds"
counts the damage over a boss fight that long (3 to 120 s), from its
first second, rather than once everything has built up: damage that comes
late, like long poisons, then counts only as far as it's dealt before the
boss is dead. Fights a quarter shorter to a quarter longer are averaged,
and the long fight's DPS stands beside it. It's kept with the rotation
and everything that ranks by the rotation follows it; it starts off
(`--fight 10` from the command line). "Use my boss timer" under it takes
your own average from Progress's Boss times. With a fight's length set and a trap
skill on the build, "Traps set before the boss wakes" adds the traps you
throw during its intro: you say how many of each, and throwing them takes
none of the fight's time. By the game's rules they wait while you're in
Stealth and go off when you break it, in the order you placed them. The
DPS without them stands beside it, traps past your Trap Limit don't count,
and a trap from the other weapon set counts with that set's bonuses, which
isn't confirmed in the game. With two kinds, pick which you throw first
(they alternate): the DPS of each order is shown, with Careful Planning,
Prospero's Pact and Devastating Devices counted for the first, second and
third trap (`--opener "Shrapnel Trap x4, Poison Trap x3"`, `--opener off`).
Each build keeps its rotations (`<cache>/pob-calc/rotations.json`):
the "Rotation:" list at the top picks one (say "Mapping" or "Bossing"),
"New" starts another, "Rename" renames it and
"Delete" drops it. The window follows the character you play,
so each character has its own. The rotation picked is the one the gem
ranking uses.
To share one, "Copy rotation" copies it as a short code to send in any
chat; the other person copies the message and presses "Paste rotation",
which adds it beside their own rotations and never replaces one. A step
whose skill their build lacks stays on its card, marked "not in your
build", and the window names what's missing. A code that was cut short, or
that comes from a newer version of the app, says so and adds nothing. From
the command line, `poe2-pricer rotation --step Engage --step Cyclone
--name Bossing --copy` prints the code (with `--step` it needs no build,
so check the skills' spelling), and `--paste <code>` works one out
(`--save` adds it to the build).
From the command line: `poe2-pricer rotation --step Shroud --step "Viper
Strike" --step "Pestilent Volley" --step "Viper's Bite" --save` (a step is
the skill's name then `+ambush`, `+not-poisoned`, `+x2`, `+triggered`,
`+then=conditionEnemyHindered/4` (`/next`, `/after4`), `+targets=all`,
`+spread=2`, `+distance=7` (metres)...; `--filler <skill>` or `--wait` for cooldowns, `--filler-unpoisoned "Viper Strike"`; `--layout loose` (`boss`, `clump`, `loose`, `line`, `adds`; `loose@1.5` for spacing 1.5); `--pack 5` for N enemies on one spot; `--serpent-targets 3` (or `all`); `--kills` (or `--kills 5000`, an enemy's life; `--kills off`); `--tough 8` (with `--kills`: the nearest enemy, the boss on `adds`, has 8 times the life); `--enemy boss` (`normal`, `rare`, `pinnacle`, `config`); `--name Bossing` picks a rotation, or with `--step ... --save` makes one). Optional hotkey:
`rotation_hotkey`.

**Comparing build variants (command line, for agents):** `poe2-pricer
compare` works out the build and named variants of it side by side, each a
list of `pob-edit` changes (and, if it needs one, its own rotation steps),
each starting from the build as it is (its plan included; `--saved` leaves
the plan out). PoB runs them on a scratch copy in a temporary folder, so
the build, its plan, the kept rotations and the backups folder are never
touched, and there's nothing to clean up. It prints PoB's stats (the
headline DPS, Life, EnergyShield, TotalEHP; any of PoB's output keys with
`--stat`, every one with `--all-stats`) and the rotation's DPS, single
target and pack (`--layout clump`, or `--pack 5` on one spot), with each variant's change against the base;
`--json` for the same as JSON. For example: `poe2-pricer compare --pack 5
--variant 'lvl50=[{"kind":"level","level":50}]' --variant
'trap={"changes":[{"kind":"add_gem","group":0,"name":"Poison Trap"}],"steps":["Poison
Trap","Viper Strike","Viper's Bite"]}'`, or `--variants variants.json` (`-`
for standard input) with a list of `{"name", "changes", "steps", "filler",
"filler_unpoisoned", "wait", "pack", "no_triggers", "serpent_targets", "kills"}`
(`--kills` adds a row with each variant's seconds to kill a pack).
A variant that fails (a change PoB refuses) says why; the rest still run,
and the command exits 1.

**Configuration (PoB's Configuration tab):** My character's Configuration tab opens Path of Building's Configuration
for the character you're playing: every option PoB shows for your build
and skill, by PoB's sections (General, skill options, map mods, "When in
combat", "For effective DPS": is the enemy poisoned, bleeding, blinded,
shocked...), with PoB's tooltips. Tick a box, pick from a list or change
a number and it is saved to your character's build at once (each
character keeps their own), and every PoB number in the app (price
checks, Character, Calcs, Next passives, the optimizer, the Trader)
follows it. While a plan is open, the change joins the plan instead and
goes with it when you save or drop it. Options set away from PoB's
default show in blue with a Reset button; "Find" narrows the list.
Custom Modifiers, as in PoB: groups of mod lines (one per line, as on an
item, e.g. "+100 to maximum Life") added to your character while their
group is ticked; lines PoB can't read are listed under their group.
Optional hotkey: `pob_config_hotkey`.

**The app's patches to PoB:** some PoE2 lines Path of Building doesn't
read yet, the app reads itself until PoB does: "with Ambushing Skills"
damage and critical hit lines, Lucky Ambushing Hits and Ambushing Hits
that inflict Bleeding (dagger bases' implicits; with an "Is the hit
Ambushing?" option among PoB's), Lucky damage making the hit's Poison,
Bleeding and Ignite stronger too (PoB made only the hit Lucky), Darkness (an Ambushing Attack's 2%
more damage per Darkness expended, "+N to Maximum Darkness", "per
Darkness spent in the last 8 seconds"), lines "per Shade you have"
(with a Shades count), and Necrotic Poison: poison that is Necrotic
("Poison you inflict is Necrotic", a weapon's, a skill's such as Viper's
Bite's serpent) has no stack limit, "Are your Poisons
Necrotic (Viper's Bite)?" (shown with Viper's Bite) counts every skill's
poisons as turned Necrotic, and poison re-inflicted as Necrotic on
expiry adds the poisons it brings back (16 seconds each). Glory: a
skill with a Glory requirement (Banners, Hammer of the Gods, Zerphi's
Infamy, Meginord's Pride...) is used only as fast as it builds Glory,
from its own hits (a share of the enemy's Power: normal 1, magic 2, rare
5, boss 20, once per enemy each half second) and the Life it spends, plus
"Glory per second from your other skills" (an option, with "Enemy's
Power (for Glory)", shown when a skill needs Glory). Zerphi's Infamy on a
skill that costs Mana now deals nothing, as in the game. A skill whose
Glory comes from something else (heavy stuns, kills...) keeps PoB's
number. The skill rotation plays Glory out itself: every step's hits,
Life spent, ignites and shocks feed every Glory skill, a step without
its Glory is left out that time (the rotation says how often), and the
filler is used while one builds it. Withered: Withering Presence keeps
Withered stacks on the enemy (5% increased Damage over Time taken each:
its duration over how often it Withers, at most 10) while "# of Withered
Stacks" is empty; a number typed there wins. Grim Bargain: "Skills count as
consuming X% more Darkness" makes an Ambushing hit's Darkness count that
much more. The skill rotation keeps your Darkness: you start with none
and only gain what something gives you (Conceal on a Stealth skill: 10
on entering Stealth; Dark Fortune: 3 a second; Grim Bargain: 3 a second
while you've crit recently), and each ambush expends what you have, so
a build with no Darkness source gets no Darkness damage in the rotation.
Dark Torture on a melee attack spends 30 Darkness, when you have it, to
make that use Ambush (its "30% less effect of Darkness" counted); the
rotation shows how often a step Ambushed and the Darkness it expended. Viper
Strike and Viper's Bite: the gems' Empowered attack count and the
serpent's poison threshold are read for the skill rotation (they change
no number PoB shows). Poison Trap: its gas cloud "Inflicts Necrotic
Poison on targets within the cloud as though Hitting them", which PoB
doesn't read (it showed no poison). Trap passives: "First Trap: 50%
increased Damage" and the like count for the trap in that place as Stealth
breaks, and a trap's chance to Rearm counts as going off again. Multitrap: its "20% less Damage" (its
extra traps land apart, so an enemy is hit by one). Found by a scan of every line PoB
can't read (2026-12-19), for a Poison Shadow: Viper Strike's extra poison
while dual wielding; Impale lines (magnitude, maximum Impales, extra
Extractions, Spectral, "Critical Hits Impale", lines "per Impale on target"
with a "# of Impales on the enemy" option, Necrosectomy's magnitude per
Necrotic Poison, Torturer's Thrill's per Impale Extracted lately, and Weak
Points' damage after Extracting one); Dark Entropy's Withered; Perfect
Crime's Shade taking part of each hit; Find Weakness and other lines
that inflict Critical Weakness (PoB's "Is the enemy Critically Weak" now
shows); cooldown uses for non-instant skills and traps (Expert Planning,
Engineering Enigma); Cospri's Will's infinite Withered (always 10 stacks);
Into the Shadows' Elusive Shade (every hit Deflected while "Are you in
Stealth?" is ticked); Soul Collector's Killstreak (a "Killstreak" option,
empty counting 250: 15% more Evasion and Energy Shield from 25, 30%
increased Damage from 150, 8% Skill Speed from 250, 10% Movement Speed
from 450, Culling Strike on Unique enemies from 1000; while it counts,
the Character window tells your Energy Shield and Evasion in town too, the
numbers the game shows you before a Killstreak); Jagged Edge
(each shard's added Physical damage to Melee attacks; "# of Jagged Edge
shards", empty counting the maximum when the build can Impale, else none);
and Ghost Dance (Energy Shield regeneration of 2% of Evasion a second while
"Have you been Hit Recently?" is ticked). Found by a review of every
unique's lines (2026-12-20), for a Poison Shadow: Atsak's Sight's
"Ambushing Hits inflict Poison"; Fidelio's Lucky Deflect once Stealth has
broken (while "Has Stealth broken Recently?" or "Is the hit Ambushing?" is
ticked); Sorrowshroud's infinite Shades (an empty "Shades you have" counts
your Shade Limit: 3, plus "+N to Shade Limit"); Killjoy's and Grip of
Kulemak's doubled Killstreak (an empty "Killstreak" counts 500 with one,
1000 with both); and the Bloodletting Dagger's (and Viper's Pledge's)
Corrupted Blood on an Ambushing hit, counted as that much more of the
hit's damage while Ambushing (it doesn't feed the poison). And Pure
Brutality's 30% more Physical Damage, which PoB 0.27.0 leaves out (a later
PoB that reads it uses its own). Defiance of Destiny's "Recover X% of Missing
Life before being Hit by an Enemy" counts in the Effective Hit Pool: that
share of the Life you are missing comes back before each Hit, for the first
10 Hits that find you hurt (PoB takes every Hit as the same size, and
without a limit small ones would never kill you). The biggest hit you can
take from full doesn't change. The Configuration window lists them at the
bottom ("The app's patches to Path of Building"), each with a tick box
to turn it off (`pob_patches_off`) and the lines of your build it reads
now. A patch never changes PoB's files, and it steps aside by itself: a
line PoB reads is PoB's, and once PoB reads a patch's lines itself the
whole patch stops.

**Skills (PoB's Skills tab):** My character's Skills tab opens Path of Building's Skills tab for the character you're
playing, laid out like the game's own skill menu: each socket group is a
row in the game's art, the skill gem in its socket and its supports in
the sockets beside it (the main skill's row trimmed in gold). Click a row
to open it (the socket strip, then its gems' controls) or close it;
Expand all and Collapse all do every row. The gems of an open row show
in their colours. Find a gem by name and click it to add
it (or start a new group with it), change a gem's level or quality with
- and +, turn a gem or a group off, count a group in Full DPS, label or
remove a group. "Weapon sets" picks the sets a skill is used in ("Set 1",
"Set 2"); a box is greyed out where that set's weapon can't use the skill,
and a skill not on every set says so on its row ("Set 2"). Importing your
character keeps what you pick. Each change is a plan: every PoB number in the app
(price checks, Character, Calcs...) shows it at once, until
you "Save plan" into the build or "Drop plan"; Undo and Redo step
through it. The gems of a group an item gives can't be changed. Which
supports to use is the build optimizer's to answer (below). Each gem shows
its picture from the game's files (taken once into the cache, as the
item pictures are); the optimizer's results show
them too. "Damage" is the picked skill's own (PoB's Full DPS only while
that skill's group counts in Full DPS). An attack PoB shows by its average
hit (Viper Strike) is told per second instead: its hit DPS plus its poison,
bleeding and ignite DPS, so attack speed counts (in Next passives and
in the optimizer). Optional hotkey:
`skills_hotkey`.

**Items (PoB's Items tab):** My character's Items tab opens Path of Building's Items tab for the character you're
playing: what each slot wears, in its rarity's colour. Hover an item for
PoB's own tooltip, with what taking it off would change. "Wear..." puts
another of the build's items in a slot (PoB's tooltip says what it would
change), "Take off" empties one, and an item copied from the game
(Ctrl+Alt+C) and pasted into the box goes on in a slot of its kind (the
first empty one), or the slot picked. "Add a unique or a base from Path
of Building" finds PoB's uniques (by name, base or a line of their mods)
or its bases, by type too; hover one for PoB's tooltip (what wearing it
would change), "Add" puts it in the build's items and "Wear" also wears it
in its slot (a base comes as a Normal item, as PoB's Craft item makes
it). "Edit" beside a worn item (or "Edit an item" for any of the build's
items) opens its text as PoB's "Edit..." shows it: change any line, hover
"Save" for PoB's tooltip on the edited item (lines PoB can't read show
red), and Save keeps it worn where it was; "Remove from build" takes it
out of the build's items. Each line with a roll range gets a slider (where
in its range it rolled, as PoB's range sliders), and "Add a modifier from
Path of Building's list" offers PoB's prefixes, suffixes, essences,
desecrated and rune-influenced mods for the item, found by words; Add puts
one into the text. A unique with variants gets PoB's variant lists (one per
pick PoB keeps: a second variant, each group's, its version), and the item's
sockets (as many as its base can have, + and -) each pick a rune, soul
core or idol from PoB's list for that item; one the item had that is
socket-bound in the game (Astrid's Creativity, say) is named in red when you
take it out, as the game never lets it go. An amulet gets "Anoint": what
it's anointed with ("Remove anoint" takes it off), and every notable an anoint
can give, with its three Distilled Emotions, found by words in its name,
lines or emotions; pick one to write PoB's "Allocates" line in. PoB's 1.0
data has no anoint recipes, so the app reads the game's own from its
files (the game must be installed). Each
change is a plan, as in the Skills window: every PoB number in the app
shows it until you save or drop it. Optional hotkey: `items_hotkey`.

**Passive tree (PoB's tree):** My character's Passive tree tab opens Path of Building's passive tree for the character
you're playing, laid out and drawn by PoB's own art (each passive's icon,
its frame lit when allocated or on the way, notables' and keystones'
glow; plain circles when zoomed far out), with PoB's
points line (passives, weapon sets, ascendancy) and the build's DPS and
life above it. "Re-import character" brings in the points you've just spent
in game (with your items and skills) without waiting for the automatic
import; with a plan on the build it reads "Drop plan and re-import" and does
both. GGG's copy of the character can lag behind the game: if points are
still missing, change zone and press it again. Drag to move it, the mouse wheel zooms, "Fit" shows it
all. Hover a passive for PoB's own tooltip (what taking it and the
passives on the way would change; the way is lit green, or red for what
taking an allocated one back would drop). "Numbers for" says what the DPS
in this window is for, and changes it: one of your skills, or one of your
skill rotations (made in the Skill rotation window). Ranking Next passives
by "Skill rotation DPS" switches it to the rotation by itself; the
tooltips, the list and the DPS above the tree then all tell that
rotation's DPS, and one skill's is left out. A click plans it and the way to
it, a click on an allocated one takes it back; "Attributes give" picks
what attribute passives planned give, and a right-click on an allocated
attribute passive switches it. "Find" rings passives by name or line, and
"Show" centres on each in turn. "Power" colours the passives within a few
points by what each adds itself (DPS, effective HP or your skill
rotation's DPS), so the glow is on the passives that give it, small ones
too, and a passive that adds nothing stays dark; hovering one says how much,
alone and with the passives on the way. "Jewels" lists each
jewel socket you've allocated: "Socket N" centres on it, and its picker puts
one of the build's jewels in it or takes it out (PoB's Items tab's socket
slots); a socketed jewel shows on the tree in its rarity's colour, with its
radius ring (the passives it reaches ringed in its colour), and hovering the socket gives PoB's tooltip for the jewel. Next passives
are listed beside the tree (below). As in the other windows, changes are a
plan until saved or dropped. "Send to in-game planner" puts the build with
that plan on the game's own Build Planner list, as the Notes and share tab's button
does (below); while a search's result is shown there ("Show on tree"), it
sends that result, as `<build> (optimizer)`. Optional hotkey:
`pob_tree_hotkey`.

**Build (PoB's notes and sharing):** My character's Notes and share tab shows the build's notes (Path of Building's Notes tab;
`^xRRGGBB` colours as in PoB), saved with the build at once, or with the
open plan. "Build code" makes Path of Building's own code for the build as
the app has it (a plan included), to paste into any Path of Building or build site. "Share" sends
that code to pobb.in or poe.ninja, as PoB's own Share does, and gives the
link: the build is public there, and nothing is sent until you press it.
"Send to in-game planner" writes the build (a plan included) for PoE2's own
Build Planner: in game, open the passive tree, press "Build Planner" (top
left) and pick it, and the game highlights its passives (ascendancy and
weapon-set ones too), lists its skill gems with their supports, and marks
each gear slot with its unique, or a rare's base and mods. The file goes to
`Documents\My Games\Path of Exile 2\BuildPlanner` as `<build>.build`, in
the format GGG documents for tools like this; the game notices it while
running, and sending again replaces it. "Clear from in-game planner" takes
every build the app sent off the game's list at any time (only files the app
wrote: a poe.ninja export there stays). Nothing of the game's is read or
changed. Optional hotkey: `build_hotkey`.

**Build optimizer:** "Upgrades" in the menu button's list or the tray's
menu, on its Optimizer tab, lets Path of Building search your character's build for the
changes that give the most of what you pick: the skill's damage, or any
stat PoB counts (Poison DPS, Bleed DPS, Armour...;
poison and the like are offered even before the build has any), or
"Skill rotation DPS": each rotation you made in the Skill rotation window
is in the list by its name (picking one doesn't change that window's),
each change worked out over all its steps (slower, as each try is
several calculations). "Where the enemies stand" beside it starts at the
rotation's own layout and can be changed for the search (with more than
one enemy, it's the whole pack's DPS; `--layout loose` or `--pack N` from
the command line). "My bosses die in about ... seconds" under it is the
rotation's own (see the Skill rotation above): turn it on if your bosses
die fast, or changes that only pay off in a long fight are overvalued.
The slider under it weighs that against your EHP: all
the way right is full DPS, all the way left full EHP, and between them the
words under it say the trade ("1% more DPS counts as much as 3% more
EHP", where it starts); its right end is whatever you picked, the skill
rotation too, and its place is kept for each build. "Look for life
regen too", under it, counts the life you get back in a fight as more
EHP: regeneration, leech and life gained on hit (Energy Shield too), less
what your skill costs in life and what drains you (Berserk). It says
where your build stands now as a sum, and each change then shows its
life per second. The seconds beside it (10 to start with) say how much
it's worth: longer counts regeneration for more. With Berserk and
no Rage set in Configuration, it counts full Rage, and says so. Flasks, life recouped
and Energy Shield recharge aren't in it. Tick what
may change: the skill's support gems (each support's place tried with
every support gem that can support it, and the skill gem's empty support
sockets filled; with the skill rotation as the goal, on every skill the
rotation uses, each row naming its skill; how many sockets each skill gem
has comes with your character's import, and until one, or on a build you
made by hand, only the supports there are swapped), uniques (every unique in PoB's
database for each slot, a weapon only of the kind you hold), rares
(bought on the trade site by default: for each slot, Path of Building's
own weighted search for your goal, as the Trader's "Find best" makes it,
is sent once a search with the GGG sign-in (Settings > Character
import, with trade access) and its listings are tried in your build; the
best one that keeps your rules is listed as "Buy ... for <slot>" with its
asking price and seller, "Open on trade site" opens that listing and
"Travel" (an instant buyout) takes you to the seller's hideout; the
slot's budget, when set, caps them too; a note says when a slot's
listings did no better and which rule they broke. "Rares: craft from
bases" under the kinds makes them instead, which is slower: for
each slot a rare made on the base you wear and the best base of each sort
your level can wear (every ring, amulet and belt base, for their
implicits; a weapon of the kind you hold), filled one mod at a time with
the base's own prefixes and suffixes: three of each, one of a family, as
the game rolls them, each at the highest tier your level can wear (an
item asks for 80% of its highest mod's level), rolled mid-range, with
the sockets an uncorrupted item of its kind can have (two on a two-handed
weapon or body armour, one elsewhere); what the
build would otherwise lose, resistances first, is made up before what
gains most; the rare is listed with its mods: "Find similar on trade..."
opens its card, where you untick the mods that don't matter to you, then
"Find similar on trade" searches for rares like it in the price panel at
once (its filters can be changed there), or "Open on trade site" opens
that search on the site),
anoints
(every notable the game's recipes give, on your amulet; the step names
the three emotions), jewels (PoB's unique jewels, radius ones too, in your
tree's jewel sockets, and your own radius jewels, worn or spare, moved to
the socket where they give most; with passives ticked too, every socket
your points can reach is tried, the socket and the way to it bought with
the jewel when that beats spending the points on passives, so a radius
jewel ends up where the passives around it are worth most; a unique
whose copies differ, such as Pale Sovereign's Demand with its affinities,
Megalomaniac or Mageblood, is tried with one set of mods, Path of
Building's own: the row names them, its price is the cheapest listing on
the trade site with those very mods, with its seller, and a budget holds
that price; with a budget, one nobody sells is left out, with a note;
Path of Building's own Heart of the Well has a mod no Heart can roll, so
that one is put together from mods that can and that your build gains
from, as many of them as somebody sells within the budget),
socketables (every rune, soul core and
idol PoB allows, in the sockets your gear has, a socket-bound one already
there left alone; none in a Bejewelled
sword's, which are jewel sockets), flasks and charms (PoB's
unique ones in their slots, as many charms as your belt allows, each counted
as kept up: its slot ticked active, as PoB's own tick does, since PoB
has no uptime) and passives
(points to spend, PoB's count of your unspent ones to start with;
"Passives it may swap out": your allocated passives it may refund to take
better ones instead, all of them to start with; the weakest go first, swaps keep
coming while they gain, and the tree view lists them under "Refund";
each swapped passive also shows "+x% in the plan", what it's worth in
the finished plan, since its own number counts from where the refunds
before it left the build). Not refunded, and named under the result: a
passive with a line the app can't count, and those of a weapon set none of
the skills searched for use (they'd look worth nothing); refund those by
hand if you don't want them. Nor is one your gear or skills need.
Each step takes the change
that gains most by PoB's own calculation; attribute requirements stay
met (the weapon in your other weapon set included), and a build that starts
short of one is brought up to it first: an attribute passive gives the missing
attribute, one close by is taken, or a support makes way for one you can use.
If nothing it may change makes up for it, the result says how much is
short. The Spirit your skills reserve stays covered too. An item isn't
swapped out if it grants a skill searched for or holds passives of your
tree, and an off-hand a new two-hander leaves no hand for gets a "Take off"
row. Resistances and movement speed may not drop (untick to allow
it), nor may your mana run out sooner while attacking nonstop with the
skill (its cost against regeneration, leech and gains on hit; the summary
says how long it lasts, before and after), nor may enemy hits stun you more
easily (your stun threshold against what a hit deals after armour, and your
chance to avoid stuns; a build that can't be stunned stays that way, and
the summary says when a plan changes it). Nothing else holds damage or
EHP up: the slider alone weighs them. Gems and uniques above your level are left out unless
ticked. The window reads top to bottom: "Get the most [goal] for
[skill]" with the goal's value now (every gain is measured from it),
the slider from full EHP to full DPS, a
toggle for each kind of change saying what it will do (the passives' says
the points it will spend and how many it may swap), "Which slots, and how
much?" (your gear on the game's inventory: right-click a slot to skip it,
so it stays as it is and reads "Off", and again to search it; click one
for its settings, where you can tick "Up to" and set the most
anything bought for it may cost; the main hand and off-hand also say what
kinds of item they may take: the kind worn (as before), any kind the
other hand allows, or only those ticked, e.g. daggers only in the main
hand and any off-hand, kept for each build (rares bought on the trade
site are one search a kind, so "Any kind" asks for the five likeliest and
says which it left out); "Every slot" sets one budget on all of
them, or takes them off; the jewel sockets have a button of their own
below), and the Rules folded to one line (unfold them for the passives,
what must not drop and the time). Press "Find improvements": the search runs on a Path of
Building of its own, so the app's other windows keep working, and it goes
on with the window closed for as long as it takes (or until "Stop after"
minutes). Once it runs, the set-up folds to one line (Edit opens it again
after) and a card at the top of the window, there whatever else it shows, says
which step it's on ("Step 3 of 8: Rares", and the round: each round tries
every kind again, until a whole
round gains nothing), its clock and its calculations. "Work on" keeps it
to one kind of change for a while: Passives, Gear (uniques, rares, jewels,
flasks and charms), Gems or Runes & anoints, of those the set-up ticks. It
goes on from where the build stands, so nothing found is lost by
switching, and says what that kind has gained since; once nothing more of
it gains, the search goes back to Auto, every kind in turn. Its best so far
shows as it goes; "Stop and keep the best so far" keeps that. Beside it,
"Skip passives" (named after whatever it's trying now) leaves that kind of
change with what it found so far and goes on to the next, without stopping
the search; a skipped kind is struck out and isn't tried again in later
rounds. The results open with how it ended (finished, stopped by you, or
out of time: the last two may have more to find; any kinds you skipped are
named too), the goal's value it reached, and the other
numbers that moved; then each change with its picture (a gem's, a
passive's), what it added in the goal's own units on top of the changes
above it, and that as a share of where you started, so they add up; tabs
show Gear, Gems or Passives alone. Untick a change to leave it out (the
passives go in together, as one tree). "Put N changes in plan" makes the
ones ticked in the build's plan, then Save plan and Drop plan are right
there.
It never buys or crafts anything. Each unique it picks shows poe.ninja's
price (its cheapest uncorrupted listing), with the total. A slot's budget
is the one budget for everything bought for it: a unique there (by
poe.ninja's price; one it has no price for isn't tried then), a rare
bought there (by its listing), and the runes, soul cores and idols put in
it (by poe.ninja's price, added to the item's: with 50 ex on gloves, no
rune worth a divine goes in them), and an anoint on the amulet (its three
Liquid Emotions, by poe.ninja's prices). When a budget (or having nothing
to put it on) kept every anoint or socketable from being tried, the result
says so. A bought item gets your
current item's runes and anoint (as PoB's Trader does); since you'd buy
those again, their price counts with the listing's, and when the two are
over the slot's budget the listing is tried as it comes. Uniques have no
budget of their own. "Passives to always have":
find a passive by words in its name or text ("movement speed stealth") and
add it; the search never refunds it, and takes it first (with the way to
it) if it isn't allocated yet, whatever it adds. The list is kept for each
build, and the slots and budgets too (`<cache>/pob-calc/optimizer.json`),
with the currency they were set in: after a change of display currency
they are converted (50 ex reads as its worth in divines), or taken off if
nothing converts them. A unique budget kept by an older version becomes
every slot's. "Show on
tree" opens the passive tree window with the search's tree in place of
your build's: passives to take ringed in green, to refund in red, and
listed by name above it. The window's "Send to in-game planner" then sends
what's shown. Nothing is planned or saved; "Back to your build" shows your own
tree again. "Send to in-game planner" puts the ticked changes in the
plan (if they aren't in yet) and sends the build with them to the game's
own Build Planner (see Build above), as `<build> (optimizer)`, beside the
build itself: pick it in the passive tree's "Build Planner" and the game
highlights the passives to take. "Remove from in-game planner" takes it
off the game's list again ("Drop plan" drops the changes in the app).
"Compare with my build" lists every stat the ticked changes move, now and
after, and your skill rotations' DPS on both.
"Next five buys" puts the result in the order to buy it: at each step the
buy that gives the most for its price on your build with the ones before it
in, and never one that leaves an attribute, Spirit or a resistance short,
slows you or costs you a skill. When an item only holds together with
another, the two are one step. What costs nothing (passives, ordinary
support gems) comes first. Each step shows its price, what your goal and
Effective Hit Pool gain, and what you have spent and gained by then. It is
worked out on Path of Building, a step at a time, so it can take a few
minutes with a skill rotation; closing it stops the work. When the search picks uniques, the results show your gear as
the game's inventory does, on the game's own equipment panel: each item's
picture in its slot, its sockets with their runes and soul cores, and the
slots the search would change lit green with the new unique and what it
gains (hover a slot for the item, its price and what it replaces).
"Weapon set 2 too" searches both weapon sets together (set 1 for mapping,
set 2 for single target, say): the goal above is weapon set 1's, and set 2
gets its own goal and skill, with a slider for how much each set counts.
Each set is measured against where it starts, so a 20% gain counts the
same in either. Set 2's weapons are judged on set 2 (the set-up lists set
2's main and off hand beside the inventory, each with its own budget, else
set 1's weapon's), armour and jewellery must serve both, and the guards
(resistances, attributes, speed, mana, EHP) hold in both sets. A passive
can go to one set when that's worth more: a set 1 passive and a set 2 one
share a point (up to 24 each, as in game), so two sets that want different
passives get each its own for one point. Each change says what it did for
each set ("set 1 +4.2%, set 2 0%"), and set 2's numbers have a line of
their own. Kept for each build. The skill picked for set 2 is turned on
for set 2 in the plan if the build has it off there.
A skill kept to one weapon set in the Skills window (a Duelist's Cyclone on
set 2 only) is worked out in that set: searched alone, its set's weapons
are the ones tried, and a skill rotation step with it uses that set's
weapons and passives, as the Skill rotation window does.
Optional
hotkey: `optimizer_hotkey`.

The command line does the same without the overlay, on any system (a
Linux box too, with a clone of PoB named by `POE2_PRICER_POB_DIR`): `poe2-pricer optimize --file
<build.xml> --goal PoisonDPS --respec 5 --budget 50 --slot-budget "Gloves=20"
--skip-slot "Ring 2" --always "Silent Steps" --slot-kind "Weapon 1=Dagger"
--slot-kind "Weapon 2=any"` (`--budget` for every slot without its own;
`--slot-kind` takes PoB's base types, comma-separated, or `any`);
`--find-passive "stealth"` lists the passives those words find, with their
ids (small passives share names: give those by id), and `--prices
<file>` / `--save-prices <file>` take poe.ninja's prices from or to a file.

**Long search (leave it running for days):** the optimizer takes one
change at a time, the one that gains most on its own, so it never finds
two items that only pay off together. Pick "Keep searching" in the last
step of the set-up, "How long should it look?", and "Start searching" for
a search that does; or press "Keep searching from here" on a finished
quick search, which goes on from that answer. The set-up is the same for
both (goal, the skill rotation included, the slider from full EHP to full
DPS, what may change, slots and their budgets, rules). While one runs, a
strip at the top of the window says how it is doing and its best build so
far, with "Stop"; a quick search can be run beside it. The strip also names
the step it's on (hover it for all of them) and has the same "Work on"
buttons: Passives (whole trees) and Gear (combinations of uniques) go on
until you press another; Gems and Runes & anoints run out in minutes and
go back to Auto. Each starts from the best build found so far, and says
what it gained and how long ago it last found something. Switching takes
some seconds: the calculation going on is finished, then Path of Building
starts again from the best build. Auto alone finds what pays off only
together, such as an item that needs other passives, and goes on from what
the others found. One started by an older version has the buttons once
it's been stopped and continued. The search tries whole passive trees for your
build as it is first ("Search whole passive trees", on by default; see
below), as they gain a lot quickly, then the optimizer's own answer, which with a skill
rotation can take most of an hour, then whole trees again for that
answer's items, then every
unique on its own (ranked by what it adds), every two uniques together
(noting the pairs worth more together than apart), then threes and fours
made only from those pairs and the best uniques alone (far fewer than
every three), then it explores for as long as it's left (simulated
annealing), leaning towards the best uniques and the pairs found. Each
combination is tried with the gems, passives and runes searched again
around it, and the best ones with rares in the other slots: bought from
the trade site within the slot's budget, or crafted (the ideal rare for
those uniques), as "Rares" in the set-up says. Bought
rares are searched once per slot and worker, a slot the site's limits
held back again a minute later. It runs as its own program in the background, below normal
priority, pauses while the game is in front (tick "Keep searching while
I play" under "Keep searching" to have it go on; a running search takes the change by
itself, and unticking it pauses it again), and goes on from where it
was when started again (Continue), even after a restart. "Best builds
found" lists its best ten together with the quick answer of the same
set-up, best first, a line each: what the build does to your DPS and to
your EHP as two numbers (the DPS named for what it's of: Poison DPS, your
rotation's; every change is against your build as it is), when it was
found and how. Rotations it lowers are named there once "Compare with my
build" has worked them out. "Open" shows one, laid out on
the game's inventory: the slots a
find changes lit green, hover one to compare with what you wear; its
gems, passives and runes folded beside it, each with its picture, repeats
counted once (hover a passive for what it gives, and what the ones taken on
the way to it give; a gem for its text; a jewel socket names the jewel to put
in it, and shows it); with
"Put in plan" to try it, "Show on tree", and "Send to in-game planner",
which puts your build with the find on the game's own Build Planner list
as `<build> (optimizer)` in one press, leaving your build and any plan
alone; the search goes on meanwhile. Under the list, folded: what each
worker is on, and each find that beat the best before it (hover a line for
its items). Hovering a build's numbers says what the score that ranks it is
made of, with the main numbers now and with the find; "Compare
with my build" lists every stat of the Character window that changes (now,
with the find, and the difference, gains green and losses red) and each of
your skill rotations' DPS on both, for finds of any age. It's worked out
when opened, which takes some seconds. The search follows the
character as it's played: when the build changes (a level, passives,
sockets or gear, from the app's import or a save) and stays so for 10
minutes, the search moves to it by itself, runs the optimizer's own
answer again, tries its best finds again on it (kept until each has been
tried, whatever stops the search meanwhile), and goes on from where it
was (its unique combinations start again only when a level lets new
uniques into a slot). Passive points asked as "all of them" follow the
new count. A save or import that changes nothing of the character doesn't
count. It runs from its own copy of the program (in
`<cache>/pob-calc/long/bin/`), so the overlay updating itself, closing or
restarting never stops it. Each worker takes about 1 GB of memory. When
the PC runs out, or is about to, a worker gives its memory back and starts
again by itself once 2 GB are free, from where it was; the card says so
meanwhile, and the other workers go on. The optimizer's own answer is worked out
once, by the first worker, and the others start from it (as does a
search started again, unless the build changed): on a big set-up that
answer alone takes an hour. Each
set-up (goal, skill, slots and budgets, what may change) is its own long
search,
kept beside the others under "Other long searches": going back to a
set-up goes on with its search.
To start fresh, "Start over" on a stopped search forgets what it found and
searches its set-up again from nothing, "Clear" forgets the search (one
still running is stopped first), and "Clear all", shown when there are
several, forgets every long search of this build. Each asks first, as
nothing brings the finds back.
Whole passive trees: the optimizer adds or swaps a few passives at a time,
so it doesn't give up a whole branch for a better one further away, or
take passives worth something only together. With Passives ticked and
points to spend or refunds allowed, the long search measures what every
passive in reach is worth to your goal, uses those worths to compare
thousands of whole trees, and has Path of Building's calculation work out
the most promising in full: only trees worked out in full count as finds.
It keeps to the points and refunds you set, the game's rules, "Passives
to always have" and the limits on resistances and the rest. It moves on to
the uniques when it finds nothing better, and searches trees again around
each new best set of uniques. With Uniques unticked it only searches
trees, until you stop it. The more refunds you allow, the more it can
find. `--no-deep-passives` leaves it out on the command line.
From the command line: `poe2-pricer optimize --long` (the same options as
`optimize`; `--workers N`, `--hours H`, `--fresh` to forget what was
found, `--no-pause`), `poe2-pricer optimize --long --status` and
`poe2-pricer optimize --long --stop`. It's kept in
`<cache>/pob-calc/long/`.

**Next passives (where to put your passive points):** beside the passive
tree (untick "Next passives" to hide it), the passives your Path of Building build's tree can reach within a
few points (5 by default), ranked by what Path of Building's own
calculation says each adds per point spent, counting the passives on the
way: damage and effective hit pool together, damage only, defence only,
or any stat PoB counts that a passive changes (Poison DPS, Bleed DPS,
Armour...; kept in `passives_rank`).
Each row shows the DPS, EHP, life and energy shield change; hover it for
the passive's lines, the passives on the way and PoB's full comparison.
Click its name to centre the tree on it, or "Plan" to plan it and the way
to it. Ranked by a skill rotation it can take a minute or more: close the
window meanwhile and it goes on, the menu's row saying "working", then
"ready"; or fold the window up to its title bar (the arrow beside the close
button), which counts the time and says when it's done. A changed character
starts it again; an import that finds nothing changed doesn't. Until it is
done, a price check's "vs your gear" numbers wait for it.
Small passives are left out unless ticked, and so is a passive that
adds nothing itself, however good the small ones on the way to it are. The game's own tree
key (P) opens nothing in the app. `poe2-pricer passives` lists the same from the
command line (`--by damage`, `--small`, `--depth 3`). Needs your
character's build.

**Trade for items (Path of Building's Trader):** "Upgrades" in the menu button's list or the tray's menu, on its Trade for
items tab, is a window like Path of Building's "Trade for these items": a row for each gear slot
of your PoB build, with what you wear there. "Find best" has Path of
Building weigh every mod the slot can roll by what it adds to your build
(its own code, one calculation a mod), searches the trade site for the
items whose mods weigh the most, then has PoB score each listing against
your build: the row's list shows each with its price and its change for
the build ("+68.5%": the weighted change in Full DPS and Effective Hit
Pool, PoB's default weights). Hover a listing for the change in each
stat, PoB's own comparison lines and the item. "Sort by" orders them by
most gain, gain for the price, cheapest, or the search's own weight;
"Search weights..." changes what counts (any of PoB's stats, 0 to 1,
kept as `trader_weights`; "Add a stat" has a search box; "Skill rotation
DPS" is offered when your build keeps a skill rotation: the one picked
beside it (the Skill rotation window's at first) is played out for every
mod PoB weighs and
every listing it scores, so a search can look for what raises the damage
of the skills you actually use in turn, which is slower than PoB's own
stats; a rotation whose enemies die measures how fast packs die, not a
long fight), whether your
item's runes and anoint are put on each listing before it's scored (PoB's
default), corruption mods, mirrored items and the most to pay. "Highest
level" starts at your character's level in the build (change it, or
empty it for any). A build with more than one weapon set gets "Weapon
set I / II": the rows show that set's weapons, and every search and score
is worked out with that set in use (its own skill when the main one isn't
used in it), as PoB's Items tab's I / II buttons would; picking another
set clears what was found. It opens on the set your main skill is used in.
A line says so when the build keeps the skill to one set; change that in
the Skills window. (GGG's data
doesn't say which set a skill is used in: importing takes a skill off a
set whose weapon can't use it, and puts it back once the weapon fits. A
set you took it off yourself stays off.) Your tree's allocated
jewel sockets are rows too ("Jewel 1", with the notable each is near;
the passive tree window numbers them the same), and so are the jewel
sockets in an item you wear. Pick the kind of jewel to look for beside
one: Regular, Time-Lost, or one of the uniques whose mods differ from one
to the next (Megalomaniac, Heart of the Well, Against the Darkness, Pale
Sovereign's Demand). An off-hand has a kind to pick too, from what fits
beside your weapon: Shield, Buckler, Focus, Sceptre or a second weapon
(the trade site keeps each in a category of its own). It starts on the
kind you wear; "Every kind" searches shields, bucklers, focuses and
sceptres one after the other (up to three searches each, about the same
number of listings altogether) and ranks what they find together. If the
site holds one back, the row says which kinds weren't searched.
"Uniques too" (on at first) ranks uniques with the rares: Path of
Building tries every unique the slot can take at your level, and the
three that help your build most are looked up on the trade site by name,
the five cheapest listings of each (one a seller) scored by their own
rolls. With a most to pay, uniques poe.ninja prices above it are passed
over. In a jewel socket it goes with Regular jewels. It costs up to three
more searches a "Find best", sent without your sign-in.
A listing picked in one row isn't the first pick of
another, so two sockets start on two jewels. "Must have..." adds mods every search must have, each
with a least value if you like ("at least 10 Dexterity"): search the
trade site's mods by name, kept as `trader_required`. "Clear all" empties
every slot's results. "Open" by the picked listing shows that listing
on the trade site (the site has no page for one listing, so the app
sends one search, anonymously, for that seller's item of that base, item
level and price, and opens its page). An instant-buyout listing has
"Travel to hideout" in place of "Open" once you've logged in: it
takes you to the seller's hideout (see the price panel's Travel to
Hideout). "Open search" shows the whole
search; "Put in build" does PoB's Import Item: the
picked listing is added to your build, worn in that slot, and the build
saved (the old file is kept in the cache's `pob-calc/backups`). The
picked listings' prices add up at the bottom. Each "Find best" sends at
most three searches (a second one with a lower least weight when too few
match, as PoB does, or a higher one when too many; fewer mods if the
site says the search is too complex), beside the uniques', and fetches `trader_listings` (20)
listings, ten at a time, under the same rate limits as a price check.
The trade site takes these weighted searches only signed in, so they go
with your GGG sign-in from Settings > Character import, as PoB's
own Trader's do (nothing else is sent signed in). A sign-in made before
the Trader came can't trade: sign out and in again once. Needs your
character's build and that sign-in. `poe2-pricer trader` does the same from the command line
(`--slot Helmet` prints PoB's search; `--search` sends it and lists what
it finds, scored; `--weights "RotationDPS:1"` weighs by other stats than
the config's; `--weapon-set 2` works in weapon set II; `--rotation Bossing` picks the
rotation; `--slot "Jewel 60735" --jewel Time-Lost` looks for a jewel, `--slot "Weapon 2" --kind Focus`
for a focus).

**Told about upgrades:** tick "Tell me about upgrades" at the top of Trade
for items, set the most you'd pay for one item ("Up to 3 divine") and the
least it must gain ("Better by 5%"). While the game is open, the app then
looks at the trade site about six times an hour, one slot at a time, for
instant buyouts that make your character better by the window's search
weights (the line under it says which, and the rotation, which is
remembered for each build). "Slots..." leaves slots out. An item that
scores well is first put on in a copy of your build, and you only hear of
it if it still holds: not if it leaves you short of Strength, Dexterity,
Intelligence or Spirit, under a resistance cap, slower, without a skill you
use, or costs more than 5% of anything you weigh. When there is one, a small
note comes up in town or your hideout (never in a map) with its price, what
it changes and "Travel to hideout", and goes by itself after 45 seconds.
Everything found stays listed at the top of the window for six hours, and
is counted on the menu button until you have looked; the x puts one away.
Buying is always yours to do: the app never travels by itself.

These looks never hold up a price check: one only goes out when the trade
site's limits have room to spare for a whole price check besides. Each is at
most one search and one fetch. The searches for rares go with your GGG
sign-in, as "Find best" does; those for uniques go without. Path of Building
is started for a look only when there is something new to weigh, at low
priority, and not when the PC is short of memory (the line under the box says
so). `poe2-pricer upgrades --budget "3 divine" --looks 3` does a few looks
from the command line, for agents.

### Ask Claude

A chat about your character, an item, a price or the app: "What should I fix
first?", "Would this ring be better?", "What's the best upgrade for 5 divine?".
Open it from the menu button, the tray, or with a hotkey (`ask_hotkey`).

Claude is an AI made by Anthropic. Here it can use the app's own tools, so its
numbers are the app's: Path of Building's for damage and survival, the trade
site's and poe.ninja's for prices. The chat shows which one it is using. It can
still be wrong about what they mean.

- **You need a key from Anthropic**, and pay them for what you use. The window
  has the link: make an account, add a little credit, create a key, paste it.
  A question usually costs a few cents, up to about 25 cents for one that takes
  a lot of looking up. The chat's cost so far is always shown (Anthropic's bill
  is what counts). A long chat costs more per question: **New chat** starts over.
- **Two models**: the best one, and a cheaper one for about half as much.
- **It asks before it changes anything.** A change to your build is shown with
  what it does to your damage and survival. Say yes and it goes into the build's
  plan, which you can undo, save or drop in My character. A skill rotation is added
  beside your own. It can't touch the game, buy anything or message anyone.
- **Found a fault in the app?** Tell Claude to report it. You see the whole
  report, can change it, and choose. Keys, email addresses, account and character
  names and build codes are taken out first. (The service that receives reports
  isn't set up yet; until then you copy the report and pass it on yourself.)

**What goes where:** your key is stored encrypted on your PC (`claude.dat`
beside the cache folder, readable only by your Windows user) and is sent only to
Anthropic. Your questions, and what the tools say about your character while
answering them, go to Anthropic too. Chats aren't kept when the app closes.
**Key..., Forget my key** deletes the key.

For agents: `poe2-pricer ask "question"`, with the key in `ANTHROPIC_API_KEY`;
what it would change is printed, never done.

### Progress

"Progress" in the menu button's list or the tray has five tabs: Campaign
(below), the Road to 100, Maps, the Death journal and Boss times. Optional
hotkeys: `campaign_hotkey` and `road_hotkey`.

#### Road to 100

How the character you're playing is getting on:

- **How far:** the percent of the level, and of all the experience to
  level 100 (level 92 is about halfway).
- **How fast:** the maps and the hours of play to the next level, XP an
  hour, and the hours to level 100, from your last couple of hours of play.
  Time in your hideout counts for up to 5 minutes a visit; time away
  doesn't. When a map's level is too low for you, it says how little XP it
  gives.
- **If you die:** what a death costs in play, bare and with an Omen of
  Amelioration, and the omen's price.
- **This session:** time played, maps, deaths and what they cost.

**The omen:** the app can't see your inventory. The game's log does say when
an omen is used up, so tick "I have one active" when you activate one, and
it clears by itself when you die. A note on screen reminds you when you
start playing without one ticked, and after a death that used one up or had
none; untick "Remind me on screen" to stop that.

Your experience comes from GGG, so sign in under Settings > Character
import. GGG saves it from time to time, so it can trail the game a little.
Without a sign-in the pace goes by your level-ups alone. What a death costs
and what low maps give are players' figures: GGG doesn't publish them.

#### Maps

Which maps and waystone mods suit your build: how many you ran, the average
time in one, how often you died, and about how much XP an hour they give.
Maps from before you had this are there too, as far back as the game's log
goes.

- **By map / By waystone mod:** a click on a heading puts the best first:
  fastest, safest or most XP. Anything you ran fewer than 3 times is grey and
  comes last, since it may be chance.
- **Waystone mods** aren't in the game's log. Price check the waystone in
  your hideout before you put it in, and its mods go with the next map you
  enter. The tab says which waystone it holds; "Not this one" (or "Not this
  waystone", once in the map) puts a wrong one right. One you check inside a
  map is taken for a drop and goes with nothing.
- **Latest:** every map one by one, with its waystone's mods. Untick "Count
  this map" to keep one out of the averages.
- **Not counted:** the map you're in, one you left within a minute, and
  pinnacle bosses' arenas. Time in your hideout or away isn't the map's.
- **XP** is about: GGG's number comes now and then, and is shared over the
  maps you ran since by time. After more than a few maps without one, or
  without a sign-in to GGG, those maps have none. What a death takes isn't
  held against the map.

The log never says that a map was completed, so every map you enter counts.
For agents: `poe2-pricer maps` prints it all as JSON.

#### Death journal

This tab lists every death of
your character, newest first: when, in which area and at what level, and
what it cost. Deaths from before you had the app are there too, as far back
as the game's log goes.

**What killed you** isn't in the log. The game shows it in its Death
Summary, which only you can open. So after a death a small note comes up at
the top of the screen:

1. Open the Death Summary (the small chart button by Resurrect).
2. Press **F8**, or the note's "Take picture" button.

The app takes a picture of the game's window, cuts it to the summary, and
reads it with Windows' own text reading: the damage of each kind, how long
it took and how many hits. The journal keeps the numbers and the picture
(the newest 60 pictures), and says which damage was the worst of your last
10 summaries. If the numbers read don't add up to the total, it says so.

The note goes when the picture is taken, when you close it, or when you
leave the area; the death is in the journal either way. Your omen reminder
is in the same note. F8 is also the game's own screenshot key: the app takes
it only while the note asks for a picture. Another key is `recap_hotkey`
(Settings, "Death picture key"); the journal's box turns the note off.

Nothing is read from the game's memory and nothing is sent to it. The game
must be in Windowed or Windowed Fullscreen, and Windows needs a language with
text reading (English has it). For agents:
`poe2-pricer deaths` prints it as JSON, and `poe2-pricer deaths --picture
summary.png` reads one picture (Windows).

#### Boss times

How long your bosses take to die.

- **Timing a kill:** click the small hourglass over the game when the boss
  can first be hurt, and click it again when it dies. The time counts up
  beside it. A key does the same: set "Boss timer key" in Settings
  (`boss_timer_hotkey`; none to start with). Drag the hourglass to move it;
  Settings can hide it (`boss_timer_button`), and with a key set it still
  shows while a fight is timed.
- **Not counted:** a fight you die in, one you leave the area during, one
  you right-click away, and one left running for 10 minutes.
- **The averages** are over your last 20 kills, so they follow your build as
  it grows. Pinnacle bosses have their own, told by their arena; a click on
  "Map boss" or "Pinnacle" in the list moves a kill to the other. "Remove"
  forgets one timed wrong.
- **Your damage over your own average:** from 3 kills on, tick "Use my boss
  timer" under "The fight" in the Skill rotation window (or beside the
  optimizer's rotation goal). The fight's length then keeps up with your
  average, in whole seconds, once it has moved by a second or more.

- **By itself:** Settings > "Boss timer runs by itself (new)"
  (`boss_timer_auto`, off to start with; new, and still being tested).
  While you're in a map or a pinnacle boss's arena, the app looks at the
  boss's health bar at the top of the screen four times a second. The time
  starts when the bar first drops, so a boss's opening speech isn't counted,
  and stops when the bar goes. It's kept only if "Map Completed" follows, so
  other unique enemies don't count. Your own presses still work, and go
  first. The game must be in English, and Windowed or Windowed Fullscreen.

The game's log never says when a boss fight starts or ends, or that a map
was completed, which is why this reads the screen. The pictures are ordinary
ones of two small parts of it; none is kept, and nothing is read from the
game or sent to it. `poe2-pricer boss-times` prints the kills and averages
as JSON; `poe2-pricer boss-times --picture screen.png` says what the timer
sees in a picture of the whole screen (Windows).

### Campaign tracker and the game's log

The Campaign tab of "Progress" in the menu button's list or
the tray's menu is for the campaign. "Rewards" lists, act
by act, every permanent bonus the campaign gives that you could walk past
(spirit, resistances, life, charm slots, the reward choices) and the
Books of Specialisation with their weapon set passive points, each with
where to find it, read from the game's own files. They tick themselves:
the books when the game's log says you got the points, and the bonuses
(choices too, showing which one you took) from your character on GGG's
site, asked when the app starts, after each change of zone (at most
every 90 seconds), every 5 minutes in the same zone, and when you open
the window, when you've signed in under Character import; the
game's log no longer says when you receive one. The log doesn't name
your character when you log in either (only at its next level-up), so
GGG's list of your characters says which one you're playing: asked at
start and once you're in a zone after logging in. "(you are here)" marks the ones in the
zone you're in. `poe2-pricer campaign --ask` asks GGG once from the
command line.
"Quest items" lists each act's quest items: where to find them, what to
do with them and what they lead to; the log doesn't say when one is
picked up, so tick those yourself (tick or untick anything: the log's
own record comes back if you change your mind). It shows only the
character you're playing: party members never count (the log tells
their level-ups too), and once you've signed in under Character import, only your account's characters can be the one playing. Each of
your characters keeps its own ticks. "Hide done" leaves only what's left, and stays ticked next time. Kept in `campaign.json` in the cache.

**The game's log:** `poe2-pricer log` reads the game's own log,
`logs/Client.txt` in the install (the configured `game_dir`'s, else the most
recently written one found, Steam or standalone), and lists what happened
lately: areas entered with their level, level-ups, deaths, buyers' whispers
read back (item, price, league, stash tab and spot), trades accepted,
rewards (skill points, spirit, resistances), passives allocated and NPC and
boss lines, then where you are now (area, act). `--follow` keeps showing new
events as the game writes them, `--chat` adds public chat, `--json` prints
JSON lines. GGG allows overlays to read the log; the app only shows what it
reads, never sends anything to the game because of it, and doesn't write
chat or other players' names to its own log. The overlay follows it for
the campaign tracker's ticks and to notice when you switch character, so
the Path of Building numbers follow the character you play.

**The game's data tables:** the app reads a few of the game's own tables
from the Steam install, once after each patch (about a second), and keeps
them in the cache as `game/data.json`:
- every area's name, act and level, so the log shows "entered The Grelwood"
  rather than `G1_4`;
- every item the in-game Currency Exchange trades, with its category. A
  stackable is looked up on poe.ninja under the exchange's category first
  (Forgemarks under "Conquerors", Alloys under Verisium), then by words in
  its name as before, so a new league's currency is priced from its first
  day.

GGG publishes no layout for these tables. Each read checks rows whose values
are known (`G1_town` is act 1's town, Clearfell Encampment; the Orb of
Augmentation is Currency). When a patch moves a column, the app says so in
its log and carries on as before: routing by name, area ids in the log.

### The game's look, icons and pictures

Currency icons come from the game's own files: the Steam install's
`Bundles2` folder is read (never written), each icon the trade site's list of
stackables names (currency, omens, soul cores, runes and the rest, about 650)
is decoded and kept as a PNG in the cache's `icons` folder, and
they are extracted again when a patch changes the game's index. The overlay
does this by itself when it starts; without an install it shows currency
names instead. The install is found by itself: Steam's own folder (from
the registry, or the usual places) and every library it lists, then a
`SteamLibrary`, `Steam` or `Games\Steam` folder on each drive; with
several, the one played last. Settings shows the folder found in the empty
Game folder field; type a folder there to use another. The standalone
client (`Content.ggpk`) isn't read.

The item being priced shows its picture in the panel's title, from the same
files: EE2's item list names each base's, unique's and gem's art (a
Runemastered or Runeforged base uses the plain one), and for an item the list
lacks, a trade listing of the same base or unique does. Each picture is
extracted the first time it is needed (the game's index takes about half a
second to open, once; a picture about 10 ms) and kept in the cache's
`icons/items` folder until a patch.

The panel also looks like the game's own tooltips, from the same files: the
item's name sits in its rarity's header bar (a unique's or a rare's name over
its base type) in Fontin SmallCaps and the rarity's colour, sections are
parted by the rarity's separator line, and all text is Fontin SmallCaps, as
the game's labels and buttons are. The panel closes with the game's own
round close button (brighter under the pointer, darker when pressed), and
so do the app's other windows, which
have the app's own title bar instead of Windows' frame: drag it to move
the window, double-click it to maximize, drag an edge or corner to resize.
Every window folds up to its title bar with the arrow beside the close
button, to be out of the way without closing it; the arrow again (or a
double-click on the bar) opens it out to the size it had. What it is working
out goes on, and the build optimizer's and the passive tree's bars say how far
they are. (The price panel, which closes by itself, doesn't fold.)
The menu button is the game's own HUD menu button (three bars in its
ornate gold frame), and the crafting simulator's orbs, omens and essences sit in the game's square
gold-cornered slots. Market at a glance and the Settings are
dressed as currency: the Market's header bar names the open tab, the
Settings' bars name its sections. The font and the 4K tooltip art are extracted into the cache's `ui` folder when the
overlay starts (about a second, once a patch) and never shipped. Untick
"Use the game's fonts and tooltip frames" in Settings (`game_look`) for the
plain look; without an install the panel looks plain anyway.

## Command line

Everything the overlay does has a command behind it, and all but the
overlay, `preview`, `harness`, `trader` and `pob-import` run on any OS.

```sh
poe2-pricer                             # the overlay (Windows)
poe2-pricer config                      # show the settings, writing the defaults on first run
poe2-pricer parse --file item.txt       # item text -> parsed item JSON (`-` reads stdin)
poe2-pricer query --file item.txt       # the trade search it would send; --plan shows every stat
poe2-pricer check --file item.txt       # price it; --league, --json, --bulk, --file again for more
poe2-pricer market --tab Omens          # Market at a glance: a poe.ninja category, dearest first
poe2-pricer shop --account Name#1234     # what that account has for sale (for agents; --price judges each)
poe2-pricer trade-search --name "Seske's Spoon" --corrupted --sockets 3  # a quick trade search by hand (for agents)
poe2-pricer loot-filter                 # write the loot filter once, as its window sets it (--out elsewhere, --scan-bases)
poe2-pricer backtest collect --out dir --categories weapon.dagger  # sample real rare listings (slow: a search and a fetch a minute)
poe2-pricer backtest run --sample dir   # replay checks against the sample, offline: scores and per-mod evidence
poe2-pricer icons                       # extract the currency icons, fonts and tooltip art from the game's files
poe2-pricer log --follow                # what the game's log says: areas, level-ups, buyers, NPC lines
poe2-pricer campaign                    # the campaign's rewards you can miss, and which your character has
poe2-pricer pob --item item.txt         # your Path of Building gear, and how an item compares
poe2-pricer pob --item item.txt --dps   # and Path of Building's own DPS numbers for it
poe2-pricer passives                    # where to spend the next passive points, by PoB's numbers
poe2-pricer gems                        # the skill gem planner: supports ranked by PoB's numbers
poe2-pricer pob-import                  # import your character into the PoB build (Windows; signs in once)
poe2-pricer pob-edit '{"kind":"level","level":90}' --save  # edit the PoB build as PoB's tabs do, with undo
poe2-pricer planner                     # send the PoB build (with its plan) to the game's own Build Planner
poe2-pricer planner --remove-all        # take every build the app sent off the game's Build Planner
poe2-pricer optimize --goal PoisonDPS --respec 5  # the build optimizer: PoB's best gems, uniques, rares (bought; --craft-rares to make them) and passives (--only rares: one kind)
poe2-pricer optimize --goal rotation              # ... for the skill rotation's DPS (--rotation <name> for another)
poe2-pricer optimize --budget 50 --always "Silent Steps"  # up to 50 ex a slot; a passive always had
poe2-pricer optimize --slot-budget "Gloves=20" --skip-slot "Ring 2"  # a slot's own budget; a slot left alone
poe2-pricer optimize --slot-kind "Weapon 1=Dagger" --slot-kind "Weapon 2=any"  # main hand daggers only, any off-hand
poe2-pricer optimize --goal PoisonDPS --balance 40  # the DPS to EHP slider: 40% Poison DPS, 60% EHP (100: DPS alone, 0: EHP alone; default 75)
poe2-pricer optimize --balance 50 --recovery 10  # life got back in 10 s of a fight (regen, leech, less life costs) counts as EHP
poe2-pricer optimize --goal PoisonDPS --long     # the long search: runs until stopped, resumes where it was
poe2-pricer optimize --long --status             # where every long search is, its best finds and tally
poe2-pricer optimize --set2-skill "Viper Strike" --set2-goal PoisonDPS --set1-weight 40  # both weapon sets: set 2 told by its own skill and goal
poe2-pricer pob-update                  # fetch and check the newest PoB for the app's own copy (--back)
poe2-pricer trader --slot Helmet --search  # PoB's "Trade for these items" for a slot (Windows)
poe2-pricer upgrades --budget "3 divine" --looks 3  # looks for upgrades for sale, as the overlay does in the background (for agents; --json)
poe2-pricer preview --file item.txt --out panel.png   # the overlay's panel as a picture (Windows)
poe2-pricer preview --market Currency --out market.png  # Market at a glance as a picture
poe2-pricer harness --script steps.json --out-dir out   # drive the overlay from a script (Windows)
```

**Quick trade searches.** `trade-search` asks the trade site anything,
without an item to copy: `--name` (a unique; its base is looked up),
`--type` (a base, spaces optional; close names are offered for a
misspelt name or base), `--category`,
`--rarity`, `--corrupted`, `--sockets`/`--sockets-max`, `--ilvl`,
`--quality`, `--stat` (an id or words of the stat's text, with
`=MIN..MAX`), `--status`, `--price-in`/`--price-max`, and `--query` for
the site's own JSON (a whole request or its `query`), which the flags are
laid over. It lists matching listings cheapest first, one a seller, with
their mods and the estimate a check would give; `--listings N` fetches
more (up to 100), `--json` prints it all, and `--dry-run` only prints
the request. It goes through the same rate limiter as the overlay, so
it can't spend the trade site's limits faster than checks do.

**Backtest.** `backtest collect` takes ten rare listings in each of 18
price brackets (under 1.5 ex to over 500 ex) for each trade category
given, at one search and one fetch a minute: the trade site blocked a
faster collector for 10 minutes, twice, though its published limits were
only half used. Run it again on the same folder to carry on. `backtest run`
then prices every item of the sample as a check would, against the rest of
the sample (never its own listing or its seller's others), with top mods
and with all mods, and prints how far the estimates land from the asks
(in doublings: 1.00 is off by 2x), how often within 2x, the bias, and how
well they order items by worth, beside a plain "category median" guess.
It then lists each mod's evidence per category: how much more items with
it ask (lift), whether its top tiers ask more, and its rating in the
top-mods pick, to tune the ratings by hand. The overlay also keeps every
rare listing its own checks fetch in `<cache>\backtest\observed`, a sample
`backtest run --sample` reads as it grows. Asking prices aren't sales: read
the scores against each other (before and after a change, top against
all), not as the market's.

Pass `--config <path>` to any command to use another config file, and
`--cache-dir <path>` to keep downloaded data elsewhere. The cache folder must
be writable: the trade site's rate limits and poe.ninja's hourly budget are
kept there for the next run, so if they can't be, nothing is sent and the
error says so. `POE2_PRICER_LOG=debug` shows what the program does (even at
`trace`, the WebSocket library's own trace lines, which would hold the live
search's session cookie, are left out).

## Config

`%APPDATA%\poe2-pricer\config.toml` on Windows (`~/.config/poe2-pricer/` elsewhere),
written with the defaults on first run. Set `contact_email` before using trade
searches: it goes in every request's User-Agent, and the app sends no trade
request without it. Cache and logs live under `%LOCALAPPDATA%\poe2-pricer\`.
You can edit the file while the overlay runs: when the overlay saves (the
Settings, or a dragged menu button) it changes only the keys it changed,
over the file as it is then. A value of the wrong kind is reported with its
key (`alert_move_pct: invalid type …`).

| Key | Default | Meaning |
| --- | --- | --- |
| `contact_email` | `""` | Required for trade searches; sent in the User-Agent |
| `league` | `""` | Trade league; empty means the first non-Standard league |
| `hotkey` | `"Ctrl+D"` | The price-check hotkey (not Ctrl+Alt+C: the app sends those keys to copy) |
| `window_title` | `"Path of Exile 2"` | The copy shortcut is sent only to this window |
| `restore_clipboard` | `true` | Put back what was on the clipboard (only when the copy changed it) |
| `price_copied_items` | `true` | Price an item's text the game copies by itself while it's in front (the trade market's copy button, Ctrl+C over an item); nothing is sent to the game |
| `stat_range_pct` | `10` | How far below each rolled value a stat filter starts |
| `listing_status` | `"securable"` | `securable` (instant buyout), `available` (instant buyout and in person), `online` or `any`. A `securable` search finding fewer than 5 is searched again as `available` (if that search is refused, what the first found is kept, with a note) |
| `match_base_type` | `false` | Add the base type to rare searches |
| `quick_mods` | `true` | Search a magic or rare item by its 4 most valuable mods ("top mods"); `false` searches every mod that isn't filler. The panel switches either way. Set in the config file (not in Settings) |
| `display_currency` | `"exalted"` | Currency prices are shown in |
| `game_dir` | `""` | The game's install folder, for currency icons; empty means find the Steam install |
| `collapse_listings` | `true` | One listing a seller; `false` shows a seller's repeats as "×N" |
| `wait_for_search` | `true` | Rare and magic items and most gems wait for Search (EE2's smart initial search) |
| `boss_timer_button` | `true` | Show the boss timer's hourglass over the game |
| `boss_timer_x`, `boss_timer_y` | `16`, `280` | Where it is; drag it to move it |
| `boss_timer_auto` | `false` | Start and stop the boss timer by the boss's health bar on the screen |
| `boss_timer_hotkey` | `""` | The key that starts and stops the boss timer, taken only while the game or one of the app's windows is in front; empty = none |
| `menu_button` | `true` | Show the menu button, which opens the app's windows |
| `game_look` | `true` | Draw the panel with the game's fonts and tooltip frames (read from its files) |
| `ui_scale_pct` | `100` | How big the panel, the Settings, the Market (and its button) and the crafting window are drawn, 50 to 300 percent; "UI scale" in Settings |
| `menu_x`, `menu_y` | `16`, `240` | Where the menu button is, in points; dragging it sets them (an older config's `market_x`, `market_y` are taken) |
| `market_window_x`, `market_window_y` | `400`, `120` | Where Market at a glance opens (its top left, in pixels; kept on the nearest screen); moving the window sets them |
| `market_window_width`, `market_window_height` | `0`, `0` | Its size in pixels (0: its own size); resizing the window sets them |
| `shop_account` | `""` | Whose shop the Market's My shop tab shows (`Name#1234`); empty = the account signed in to GGG |
| `character_window_x`, `character_window_y`, `character_window_width`, `character_window_height` | `420`, `90`, `0`, `0` | Where the My character window opens and its size, in pixels (0: its own size); saved when you move or resize it |
| `sheet_sidebar` | `true` | Show the character's stats beside My character's tabs |
| `upgrades_window_x`, `upgrades_window_y`, `upgrades_window_width`, `upgrades_window_height` | `700`, `120`, `0`, `0` | The same for the Upgrades window |
| `crafting_window_x`, `crafting_window_y`, `crafting_window_width`, `crafting_window_height` | `640`, `100`, `0`, `0` | The same for the Crafting window |
| `trader_window_x`, `trader_window_y`, `trader_window_width`, `trader_window_height` | `760`, `160`, `0`, `0` | The same for Trade for items in a window of its own |
| `checkup_window_x`, `checkup_window_y`, `checkup_window_width`, `checkup_window_height` | `540`, `140`, `0`, `0` | The same for the Check-up window |
| `road_window_x`, `road_window_y`, `road_window_width`, `road_window_height` | `500`, `160`, `0`, `0` | The same for the Progress window |
| `settings_window_x`, `settings_window_y`, `settings_window_width`, `settings_window_height` | `640`, `130`, `0`, `0` | The same for the Settings window |
| `death_pictures` | `true` | After a death, ask for a picture of the game's Death Summary (the Death journal's box) |
| `recap_hotkey` | `"F8"` | The key that takes that picture, held only while the note asks for it; empty = only the note's button |
| `omen_reminders` | `true` | Remind on screen when no Omen of Amelioration is ticked as active, and after a death that used one up or had none (the Road to 100's "Remind me on screen") |
| `sheet_window_x`, `sheet_window_y`, `sheet_window_width`, `sheet_window_height` | `580`, `120`, `0`, `0` | The same for the Character window |
| `calcs_window_x`, `calcs_window_y`, `calcs_window_width`, `calcs_window_height` | `620`, `100`, `0`, `0` | The same for the Calcs window |
| `rotation_window_x`, `rotation_window_y`, `rotation_window_width`, `rotation_window_height` | `640`, `120`, `0`, `0` | The same for the Skill rotation window |
| `pob_config_window_x`, `pob_config_window_y`, `pob_config_window_width`, `pob_config_window_height` | `660`, `80`, `0`, `0` | The same for the Configuration window |
| `skills_window_x`, `skills_window_y`, `skills_window_width`, `skills_window_height` | `700`, `90`, `0`, `0` | The same for the Skills window |
| `items_window_x`, `items_window_y`, `items_window_width`, `items_window_height` | `740`, `100`, `0`, `0` | The same for the Items window |
| `pob_tree_window_x`, `pob_tree_window_y`, `pob_tree_window_width`, `pob_tree_window_height` | `760`, `80`, `0`, `0` | The same for the passive tree window |
| `build_window_x`, `build_window_y`, `build_window_width`, `build_window_height` | `780`, `120`, `0`, `0` | The same for the Build window |
| `optimizer_window_x`, `optimizer_window_y`, `optimizer_window_width`, `optimizer_window_height` | `800`, `140`, `0`, `0` | The same for the build optimizer |
| `panel_x`, `panel_y` | `1300`, `120` | Where the price panel opens (its top left, in pixels; kept on the nearest screen); dragging its title sets them. (`overlay_timeout_secs`, from before the panel closed only by its x, is read and dropped.) |
| `market_favourites` | `[]` | Starred rows in Market at a glance (`Category:id`); click a star to change |
| `alert_move_pct` | `15` | Flag a favourite that moved this many percent since you last looked; `0` turns alerts off |
| `good_base_min` | `10` | A base worth this many exalted orbs or more is called a good base |
| `pob_import_minutes` | `15` | Once signed in, import the character at start and this often while the game is open; 0 = only "Import now" |
| `pob_skill` | `""` | The skill Path of Building's DPS numbers are for (picked in the panel's dropdown); empty = the build's own main skill |
| `ask_cheaper` | `false` | Ask Claude uses the cheaper model; picked in its window |
| `market_hotkey`, `loot_filter_hotkey`, `campaign_hotkey`, `checkup_hotkey`, `road_hotkey`, `sheet_hotkey`, `calcs_hotkey`, `rotation_hotkey`, `pob_config_hotkey`, `skills_hotkey`, `items_hotkey`, `pob_tree_hotkey`, `build_hotkey`, `optimizer_hotkey`, `trader_hotkey`, `craft_hotkey`, `ask_hotkey`, `settings_hotkey` | `""` | A hotkey that opens and closes that window (as its row in the menu button's list), taken only while the game or one of the app's windows is in front; set in Settings' "Window hotkeys"; empty = none |
| `build_history_damage` | `""` | The skill rotation the build history's damage is of, by name, or `main skill` (picked in My character's History tab); empty = a boss rotation, if there is one |
| `passives_rank` | `""` | What Next passives (beside the passive tree) ranks by: `both`, `damage`, `defence` or a Path of Building stat such as `PoisonDPS` (picked in its window); empty = both |
| `campaign_hide_done` | `false` | The Campaign window's "Hide done" box: show only what's still to get (ticked there) |
| `trader_weights` | `"FullDPS:1, TotalEHP:0.5"` | What the Trader's searches and scores weigh: Path of Building's stats, each 0 to 1 ("Search weights..." in its window) |
| `trader_listings` | `20` | Listings the Trader fetches for a slot, 1 to 100 |
| `trader_uniques` | `true` | The Trader looks for uniques that help too, ranked with the rares ("Uniques too" in its window) |
| `upgrade_watch` | `false` | Look for upgrades for sale in the background ("Tell me about upgrades" in the Trader's window) |
| `upgrade_budget` | `""` | The most to pay for one, such as `3 divine` (exalted, chaos or divine); empty = no looks |
| `upgrade_least` | `5` | The least an upgrade must gain, in percent, 1 to 100 |
| `upgrade_skip` | `[]` | Slots not looked at ("Slots..." beside it) |
| `flip_watch` | `false` | Look for things for sale too cheap in the background (the tick in the Market's Flips tab) |
| `flip_spend` | `""` | The most to pay for one, such as `5 divine` (exalted, chaos or divine); empty = no looks |
| `flip_profit` | `"1 divine"` | The least one must make, sold for a little under the next cheapest |
| `craft_budget` | `"1 divine"` | The most to spend on crafting one item ("Spend at most" in the Crafting window) |
| `long_search_while_playing` | `false` | Long searches go on while the game is in front, rather than pause ("Keep searching while I play" in the build optimizer) |
| `trader_required` | `""` | Mods every Trader search must have, with least values (set with "Must have..." in its window) |
| `waystone_avoid`, `waystone_want` | a starter list each | Waystone mods marked red / green (mod lines with numbers as `#`); click a mark in the panel to change them |

## Building and testing

Rust 1.94.1 or newer.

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
POE2_GAME_DIR="C:/path/to/Path of Exile 2" cargo test -p pricer-bundle --test live -- --ignored --nocapture
```

`probe_search_paths` among them says which of the two trade search paths the
site takes (`pricer_net::trade::SEARCH_PATH` should be the one that works).
Most of the trade site's responses in `fixtures/http/trade/` are written by
hand (the site refused the build machine; its README says which are recorded);
poe.ninja's in `fixtures/http/ninja/` are recorded.

### Looking at and driving the overlay without the game

`preview` runs the overlay's own code without the game, the hotkey or a
mouse: it prices the item text, opens the panel, saves the panel's rendered
frame as a PNG and quits. `--hover N` shows listing N's tooltip (0 is the
first), `--bulk` presses "Bulk offers" for a stackable, `--at X Y` puts the
panel by that point on the screen. It sends the
same requests a check does, and needs no tray or hotkey, so it can run
beside the overlay.

`preview` and `harness` keep out of your way: their panel shows on a
monitor other than your main one, or off every screen if you have just one,
and never takes the keyboard. `--screen main` puts it on the main monitor
to watch it (`--screen off` hides it even with a second monitor); `--at`
and a saved panel place are read as if on the main monitor either way. The
mock scripts below take `--screen` too.

`scripts/preview_mock.py` takes pictures without sending anything to GGG or
poe.ninja: it runs stand-ins for both sites (`scripts/mock_sites.py`, with
made-up listings: repeated sellers, every seller state, mixed currencies, or
price fixing) and runs `preview` for each item file against them. See its
docstring.

`harness` drives the overlay from a script, for testing it without the
game, a mouse or a keyboard. The script is a JSON list of steps: price an
item, open the Market or Settings, wait for the answer, hover, click, scroll
and type (widgets are named by their text, or by role for text boxes), take
pictures, dump every widget with its place, dump the app's state as JSON,
and check what shows (`expect`, `expect_text`, `expect_gone`,
`expect_no_text`, `expect_opened`) and what the app holds (`expect_state`,
a JSON pointer into the state dump: equals, contains or exists) and logs
(`expect_log`, `expect_no_log`). A `config` step changes settings in the
running app (checked like the config file, not saved). Run against the
stand-in sites, a `mock` step makes them answer as told from then on (a 429
with Retry-After, a 403 challenge page, a server error, a slow answer, no
results, after letting some requests through) and `expect_requests` checks
what the app sent (method, path, body; a count, a minimum, a maximum): the
suite uses them to check the trade rules (no request during a rate-limit
wait, at most three searches a check, a failed fetch keeping what was
found). The steps are listed at the top of
`crates/pricer-app/src/gui/harness.rs`. Input goes to the app alone: the
Windows cursor doesn't move and the window never takes the keyboard. A
hover or click acts only on a widget egui has under the pointer: one
scrolled out of view fails the step until a `scroll` brings it in. Links
are noted, not opened; a session is never saved or forgotten. Each step's
result goes to `transcript.jsonl`; a failing step saves `failed.png`, the
widgets and the state, and the command exits non-zero. Run on its own,
`harness` uses your real config and cache, so a script that clicks Save in
the Settings or changes the Market's favourites changes them for real; give
`--config` and `--cache-dir` to keep a run apart.
`scripts/harness_mock.py` runs a script against the stand-in sites with a
scratch config and cache. `scripts/harness_suite.py --out-dir <dir>`
runs every script in `scripts/harness/` that way and checks
each ended as it says: passed, failed at the step it names (a check that
must catch something), or refused before running. `scripts/fake_client_log.py` appends lines in the
game's log format (a short session, or lines of your own) for `log --follow`
to read.

What needs checking by hand, on Windows and in game, is listed in
[docs/manual-checks.md](docs/manual-checks.md).

## Credits

The stat and item data in `data/en/` come from
[Exiled Exchange 2](https://github.com/Kvan7/Exiled-Exchange-2) (MIT, see
[`data/LICENSE-EE2`](data/LICENSE-EE2) and [`data/SOURCE.md`](data/SOURCE.md)),
which is also the reference this app's parsing and queries follow.

The crafting simulator's modifier pools and weights are
[Craft of Exile](https://www.craftofexile.com/)'s community estimates
(built with the Prohibited Library's research), fetched at run time on the
user's PC and never stored in this repository.

Reading the game's bundles follows the format as
[poe_data_tools](https://github.com/adamthedash/poe_data_tools) (MIT or
Apache-2.0) reads it; the Oodle decompression is
[oozextract](https://github.com/lvlvllvlvllvlvl/oozextract) (MIT) and the
texture decoding [texture2ddecoder](https://github.com/UniversalGameExtraction/texture2ddecoder)
(MIT or Apache-2.0).

The loot filter is built on
[NeverSink's filter for PoE2](https://github.com/NeverSinkDev/NeverSink-Filter-for-PoE2)
(MIT, fetched at run time; a recorded copy for the tests is in
`fixtures/neversink/` with its licence), and its price rules are ported from
[MrW Overlay](https://github.com/kadircelebi/mrw-overlay-poe2)'s
(MIT, Copyright (c) 2026 kadircelebi). Valuable bases' prices are read from
the scan MrW Overlay's servers publish
([poe2-filtre-data](https://github.com/kadircelebi/poe2-filtre-data)'s `data`
release), downloaded at run time, never part of this repository.

The DPS numbers are [Path of Building Community](https://github.com/PathOfBuildingCommunity/PathOfBuilding-PoE2)'s
own calculation, run from the app's own copy of PoB (fetched from PoB's
GitHub at run time, never part of this repository) or an installed one; the driver that runs
it without a window (`crates/pricer-app/src/pob_calc/driver.lua`) is adapted
from PoB's `HeadlessWrapper.lua` and `_SimpleGraphic.def.lua` (MIT).
