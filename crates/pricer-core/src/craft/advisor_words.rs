//! The advisor's answer in words: a craft as numbered steps, and what its
//! first step might give.
//!
//! Ches's ask (2026-12-26): "very clear, simple laid out steps", such as
//! "activate this omen, and then use this orb". So a step is one thing the
//! player does with one thing in hand, in the order the game needs them:
//! omens first, for they only change what is used after them. A step says
//! what it does in a sentence, for someone new to crafting.
//!
//! The steps end where the player has rolled something: what to do next
//! hangs on what came up, so the plan for after it is not written out as if
//! it were known. The price check key brings the item back as it is then,
//! and the advisor is asked again.

use std::collections::HashMap;

use super::abyss::BoneTier;
use super::advisor::{Advice, Bench, Costs, Market, Move, Run, Use};
use super::forge::Mark;
use super::kit::Kit;
use super::omens::OmenKind;
use super::orbs::{self, CraftItem, OrbKind, Rarity};
use super::pool::ItemMod;
use super::session::{Session, omen_name};
use super::{Affix, CraftData};
use crate::quick;

/// The picture beside a step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Picture {
    /// The item of this name (an orb, an omen...).
    Item(String),
    /// Looking at the item: the price check key.
    Look,
    /// The Well of Souls, where a desecrated modifier is revealed.
    Well,
    /// The Reforging Bench.
    Bench,
    /// Selling it.
    Sell,
}

/// One numbered step.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub picture: Picture,
    pub title: String,
    /// What to press, and what it does.
    pub note: String,
    /// What it uses up, in Exalted Orbs; `None` for a step that costs
    /// nothing.
    pub cost: Option<f64>,
}

/// What a person calls an item of the game's `class`: "Rings" is "ring".
pub fn noun(class: &str) -> String {
    match class {
        // Worn in pairs: "the boots" is right as it is.
        "Boots" | "Gloves" => class.to_lowercase(),
        "Foci" => "focus".into(),
        "Quarterstaves" => "quarterstaff".into(),
        "Staves" => "staff".into(),
        "" => "item".into(),
        other => {
            let word = other.to_lowercase();
            word.strip_suffix('s').map(str::to_owned).unwrap_or(word)
        }
    }
}

/// "a" or "an" before `word`.
fn a(word: &str) -> &'static str {
    match word.chars().next() {
        Some('A' | 'E' | 'I' | 'O' | 'U') => "an",
        _ => "a",
    }
}

fn side_word(side: Affix) -> &'static str {
    match side {
        Affix::Prefix => "prefix",
        Affix::Suffix => "suffix",
    }
}

/// What an omen does to the step after it, in a sentence.
fn omen_does(omen: OmenKind) -> &'static str {
    use OmenKind as O;
    match omen {
        O::Whittling => "The next orb then removes the modifier of the lowest level.",
        O::SinistralErasure => "The next orb then removes a prefix, never a suffix.",
        O::DextralErasure => "The next orb then removes a suffix, never a prefix.",
        O::SinistralAlchemy => "The next orb then adds as many prefixes as it can.",
        O::DextralAlchemy => "The next orb then adds as many suffixes as it can.",
        O::SinistralCoronation | O::SinistralExaltation => "The next orb then adds a prefix.",
        O::DextralCoronation | O::DextralExaltation => "The next orb then adds a suffix.",
        O::HomogenisingCoronation | O::HomogenisingExaltation => {
            "The next orb then adds a modifier of a kind the item already has."
        }
        O::GreaterExaltation => "The next orb then adds two modifiers.",
        O::GreaterAnnulment => "The next orb then removes two modifiers.",
        O::SinistralAnnulment => "The next orb then removes a prefix.",
        O::DextralAnnulment => "The next orb then removes a suffix.",
        O::SinistralCrystallisation => "The essence then replaces a prefix.",
        O::DextralCrystallisation => "The essence then replaces a suffix.",
        O::Corruption => "The next Vaal Orb then always changes the item.",
        O::Light => "The next orb then removes the desecrated modifier.",
        O::AbyssalEchoes => "At the Well of Souls you can then roll the choices again once.",
        O::Sovereign => "One of the choices at the Well of Souls is then Ulaman's.",
        O::Liege => "One of the choices at the Well of Souls is then Amanamu's.",
        O::Blackblooded => "One of the choices at the Well of Souls is then Kurgal's.",
        O::Putrefaction => "The bone then replaces every modifier.",
        O::SinistralNecromancy => "The bone then adds a prefix.",
        O::DextralNecromancy => "The bone then adds a suffix.",
    }
}

