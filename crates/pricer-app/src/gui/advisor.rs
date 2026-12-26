//! "What should I do?": the crafting advisor's tab of the Crafting window,
//! as in the picture Ches approved (2026-12-26). The item on the left, with
//! what it sells for and the most to spend; on the right the best craft as
//! numbered steps, what it might give, and the other ways.
//!
//! What it shows is worked out in `craft_advisor.rs`; here it is only drawn,
//! and what is pressed is handed back ([`Press`]).

use eframe::egui::{self, Color32, RichText, Ui, vec2};
use pricer_core::craft::Affix;
use pricer_core::craft::advisor_words::{self as words, Outcome, Picture, Step};
use pricer_core::craft::kit::Kit;
use pricer_core::craft::orbs::{self, CraftItem};
use pricer_core::item::Rarity;
use pricer_core::shop::Worth;
use pricer_net::NetError;

use super::craft::{self, Craft, item_art};
use super::look;
use super::panel::{BAD, MUTED, PRICE, money};
use super::textures::Icons;
use crate::craft_advisor::{Advisor, Answer, Refused};

/// What was pressed, for the app to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Press {
    /// The most to spend, as the config writes it.
    Budget(String),
    /// Open the item in the simulator.
    Simulate,
}

const GOOD: Color32 = Color32::from_rgb(128, 208, 96);
const HEADING: Color32 = Color32::from_rgb(231, 180, 120);
const WHITE: Color32 = Color32::from_rgb(226, 220, 206);
/// The item's column, and the least width that leaves the steps room beside
/// it; narrower, they go under it.
const LEFT: f32 = 300.0;
const SIDE_BY_SIDE: f32 = 740.0;
/// How many other ways are listed.
const OTHERS: usize = 5;

/// Why the network didn't answer, as the advisor waits it out.
pub fn refused(e: &NetError) -> Refused {
    Refused {
        why: e.to_string(),
        wait: match e {
            NetError::RateLimited { retry_in }
            | NetError::Penalized { retry_in, .. }
            | NetError::FailedRecently { retry_in, .. } => Some(*retry_in),
            _ => None,
        },
        this_item: crate::shop::about_the_item(e),
    }
}

/// What an item sells for, in one number.
pub fn worth(w: &Worth) -> f64 {
    if w.worthless { 0.0 } else { w.fair }
}

/// Small capitals, as the game writes titles; plain without its fonts.
fn caps(ui: &Ui, text: &str, size: f32) -> RichText {
    let text = RichText::new(text).size(size);
    if look::current(ui.ctx()).is_some() {
        text.family(look::small_caps())
    } else {
        text
    }
}

pub fn contents(
    ui: &mut Ui,
    a: &mut Advisor,
    c: &mut Craft,
    icons: &mut Icons,
    height: f32,
) -> Option<Press> {
    if !craft::loaded_or_says(ui, c) {
        return None;
    }
    let kit = c.kit()?;
    let mut press = None;
    egui::ScrollArea::vertical()
        .id_salt("advisor")
        .max_height(height)
        .auto_shrink([false, height.is_finite()])
        .show(ui, |ui| {
            if a.session().is_none() {
                no_item(ui, a);
                return;
            }
            // Taken out while it is drawn: what is pressed changes `a`.
            let pricing = a.pricing();
            let answer = a.answer.take();
            let mut act = Act::default();
            if ui.available_width() >= SIDE_BY_SIDE {
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(LEFT);
                        left(ui, a, &kit, answer.as_ref(), pricing, icons, &mut act);
                    });
                    ui.add_space(12.0);
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width());
                        right(ui, a, answer.as_ref(), icons, &mut act);
                    });
                });
            } else {
                left(ui, a, &kit, answer.as_ref(), pricing, icons, &mut act);
                ui.add_space(10.0);
                right(ui, a, answer.as_ref(), icons, &mut act);
            }
            a.answer = answer;
            if let Some(i) = act.show {
                a.shown = i;
                a.picking = None;
            }
            if let Some(i) = act.pick {
                a.picking = i;
            }
            if let Some(item) = act.got {
                a.got(item);
            }
            if act.another {
                a.put_away();
            }
            press = act.press;
        });
    press
}

/// What was clicked in one frame.
#[derive(Default)]
struct Act {
    press: Option<Press>,
    another: bool,
    /// Another craft's steps.
    show: Option<usize>,
    /// A result's list opened (or shut).
    pick: Option<Option<usize>>,
    /// What the player got.
    got: Option<CraftItem>,
}

