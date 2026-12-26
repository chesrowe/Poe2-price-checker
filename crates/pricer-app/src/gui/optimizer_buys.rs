//! "Next five buys" in the optimizer window: a search's result (the quick
//! answer, or a long search's find) in the order to buy it, opened in place
//! under the result it's of (`pricer_core::next_buys` picks the order).
//!
//! Ches approved it on 2026-12-26, "inside the optimizer window itself".
//! So it's a button beside "Compare with my build", not a list of its own:
//! the results already say what to end up with, this says in what order.
//!
//! It takes Path of Building minutes, so each buy shows as soon as it is
//! settled; closing it, or changing the ticks, gives the rest up.

use std::sync::atomic::Ordering::Relaxed;

use eframe::egui::{self, RichText, Ui};
use pricer_core::next_buys::{NextBuys, Step};
use pricer_core::optimize::{Move, OptimizeRequest, UniquePrices};
use pricer_core::pob::Change;

use super::compare::Of;
use super::{BAD, MUTED, Optimizer, PRICE, ROW_ICON, card, edge, heading};
use crate::pob_calc::{NextBuysAsk, TraderAnswer, TraderAsk};

/// The one order open.
#[derive(Default)]
pub struct Buying {
    open: Option<(Of, Result<NextBuysAsk, String>)>,
    /// The ask being worked out, and the job's id.
    asking: Option<(u64, NextBuysAsk)>,
    /// What came of it: so far, while it's still being worked out.
    got: Option<(NextBuysAsk, Result<NextBuys, String>)>,
}

impl Buying {
    pub fn is_open(&self, of: &Of) -> bool {
        self.open.as_ref().is_some_and(|(o, _)| o == of)
    }

    pub fn working(&self) -> bool {
        self.asking.is_some() || self.wanted().is_some()
    }

    /// Opens the order of `of`, or closes it when it's the one open.
    pub fn toggle(&mut self, of: Of, ask: Result<NextBuysAsk, String>) {
        self.give_up();
        self.open = (!self.is_open(&of)).then_some((of, ask));
    }

    /// The open one's result as it is now: a tick changed means another
    /// order, and what's being worked out is of no more use.
    pub fn follow(&mut self, of: &Of, ask: Result<NextBuysAsk, String>) {
        if let Some((o, now)) = &mut self.open
            && o == of
            && *now != ask
        {
            *now = ask;
            self.give_up();
        }
    }

    /// Tells the helper to stop: it would hold a PoB in memory for minutes.
    fn give_up(&mut self) {
        if let Some((_, ask)) = self.asking.take() {
            ask.given_up.store(true, Relaxed);
            // Half an order isn't one to keep.
            self.got = None;
        }
    }

    /// What's open and neither known nor being worked out. A result with
    /// nothing to pay for has no order.
    fn wanted(&self) -> Option<&NextBuysAsk> {
        let (_, Ok(ask)) = self.open.as_ref()? else {
            return None;
        };
        let known = self.got.as_ref().is_some_and(|(a, _)| a == ask);
        (!known && self.asking.is_none() && ask.buys.iter().any(|b| !b.free)).then_some(ask)
    }

    /// The next to ask, with the id `id` gives it.
    pub fn next_ask(&mut self, id: impl FnOnce(TraderAsk) -> u64) {
        if let Some(mut ask) = self.wanted().cloned() {
            // A flag of its own: the open ask's may be up from the last time.
            ask.given_up = Default::default();
            let job = id(TraderAsk::NextBuys(Box::new(ask.clone())));
            self.asking = Some((job, ask));
        }
    }

    /// Takes the answer, if `id` is this one's: several come, each with
    /// another buy settled.
    pub fn answered(&mut self, id: u64, answer: &Result<TraderAnswer, String>) -> bool {
        let Some((_, ask)) = self.asking.take_if(|(asked, _)| *asked == id) else {
            return false;
        };
        let result = match answer {
            Ok(TraderAnswer::NextBuys(n)) => Ok((**n).clone()),
            Ok(other) => Err(format!("unexpected answer {other:?}")),
            Err(e) => Err(e.clone()),
        };
        if result.as_ref().is_ok_and(|n| n.working) {
            self.asking = Some((id, ask.clone()));
        }
        self.got = Some((ask, result));
        true
    }

    /// What is known of the open one.
    fn result(&self) -> Option<&Result<NextBuys, String>> {
        let (_, Ok(ask)) = self.open.as_ref()? else {
            return None;
        };
        self.got.as_ref().filter(|(a, _)| a == ask).map(|(_, r)| r)
    }

