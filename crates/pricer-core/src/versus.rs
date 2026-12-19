//! How a listing compares with the item being priced, stat by stat: for
//! each stat the search used, is the listing's roll higher or lower than
//! the item's? A listing that is cheap because it is a worse item shows as
//! such.

use serde::Serialize;

use crate::item::{ModKind, ParsedMod};
use crate::matching::match_mods;
use crate::pseudo::totals;
use crate::query::{Defence, DpsKind, QueryPlan};
use crate::trade::{ItemDetails, ModGroup};

/// Rolls this close (as a share of the item's) count as the same.
const SAME_SHARE: f64 = 0.02;
/// How fast likeness falls with the rolls' average difference: a listing
/// 20% off on average counts 0.625 as much as one like the item, 50% off 0.4.
const UNLIKE: f64 = 3.0;

/// The listing against the item, over the stats the search used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    /// At least one roll better, none worse.
    Better,
    /// At least one roll worse, none better.
    Worse,
    /// Some better, some worse.
    Mixed,
    /// Every roll about the same.
    Same,
}

impl Verdict {
    pub fn text(self) -> &'static str {
        match self {
            Self::Better => "better rolls than yours",
            Self::Worse => "worse rolls than yours",
            Self::Mixed => "some rolls better, some worse",
            Self::Same => "about the same rolls as yours",
        }
    }
}

/// One stat of the search, on both items.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StatVersus {
    /// The stat as the item shows it.
    pub text: String,
    pub ours: f64,
    /// The listing's roll, when it has the stat.
    pub theirs: Option<f64>,
    /// Higher is better (a filter with only a maximum means lower is).
    pub higher_is_better: bool,
}

