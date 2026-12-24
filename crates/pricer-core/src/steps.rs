//! The build optimizer's steps, in the order it takes them, and the few
//! groups of them a player can have it keep to.
//!
//! Ches (2026-12-24) wanted the optimizer to say which step it's on, at the
//! top of its window, and to be able to go to another: "a button for each
//! step ... have it all only passives for a while, if it never finishes,
//! you could press equipment for a while, and then switch back".
//!
//! A button a step would be fifteen for a long search, most of them words
//! only the code knows ("threes from the best"). So there are four, named
//! as a player would ([`Group`]), and the step itself is a line of text.
//! The names of steps and groups are driver.lua's (`W.FOCUS`): they go to
//! it and come back in its answers.

use crate::optimize::OptimizeRequest;

/// What the optimizer can be told to keep to for a while.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Passives,
    Gear,
    Gems,
    /// Runes, soul cores and the amulet's anoint: small, and none of them
    /// changes what is worn, so one button does for them.
    Runes,
}

impl Group {
    pub const ALL: [Group; 4] = [Group::Passives, Group::Gear, Group::Gems, Group::Runes];

    /// Its name to the driver and in a kept search.
    pub fn name(self) -> &'static str {
        match self {
            Group::Passives => "passives",
            Group::Gear => "gear",
            Group::Gems => "gems",
            Group::Runes => "runes",
        }
    }

    pub fn from_name(name: &str) -> Option<Group> {
        Group::ALL.into_iter().find(|g| g.name() == name)
    }

    /// On its button.
    pub fn label(self) -> &'static str {
        match self {
            Group::Passives => "Passives",
            Group::Gear => "Gear",
            Group::Gems => "Gems",
            Group::Runes => "Runes & anoints",
        }
    }

    /// Whether the set-up lets the search change any of it.
    pub fn asked(self, ask: &OptimizeRequest) -> bool {
        match self {
            Group::Passives => ask.passives,
            Group::Gear => ask.items || ask.rares || ask.jewels || ask.flasks,
            Group::Gems => ask.gems,
            Group::Runes => ask.anoints || ask.socketables,
        }
    }

    /// Whether a long search kept to it goes on until told otherwise:
    /// whole passive trees and combinations of uniques never run out. The
    /// rest is over in minutes, and the search goes on with every kind.
    pub fn endless(self, ask: &OptimizeRequest) -> bool {
        match self {
            Group::Passives => whole_trees(ask),
            Group::Gear => ask.items,
            Group::Gems | Group::Runes => false,
        }
    }
}

/// The groups worth a button for a set-up: none when there is only one, as
/// keeping to it would change nothing.
pub fn groups(ask: &OptimizeRequest) -> Vec<Group> {
    let asked: Vec<Group> = Group::ALL.into_iter().filter(|g| g.asked(ask)).collect();
    if asked.len() > 1 { asked } else { Vec::new() }
}

/// As driver.lua's `deep_on`: whether a long search tries whole passive
/// trees.
fn whole_trees(ask: &OptimizeRequest) -> bool {
    ask.passives && ask.deep_passives && (ask.points > 0 || ask.respec > 0)
}

/// The kinds of change a round of the optimizer tries, in its order.
pub fn round_steps(ask: &OptimizeRequest) -> Vec<&'static str> {
    [
        ("gems", ask.gems),
        ("uniques", ask.items),
        ("rares", ask.rares),
        ("jewels", ask.jewels),
        ("flasks", ask.flasks),
        ("anoints", ask.anoints),
        ("socketables", ask.socketables),
        ("passives", ask.passives),
    ]
    .into_iter()
    .filter_map(|(step, on)| on.then_some(step))
    .collect()
}

/// The steps of a long search on every kind of change, in its order.
pub fn long_steps(ask: &OptimizeRequest) -> Vec<&'static str> {
    let trees = whole_trees(ask);
    let mut steps = Vec::new();
    if trees {
        steps.push("trees_first");
    }
    steps.extend(round_steps(ask));
    if ask.items {
        if trees {
            steps.push("trees");
        }
        steps.extend(["singles", "pairs", "triples", "quads", "explore"]);
    } else if trees {
        steps.push("trees_more");
    }
    steps
}

