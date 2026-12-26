//! The game's inventory, as the build optimizer lays out its items: each
//! equipment slot where the game's inventory puts it (in the pixels of the
//! game's own equipment panel art, which the overlay draws them on), what's
//! worn there and what the search would wear instead,
//! with the item's picture and its sockets' socketables.

use crate::item::ModKind;
use crate::items::{Namespace, index};
use crate::optimize::Move;
use crate::pob::{Change, NewItem};
use crate::pob_items::{BuildItem, ItemsInfo, sockets};

/// An equipment slot's place in the inventory, in pixels of the game's 4K
/// equipment panel (`inventorypanelupperbackground`, 1310x1018 trimmed):
/// the inside of the slot's frame painted in it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    /// PoB's name for the slot.
    pub slot: &'static str,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

const fn place(slot: &'static str, x: f32, y: f32, w: f32, h: f32) -> Place {
    Place { slot, x, y, w, h }
}

/// The game's 4K equipment panel's size, in its pixels.
pub const PANEL: (f32, f32) = (1310.0, 1018.0);

/// Where the frame the flasks and charms sit in (`potionsareaframe`, 608x226
/// in 4K) goes on the panel: centred under the belt, as in the game.
pub const POTIONS: (f32, f32, f32, f32) = (351.0, 782.0, 608.0, 226.0);

/// The frame's five openings, from its left edge: x and width (each runs
/// y 12 to 215): a life flask, three charms, a mana flask.
const OPENINGS: [(f32, f32); 5] = [
    (44.0, 98.0),
    (150.0, 97.0),
    (255.0, 97.0),
    (360.0, 97.0),
    (465.0, 95.0),
];

const fn flask(slot: &'static str, i: usize) -> Place {
    place(
        slot,
        POTIONS.0 + OPENINGS[i].0,
        POTIONS.1 + 12.0,
        OPENINGS[i].1,
        204.0,
    )
}

/// A charm takes one cell, in the middle of its opening.
const fn charm(slot: &'static str, i: usize) -> Place {
    place(
        slot,
        POTIONS.0 + OPENINGS[i].0,
        POTIONS.1 + 12.0 + (204.0 - 97.0) / 2.0,
        OPENINGS[i].1,
        97.0,
    )
}

/// Every slot the game's equipment panel shows, where its frame is (the
/// insides of the frames, measured on the 4K art).
pub const LAYOUT: [Place; 15] = [
    place("Weapon 1", 137.0, 106.0, 210.0, 420.0),
    place("Helmet", 550.0, 80.0, 210.0, 210.0),
    place("Amulet", 809.0, 291.0, 105.0, 104.0),
    place("Weapon 2", 963.0, 106.0, 210.0, 420.0),
    place("Ring 1", 396.0, 422.0, 105.0, 104.0),
    place("Body Armour", 550.0, 316.0, 210.0, 316.0),
    place("Ring 2", 809.0, 422.0, 105.0, 104.0),
    place("Gloves", 290.0, 553.0, 211.0, 210.0),
    place("Boots", 809.0, 553.0, 210.0, 210.0),
    place("Belt", 550.0, 658.0, 210.0, 105.0),
    flask("Flask 1", 0),
    charm("Charm 1", 1),
    charm("Charm 2", 2),
    charm("Charm 3", 3),
    flask("Flask 2", 4),
];

/// The layout's size, in the panel's pixels.
pub fn size() -> (f32, f32) {
    PANEL
}

/// An item as the inventory shows it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shown {
    /// Its name (a unique's own, without its base).
    pub name: String,
    pub base: Option<String>,
    /// `NORMAL`, `MAGIC`, `RARE`, `UNIQUE`, `RELIC`.
    pub rarity: Option<String>,
    /// Its picture in the game's files (`Art/2DItems/...dds`).
    pub art: Option<String>,
    /// Each socket's socketable ("None": empty), as PoB writes them.
    pub sockets: Vec<Socket>,
    /// Its mod lines, as PoB's text holds them (rolled to the range PoB
    /// was told): the tooltips set an item the search picks beside the
    /// one it replaces, mod by mod (Ches, 2026-12-19: "I should see a
    /// comparison of the items"). Empty when only the item's name is
    /// known (a unique PoB adds by name) or its text isn't PoB's.
    pub mods: Vec<ShownMod>,
}