/// What an orb with no omen does to the item, in a sentence.
fn orb_does(kind: OrbKind, omens: &[OmenKind]) -> String {
    let side = omens.iter().find_map(|o| o.side()).map(side_word);
    let one = side.unwrap_or("modifier");
    match kind {
        OrbKind::Transmutation => "It makes the item Magic, with one modifier.".into(),
        OrbKind::Augmentation => "It adds the second modifier.".into(),
        OrbKind::Regal => format!("It makes the item Rare and adds one new {one}."),
        OrbKind::Alchemy => "It makes the item Rare, with four new modifiers.".into(),
        OrbKind::Exalted if omens.contains(&OmenKind::GreaterExaltation) => {
            let two = match omens.iter().find_map(|o| o.side()) {
                Some(Affix::Prefix) => "prefixes",
                Some(Affix::Suffix) => "suffixes",
                None => "modifiers",
            };
            format!("It adds two new {two}.")
        }
        OrbKind::Exalted => format!("It adds one new {one}."),
        OrbKind::Chaos if omens.contains(&OmenKind::Whittling) => {
            "It replaces the modifier of the lowest level with a new one.".into()
        }
        OrbKind::Chaos => format!("It replaces one {one} at random with a new one."),
        OrbKind::Annulment => format!("It removes one {one} at random."),
        // Not tried by the advisor.
        _ => String::new(),
    }
}

/// The craft `first`, step by step, up to the one that shows what came up.
/// `key`: the price check hotkey as the player set it.
pub fn steps(
    first: &Move,
    session: &Session,
    bench: &Bench,
    kit: &Kit,
    costs: &Costs,
    results: &[Outcome],
    key: &str,
) -> Vec<Step> {
    let data = &kit.data;
    let item = noun(&session.base.class);
    let cost = |name: &str| costs.get(name).copied();
    let omen = |o: OmenKind| omen_step(o, data, costs);
    let mut out: Vec<Step> = Vec::new();
    // The omens of the reveal have no part in the bone's own use, but are
    // active either way: all of them first keeps the order simple.
    out.extend(first.omens.iter().filter_map(|&o| omen(o)));
    let mut using = |name: &str, note: String| {
        out.push(Step {
            picture: Picture::Item(name.to_owned()),
            title: format!("Use {} {name} on the {item}", a(name)),
            note,
            cost: cost(name),
        });
    };
    let at_the_well = || Step {
        picture: Picture::Well,
        title: format!("Take the {item} to the Well of Souls"),
        note: match wanted(results) {
            Some(best) => format!("Reveal it, and pick the first of these you see: {best}."),
            None => "Reveal it, and pick the choice you like best.".into(),
        },
        cost: None,
    };
    let at_the_bench = || Step {
        picture: Picture::Bench,
        title: format!("Put the {item} in the Reforging Bench"),
        note: "The mark turns into a new modifier that can never be removed.".into(),
        cost: None,
    };
    match &first.what {
        Use::Orb(orb) => using(&orb.name(), orb_does(orb.kind, &first.omens)),
        Use::Essence(def) => {
            let removes = kit.coe.essence(&def.id).is_some_and(|e| e.removes);
            let note = if removes {
                "It takes one modifier away and adds its own."
            } else {
                "It makes the item Rare and adds its own modifier."
            };
            using(&def.name, note.into());
        }
        Use::Bone(def, bone) => {
            let note = match bone.tier {
                BoneTier::Ancient => "It adds a hidden modifier, one of the better ones.",
                _ => "It adds a hidden modifier.",
            };
            // Said, since it can cost the player the best one.
            let full = session.item.mods.len() >= 6;
            let note = if full {
                format!("{note} The item is full, so one modifier at random goes.")
            } else {
                note.to_owned()
            };
            using(&def.name, note);
            out.push(at_the_well());
        }
        Use::Reforge(def, material) => {
            let on = bench
                .to_mark(session, *material)
                .map(|i| session.item.mods[i].lines.join(", "))
                .unwrap_or_default();
            let note = match material.mark {
                Mark::Upgrade => format!("Mark \"{on}\": it goes up a tier."),
                _ => format!("Mark \"{on}\": that modifier is the one given up."),
            };
            using(&def.name, note);
            out.push(at_the_bench());
        }
        Use::Reveal => out.push(at_the_well()),
        Use::Bench => out.push(at_the_bench()),
    }
    out.push(Step {
        picture: Picture::Look,
        title: format!("Hover the {item} and press your price check key ({key})"),
        note: "The app reads what you rolled and shows the next step here.".into(),
        cost: None,
    });
    out
}