fn no_item(ui: &mut Ui, a: &Advisor) {
    if let Some(why) = &a.problem {
        ui.colored_label(BAD, why);
        ui.add_space(6.0);
    }
    ui.add_space(24.0);
    ui.vertical_centered(|ui| {
        look::art_icon(ui, "icon-search", 48.0);
        ui.add_space(8.0);
        ui.label(caps(ui, "Bring an item", 22.0).color(HEADING));
        ui.label(
            RichText::new("Hover a piece of gear in the game and press your price check key.")
                .size(15.0)
                .color(WHITE),
        );
        ui.label(
            RichText::new(
                "The app then tells you, one step at a time, what to use on it to make the most money.",
            )
            .color(MUTED),
        );
    });
    ui.add_space(24.0);
}

/// The item, what it sells for, and the most to spend.
fn left(
    ui: &mut Ui,
    a: &Advisor,
    kit: &Kit,
    answer: Option<&Answer>,
    pricing: bool,
    icons: &mut Icons,
    act: &mut Act,
) {
    card(ui, a, kit);
    ui.add_space(8.0);
    row(ui, |ui| {
        ui.label(caps(ui, "Sells now for about", 15.0).color(PRICE));
        ui.with_layout(right_side(), |ui| match answer {
            Some(answer) if answer.now > 0.0 => {
                money(ui, icons, &a.money(answer.now), WHITE, Some(17.0));
            }
            Some(_) => {
                ui.label(RichText::new("next to nothing").color(MUTED));
            }
            None => {
                ui.spinner();
            }
        });
    });
    row(ui, |ui| {
        ui.label(caps(ui, "Spend at most", 15.0).color(PRICE));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // Left to right inside, so the amount comes before its currency.
            ui.horizontal(|ui| {
                let mut text = a.budget.clone();
                super::upgrade_watch::amount(
                    ui,
                    "craft-budget",
                    &mut text,
                    "The most one item's crafting may cost you, altogether",
                );
                if text != a.budget {
                    act.press = Some(Press::Budget(text));
                }
            });
        });
    });
    ui.label(
        RichText::new("Nothing suggested ever costs more than this.")
            .small()
            .color(MUTED),
    );
    ui.add_space(10.0);
    let wide = vec2(ui.available_width().min(360.0), 34.0);
    if button(ui, "button-green", wide, "Try it in the simulator")
        .on_hover_text("Opens the item in the next tab, where trying costs nothing")
        .clicked()
    {
        act.press = Some(Press::Simulate);
    }
    if button(ui, "button", wide, "Bring another item")
        .on_hover_text(
            "Puts this one away: the next item you press your price check key on comes here",
        )
        .clicked()
    {
        act.another = true;
    }
    ui.add_space(8.0);
    let checks = match a.checks() {
        0 => "No real trade search yet: prices are typical ones.".to_owned(),
        1 => "Priced from 1 real trade search.".to_owned(),
        n => format!("Priced from {n} real trade searches."),
    };
    ui.label(RichText::new(checks).color(PRICE));
    if pricing {
        ui.horizontal_wrapped(|ui| {
            ui.spinner();
            ui.label(
                RichText::new("Looking up more, one each half minute. The steps may still change.")
                    .small()
                    .color(MUTED),
            );
        });
    } else if a.checks() > 0 {
        ui.label(
            RichText::new("Prices of other results are estimates between those.")
                .small()
                .color(MUTED),
        );
    }
    if let Some(note) = &a.note {
        ui.label(RichText::new(note).small().color(BAD));
    }
    if let Some(answer) = answer.filter(|a| !a.unpriced.is_empty()) {
        ui.label(
            RichText::new(format!(
                "{} currencies have no price on poe.ninja, so they aren't suggested.",
                answer.unpriced.len()
            ))
            .small()
            .color(MUTED),
        )
        .on_hover_text(answer.unpriced.join("\n"));
    }
}