/// One of an item's mod lines, and what kind of mod it is (an implicit,
/// a rune's...), which the tooltip colours as the game does.
#[derive(Debug, Clone, PartialEq)]
pub struct ShownMod {
    pub text: String,
    pub kind: ModKind,
}

impl ShownMod {
    /// Whether `other` has a line of the same mod (its numbers aside):
    /// the tooltips mark the lines only one of the two items has, as
    /// what one gives and the other doesn't.
    pub fn on(&self, other: &[ShownMod]) -> bool {
        let me = template(&self.text);
        other.iter().any(|o| template(&o.text) == me)
    }
}

/// A mod line with its numbers taken out (`+42 to maximum Life` ->
/// `+# to maximum Life`): two rolls of one mod match.
pub fn template(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_number = false;
    for c in text.chars() {
        if c.is_ascii_digit() || (in_number && c == '.') {
            if !in_number {
                out.push('#');
            }
            in_number = true;
        } else {
            in_number = false;
            out.push(c);
        }
    }
    out
}

/// A socket, and what's in it.
#[derive(Debug, Clone, PartialEq)]
pub struct Socket {
    /// The rune, soul core... (`None`: empty).
    pub name: Option<String>,
    /// Its picture.
    pub art: Option<String>,
}

/// A slot of the inventory: where it is, what's worn, and what the search
/// would wear instead (with the move that does it).
#[derive(Debug, Clone, PartialEq)]
pub struct Slot {
    pub place: Place,
    pub worn: Option<Shown>,
    pub new: Option<Shown>,
    /// The move (in the search's list) that puts `new` there.
    pub move_at: Option<usize>,
}

impl Slot {
    /// What the slot shows: the new item, else the one worn.
    pub fn shown(&self) -> Option<&Shown> {
        self.new.as_ref().or(self.worn.as_ref())
    }
}

/// The inventory: every slot of [`LAYOUT`] the build shows (all of them
/// when the build's slots aren't known), what's worn there, and the
/// search's moves' items in theirs. A later move in a slot wins.
pub fn slots(gear: Option<&ItemsInfo>, moves: &[Move]) -> Vec<Slot> {
    let mut out: Vec<Slot> = LAYOUT
        .iter()
        .filter(|p| {
            gear.is_none_or(|g| g.slots.is_empty() || g.slots.iter().any(|s| s.slot == p.slot))
        })
        .map(|&place| {
            let worn = gear
                .and_then(|g| g.slots.iter().find(|s| s.slot == place.slot))
                .and_then(|s| s.item.as_ref())
                .map(|i| {
                    // A slot's item comes without its text; the build's
                    // list of items has it.
                    let raw = Some(i.raw.as_str())
                        .filter(|r| !r.is_empty())
                        .or_else(|| {
                            gear.and_then(|g| g.items.iter().find(|x| x.id == i.id))
                                .map(|x| x.raw.as_str())
                        })
                        .unwrap_or_default();
                    shown(&i.name, i.base.as_deref(), i.rarity.as_deref(), raw)
                });
            Slot {
                place,
                worn,
                new: None,
                move_at: None,
            }
        })
        .collect();
    for (at, m) in moves.iter().enumerate() {
        let Some(new) = move_item(m) else {
            continue;
        };
        let slot = match &m.change {
            Change::AddItem {
                slot: Some(slot), ..
            }
            | Change::Equip { slot, .. } => slot,
            // An item of the build's changed (an anoint, socketables): in
            // the slot the search had it in, else where it's worn now.
            Change::EditItem {
                slot: Some(slot), ..
            } => slot,
            Change::EditItem { id, slot: None, .. } => {
                match gear.and_then(|g| worn_in(g, *id, &new)) {
                    Some(slot) => slot,
                    None => continue,
                }
            }
            _ => continue,
        };
        if let Some(s) = out.iter_mut().find(|s| s.place.slot == slot) {
            s.new = Some(new);
            s.move_at = Some(at);
        }
    }
    out
}