fn omen_step(omen: OmenKind, data: &CraftData, costs: &Costs) -> Option<Step> {
    let name = omen_name(omen, data)?;
    Some(Step {
        title: format!("Activate the {name}"),
        note: format!("Right-click it in your inventory. {}", omen_does(omen)),
        cost: costs.get(&name).copied(),
        picture: Picture::Item(name),
    })
}

/// The one step left when no craft makes money.
pub fn sell_step(session: &Session, now: f64) -> Step {
    let item = noun(&session.base.class);
    // Under an Exalted Orb nobody bothers to list it (`Market`).
    let (title, note) = if now > 0.0 {
        (
            format!("Sell the {item} as it is"),
            "Anything you could use on it costs more than it adds, on average.",
        )
    } else {
        (
            format!("Leave this {item}"),
            "It sells for next to nothing, and nothing within your budget changes that.",
        )
    };
    Step {
        picture: Picture::Sell,
        title,
        note: note.into(),
        cost: None,
    }
}

/// One thing the first step can leave the player with.
#[derive(Debug, Clone)]
pub struct Landed {
    /// The item then, its lines written out.
    pub item: CraftItem,
    /// The lines it got, or what it lost.
    pub what: String,
    /// How often, 0 to 1.
    pub share: f64,
}

/// Results of the first step that mean the same for the player.
#[derive(Debug, Clone)]
pub struct Outcome {
    /// Whether it is worth using more on it then.
    pub keep_going: bool,
    /// Whether it ends better off than selling the item before the craft.
    pub gain: bool,
    /// How often it comes up, 0 to 1.
    pub share: f64,
    /// What the item sells for in the end, on average, in Exalted Orbs.
    pub worth: f64,
    /// The kinds of modifier it is about, the best first ("Rarity of Items
    /// found"); empty when nothing buyers look for came up.
    pub kinds: Vec<String>,
    /// Every result in it, the likeliest first.
    pub landed: Vec<Landed>,
}

/// How many kinds an [`Outcome`] names.
const NAMED: usize = 3;

/// A modifier's line as a person names it: without its numbers.
fn kind(line: &str) -> String {
    let text = quick::mod_wording(&[line]);
    let text = text.replace(['#', '%', '+'], " ");
    let words: Vec<&str> = text.split_whitespace().collect();
    // "Adds # to # Fire Damage to Attacks" is "added Fire Damage to Attacks".
    let (lead, rest) = match words.as_slice() {
        ["Adds" | "adds", "to", rest @ ..] => ("added ", rest),
        ["to" | "increased", rest @ ..] => ("", rest),
        all => ("", all),
    };
    let named = rest.join(" ");
    let named = named.strip_prefix("maximum ").unwrap_or(&named);
    format!("{lead}{named}")
}

/// The modifiers `after` has that `before` doesn't, by place in `after`.
fn new_mods<'a>(before: &CraftItem, after: &'a CraftItem) -> Vec<&'a ItemMod> {
    let mut old: Vec<Option<&str>> = before.mods.iter().map(|m| m.id.as_deref()).collect();
    after
        .mods
        .iter()
        .filter(|m| {
            let at = old.iter().position(|o| *o == m.id.as_deref());
            if let Some(at) = at {
                old.remove(at);
            }
            at.is_none()
        })
        .collect()
}