/// The item as the game draws it, with its tiers and open slots.
fn card(ui: &mut Ui, a: &Advisor, kit: &Kit) {
    let (Some(s), Some(found)) = (a.session(), a.found()) else {
        return;
    };
    let entries = a.entries(kit);
    let rarity = match s.item.rarity {
        orbs::Rarity::Normal => Rarity::Normal,
        orbs::Rarity::Magic => Rarity::Magic,
        orbs::Rarity::Rare => Rarity::Rare,
        orbs::Rarity::Unique => Rarity::Unique,
    };
    egui::Frame::new()
        .fill(craft::TOOLTIP_GROUND)
        .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
        .inner_margin(8.0)
        .show(ui, |ui| {
            look::with_dress(ui, &rarity, |ui| {
                let width = ui.available_width();
                // A name made up for a rare is known only from the copy.
                let name = if found.rarity == rarity {
                    found.name.as_str()
                } else {
                    s.base.name.as_str()
                };
                if !look::title_bar(ui, &[name], width) {
                    ui.vertical_centered(|ui| ui.label(RichText::new(name).strong().size(17.0)));
                }
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(words::described(&s.item)).color(MUTED));
                    look::separator(ui);
                    mods(ui, &s.item, kit, &entries, craft::slots(s));
                });
            });
        });
}

fn mods(
    ui: &mut Ui,
    item: &CraftItem,
    kit: &Kit,
    entries: &[pricer_core::craft::pool::Entry],
    (_, _, room): (usize, usize, usize),
) {
    for side in [Affix::Prefix, Affix::Suffix] {
        let word = side.label();
        let here = item.mods.iter().filter(|m| m.affix == side);
        for m in here.clone() {
            let tier =
                m.id.as_deref()
                    .and_then(|id| kit.find(id))
                    .filter(|d| entries.iter().any(|e| e.m.id == d.id))
                    .map(|d| format!(", tier {}", orbs::tier(d, entries)))
                    .unwrap_or_default();
            ui.add_space(2.0);
            ui.label(RichText::new(format!("{word}{tier}")).small().color(MUTED));
            let (lines, colour) = match (m.veil.is_some(), m.forge) {
                (true, _) => (
                    vec!["Hidden until the Well of Souls".to_owned()],
                    craft::DESECRATED,
                ),
                (_, Some(mark)) if m.id.is_none() => {
                    (vec![mark.label().to_owned()], craft::FRACTURED)
                }
                _ if m.fractured => (m.lines.clone(), craft::FRACTURED),
                _ if m.crafted => (m.lines.clone(), craft::CRAFTED),
                _ => (m.lines.clone(), craft::MAGIC),
            };
            for line in lines {
                ui.label(RichText::new(line).color(colour));
            }
        }
        for _ in here.count()..room {
            ui.label(
                RichText::new(format!("Open {} slot", word.to_lowercase()))
                    .small()
                    .color(MUTED),
            );
        }
    }
}

/// The steps, what they might give, and the other ways.
fn right(ui: &mut Ui, a: &Advisor, answer: Option<&Answer>, icons: &mut Icons, act: &mut Act) {
    let Some(answer) = answer else {
        boxed(ui, |ui| {
            if !a.has_budget() {
                ui.label(caps(ui, "Set the most to spend first", 18.0).color(HEADING));
                return;
            }
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(if a.has_costs() {
                    "Trying every craft thousands of times..."
                } else {
                    "Reading what the currencies cost..."
                });
            });
        });
        return;
    };
    // The best craft loses money: that is said first, and the crafts are
    // still there to look at.
    let selling = answer.sell.as_ref().filter(|_| a.shown == 0);
    let craft = answer.crafts.get(a.shown);
    boxed(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(caps(ui, "Do this", 22.0).color(HEADING));
            ui.with_layout(right_side(), |ui| {
                let Some(c) = craft.filter(|_| selling.is_none()) else {
                    return;
                };
                ui.vertical(|ui| {
                    ui.with_layout(right_side(), |ui| {
                        ui.label(caps(ui, "on average", 14.0).color(MUTED));
                        signed(ui, icons, a, c.profit, 20.0);
                    });
                    ui.with_layout(right_side(), |ui| {
                        let colour = if c.losing < 0.5 { MUTED } else { BAD };
                        ui.label(caps(ui, &losing(c.losing), 13.0).color(colour))
                            .on_hover_text(
                                "How often you end up with less than by selling it as it is",
                            );
                    });
                });
            });
        });
        look::separator(ui);
        if let Some(sell) = selling {
            step(ui, 1, sell, a, icons);
            return;
        }
        let Some(c) = craft else {
            ui.label("Nothing can be used on this item within what you want to spend.");
            return;
        };
        for (i, s) in c.steps.iter().enumerate() {
            step(ui, i + 1, s, a, icons);
        }
        look::separator(ui);
        ui.horizontal(|ui| {
            ui.label(caps(ui, "What you might get", 15.0).color(MUTED));
            ui.with_layout(right_side(), |ui| {
                ui.label(RichText::new("or click what you got").color(MUTED));
            });
        });
        for (i, r) in c.results.iter().enumerate() {
            result(ui, i, r, a, icons, act);
        }
    });
    others(ui, a, answer, selling.is_some(), icons, act);
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        look::art_icon(ui, "info", 20.0);
        ui.label(
            RichText::new(
                "The chances are players' estimates (Craft of Exile): the game keeps the real ones secret.",
            )
            .small()
            .color(MUTED),
        );
    });
}