/// The slot an edited item (`new`, the item as edited) is worn in, for an
/// edit that doesn't say. The id alone can't be trusted: PoB's ids are
/// only places in the build's list, and an import hands them out anew, so
/// an old long-search find's edit of item 4, a pair of sandals, was drawn
/// on the mana flask that had become item 4 (Ches, 2026-12-23). So the
/// item under the id must be of the edit's base (a rune or an anoint never
/// changes it); if it isn't, the same item (name and base) is looked for
/// under any id, and if it's no longer worn the edit is drawn nowhere.
fn worn_in<'a>(gear: &'a ItemsInfo, id: u32, new: &Shown) -> Option<&'a str> {
    // A magic item's text has its base inside its one name line, which
    // `new.base` then holds whole; hence "contains", not "equals".
    let same_base = |i: &BuildItem| match (&i.base, &new.base) {
        (Some(worn), Some(edited)) => edited.contains(worn.as_str()),
        // Not known: only the id to go by.
        _ => true,
    };
    // PoB names a rare or a unique "Title, Base"; the text has the title
    // on a line of its own.
    let same_name = |i: &BuildItem| {
        i.name
            .strip_prefix(new.name.as_str())
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(", "))
    };
    let find = |fits: &dyn Fn(&BuildItem) -> bool| {
        gear.slots
            .iter()
            .find(|s| s.item.as_ref().is_some_and(fits))
            .map(|s| s.slot.as_str())
    };
    find(&|i| i.id == id && same_base(i)).or_else(|| find(&|i| same_name(i) && same_base(i)))
}

/// The item changes of `moves` that `slots` (as [`slots`] laid them out
/// for the same moves) doesn't show, by their place in `moves`: a jewel
/// (its sockets are on the tree, not in the inventory), or an item for a
/// slot the build's inventory hasn't got. The long search's finds list
/// these in words under their inventory (Ches, 2026-12-21, asked for the
/// optimizer's inventory on each find), so nothing a find buys goes
/// unseen. A move whose slot is laid out but which a later move in the
/// same slot replaced isn't listed: the slot shows what the find ends
/// up wearing, and the replaced item is never worn.
pub fn not_laid_out(slots: &[Slot], moves: &[Move]) -> Vec<usize> {
    moves
        .iter()
        .enumerate()
        .filter(|(_, m)| matches!(m.kind.as_str(), "item" | "rare" | "jewel" | "flask"))
        .filter(|(at, m)| {
            if slots.iter().any(|s| s.move_at == Some(*at)) {
                return false;
            }
            let slot = match &m.change {
                Change::AddItem {
                    slot: Some(slot), ..
                }
                | Change::Equip { slot, .. } => Some(slot.as_str()),
                _ => None,
            };
            // Replaced by a later move in a slot that's shown: not listed.
            !slot.is_some_and(|slot| slots.iter().any(|s| s.place.slot == slot))
        })
        .map(|(at, _)| at)
        .collect()
}

/// The item a change puts on (added, worn, or one of the build's
/// rewritten), as the inventory shows it; `None` for any other change.
/// The optimizer's change list draws its rows' item pictures from it,
/// so a row shows the same picture as its slot above (Ches asked for
/// pictures on the item rows, 2026-12-19), also for a change whose slot
/// the inventory doesn't lay out.
pub fn change_item(change: &Change) -> Option<Shown> {
    match change {
        Change::AddItem { item, .. } => Some(new_item(item)),
        Change::Equip { item, .. } | Change::EditItem { item, .. } => Some(shown_text(item)),
        _ => None,
    }
}

/// The item a move puts on ([`change_item`]), with a unique's mods from
/// the text PoB sent with the move (`item_text`): the change itself names
/// the unique only.
pub fn move_item(m: &Move) -> Option<Shown> {
    let mut item = change_item(&m.change)?;
    if item.mods.is_empty()
        && let Some(text) = &m.item_text
    {
        item.mods = item_mods(text);
    }
    Some(item)
}

/// An item the search adds.
fn new_item(item: &NewItem) -> Shown {
    match item {
        // PoB's name for a unique is "Title, Base".
        NewItem::Unique { name } => {
            let (title, base) = match name.split_once(", ") {
                Some((t, b)) => (t, Some(b)),
                None => (name.as_str(), None),
            };
            shown(title, base, Some("UNIQUE"), "")
        }
        NewItem::Base { name } => shown(name, Some(name), Some("NORMAL"), ""),
        NewItem::Text { item } => shown_text(item),
    }
}