/// What a step is called.
pub fn label(step: &str) -> &str {
    match step {
        "gems" => "Support gems",
        "uniques" => "Uniques",
        "rares" => "Rares",
        "jewels" => "Jewels",
        "flasks" => "Flasks and charms",
        "anoints" => "Anoints",
        "socketables" => "Socketables",
        "passives" => "Passives",
        "trees_first" => "Whole passive trees",
        "trees" => "Whole passive trees around the best build",
        "trees_more" => "Whole passive trees, for as long as it runs",
        "rescore" => "Trying the old finds on your changed build",
        "singles" => "Every unique on its own",
        "pairs" => "Every two uniques together",
        "triples" => "Three uniques together",
        "quads" => "Four uniques together",
        "explore" => "Mixing uniques, for as long as it runs",
        // Keeping to a group: its own few kinds, before any combinations.
        "gear" => "Gear",
        "runes" => "Runes & anoints",
        other => other,
    }
}

/// "Step 3 of 8: Rares"; just the name of one that isn't among `steps`.
pub fn line(steps: &[&str], step: &str) -> String {
    match steps.iter().position(|s| *s == step) {
        Some(at) => format!("Step {} of {}: {}", at + 1, steps.len(), label(step)),
        None => label(step).to_owned(),
    }
}

/// What a focus gained so far and how long ago it last did, for the line
/// beside the buttons: "+3.1% so far, the last 4 min ago".
pub fn gain_words(gain: Option<f64>, ago: Option<String>) -> String {
    match (gain, ago) {
        (Some(g), Some(ago)) if g > 0.0 => {
            format!("+{:.1}% score so far, the last {ago}", g * 100.0)
        }
        // A score that started from nothing has no share to tell.
        (None, Some(ago)) => format!("last found something {ago}"),
        _ => "nothing better yet".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> OptimizeRequest {
        OptimizeRequest {
            points: 5,
            ..OptimizeRequest::default()
        }
    }

    #[test]
    fn a_long_search_names_its_steps_in_order() {
        let steps = long_steps(&all());
        assert_eq!(steps.first(), Some(&"trees_first"));
        assert_eq!(steps.last(), Some(&"explore"));
        assert_eq!(line(&steps, "gems"), "Step 2 of 15: Support gems");
        assert_eq!(line(&steps, "gear"), "Gear");
        // Every step has words of its own.
        assert!(steps.iter().all(|s| label(s) != *s), "{steps:?}");
        // No uniques: trees for good. No points: no trees at all.
        let trees = OptimizeRequest {
            items: false,
            ..all()
        };
        assert_eq!(long_steps(&trees).last(), Some(&"trees_more"));
        let none = OptimizeRequest {
            points: 0,
            respec: 0,
            ..all()
        };
        assert_eq!(long_steps(&none).first(), Some(&"gems"));
    }

    #[test]
    fn buttons_are_for_what_the_set_up_lets_change() {
        assert_eq!(groups(&all()), Group::ALL);
        let some = OptimizeRequest {
            gems: false,
            anoints: false,
            socketables: false,
            ..all()
        };
        assert_eq!(groups(&some), [Group::Passives, Group::Gear]);
        assert!(Group::Gear.endless(&some));
        assert!(!Group::Gems.endless(&some));
        // One kind alone: nothing to choose between.
        let gear = OptimizeRequest {
            passives: false,
            ..some
        };
        assert!(groups(&gear).is_empty());
        for g in Group::ALL {
            assert_eq!(Group::from_name(g.name()), Some(g));
        }
        assert_eq!(Group::from_name("auto"), None);
    }

    #[test]
    fn a_focus_says_what_it_gained() {
        let ago = || Some("4 min ago".to_owned());
        assert_eq!(
            gain_words(Some(0.031), ago()),
            "+3.1% score so far, the last 4 min ago"
        );
        assert_eq!(gain_words(None, ago()), "last found something 4 min ago");
        assert_eq!(gain_words(Some(0.0), None), "nothing better yet");
    }
}