/// One numbered step: its number, its picture, what to do, what it costs.
fn step(ui: &mut Ui, n: usize, s: &Step, a: &Advisor, icons: &mut Icons) {
    const PICTURE: f32 = 44.0;
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(28.0, PICTURE), egui::Sense::hover());
        let ring = egui::Stroke::new(1.2, HEADING);
        ui.painter()
            .circle(rect.center(), 13.0, craft::TOOLTIP_GROUND, ring);
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            n,
            egui::FontId::proportional(15.0),
            HEADING,
        );
        let (rect, _) = ui.allocate_exact_size(vec2(PICTURE, PICTURE), egui::Sense::hover());
        look::paint_slot(ui, rect);
        picture(ui, &s.picture, rect.shrink(4.0), icons);
        ui.add_space(4.0);
        // The cost keeps its room however long the words are.
        let words = (ui.available_width() - 86.0).max(120.0);
        ui.vertical(|ui| {
            ui.set_width(words);
            ui.label(caps(ui, &s.title, 17.0).color(WHITE));
            ui.label(RichText::new(&s.note).color(PRICE));
        });
        if let Some(cost) = s.cost {
            ui.with_layout(right_side(), |ui| {
                money(ui, icons, &a.money(cost), WHITE, Some(15.0));
            });
        }
    });
    ui.add_space(4.0);
}

fn picture(ui: &mut Ui, of: &Picture, rect: egui::Rect, icons: &mut Icons) {
    let piece = match of {
        Picture::Item(name) => {
            if let Some(t) = item_art(name).and_then(|art| icons.item(ui.ctx(), &art)) {
                egui::Image::new(&t)
                    .maintain_aspect_ratio(true)
                    .paint_at(ui, rect);
            }
            return;
        }
        Picture::Look => "icon-search",
        Picture::Well => "icon-lore",
        Picture::Bench => "icon-settings",
        Picture::Sell => "gold",
    };
    look::paint_piece(ui, piece, "normal", rect.shrink(4.0), Color32::WHITE);
}

/// One line of "What you might get"; clicked, the list of what is in it.
fn result(ui: &mut Ui, i: usize, r: &Outcome, a: &Advisor, icons: &mut Icons, act: &mut Act) {
    let what = match (r.gain, r.kinds.is_empty()) {
        (true, true) => "Something worth more".to_owned(),
        (false, true) => "Nothing buyers want".to_owned(),
        (true, false) => r.kinds.join(", "),
        (false, false) => format!("Not worth enough: {}", r.kinds.join(", ")),
    };
    let open = a.picking == Some(i);
    ui.horizontal(|ui| {
        let sign = if r.gain { "tick" } else { "cross" };
        if look::art_icon(ui, sign, 18.0).is_none() {
            let (mark, colour) = if r.gain { ("+", GOOD) } else { ("-", BAD) };
            ui.colored_label(colour, mark);
        }
        ui.add_sized(
            vec2(62.0, 20.0),
            egui::Label::new(caps(ui, &words::in_ten(r.share), 14.0).color(WHITE)),
        );
        ui.with_layout(right_side(), |ui| {
            money(ui, icons, &a.money(r.worth), WHITE, Some(15.0));
            let then = if r.keep_going {
                "keep going: worth about"
            } else {
                "sell it for about"
            };
            ui.label(caps(ui, then, 13.0).color(MUTED));
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let words = egui::Button::selectable(open, RichText::new(&what).color(PRICE));
                if ui
                    .add(words.truncate())
                    .on_hover_text("Click if this is what you got, and pick it from the list")
                    .clicked()
                {
                    act.pick = Some((!open).then_some(i));
                }
            });
        });
    });
    if !open {
        return;
    }
    let list = egui::ScrollArea::vertical()
        .id_salt(("advisor got", i))
        .max_height(180.0);
    look::inner_scroll(ui, list, |ui| {
        ui.set_width(ui.available_width());
        for l in &r.landed {
            let text = egui::Button::selectable(false, RichText::new(&l.what).color(craft::MAGIC));
            if ui.add(text.wrap()).clicked() {
                act.got = Some(l.item.clone());
            }
        }
    });
}