/// An item from its text (PoB's or the game's): its rarity, name and base
/// from the first lines.
fn shown_text(text: &str) -> Shown {
    let mut lines = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("Item Class:"));
    let mut rarity = None;
    let mut first = lines.next().unwrap_or_default();
    if let Some(r) = first.strip_prefix("Rarity: ") {
        rarity = Some(r.trim().to_uppercase());
        first = lines.next().unwrap_or_default();
    }
    let second = lines.next().filter(|l| !l.contains(':'));
    let base = match rarity.as_deref() {
        Some("RARE" | "UNIQUE" | "RELIC") => second.or(Some(first)),
        _ => Some(first),
    };
    shown(first, base, rarity.as_deref(), text)
}

/// An item only its names are kept of (a long search's idea): its picture.
pub fn named(name: &str, base: Option<&str>, rarity: Option<&str>) -> Shown {
    shown(name, base, rarity, "")
}

fn shown(name: &str, base: Option<&str>, rarity: Option<&str>, raw: &str) -> Shown {
    Shown {
        name: name.to_owned(),
        base: base.map(str::to_owned),
        rarity: rarity.map(str::to_owned),
        art: art(name, base, rarity),
        sockets: sockets(raw)
            .into_iter()
            .map(|s| {
                let name = (s != "None").then_some(s);
                let art = name.as_deref().and_then(any_art);
                Socket { name, art }
            })
            .collect(),
        mods: item_mods(raw),
    }
}