    /// For the harness.
    pub fn state(&self) -> serde_json::Value {
        let error = match (&self.open, self.result()) {
            (Some((_, Err(e))), _) | (_, Some(Err(e))) => Some(e),
            _ => None,
        };
        serde_json::json!({
            "open": self.open.is_some(),
            "working": self.working(),
            "error": error,
            "order": self.result().and_then(|r| r.as_ref().ok()),
        })
    }
}

/// The button that opens and closes `of`'s order; true when pressed.
pub fn button(ui: &mut Ui, o: &Optimizer, of: &Of, can: bool) -> bool {
    ui.add_enabled(
        can,
        egui::Button::new(if o.buying.is_open(of) {
            "Hide the next buys"
        } else {
            "Next five buys"
        }),
    )
    .on_hover_text(
        "What to buy first: the most for your money at each step, with your requirements and \
         resistances still met after every one",
    )
    .on_disabled_hover_text("Once the search stops")
    .clicked()
}

/// The result an order is shown for.
pub struct Bought<'a> {
    pub of: &'a Of,
    pub moves: &'a [Move],
    /// What its search went by, and its goal's name: what the gains are of.
    pub ask: Option<&'a OptimizeRequest>,
    pub label: &'a str,
    /// The inventory with the result in it, for what is worn now.
    pub slots: &'a [pricer_core::inventory::Slot],
    pub priced: Option<&'a UniquePrices>,
}

/// The order, when this result's is the one open.
pub fn show(ui: &mut Ui, o: &mut Optimizer, of: &Bought) {
    let Some((_, ask)) = o.buying.open.as_ref().filter(|(open, _)| open == of.of) else {
        return;
    };
    let problem = match ask {
        Err(e) => Some(format!("Can't put it in order: {e}")),
        Ok(_) => None,
    };
    let nothing = ask
        .as_ref()
        .is_ok_and(|ask| !ask.buys.iter().any(|b| !b.free));
    let result = o.buying.result().cloned();
    let fill = egui::Color32::from_rgb(18, 19, 24);
    card(ui, fill, edge(ui), |ui| {
        heading(ui, "Your next five buys");
        if let Some(e) = problem {
            ui.colored_label(BAD, e);
            return;
        }
        if nothing {
            ui.label("Nothing in this result has to be bought.");
            return;
        }
        ui.label(
            RichText::new(
                "The most for your money first. Your requirements and resistances still hold \
                 after every step.",
            )
            .color(MUTED),
        );
        match result {
            Some(Err(e)) => {
                ui.colored_label(BAD, format!("Path of Building couldn't: {e}"));
            }
            Some(Ok(n)) => steps(ui, o, of, &n),
            None => working(ui, 0),
        }
    });
}

fn working(ui: &mut Ui, found: usize) {
    ui.horizontal(|ui| {
        ui.spinner();
        ui.label(if found == 0 {
            "Trying each one on your build. This can take a few minutes."
        } else {
            "Working out the next one."
        });
    });
}

fn steps(ui: &mut Ui, o: &mut Optimizer, of: &Bought, n: &NextBuys) {
    let mut rank = 0;
    for (at, step) in n.steps.iter().enumerate() {
        ui.separator();
        rank += usize::from(!step.free);
        one(ui, o, of, n, at, step, rank);
    }
    ui.separator();
    if n.working {
        working(ui, n.steps.len());
        return;
    }
    let small = |ui: &mut Ui, text: String| ui.label(RichText::new(text).color(MUTED));
    let things = |k: usize| if k == 1 { "buy" } else { "buys" };
    if n.rest_adds_nothing && n.left > 0 {
        small(
            ui,
            format!(
                "The other {} {} nothing you would notice on top of these.",
                count(n.left, things(n.left)),
                if n.left == 1 { "adds" } else { "add" }
            ),
        );
    } else if n.left > 0 {
        small(
            ui,
            format!(
                "{} in this result after these.",
                count(n.left, &format!("more {}", things(n.left)))
            ),
        );
    }
    if n.free_left {
        small(
            ui,
            "Leave this result's passives and gems for last: they only pay off with more of the \
             items in."
                .to_owned(),
        );
    }
}

fn count(n: usize, what: &str) -> String {
    format!("{n} {what}")
}