/// What the first step of `advice` might give, the results that mean the
/// same together: the ones to go on with first, then those that sell for
/// more than before, then the ones that lose.
pub fn outcomes(
    advice: &Advice,
    session: &Session,
    bench: &Bench,
    kit: &Kit,
    market: &Market,
    now: f64,
) -> Vec<Outcome> {
    let runs = &advice.runs;
    let all = runs.len().max(1) as f64;
    // The runs by what the first step left: the modifiers' ids say it (a
    // roll within a tier is the same result).
    let mut by_result: HashMap<Vec<String>, Vec<&Run>> = HashMap::new();
    for r in runs {
        let mut ids: Vec<String> = r
            .after
            .mods
            .iter()
            .map(|m| m.id.clone().unwrap_or_else(|| m.lines.join("\n")))
            .collect();
        ids.sort();
        by_result.entry(ids).or_default().push(r);
    }
    struct Group<'a> {
        runs: usize,
        worth: f64,
        /// The kinds seen: how much each is worth times how often.
        kinds: HashMap<String, f64>,
        landed: Vec<(&'a Run, usize)>,
    }
    let mut groups: HashMap<(bool, bool), Group> = HashMap::new();
    for same in by_result.values() {
        let n = same.len() as f64;
        let sells: f64 = same.iter().map(|r| market.price(r.score)).sum::<f64>();
        let spent: f64 = same.iter().map(|r| r.spent).sum::<f64>();
        // The same item is always gone on with or not, but for the budget
        // running out: the greater part says it.
        let on = same.iter().filter(|r| r.went_on).count() * 2 > same.len();
        let gain = (sells - spent) / n > now;
        let g = groups.entry((on, gain)).or_insert_with(|| Group {
            runs: 0,
            worth: 0.0,
            kinds: HashMap::new(),
            landed: Vec::new(),
        });
        g.runs += same.len();
        g.worth += sells;
        for m in new_mods(&session.item, &same[0].after) {
            let worth = bench.worth(m);
            if worth >= quick::FLOOR {
                let lines =
                    m.id.as_deref()
                        .and_then(|id| kit.find(id))
                        .map(|def| orbs::range_lines(def, &kit.descriptions))
                        .unwrap_or_else(|| m.lines.clone());
                if let Some(line) = lines.first() {
                    *g.kinds.entry(kind(line)).or_default() += worth * n;
                }
            }
        }
        g.landed.push((same[0], same.len()));
    }
    let mut out: Vec<Outcome> = groups
        .into_iter()
        .map(|((keep_going, gain), mut g)| {
            g.landed
                .sort_by(|a, b| b.1.cmp(&a.1).then(b.0.score.total_cmp(&a.0.score)));
            let mut kinds: Vec<(String, f64)> = g.kinds.into_iter().collect();
            kinds.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
            Outcome {
                keep_going,
                gain,
                share: g.runs as f64 / all,
                worth: g.worth / g.runs as f64,
                kinds: kinds.into_iter().take(NAMED).map(|(k, _)| k).collect(),
                landed: g
                    .landed
                    .into_iter()
                    .map(|(r, n)| {
                        let item = super::advisor::worded(&r.after, kit);
                        Landed {
                            what: what_changed(&session.item, &item),
                            item,
                            share: n as f64 / all,
                        }
                    })
                    .collect(),
            }
        })
        .collect();
    out.sort_by(|a, b| {
        let rank = |o: &Outcome| (!o.gain, !o.keep_going);
        rank(a).cmp(&rank(b))
    });
    out
}

/// What a step changed, for the list the player picks from.
fn what_changed(before: &CraftItem, after: &CraftItem) -> String {
    let named = |mods: Vec<&ItemMod>| {
        mods.iter()
            .map(|m| m.lines.join(", "))
            .collect::<Vec<_>>()
            .join(" and ")
    };
    let got = named(new_mods(before, after));
    let lost = named(new_mods(after, before));
    match (got.is_empty(), lost.is_empty()) {
        (false, true) => got,
        (false, false) if before.rarity == after.rarity => format!("{got}, instead of {lost}"),
        (false, false) => got,
        (true, false) => format!("Lost {lost}"),
        (true, true) => "Nothing changed".into(),
    }
}

/// The modifiers to hope for at the Well of Souls, the best first.
fn wanted(results: &[Outcome]) -> Option<String> {
    let kinds: Vec<&str> = results
        .iter()
        .filter(|o| o.gain)
        .flat_map(|o| o.kinds.iter().map(String::as_str))
        .take(NAMED)
        .collect();
    (!kinds.is_empty()).then(|| kinds.join(", "))
}

/// A share as people say it: "2 in 10".
pub fn in_ten(share: f64) -> String {
    match (share * 10.0).round() as u32 {
        // Never said to be impossible, or certain, when it isn't.
        0 if share <= 0.0 => "never".into(),
        0 => format!("{} in 100", ((share * 100.0).round() as u32).max(1)),
        10 if share >= 1.0 => "always".into(),
        10 => "9 in 10".into(),
        n => format!("{n} in 10"),
    }
}

/// The craft in a few words, for the list of other ways.
pub fn short_name(first: &Move, data: &CraftData) -> String {
    let with = match first.omens.len() {
        0 => "",
        1 => " with an omen",
        2 => " with two omens",
        _ => " with three omens",
    };
    match &first.what {
        Use::Reveal => format!("Reveal it at the Well of Souls{with}"),
        Use::Bench => "The Reforging Bench".into(),
        _ => format!("{}{with}", first.uses(data)[0]),
    }
}