/// An item's mod lines from PoB's text. Only PoB's form is read: the
/// game's copy (`Item Class:` first, `--------` between sections) would
/// have its headers and separators read as mods by PoB's parser, and the
/// optimizer's items all come as PoB's text anyway.
fn item_mods(raw: &str) -> Vec<ShownMod> {
    let raw = raw.trim_start();
    if !raw.starts_with("Rarity: ") || raw.contains("--------") {
        return Vec::new();
    }
    crate::pob::parse_item(raw, None)
        .map(|item| {
            item.mods
                .into_iter()
                .flat_map(|m| {
                    let kind = m.kind;
                    m.lines
                        .into_iter()
                        .map(move |l| ShownMod { text: l.text, kind })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// An item's picture: a unique's (or relic's) own, else its base's.
pub fn art(name: &str, base: Option<&str>, rarity: Option<&str>) -> Option<String> {
    let idx = index();
    let unique = matches!(rarity, Some("UNIQUE" | "RELIC"))
        .then(|| {
            idx.find(name)
                .filter(|i| i.namespace == Namespace::Unique)
                .find_map(|i| i.art.clone())
        })
        .flatten();
    unique.or_else(|| {
        let base = base?;
        let plain = ["Runemastered ", "Runeforged "]
            .iter()
            .find_map(|p| base.strip_prefix(p))
            .unwrap_or(base);
        idx.base(base)
            .or_else(|| idx.base(plain))
            .and_then(|i| i.art.clone())
            .or_else(|| crate::items::item_art(base))
            .or_else(|| crate::items::item_art(plain))
    })
}

/// The picture of anything the list names (a rune, a soul core...), else
/// the game's tables'.
fn any_art(name: &str) -> Option<String> {
    index()
        .find(name)
        .find_map(|i| i.art.clone())
        .or_else(|| crate::items::item_art(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pob_items::SlotWorn;

    fn worn(slot: &str, name: &str, base: &str, rarity: &str, raw: &str) -> SlotWorn {
        SlotWorn {
            slot: slot.into(),
            item: Some(BuildItem {
                id: if slot == "Helmet" { 1 } else { 2 },
                name: name.into(),
                rarity: Some(rarity.into()),
                base: Some(base.into()),
                raw: raw.into(),
                ..Default::default()
            }),
        }
    }

    fn add_unique(name: &str, slot: &str) -> Move {
        Move {
            kind: "item".into(),
            text: format!("{name} in {slot}"),
            change: Change::AddItem {
                item: NewItem::Unique { name: name.into() },
                wear: true,
                slot: Some(slot.into()),
                active: false,
            },
            skill: None,
            gain: "+5%".into(),
            sides: None,
            score_after: 0.0,
            price: None,
            net: None,
            lineage: false,
            way: Vec::new(),
            wanted: false,
            switched: false,
            rare: None,
            trade_ref: None,
            listing: None,
            lines: Vec::new(),
            tip: Vec::new(),
            item_text: None,
        }
    }

    #[test]
    fn a_finds_items_the_inventory_doesnt_show_are_listed() {
        // A jewel (no inventory slot), a ring later replaced by another
        // in the same slot, and a ring that stays.
        let mut jewel = add_unique("Grand Spectrum, Ruby", "Jewel 1");
        jewel.kind = "jewel".into();
        let moves = vec![
            add_unique("Andvarius, Gold Ring", "Ring 1"),
            jewel,
            add_unique("Blackflame, Amethyst Ring", "Ring 1"),
        ];
        let slots = slots(None, &moves);
        // Ring 1 shows the later ring; the jewel is the one left over.
        let ring = slots.iter().find(|s| s.place.slot == "Ring 1").unwrap();
        assert_eq!(ring.move_at, Some(2));
        assert_eq!(not_laid_out(&slots, &moves), vec![1]);
    }

    #[test]
    fn the_layout_has_no_slots_on_top_of_each_other() {
        for (i, a) in LAYOUT.iter().enumerate() {
            for b in &LAYOUT[i + 1..] {
                let apart =
                    a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y;
                assert!(apart, "{} overlaps {}", a.slot, b.slot);
            }
        }
        for p in &LAYOUT {
            assert!(p.x >= 0.0 && p.y >= 0.0, "{}", p.slot);
            assert!(p.x + p.w <= PANEL.0 && p.y + p.h <= PANEL.1, "{}", p.slot);
        }
        // The flasks' frame clears the gloves, belt and boots above it.
        assert!(POTIONS.1 > 766.0 && POTIONS.1 + POTIONS.3 <= PANEL.1);
    }

    #[test]
    fn worn_items_and_the_searchs_uniques_go_in_their_slots() {
        let gear = ItemsInfo {
            slots: vec![
                // As PoB answers: the slot's item without its text.
                worn("Helmet", "Doom Crown", "Hunter Hood", "RARE", ""),
                worn("Ring 1", "Some Ring", "Sapphire Ring", "RARE", ""),
                SlotWorn {
                    slot: "Boots".into(),
                    item: None,
                },
            ],
            items: vec![BuildItem {
                id: 1,
                raw: "Rarity: RARE\nDoom Crown\nHunter Hood\nSockets: S S\nRune: Iron Rune\n"
                    .into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let moves = vec![
            add_unique("Andvarius, Gold Ring", "Ring 1"),
            add_unique("Nothing Like It, Gold Ring", "Amulet"),
        ];
        let slots = slots(Some(&gear), &moves);
        let names: Vec<&str> = slots.iter().map(|s| s.place.slot).collect();
        // Only the slots the build shows.
        assert_eq!(names, ["Helmet", "Ring 1", "Boots"]);

        let helmet = &slots[0];
        assert!(helmet.new.is_none());
        let worn = helmet.worn.as_ref().unwrap();
        assert!(worn.art.as_deref().unwrap().starts_with("Art/2DItems/"));
        assert_eq!(worn.sockets.len(), 2);
        assert_eq!(worn.sockets[0].name.as_deref(), Some("Iron Rune"));
        assert!(worn.sockets[0].art.as_deref().unwrap().contains("Rune"));
        assert_eq!(
            worn.sockets[1],
            Socket {
                name: None,
                art: None
            }
        );

        let ring = &slots[1];
        assert_eq!(ring.move_at, Some(0));
        let new = ring.new.as_ref().unwrap();
        assert_eq!(new.name, "Andvarius");
        assert_eq!(new.base.as_deref(), Some("Gold Ring"));
        assert!(new.art.as_deref().unwrap().starts_with("Art/2DItems/"));
        assert_eq!(ring.shown().unwrap().name, "Andvarius");
        assert_eq!(ring.worn.as_ref().unwrap().name, "Some Ring");

        assert!(slots[2].shown().is_none());
    }

    #[test]
    fn an_edited_item_shows_in_the_slot_its_worn_in() {
        let gear = ItemsInfo {
            slots: vec![worn("Helmet", "Doom Crown", "Hunter Hood", "RARE", "")],
            ..Default::default()
        };
        let edit = |id: u32| Move {
            kind: "socket".into(),
            text: "Desert Rune in an empty socket of Doom Crown".into(),
            change: Change::EditItem {
                id,
                slot: None,
                item: "Rarity: RARE\nDoom Crown\nHunter Hood\nSockets: S\nRune: Desert Rune\n"
                    .into(),
            },
            skill: None,
            gain: "+2%".into(),
            sides: None,
            score_after: 0.0,
            price: None,
            net: None,
            lineage: false,
            way: Vec::new(),
            wanted: false,
            switched: false,
            rare: None,
            trade_ref: None,
            listing: None,
            lines: Vec::new(),
            tip: Vec::new(),
            item_text: None,
        };
        let s = slots(Some(&gear), &[edit(1)]);
        assert_eq!(s[0].move_at, Some(0));
        let new = s[0].new.as_ref().unwrap();
        assert_eq!(new.sockets[0].name.as_deref(), Some("Desert Rune"));
        // An item not worn: nowhere.
        let other = ItemsInfo {
            slots: vec![worn("Helmet", "Dusk Veil", "Hunter Hood", "RARE", "")],
            ..Default::default()
        };
        assert!(slots(Some(&other), &[edit(9)])[0].new.is_none());
    }

    /// Ches's long search (stopped 2026-12-20, looked at 2026-12-23) put
    /// a soul core in item 4, his boots. An import since had numbered the
    /// build's items anew, item 4 now the mana flask, and the find was
    /// drawn as "wear these sandals in Flask 2". The two texts are from
    /// that find and his flask.
    #[test]
    fn an_edit_of_a_renumbered_item_isnt_drawn_on_another() {
        let with_id = |mut w: SlotWorn, id: u32| {
            w.item.as_mut().unwrap().id = id;
            w
        };
        let flask = || {
            let name = "Abundant Transcendent Mana Flask of the Apprentice";
            with_id(
                worn("Flask 2", name, "Transcendent Mana Flask", "MAGIC", ""),
                4,
            )
        };
        let sandals = |id: u32| {
            let name = "Hate Pace, Feathered Sandals";
            with_id(worn("Boots", name, "Feathered Sandals", "RARE", ""), id)
        };
        let gear = |slots: Vec<SlotWorn>| ItemsInfo {
            slots,
            ..Default::default()
        };
        let mut edit = add_unique("x", "Boots");
        edit.kind = "socket".into();
        edit.change = serde_json::from_str(
            r#"{"kind":"edit_item","id":4,"item":"Rarity: RARE\nHate Pace\nFeathered Sandals\nSockets: S\nRune: Uromoti's Soul Core of Attenuation\n"}"#,
        )
        .unwrap();
        let edit = [edit];
        let lit = |slots: Vec<SlotWorn>| -> Vec<&'static str> {
            super::slots(Some(&gear(slots)), &edit)
                .iter()
                .filter(|s| s.new.is_some())
                .map(|s| s.place.slot)
                .collect()
        };
        // The boots still worn, under another id: lit there.
        assert_eq!(lit(vec![flask(), sandals(7)]), ["Boots"]);
        // Not worn any more: nowhere, and never on the flask.
        assert!(lit(vec![flask()]).is_empty());
        // The build as it was searched.
        assert_eq!(lit(vec![sandals(4)]), ["Boots"]);

        // A find kept with its slot is drawn there whatever has the id,
        // and keeps the slot through the search's file.
        let mut kept = edit[0].clone();
        let Change::EditItem { slot, .. } = &mut kept.change else {
            unreachable!()
        };
        *slot = Some("Boots".into());
        let kept: Move = serde_json::from_str(&serde_json::to_string(&kept).unwrap()).unwrap();
        let mut other = sandals(7);
        other.item.as_mut().unwrap().name = "Doom Track, Feathered Sandals".into();
        let s = super::slots(Some(&gear(vec![flask(), other])), &[kept]);
        let at = |slot: &str| s.iter().find(|s| s.place.slot == slot).unwrap();
        assert!(at("Boots").new.is_some());
        assert!(at("Flask 2").new.is_none());
    }

    #[test]
    fn a_rare_the_search_made_shows_in_its_slot() {
        let mut m = add_unique("x", "Ring 1");
        m.kind = "rare".into();
        m.change = Change::AddItem {
            item: NewItem::Text {
                item: "Rarity: RARE\nOptimizer's Pick\nRuby Ring\nItem Level: 46\n".into(),
            },
            wear: true,
            slot: Some("Ring 1".into()),
            active: false,
        };
        let slots = slots(None, &[m]);
        let ring = slots.iter().find(|s| s.place.slot == "Ring 1").unwrap();
        let new = ring.new.as_ref().unwrap();
        assert_eq!(new.name, "Optimizer's Pick");
        assert_eq!(new.base.as_deref(), Some("Ruby Ring"));
        assert_eq!(new.rarity.as_deref(), Some("RARE"));
        assert_eq!(ring.move_at, Some(0));
    }

    #[test]
    fn without_the_builds_slots_every_slot_is_shown() {
        let slots = slots(None, &[add_unique("Andvarius, Gold Ring", "Ring 2")]);
        assert_eq!(slots.len(), LAYOUT.len());
        let ring = slots.iter().find(|s| s.place.slot == "Ring 2").unwrap();
        assert_eq!(ring.move_at, Some(0));
    }

    #[test]
    fn an_items_text_gives_its_name_base_and_sockets() {
        let s = shown_text(
            "Item Class: Gloves\nRarity: Rare\nGrim Grip\nVaal Mitts\nSockets: S\nRune: Desert Rune\n",
        );
        assert_eq!(s.name, "Grim Grip");
        assert_eq!(s.base.as_deref(), Some("Vaal Mitts"));
        assert_eq!(s.rarity.as_deref(), Some("RARE"));
        assert_eq!(s.sockets.len(), 1);
    }

    #[test]
    fn an_items_mods_come_from_pobs_text_and_match_by_their_words() {
        let worn = shown_text(
            "Rarity: RARE\nGrim Grip\nVaal Mitts\nItem Level: 70\nImplicits: 1\n\
             +10 to Strength\n+42 to maximum Life\n12% increased Attack Speed\n",
        );
        let kinds: Vec<(ModKind, &str)> = worn
            .mods
            .iter()
            .map(|m| (m.kind, m.text.as_str()))
            .collect();
        assert_eq!(
            kinds,
            [
                (ModKind::Implicit, "+10 to Strength"),
                (ModKind::Explicit, "+42 to maximum Life"),
                (ModKind::Explicit, "12% increased Attack Speed"),
            ]
        );
        let new = shown_text(
            "Rarity: RARE\nDoom Grasp\nVaal Mitts\nImplicits: 0\n\
             +71 to maximum Life\n+25% to Fire Resistance\n",
        );
        // The same mod, another roll: on both. A mod only one has: not.
        assert!(new.mods[0].on(&worn.mods));
        assert!(!new.mods[1].on(&worn.mods));
        assert!(!worn.mods[2].on(&new.mods));
        // The game's copy isn't read for mods (its separators aren't).
        let game =
            shown_text("Item Class: Gloves\nRarity: Rare\nX\nVaal Mitts\n--------\n+5 to Life\n");
        assert!(game.mods.is_empty());
        assert_eq!(
            template("Adds 3 to 5.5 Fire Damage"),
            "Adds # to # Fire Damage"
        );
    }

    #[test]
    fn a_changes_item_is_the_one_it_puts_on() {
        let m = add_unique("Andvarius, Gold Ring", "Ring 1");
        let item = change_item(&m.change).unwrap();
        assert_eq!(item.name, "Andvarius");
        assert!(item.art.is_some());
        assert!(change_item(&Change::Dealloc { node: 1 }).is_none());
        // A unique's mods come with the move, as PoB's text.
        assert!(move_item(&m).unwrap().mods.is_empty());
        let mut m = m;
        m.item_text = Some(
            "Rarity: UNIQUE\nAndvarius\nGold Ring\nImplicits: 1\n\
             {tags:drop}12% increased Rarity of Items found\n+(50-70)% increased Rarity of Items found\n"
                .into(),
        );
        let item = move_item(&m).unwrap();
        assert_eq!(item.mods.len(), 2, "{:?}", item.mods);
        assert_eq!(item.mods[0].kind, ModKind::Implicit);
        let slots = slots(None, &[m]);
        let ring = slots.iter().find(|s| s.place.slot == "Ring 1").unwrap();
        assert_eq!(ring.new.as_ref().unwrap().mods.len(), 2);
    }
}
