//! "How your build could evolve", above a long search's finds: what's new
//! since the last look, the best build for the money typed in, and the
//! family tree of the ideas tried (`pricer_core::evolution` keeps and
//! arranges them).
//!
//! In the optimizer, over the list it belongs to (Ches, 2026-12-26: inside
//! the build optimizer, no window of its own). Three lines and a fold: the
//! list under it is still what is read most, so the tree only opens by
//! itself when there is news, on the first look after hours away.
//!
//! What is worked out from the search's file is kept until the file is read
//! again ([`Drawn`]): it goes over every idea, and egui draws every frame.

use std::path::{Path, PathBuf};
use std::time::Instant;

use eframe::egui::{self, RichText, Ui};
use pricer_core::evolution::{Idea, Node, Piece, Priced, SHORT, tree, words};
use pricer_core::long_search::LongState;
use pricer_core::price::Money;

use super::{
    CARD_FILL, MUTED, Optimizer, PRICE, RISING, RowId, budget_speed, card, currency_picker, edge,
};
use crate::long_search::{ago, stage_label};

/// An item's picture beside its name.
const PICTURE: f32 = 26.0;
/// How far each step of the tree goes in, and the most steps that do: past
/// them the names would have no room.
const STEP: f32 = 20.0;
const DEEPEST: usize = 6;
/// The lines that join them. Solid: they overlap where rows meet.
const LINE: egui::Color32 = egui::Color32::from_rgb(98, 82, 54);

/// What the window keeps of it.
#[derive(Default)]
pub struct Evolution {
    /// Every idea shown, not only the few that matter most.
    all: bool,
    drawn: Option<(Key, Drawn)>,
    /// The row just opened from here is to be brought into view.
    pub(super) bring: bool,
}

/// What [`Drawn`] was worked out from.
#[derive(Debug, Clone, PartialEq)]
struct Key {
    file: PathBuf,
    read_at: Option<Instant>,
    /// What there is to spend, in the search's currency.
    purse: Option<f64>,
    since: u64,
    all: bool,
    priced: bool,
}

#[derive(Debug, Clone, Default)]
struct Drawn {
    ideas: Vec<Idea>,
    nodes: Vec<Node>,
    /// The best build for the money, and which idea it is.
    pick: Option<Priced>,
    picked: Option<usize>,
    /// Ideas of the build before it changed.
    old: usize,
}

impl Drawn {
    fn of(state: &LongState, key: &Key, o: &Optimizer) -> Drawn {
        let ideas = state.ideas_now();
        let pick = key
            .purse
            .and_then(|most| state.best_for(most, o.priced_ok()));
        let picked = pick
            .as_ref()
            .and_then(|p| ideas.iter().position(|i| i.is_of(&p.find)));
        let most = (!key.all).then_some(SHORT);
        Drawn {
            nodes: tree(&ideas, most, picked, key.since),
            pick,
            picked,
            old: state.ideas.iter().filter(|i| i.old).count(),
            ideas,
        }
    }

    fn new_ones(&self, since: u64) -> usize {
        self.ideas.iter().filter(|i| i.first > since).count()
    }

    fn best(&self) -> Option<usize> {
        (0..self.ideas.len()).max_by(|a, b| self.ideas[*a].score.total_cmp(&self.ideas[*b].score))
    }
}

/// `amount`, a price in the search's currency, as the app says prices.
fn money(o: &Optimizer, state: &LongState, amount: f64) -> String {
    if amount <= 0.0 {
        return "free".to_owned();
    }
    let own = &state.ask.currency;
    if let Some(p) = o.priced_ok()
        && let Some(now) = if own.is_empty() {
            Some(amount)
        } else {
            p.convert(amount, own, &p.currency)
        }
    {
        return p.show(now);
    }
    Money {
        amount,
        currency: own.clone(),
    }
    .to_string()
}

/// What was typed in, in the search's currency. None: nothing was, or no
/// rate turns it into that yet.
fn purse(o: &Optimizer, state: &LongState) -> Option<f64> {
    let amount = o.kept.purse?;
    let (from, to) = (o.budget_currency(), &state.ask.currency);
    if *to == from || (to.is_empty() && o.priced_ok().is_none_or(|p| p.currency == from)) {
        return Some(amount);
    }
    let priced = o.priced_ok()?;
    let to = if to.is_empty() { &priced.currency } else { to };
    priced.convert(amount, &from, to)
}