impl StatVersus {
    /// +1 better, -1 worse, 0 about the same; `None` when the listing
    /// lacks it.
    pub fn sign(&self) -> Option<i8> {
        let theirs = self.theirs?;
        let close = self.ours.abs().max(1.0) * SAME_SHARE;
        let up = if self.higher_is_better {
            theirs - self.ours
        } else {
            self.ours - theirs
        };
        Some(if up > close {
            1
        } else if up < -close {
            -1
        } else {
            0
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Versus {
    /// `None` when no stat could be compared.
    pub verdict: Option<Verdict>,
    pub stats: Vec<StatVersus>,
}

impl Versus {
    /// How alike the listing is to the item, 0 to 1: 1 when every compared
    /// roll is the item's, less the further they are on average (better or
    /// worse alike). 1 when nothing could be compared.
    pub fn likeness(&self) -> f64 {
        let off: Vec<f64> = self
            .stats
            .iter()
            .filter_map(|s| Some((s.theirs? - s.ours).abs() / s.ours.abs().max(1.0)))
            .collect();
        if off.is_empty() {
            return 1.0;
        }
        let mean = off.iter().sum::<f64>() / off.len() as f64;
        1.0 / (1.0 + UNLIKE * mean)
    }
}

/// A listing's mods matched to stats, as an item's are.
pub(crate) fn listing_stats(listing: &ItemDetails) -> Vec<crate::matching::MatchedStat> {
    let mods: Vec<ParsedMod> = listing
        .mods
        .iter()
        .map(|m| ParsedMod {
            kind: kind_of(m.kind),
            affix: None,
            name: None,
            tier: None,
            rank: None,
            tags: Vec::new(),
            unique: false,
            from_corruption: false,
            lines: m
                .text
                .lines()
                .map(|line| crate::item::ModLine {
                    text: line.to_owned(),
                    rolls: Vec::new(),
                    unscalable: false,
                    augmented: false,
                })
                .collect(),
        })
        .collect();
    match_mods(&mods).stats
}

/// Compares a listing with the item, over the stats `plan` has on.
pub fn compare(plan: &QueryPlan, listing: &ItemDetails) -> Versus {
    let matched = listing_stats(listing);
    let pseudo = totals(&matched);

    // The listing's value for a stat: a total, or its rolls summed (an item
    // can have one stat twice, and whatever kind the listing has it as: a
    // fractured roll is still the roll).
    let theirs = |key: &str| -> Option<f64> {
        if key.starts_with("pseudo.") {
            return pseudo.iter().find(|t| t.rule.id == key).map(|t| t.value);
        }
        let values: Vec<f64> = matched
            .iter()
            .filter(|m| m.trade_ids.iter().any(|t| stat_key(t) == key))
            .filter_map(|m| m.value)
            .collect();
        (!values.is_empty()).then(|| values.iter().sum())
    };

    let mut stats = Vec::new();
    if let Some(d) = plan.dps.as_ref().filter(|d| d.enabled) {
        let (name, value) = match d.kind {
            DpsKind::Pdps => ("Physical DPS at 20% quality", listing.pdps),
            DpsKind::Edps => ("Elemental DPS", listing.edps),
        };
        stats.push(StatVersus {
            text: format!("{name} ({:.0})", d.value),
            ours: d.value,
            theirs: value,
            higher_is_better: true,
        });
    }
    for d in plan.defences.iter().filter(|d| d.enabled) {
        let theirs = match d.kind {
            Defence::Armour => listing.ar,
            Defence::Evasion => listing.ev,
            Defence::EnergyShield => listing.es,
        };
        stats.push(StatVersus {
            text: format!("{} at 20% quality", d.kind.name()),
            ours: d.value,
            theirs,
            higher_is_better: true,
        });
    }
    // One comparison a stat, the item's rolls of it summed as the listing's are.
    let mut done: Vec<&str> = Vec::new();
    for s in plan.stats.iter().filter(|s| s.enabled && s.value.is_some()) {
        let Some(key) = s.trade_ids.first().map(|t| stat_key(t)) else {
            continue;
        };
        if done.contains(&key) {
            continue;
        }
        done.push(key);
        let same: Vec<_> = plan
            .stats
            .iter()
            .filter(|o| o.trade_ids.first().is_some_and(|t| stat_key(t) == key))
            .filter(|o| o.value.is_some())
            .collect();
        stats.push(StatVersus {
            text: same
                .iter()
                .map(|o| o.text.as_str())
                .collect::<Vec<_>>()
                .join(" + "),
            ours: same.iter().filter_map(|o| o.value).sum(),
            theirs: s.trade_ids.iter().find_map(|id| theirs(stat_key(id))),
            higher_is_better: !(s.min.is_none() && s.max.is_some()),
        });
    }

    let signs: Vec<i8> = stats.iter().filter_map(StatVersus::sign).collect();
    let up = signs.iter().any(|&s| s > 0);
    let down = signs.iter().any(|&s| s < 0);
    let verdict = (!signs.is_empty()).then_some(match (up, down) {
        (true, true) => Verdict::Mixed,
        (true, false) => Verdict::Better,
        (false, true) => Verdict::Worse,
        (false, false) => Verdict::Same,
    });
    Versus { verdict, stats }
}

/// A trade id without its kind (`explicit.stat_1` is `stat_1`), so a roll
/// counts whatever kind it is; totals keep theirs (`pseudo.pseudo_total_life`).
pub(crate) fn stat_key(id: &str) -> &str {
    if id.starts_with("pseudo.") {
        return id;
    }
    id.split_once('.').map_or(id, |(_, s)| s)
}

fn kind_of(group: ModGroup) -> ModKind {
    match group {
        ModGroup::Enchant => ModKind::Enchant,
        ModGroup::Rune => ModKind::Rune,
        ModGroup::Implicit => ModKind::Implicit,
        ModGroup::Fractured => ModKind::Fractured,
        ModGroup::Explicit => ModKind::Explicit,
        ModGroup::Desecrated => ModKind::Desecrated,
        ModGroup::Crafted => ModKind::Crafted,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ListingStatus;
    use crate::query::{QueryOptions, build};
    use crate::trade::ModLine;

    fn plan() -> QueryPlan {
        let path = format!(
            "{}/../../fixtures/items/ee2_rare_item.txt",
            env!("CARGO_MANIFEST_DIR")
        );
        let item = crate::parse::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
        build(
            &item,
            &QueryOptions {
                stat_range_pct: 10,
                listing_status: ListingStatus::Securable,
                match_base_type: false,
                collapse_listings: false,
                trade_stats: None,
                quick_mods: false,
            },
        )
    }

    /// A listed bow with these explicit lines and elemental DPS.
    fn listing(lines: &[&str], edps: f64) -> ItemDetails {
        ItemDetails {
            mods: lines
                .iter()
                .map(|t| ModLine {
                    text: (*t).to_owned(),
                    kind: ModGroup::Explicit,
                    tier: None,
                })
                .collect(),
            edps: Some(edps),
            ..ItemDetails::default()
        }
    }

    const SAME: [&str; 5] = [
        "Adds 5 to 82 Lightning Damage",
        "Adds 27 to 36 Fire Damage",
        "Adds 9 to 13 Cold Damage",
        "+57 to Accuracy Rating",
        "15% increased Light Radius",
    ];

    /// The two recorded Glass Shanks, each set against its own listing: the
    /// site's physical DPS is at 20% quality (9-18 at 0% is 11-22 there:
    /// 30.53, not 24.98), so the same item must compare as the same. Fifth
    /// audit, finding 5.
    #[test]
    fn a_weapon_compared_with_its_own_listing_is_the_same() {
        let json = include_str!("../../../fixtures/http/trade/fetch_recorded.json");
        let fetched: crate::trade::FetchResponse = serde_json::from_str(json).unwrap();
        let texts = [
            "Item Class: Daggers\nRarity: Rare\nGrim Sever\nGlass Shank\n--------\n\
             Physical Damage: 9-18 (augmented)\nCold Damage: 2-3 (augmented)\n\
             Critical Hit Chance: 15.00%\nAttacks per Second: 1.85\n--------\n\
             Item Level: 10\n--------\nAdds 5 to 11 Physical Damage\n\
             Adds 2 to 3 Cold Damage\n+21 to Accuracy Rating\n+7 to Intelligence\n",
            "Item Class: Daggers\nRarity: Rare\nBrimstone Barb\nGlass Shank\n--------\n\
             Physical Damage: 6-10 (augmented)\nFire Damage: 2-5 (augmented)\n\
             Cold Damage: 2-4 (augmented)\n\
             Critical Hit Chance: 15.00%\nAttacks per Second: 1.85\n--------\n\
             Item Level: 10\n--------\n44% increased Physical Damage\n\
             Adds 2 to 5 Fire Damage\nAdds 2 to 4 Cold Damage\n\
             Causes 30% increased Stun Buildup\n",
        ];
        for (text, result) in texts.iter().zip(&fetched.result) {
            let item = crate::parse::parse(text).unwrap();
            let options = QueryOptions::from_config(&crate::Config::default(), None);
            let mut plan = build(&item, &options);
            let listing = result.as_ref().unwrap().item.details();
            let dps = plan.dps.as_mut().unwrap();
            assert_eq!(dps.kind, DpsKind::Pdps);
            dps.enabled = true;
            plan.stats.iter_mut().for_each(|s| s.enabled = false);
            let v = compare(&plan, &listing);
            assert_eq!(
                (v.stats[0].ours, v.stats[0].theirs),
                (listing.pdps.unwrap(), listing.pdps),
                "{text}"
            );
            assert_eq!(v.verdict, Some(Verdict::Same), "{:#?}", v.stats);
            assert_eq!(v.likeness(), 1.0);
        }
    }

    #[test]
    fn the_same_rolls_are_the_same() {
        let v = compare(&plan(), &listing(&SAME, 103.0));
        assert_eq!(v.verdict, Some(Verdict::Same), "{:#?}", v.stats);
        assert!(v.stats.iter().all(|s| s.theirs.is_some()), "{:#?}", v.stats);
        assert_eq!(v.stats[0].text, "Elemental DPS (103)");
    }

    #[test]
    fn higher_rolls_are_better_and_lower_worse() {
        let mut better = SAME;
        better[0] = "Adds 5 to 95 Lightning Damage";
        let v = compare(&plan(), &listing(&better, 110.0));
        assert_eq!(v.verdict, Some(Verdict::Better));

        let mut worse = SAME;
        worse[0] = "Adds 5 to 60 Lightning Damage";
        let v = compare(&plan(), &listing(&worse, 90.0));
        assert_eq!(v.verdict, Some(Verdict::Worse));
        let lightning = v
            .stats
            .iter()
            .find(|s| s.text.contains("Lightning"))
            .unwrap();
        assert_eq!((lightning.ours, lightning.theirs), (43.5, Some(32.5)));

        let mut mixed = better;
        mixed[1] = "Adds 20 to 31 Fire Damage";
        assert_eq!(
            compare(&plan(), &listing(&mixed, 103.0)).verdict,
            Some(Verdict::Mixed)
        );
    }

    #[test]
    fn a_stat_rolled_twice_is_compared_as_one_total() {
        let path = format!(
            "{}/../../fixtures/items/ee2_armour_high_value_rare_item.txt",
            env!("CARGO_MANIFEST_DIR")
        );
        let text = std::fs::read_to_string(path).unwrap();
        let item = crate::parse::parse(&text).unwrap();
        let plan = build(
            &item,
            &QueryOptions {
                stat_range_pct: 10,
                listing_status: ListingStatus::Securable,
                match_base_type: false,
                collapse_listings: false,
                trade_stats: None,
                quick_mods: false,
            },
        );
        // The item's own mods, as a listing of it would show them.
        let same = ItemDetails {
            mods: item
                .mods
                .iter()
                .map(|m| ModLine {
                    text: m
                        .lines
                        .iter()
                        .map(|l| l.text.as_str())
                        .collect::<Vec<_>>()
                        .join("\n"),
                    kind: match m.kind {
                        ModKind::Implicit => ModGroup::Implicit,
                        ModKind::Rune => ModGroup::Rune,
                        _ => ModGroup::Explicit,
                    },
                    tier: None,
                })
                .collect(),
            ..ItemDetails::default()
        };
        let v = compare(&plan, &same);
        assert_eq!(v.verdict, Some(Verdict::Same), "{:#?}", v.stats);
        assert!(
            v.stats.iter().any(|s| s.text.contains(" + ")),
            "a stat rolled twice is one line: {:#?}",
            v.stats
        );
    }

    #[test]
    fn likeness_falls_with_distance_either_way() {
        let plan = plan();
        let like = |lines: &[&str]| compare(&plan, &listing(lines, 103.0)).likeness();
        assert!(like(&SAME) > 0.99, "the DPS is 103.2 against 103");
        let mut near = SAME;
        near[3] = "+60 to Accuracy Rating";
        let mut far = SAME;
        far[3] = "+90 to Accuracy Rating";
        let mut low = SAME;
        low[3] = "+24 to Accuracy Rating";
        assert!(like(&near) > like(&far), "closer counts more");
        assert!(
            (like(&far) - like(&low)).abs() < 0.01,
            "better or worse alike"
        );
        assert!(like(&far) < 0.9);
    }

    #[test]
    fn a_stat_the_listing_lacks_is_left_out() {
        let v = compare(&plan(), &listing(&SAME[..2], 103.0));
        let cold = v.stats.iter().find(|s| s.text.contains("Cold")).unwrap();
        assert_eq!(cold.theirs, None);
        assert_eq!(v.verdict, Some(Verdict::Same));
        let mut off = plan();
        off.dps = None;
        off.stats.iter_mut().for_each(|s| s.enabled = false);
        let nothing = compare(&off, &listing(&SAME, 1.0));
        assert_eq!(nothing.verdict, None);
    }
}