/// One step: its number, what to buy, its price, and what it gives.
fn one(
    ui: &mut Ui,
    o: &mut Optimizer,
    of: &Bought,
    n: &NextBuys,
    at: usize,
    step: &Step,
    rank: usize,
) {
    let gives = |ui: &mut Ui, before, after, size| {
        if let Some(ask) = of.ask {
            let sides = pricer_core::build_compare::sides(of.label, ask, before, after);
            super::side_labels(ui, &sides, size);
        }
    };
    ui.horizontal_wrapped(|ui| {
        if step.free {
            ui.label(RichText::new("First, for free").strong().color(PRICE));
        } else {
            ui.label(
                RichText::new(format!("{rank}. {}", price(step, of.priced)))
                    .size(16.0)
                    .strong()
                    .color(PRICE),
            );
        }
        ui.add_space(6.0);
        gives(ui, n.before_step(at), &step.after, None);
    });
    if step.free {
        ui.label(free_words(of.moves, step));
        return;
    }
    if step.parts > 1 {
        let why = match step.mends.as_slice() {
            [] => "they only pay off together".to_owned(),
            why => format!("without the rest, {}", why.join(", and ")),
        };
        ui.label(RichText::new(format!("Buy these together: {why}.")).color(PRICE));
    }
    let mut also = 0;
    for &m in &step.moves {
        let Some(thing) = of.moves.get(m) else {
            continue;
        };
        // Passives and gems that came with a buy: named, not listed.
        if thing.is_passive() || (thing.kind == "gem" && thing.price.is_none() && !thing.lineage) {
            also += 1;
            continue;
        }
        buy(ui, o, of, m, thing);
    }
    if also > 0 {
        ui.label(
            RichText::new("With this result's passives and gems, which cost next to nothing.")
                .color(MUTED),
        );
    }
    // Where it leaves the build: nothing new after the first.
    if at > 0 {
        ui.horizontal_wrapped(|ui| {
            let (spent, unpriced) = n.spent(at);
            let more = if unpriced {
                ", and what has no price"
            } else {
                ""
            };
            ui.label(
                RichText::new(format!("{} spent by then{more}:", money(spent, of.priced)))
                    .small()
                    .color(MUTED),
            );
            gives(ui, &n.before, &step.after, Some(11.0));
        });
    }
}

/// An item, gem, rune or anoint: its picture, its words, and the listing's
/// buttons when there is one.
fn buy(ui: &mut Ui, o: &mut Optimizer, of: &Bought, at: usize, m: &Move) {
    let item = pricer_core::inventory::move_item(m);
    let slot = of.slots.iter().find(|s| s.move_at == Some(at));
    ui.horizontal_top(|ui| {
        let picture = match (&m.change, &item) {
            (Change::AddGem { name, .. }, _) => {
                ui.scope(|ui| super::super::gem_icons::show(ui, name, ROW_ICON))
                    .response
            }
            (_, Some(item)) => super::super::inventory::picture(ui, item, ROW_ICON),
            _ => {
                let side = egui::Vec2::splat(ROW_ICON);
                ui.allocate_exact_size(side, egui::Sense::hover()).1
            }
        };
        ui.vertical(|ui| {
            let r = picture | ui.label(pricer_core::optimize::words(of.moves, m));
            if let Some(new) = &item {
                r.on_hover_ui(|ui| {
                    let name = slot.map_or("", |s| s.place.slot);
                    let worn = slot.and_then(|s| s.worn.as_ref());
                    super::super::inventory::compare(ui, name, new, worn, m, of.priced);
                });
            } else if !m.tip.is_empty() {
                r.on_hover_ui(|ui| super::gem_tip(ui, m));
            }
            if let Some(bought) = &m.listing {
                super::listing_buttons(ui, o, bought, ("next-buys", at));
            }
        });
    });
}

fn price(step: &Step, priced: Option<&UniquePrices>) -> String {
    step.price
        .map_or_else(|| "Price not known".to_owned(), |p| money(p, priced))
}

/// In the prices' currency, which the result's own are in.
fn money(v: f64, priced: Option<&UniquePrices>) -> String {
    priced.map_or_else(|| format!("{v:.1}"), |p| p.show(v))
}