/// The name a search is remembered by: its file's.
fn name(file: &Path) -> String {
    file.file_stem()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The whole card. Nothing until the search has found something.
pub(super) fn show(ui: &mut Ui, o: &mut Optimizer, file: &Path, state: &LongState) {
    let now = crate::long_search::now();
    if state.ideas_now_empty() {
        return;
    }
    let looked = o.kept.looked.entry(name(file)).or_default();
    let write = looked.at(now);
    let since = looked.since;
    if write {
        o.keep();
    }
    card(ui, CARD_FILL, edge(ui), |ui| {
        ui.horizontal(|ui| {
            super::super::look::art_icon(ui, "icon-level-up", 22.0);
            ui.label(
                RichText::new("How your build could evolve")
                    .size(16.0)
                    .strong(),
            );
        });
        spend_row(ui, o);
        // (After the row: what was just typed counts at once.)
        let d = drawn(o, file, state, since);
        pick_lines(ui, o, file, state, &d, since);
        news_line(ui, &d, since, now);
        if d.ideas.len() > 1 {
            // Each visit decides anew whether it starts open.
            egui::CollapsingHeader::new(format!("The ideas it tried ({})", d.ideas.len()))
                .id_salt(("evolution", file, since))
                .default_open(since > 0 && d.new_ones(since) > 0)
                .show(ui, |ui| family(ui, o, file, state, &d, since));
        }
    });
    ui.add_space(4.0);
}

fn drawn(o: &mut Optimizer, file: &Path, state: &LongState, since: u64) -> Drawn {
    let key = Key {
        file: file.to_owned(),
        read_at: o.long.read_at(),
        purse: purse(o, state),
        since,
        all: o.evolution.all,
        priced: o.priced_ok().is_some(),
    };
    if let Some((k, d)) = &o.evolution.drawn
        && *k == key
    {
        return d.clone();
    }
    let d = Drawn::of(state, &key, o);
    o.evolution.drawn = Some((key, d.clone()));
    d
}

fn spend_row(ui: &mut Ui, o: &mut Optimizer) {
    ui.horizontal_wrapped(|ui| {
        ui.label("I can spend");
        let currency = o.budget_currency();
        let mut amount = o.kept.purse.unwrap_or(0.0);
        let r = ui
            .add(
                egui::DragValue::new(&mut amount)
                    .range(0.0..=1_000_000.0)
                    .max_decimals(1)
                    .speed(budget_speed(&currency)),
            )
            .on_hover_text(
                "All you have for upgrades. The app can't see your stash: change it as you earn \
                 and buy",
            );
        if r.changed() {
            o.kept.purse = (amount > 0.0).then_some(amount);
            // Its currency from here on is the one it was typed in.
            o.kept.budget_currency = Some(currency);
            o.keep();
        }
        currency_picker(ui, o, "purse");
    });
}

fn pick_lines(
    ui: &mut Ui,
    o: &mut Optimizer,
    file: &Path,
    state: &LongState,
    d: &Drawn,
    since: u64,
) {
    let small = |ui: &mut Ui, text: &str| ui.label(RichText::new(text).color(MUTED));
    if o.kept.purse.is_none() {
        small(ui, "Type what you have to see the best build it buys.");
        return;
    }
    if purse(o, state).is_none() {
        small(ui, "Waiting for poe.ninja's prices.");
        return;
    }
    let Some(pick) = &d.pick else {
        small(
            ui,
            "None of its builds costs that little in all. \"Next five buys\" on one below says \
             where to start.",
        );
        return;
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("The best you can afford:").strong());
        let sides = pricer_core::build_compare::find_sides(state, &pick.find);
        if sides.is_empty() {
            if let Some(gain) = state.gain_text(pick.find.score) {
                ui.label(
                    RichText::new(format!("{gain} score"))
                        .strong()
                        .color(RISING),
                );
            }
        } else {
            super::side_labels(ui, &sides, None);
        }
        ui.label(RichText::new(money(o, state, pick.price)).color(PRICE));
        if pick.find.found_at > since && since > 0 {
            badge(ui, "New");
        }
        if ui
            .button("Open it")
            .on_hover_text("Show it in the list below, with everything it changes")
            .clicked()
        {
            open(o, file, pick.find.found_at, pick.find.score);
        }
    });
}

/// Opens a find's row in the list, which has it whether or not it is one of
/// the best ten (`super::rows`).
fn open(o: &mut Optimizer, file: &Path, found_at: u64, score: f64) {
    let id = RowId::Find((file.to_owned(), found_at, score.to_bits()));
    o.open_row(&id, false);
    o.evolution.bring = true;
}