/// The crafts not shown above, each a row that opens its steps.
fn others(
    ui: &mut Ui,
    a: &Advisor,
    answer: &Answer,
    selling: bool,
    icons: &mut Icons,
    act: &mut Act,
) {
    let rest: Vec<usize> = (0..answer.crafts.len())
        // While it says to sell, the best craft is only another way.
        .filter(|&i| selling || i != a.shown)
        .take(OTHERS)
        .collect();
    if rest.is_empty() {
        return;
    }
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(caps(ui, "Other ways", 17.0).color(HEADING));
        ui.with_layout(right_side(), |ui| {
            ui.label(RichText::new("click one to see its steps").color(MUTED));
        });
    });
    for i in rest {
        let c = &answer.crafts[i];
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 40.0), egui::Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &c.name));
        let v = ui.visuals();
        let fill = if response.hovered() {
            v.widgets.hovered.bg_fill
        } else {
            v.extreme_bg_color
        };
        ui.painter().rect(
            rect,
            2.0,
            fill,
            v.widgets.noninteractive.bg_stroke,
            egui::StrokeKind::Inside,
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(vec2(8.0, 4.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                for name in &c.uses {
                    let (at, _) = ui.allocate_exact_size(vec2(30.0, 30.0), egui::Sense::hover());
                    look::paint_slot(ui, at);
                    picture(ui, &Picture::Item(name.clone()), at.shrink(3.0), icons);
                }
                ui.with_layout(right_side(), |ui| {
                    ui.add_sized(
                        vec2(92.0, 20.0),
                        egui::Label::new(
                            caps(ui, &format!("loses {}", words::in_ten(c.losing)), 13.0)
                                .color(MUTED),
                        )
                        .selectable(false),
                    );
                    signed(ui, icons, a, c.profit, 15.0);
                    ui.add_space(10.0);
                    money(ui, icons, &a.money(c.cost), WHITE, Some(14.0));
                    ui.label(caps(ui, "costs", 13.0).color(MUTED));
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        let name = egui::Label::new(caps(ui, &c.name, 15.0).color(WHITE));
                        ui.add(name.truncate().selectable(false));
                    });
                });
            },
        );
        if response.on_hover_text(c.uses.join("\n")).clicked() {
            act.show = Some(i);
        }
    }
}

/// "loses money 4 times in 10".
fn losing(share: f64) -> String {
    match words::in_ten(share).as_str() {
        "never" => "never loses money".into(),
        "always" => "always loses money".into(),
        said => format!("loses money {}", said.replace(" in ", " times in ")),
    }
}

/// A profit or a loss, its sign and colour with it.
fn signed(ui: &mut Ui, icons: &mut Icons, a: &Advisor, exalted: f64, size: f32) {
    let m = a.money(exalted.abs());
    let (sign, colour) = if exalted < 0.0 {
        ("-", BAD)
    } else {
        ("+", GOOD)
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 1.0;
        ui.label(RichText::new(sign).color(colour).size(size).strong());
        money(ui, icons, &m, colour, Some(size));
    });
}

fn right_side() -> egui::Layout {
    egui::Layout::right_to_left(egui::Align::Center)
}

fn row(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(28.0);
        add(ui);
    });
}

fn boxed(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(ui.visuals().extreme_bg_color)
        .stroke(egui::Stroke::new(1.0, Color32::from_rgb(74, 60, 40)))
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
}

/// The game's button, or egui's without its art.
fn button(ui: &mut Ui, plate: &str, size: egui::Vec2, label: &str) -> egui::Response {
    look::art_button(ui, plate, None, size, label)
        .unwrap_or_else(|| ui.add_sized(size, egui::Button::new(label)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_often_it_loses_is_said_in_words() {
        assert_eq!(losing(0.0), "never loses money");
        assert_eq!(losing(0.42), "loses money 4 times in 10");
        assert_eq!(losing(1.0), "always loses money");
    }
}