/// "Take its passives (12 changes) and put in 2 support gems."
fn free_words(moves: &[Move], step: &Step) -> String {
    let kind = |of: fn(&Move) -> bool| {
        step.moves
            .iter()
            .filter(|m| moves.get(**m).is_some_and(of))
            .count()
    };
    let passives = kind(Move::is_passive);
    let gems = kind(|m| m.kind == "gem");
    let rest = step.moves.len() - passives - gems;
    let mut parts = Vec::new();
    if passives > 0 {
        let s = if passives == 1 { "" } else { "s" };
        parts.push(format!("change its passives ({passives} change{s})"));
    }
    if gems > 0 {
        let s = if gems == 1 { "" } else { "s" };
        parts.push(format!("put in {gems} support gem{s}"));
    }
    if rest > 0 {
        parts.push("move the jewels you have".to_owned());
    }
    let text = match parts.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, before)) => format!("{} and {last}", before.join(", ")),
        None => return String::new(),
    };
    let mut chars = text.chars();
    let first = chars.next().map(|c| c.to_ascii_uppercase());
    format!("{}{}.", first.unwrap_or_default(), chars.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pricer_core::next_buys::Buy;

    // Its edits are the core's own, so it can't be built in one go here.
    #[allow(clippy::field_reassign_with_default)]
    fn ask(price: f64) -> NextBuysAsk {
        let mut buy = Buy::default();
        buy.price = Some(price);
        let buys = vec![buy];
        NextBuysAsk::new(String::new(), buys, &OptimizeRequest::default(), None)
    }

    fn told(steps: usize, working: bool) -> Result<TraderAnswer, String> {
        Ok(TraderAnswer::NextBuys(Box::new(NextBuys {
            steps: vec![Step::default(); steps],
            working,
            ..NextBuys::default()
        })))
    }

    /// Each buy shows as it is settled, and it goes on until the last.
    #[test]
    fn the_steps_come_one_after_another() {
        let mut b = Buying::default();
        b.toggle(Of::Search, Ok(ask(1.0)));
        b.next_ask(|_| 1);
        for steps in 0..2 {
            assert!(b.answered(1, &told(steps, true)));
            assert!(b.working());
            assert_eq!(b.result().unwrap().as_ref().unwrap().steps.len(), steps);
            b.next_ask(|_| panic!("already asked"));
        }
        assert!(b.answered(1, &told(2, false)));
        assert!(!b.working());
        // Closed and opened again: still known.
        b.toggle(Of::Search, Ok(ask(1.0)));
        b.toggle(Of::Search, Ok(ask(1.0)));
        assert!(b.result().is_some() && !b.working());
    }

    /// Closed, or its ticks changed, the helper is told to stop and its
    /// late answers aren't shown for what's asked after.
    #[test]
    fn one_not_wanted_any_more_is_given_up() {
        let mut b = Buying::default();
        let mut sent = Vec::new();
        b.toggle(Of::Search, Ok(ask(1.0)));
        let mut send = |b: &mut Buying, id| {
            b.next_ask(|a| {
                if let TraderAsk::NextBuys(a) = a {
                    sent.push(a.given_up.clone());
                }
                id
            });
        };
        send(&mut b, 1);
        b.answered(1, &told(1, true));
        b.follow(&Of::Search, Ok(ask(2.0)));
        send(&mut b, 2);
        assert!(!b.answered(1, &told(2, true)), "the old ticks'");
        assert!(b.result().is_none());
        b.toggle(Of::Search, Ok(ask(2.0)));
        assert!(!b.working());
        // Opened again, it starts over.
        b.toggle(Of::Search, Ok(ask(2.0)));
        send(&mut b, 3);
        let up: Vec<bool> = sent.iter().map(|g| g.load(Relaxed)).collect();
        assert_eq!(up, [true, true, false]);
    }

    #[test]
    fn a_result_with_nothing_to_pay_for_is_not_worked_out() {
        let mut free = ask(0.0);
        free.buys[0].free = true;
        let mut b = Buying::default();
        b.toggle(Of::Search, Ok(free));
        b.next_ask(|_| panic!("nothing to order"));
        assert!(!b.working());
    }

    #[test]
    fn the_free_changes_in_words() {
        let of = |kind: &str, change: serde_json::Value| -> Move {
            serde_json::from_value(serde_json::json!({
                "kind": kind, "text": "", "gain": "", "change": change }))
            .unwrap()
        };
        let passive = of("passive", serde_json::json!({ "kind": "alloc", "node": 1 }));
        let gem = of(
            "gem",
            serde_json::json!({ "kind": "add_gem", "group": 1, "name": "x" }),
        );
        let moves = [passive.clone(), passive, gem];
        let step = |moves: &[usize]| Step {
            moves: moves.to_vec(),
            ..Step::default()
        };
        assert_eq!(
            free_words(&moves, &step(&[0, 1, 2])),
            "Change its passives (2 changes) and put in 1 support gem."
        );
        assert_eq!(free_words(&moves, &step(&[2])), "Put in 1 support gem.");
    }
}