fn news_line(ui: &mut Ui, d: &Drawn, since: u64, now: u64) {
    // The first look: all of it is new, which says nothing.
    if since == 0 {
        return;
    }
    let when = ago(since, now);
    let new = d.new_ones(since);
    let (text, colour) = if new == 0 {
        (format!("Nothing new since you last looked, {when}."), MUTED)
    } else {
        let best = d.best().is_some_and(|b| d.ideas[b].first > since);
        (
            format!(
                "{new} new idea{} since you last looked, {when}{}.",
                if new == 1 { "" } else { "s" },
                if best {
                    ", the best build among them"
                } else {
                    ""
                },
            ),
            if best { RISING } else { MUTED },
        )
    };
    ui.label(RichText::new(text).color(colour));
}

fn badge(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).small().strong().color(PRICE));
}

fn family(ui: &mut Ui, o: &mut Optimizer, file: &Path, state: &LongState, d: &Drawn, since: u64) {
    ui.label(
        RichText::new(
            "Each line is one step from the one it hangs from. Gains are against your build as \
             it is.",
        )
        .small()
        .color(MUTED),
    );
    let best = d.best();
    // Lines join the rows: no gap between them.
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (at, node) in d.nodes.iter().enumerate() {
            let idea = &d.ideas[node.idea];
            let mut badges = Vec::new();
            if best == Some(node.idea) {
                badges.push("Best");
            }
            if d.picked == Some(node.idea) {
                badges.push("Best you can afford");
            }
            if since > 0 && idea.first > since {
                badges.push("New");
            }
            if row(ui, o, state, &d.nodes, at, idea, &badges) {
                open(o, file, idea.found_at, idea.score);
            }
        }
    });
    let left = d.ideas.len() - d.nodes.len();
    if left > 0 || o.evolution.all && d.ideas.len() > SHORT {
        let text = if o.evolution.all {
            "Show only the main ones".to_owned()
        } else {
            format!("Show {left} more")
        };
        ui.add_space(4.0);
        if ui.button(text).clicked() {
            o.evolution.all = !o.evolution.all;
        }
    }
    if d.old > 0 {
        ui.label(
            RichText::new(format!(
                "{} from before your build changed: here again once found on it.",
                if d.old == 1 {
                    "1 more idea is".to_owned()
                } else {
                    format!("{} more ideas are", d.old)
                }
            ))
            .small()
            .color(MUTED),
        );
    }
}

/// Which of the levels left of row `at` have more to come further down, so
/// their line goes on past it.
fn goes_on(nodes: &[Node], at: usize) -> Vec<bool> {
    (1..=nodes[at].depth)
        .map(|level| {
            nodes[at + 1..]
                .iter()
                .take_while(|n| n.depth >= level)
                .any(|n| n.depth == level)
        })
        .collect()
}

/// One idea; true when its name was clicked, to open it.
fn row(
    ui: &mut Ui,
    o: &Optimizer,
    state: &LongState,
    nodes: &[Node],
    at: usize,
    idea: &Idea,
    badges: &[&str],
) -> bool {
    let node = &nodes[at];
    let mut clicked = false;
    let deep = node.depth.min(DEEPEST);
    let left = ui.cursor().left();
    let inner = ui.horizontal(|ui| {
        ui.add_space(deep as f32 * STEP);
        ui.vertical(|ui| {
            ui.add_space(4.0);
            // Only one still kept whole can be opened.
            let whole = state.kept_find(idea.found_at, idea.score).is_some();
            ui.horizontal_wrapped(|ui| {
                ui.set_min_height(PICTURE);
                ui.spacing_mut().item_spacing.x = 4.0;
                pictures(ui, node, idea);
                let text = RichText::new(words(node, idea));
                let r = if whole { ui.link(text) } else { ui.label(text) };
                clicked = r.on_hover_ui(|ui| tip(ui, idea, whole)).clicked() && whole;
                for b in badges {
                    ui.add_space(4.0);
                    badge(ui, b);
                }
            });
            ui.horizontal_wrapped(|ui| {
                let sides = state.idea_sides(idea);
                if sides.is_empty() {
                    if let Some(gain) = state.gain_text(idea.score) {
                        ui.label(RichText::new(format!("{gain} score")).small().color(RISING));
                    }
                } else {
                    super::side_labels(ui, &sides, Some(12.0));
                }
                let price = match idea.price {
                    Some(p) => money(o, state, p),
                    None => "price not known".to_owned(),
                };
                ui.label(RichText::new(price).small().color(MUTED));
            });
            ui.add_space(4.0);
        });
    });
    // The lines, over the room left for them, once the row's height is
    // known.
    let rect = inner.response.rect;
    let turn = rect.top() + 4.0 + PICTURE / 2.0;
    let line = egui::Stroke::new(1.0, LINE);
    let last = node.depth;
    for (i, on) in goes_on(nodes, at).into_iter().enumerate() {
        let level = i + 1;
        // Levels past the deepest are drawn in its place.
        if level > DEEPEST {
            break;
        }
        let x = left + (level as f32 - 0.5) * STEP;
        let here = level == last.min(DEEPEST);
        if here {
            ui.painter().hline(x..=x + STEP * 0.4, turn, line);
        }
        if here || on {
            let end = if on { rect.bottom() } else { turn };
            // From just under the row above, which has room there.
            ui.painter().vline(x, rect.top() - 6.0..=end, line);
        }
    }
    clicked
}