/// How the item reads in a line under its name: "Rare Sapphire Ring, item
/// level 82".
pub fn described(item: &CraftItem) -> String {
    let rarity = match item.rarity {
        Rarity::Normal => "Normal",
        Rarity::Magic => "Magic",
        Rarity::Rare => "Rare",
        Rarity::Unique => "Unique",
    };
    format!("{rarity} {}, item level {}", item.base, item.item_level)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_class_and_a_share_are_said_as_people_say_them() {
        for (class, is) in [
            ("Rings", "ring"),
            ("Body Armours", "body armour"),
            ("Boots", "boots"),
            ("Quarterstaves", "quarterstaff"),
            ("", "item"),
        ] {
            assert_eq!(noun(class), is);
        }
        for (share, is) in [
            (0.0, "never"),
            (0.004, "1 in 100"),
            (0.03, "3 in 100"),
            (0.21, "2 in 10"),
            (0.97, "9 in 10"),
            (1.0, "always"),
        ] {
            assert_eq!(in_ten(share), is, "{share}");
        }
    }

    #[test]
    fn a_modifier_is_named_without_its_numbers() {
        for (line, is) in [
            ("+(10-20) to maximum Life", "Life"),
            (
                "(6-15)% increased Rarity of Items found",
                "Rarity of Items found",
            ),
            (
                "Adds (1-2) to (3-4) Fire Damage to Attacks",
                "added Fire Damage to Attacks",
            ),
            ("+(20-30)% to Cold Resistance", "Cold Resistance"),
        ] {
            assert_eq!(kind(line), is);
        }
    }

    use super::super::CurrencyDef;
    use super::super::advisor::tests as with;
    use super::super::orbs::{Orb, Tier};

    /// An Exalted Orb behind an omen, on a ring whose suffix comes up good
    /// 1 time in 4: the omen first, then the orb, then the key; and the two
    /// results, the good one to be kept.
    #[test]
    fn a_craft_is_told_step_by_step_with_what_it_might_give() {
        let mut kit = with::kit(&[("Life1", 1), ("Kill1", 300), ("Chaos1", 100)]);
        kit.data.omens.push(CurrencyDef {
            id: OmenKind::DextralExaltation.id().into(),
            name: "Omen of Dextral Exaltation".into(),
            text: String::new(),
        });
        let mods = ["Life1", "Mana1", "Light1", "Regen1"];
        let s = with::session(&kit, Rarity::Rare, &mods);
        let costs = with::costs(&[("Exalted Orb", 5.0), ("Omen of Dextral Exaltation", 2.0)]);
        let market = with::market();
        let got = with::ask(&kit, &s, &costs, &market, 7.0);
        let a = got
            .crafts
            .iter()
            .find(|a| a.first.omens.len() == 1)
            .unwrap();
        let pool = kit.pool(&s.base);
        let bench = Bench::new(&kit, &s, &pool);
        let out = outcomes(a, &s, &bench, &kit, &market, got.now);
        assert_eq!(out.len(), 2);
        assert!(out[0].gain && !out[1].gain);
        assert_eq!(out[0].kinds, ["Chaos Resistance"]);
        assert!((out[0].share - 0.25).abs() < 0.06, "{}", out[0].share);
        assert!((out[0].share + out[1].share - 1.0).abs() < 1e-9);
        assert!(out[0].landed[0].what.contains("to Chaos Resistance"));
        assert_eq!(out[0].landed[0].item.mods.len(), 5);

        let told = steps(&a.first, &s, &bench, &kit, &costs, &out, "Ctrl+D");
        let titles: Vec<&str> = told.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "Activate the Omen of Dextral Exaltation",
                "Use an Exalted Orb on the ring",
                "Hover the ring and press your price check key (Ctrl+D)",
            ]
        );
        assert_eq!(
            told.iter().map(|s| s.cost).collect::<Vec<_>>(),
            [Some(2.0), Some(5.0), None]
        );
        assert_eq!(told[1].note, "It adds one new suffix.");
        let orb = Move {
            what: Use::Orb(Orb::new(OrbKind::Chaos, Tier::Greater)),
            omens: Vec::new(),
        };
        assert_eq!(short_name(&orb, &kit.data), "Greater Chaos Orb");
    }
}