/// The pictures of what the idea adds; the game's own sign for passives or
/// a gem when that is all that changes.
fn pictures(ui: &mut Ui, node: &Node, idea: &Idea) {
    for (piece, _) in &node.added {
        picture(ui, piece);
    }
    if node.added.is_empty() {
        let sign = if idea.tree {
            "icon-passive-point"
        } else if node.without.is_empty() {
            "icon-skill-point"
        } else {
            "icon-cancel"
        };
        super::super::look::art_icon(ui, sign, PICTURE);
    }
}

fn picture(ui: &mut Ui, piece: &Piece) {
    let item =
        pricer_core::inventory::named(&piece.name, piece.base.as_deref(), piece.rarity.as_deref());
    // No hole where there is no picture (or none yet).
    let there = |a: &str| super::super::gem_icons::art_texture(ui.ctx(), a).is_some();
    if item.art.as_deref().is_some_and(there) {
        super::super::inventory::picture(ui, &item, PICTURE);
    }
}

fn tip(ui: &mut Ui, idea: &Idea, whole: bool) {
    ui.set_max_width(420.0);
    if !idea.pieces.is_empty() {
        ui.label(RichText::new("All its items:").strong());
        for p in &idea.pieces {
            ui.label(if p.slot.is_empty() {
                p.name.clone()
            } else {
                format!("{}: {}", p.slot, p.name)
            });
        }
    }
    ui.label(
        RichText::new(format!(
            "Found {} by {}.{}",
            ago(idea.first, crate::long_search::now()),
            stage_label(&idea.stage),
            if whole {
                " Click to open it in the list below."
            } else {
                " Only its outline is kept: better builds took its place."
            }
        ))
        .color(MUTED),
    );
}

impl Evolution {
    /// For the harness.
    pub fn state(&self, purse: Option<f64>) -> serde_json::Value {
        let Some((key, d)) = &self.drawn else {
            return serde_json::json!({ "ideas": 0, "purse": purse });
        };
        serde_json::json!({
            "ideas": d.ideas.len(),
            "tree": d.nodes.iter().map(|n| words(n, &d.ideas[n.idea])).collect::<Vec<_>>(),
            "depths": d.nodes.iter().map(|n| n.depth).collect::<Vec<_>>(),
            "prices": d.ideas.iter().map(|i| i.price).collect::<Vec<_>>(),
            "all": self.all,
            "since": key.since,
            "new": d.new_ones(key.since),
            "purse": purse,
            "pick": d.pick.as_ref().map(|p| serde_json::json!({
                "price": p.price, "score": p.find.score,
            })),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(depth: usize) -> Node {
        Node {
            idea: 0,
            depth,
            root: depth == 0,
            added: Vec::new(),
            without: Vec::new(),
        }
    }

    /// A line goes on down past a row only to one that hangs beside it.
    #[test]
    fn lines_join_only_what_hangs_together() {
        let nodes: Vec<Node> = [0, 1, 2, 2, 1, 0].map(node).into();
        let lines: Vec<Vec<bool>> = (0..nodes.len()).map(|i| goes_on(&nodes, i)).collect();
        assert_eq!(
            lines,
            [
                vec![],
                vec![true],
                vec![true, true],
                vec![true, false],
                vec![false],
                vec![],
            ]
        );
    }
}
