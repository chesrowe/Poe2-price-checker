//! What the price panel shows, drawn with egui. Buttons don't act here: they
//! return what was asked for, and the app does it.

use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, RichText, Ui};
use pricer_core::ParsedItem;
use pricer_core::item::Rarity;
use pricer_core::price::{Money, age_text, amount_text};
use pricer_core::query::QueryPlan;
use pricer_net::pricer::{NinjaQuote, TradeQuote};

use super::textures::Icons;

pub const WIDTH: f32 = 460.0;
const MUTED: Color32 = Color32::from_gray(140);
const PRICE: Color32 = Color32::from_rgb(232, 196, 104);
const BAD: Color32 = Color32::from_rgb(230, 110, 100);

pub enum Content {
    Pricing,
    Ninja(Box<NinjaQuote>),
    /// A trade search, with the plan as the user is editing it.
    Trade {
        quote: Box<TradeQuote>,
        plan: QueryPlan,
        searching: bool,
    },
    Error {
        message: String,
        retry_at: Option<Instant>,
    },
}

/// What a click on the panel asks for.
pub enum Action {
    Search(QueryPlan),
    SearchExact,
    Open(String),
    Close,
}

pub fn draw(
    ui: &mut Ui,
    item: Option<&ParsedItem>,
    content: &mut Content,
    icons: &mut Icons,
) -> Option<Action> {
    let mut action = None;
    ui.horizontal(|ui| {
        let title = item.map_or_else(|| "poe2-pricer".to_owned(), title);
        ui.label(RichText::new(title).strong().size(15.0));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.small_button("x").on_hover_text("Close (Esc)").clicked() {
                action = Some(Action::Close);
            }
        });
    });
    ui.separator();
    let inner = match content {
        Content::Pricing => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Pricing...");
            });
            None
        }
        Content::Error { message, retry_at } => {
            let text = match retry_at {
                Some(at) => {
                    let left = at.saturating_duration_since(Instant::now()).as_secs();
                    if left > 0 {
                        format!("Rate limited, try again in {left}s")
                    } else {
                        "You can try again now.".to_owned()
                    }
                }
                None => message.clone(),
            };
            ui.label(RichText::new(text).color(BAD));
            None
        }
        Content::Ninja(quote) => ninja(ui, quote, item, icons),
        Content::Trade {
            quote,
            plan,
            searching,
        } => trade(ui, quote, plan, *searching, icons),
    };
    action.or(inner)
}

fn title(item: &ParsedItem) -> String {
    match (&item.rarity, &item.base_type) {
        (Rarity::Rare | Rarity::Unique, Some(base)) if *base != item.name => {
            format!("{}, {base}", item.name)
        }
        _ => item.name.clone(),
    }
}

/// The size headline prices are drawn at.
const BIG: f32 = 16.0;

/// An amount followed by its currency's icon (from the game's files), or
/// the amount and the currency's short name when there is no icon.
fn money(ui: &mut Ui, icons: &mut Icons, m: &Money, color: Color32, size: Option<f32>) {
    let body = ui
        .style()
        .text_styles
        .get(&egui::TextStyle::Body)
        .map_or(14.0, |f| f.size);
    let size = size.unwrap_or(body);
    let text = |t: String| {
        let t = RichText::new(t).color(color).size(size);
        if size > body { t.strong() } else { t }
    };
    match icons.get(ui.ctx(), &m.currency) {
        Some(icon) => {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                ui.label(text(amount_text(m.amount)));
                ui.add(
                    egui::Image::new(&icon).fit_to_exact_size(egui::vec2(size * 1.35, size * 1.35)),
                )
                .on_hover_text(&m.currency);
            });
        }
        None => {
            ui.label(text(m.to_string()));
        }
    }
}

fn price(ui: &mut Ui, label: &str, m: &Money, icons: &mut Icons) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).color(MUTED));
        money(ui, icons, m, PRICE, Some(BIG));
    });
}

fn ninja(
    ui: &mut Ui,
    q: &NinjaQuote,
    item: Option<&ParsedItem>,
    icons: &mut Icons,
) -> Option<Action> {
    price(ui, "each ", &q.each, icons);
    if let Some(stack) = &q.stack {
        price(ui, &format!("x{}", q.stack_size), stack, icons);
    }
    let mut facts = Vec::new();
    if let Some(variant) = &q.price.variant {
        facts.push(format!("variant {variant}"));
    }
    if let Some(n) = q.price.listing_count {
        facts.push(format!("{n} listed"));
    }
    if let Some(v) = &q.volume {
        facts.push(format!("volume {v}"));
    }
    facts.push(format!("poe.ninja, {}, {}", q.league, age(q.age)));
    ui.label(RichText::new(facts.join(" · ")).color(MUTED).small());
    let unique = item.is_some_and(|i| i.rarity == Rarity::Unique);
    (unique
        && ui
            .button("Search exact rolls")
            .on_hover_text("A trade search with this item's rolls")
            .clicked())
    .then_some(Action::SearchExact)
}

fn age(age: Duration) -> String {
    match age_text(age).as_str() {
        "now" => "just fetched".to_owned(),
        a => format!("{a} old"),
    }
}

fn trade(
    ui: &mut Ui,
    quote: &TradeQuote,
    plan: &mut QueryPlan,
    searching: bool,
    icons: &mut Icons,
) -> Option<Action> {
    let mut action = None;
    let s = &quote.summary;
    ui.horizontal_wrapped(|ui| {
        match &s.lowest {
            Some(lowest) => {
                ui.label(RichText::new("lowest").color(MUTED));
                money(ui, icons, lowest, PRICE, Some(BIG));
            }
            None => {
                ui.label(RichText::new("no listings").color(BAD));
            }
        }
        if let Some(median) = &s.median_of_5 {
            ui.label(RichText::new("· median of 5:").color(MUTED));
            money(ui, icons, median, MUTED, None);
        }
        let total = if s.inexact {
            format!("{}+", s.total)
        } else {
            s.total.to_string()
        };
        ui.label(RichText::new(format!("· {total} matching")).color(MUTED));
    });
    if let Some(note) = &quote.note {
        ui.label(RichText::new(note).color(MUTED).small());
    }
    if quote.widened {
        ui.label(
            RichText::new("Few instant-buyout listings; searched instant buyout and in person")
                .small()
                .color(MUTED),
        );
    }
    if !quote.dropped.is_empty() {
        ui.label(
            RichText::new(format!(
                "Nothing matched every stat; searched without: {}",
                quote.dropped.join(" / ")
            ))
            .small()
            .color(MUTED),
        );
    }

    ui.add_space(4.0);
    egui::ScrollArea::vertical()
        .id_salt("stats")
        .max_height(220.0)
        .show(ui, |ui| {
            stats(ui, plan);
        });
    ui.horizontal(|ui| {
        if ui
            .add_enabled(!searching, egui::Button::new("Search"))
            .on_hover_text("Search again with these filters")
            .clicked()
        {
            action = Some(Action::Search(plan.clone()));
        }
        if searching {
            ui.spinner();
        }
        if ui.button("Open on trade site").clicked() {
            action = Some(Action::Open(quote.url.clone()));
        }
    });

    ui.separator();
    if s.listings.is_empty() {
        ui.label(RichText::new("No priced listings.").color(MUTED));
    }
    egui::ScrollArea::vertical()
        .id_salt("listings")
        .max_height(240.0)
        .show(ui, |ui| {
            egui::Grid::new("listings")
                .num_columns(5)
                .spacing([12.0, 2.0])
                .striped(true)
                .show(ui, |ui| {
                    for l in &s.listings {
                        let shown = l.shown.as_ref().unwrap_or(&l.price);
                        money(ui, icons, shown, PRICE, None);
                        // The listed price only when it was in another currency.
                        match l.converted_from() {
                            Some(listed) => money(ui, icons, listed, MUTED, None),
                            None => {
                                ui.label("");
                            }
                        }
                        ui.label(l.age.map(age_text).unwrap_or_default());
                        ui.label(
                            l.item_level
                                .map(|i| format!("ilvl {i}"))
                                .unwrap_or_default(),
                        );
                        // The last column takes the width left, so the
                        // stripes span the panel.
                        ui.horizontal(|ui| {
                            ui.label(if l.corrupted {
                                RichText::new("corrupted").color(BAD)
                            } else {
                                RichText::new("")
                            });
                            ui.allocate_space(egui::vec2(ui.available_width(), 0.0));
                        });
                        ui.end_row();
                    }
                });
        });
    action
}

/// The filters, each with a checkbox and its bounds to edit.
fn stats(ui: &mut Ui, plan: &mut QueryPlan) {
    if let Some(dps) = &mut plan.dps {
        ui.horizontal(|ui| {
            let name = match dps.kind {
                pricer_core::query::DpsKind::Pdps => "Physical DPS",
                pricer_core::query::DpsKind::Edps => "Elemental DPS",
            };
            ui.checkbox(
                &mut dps.enabled,
                format!("{name} ({})", amount_text(dps.value)),
            );
            ui.label("min");
            ui.add(egui::DragValue::new(&mut dps.min).speed(1.0));
        });
    }
    for stat in &mut plan.stats {
        ui.horizontal(|ui| {
            let text = stat.text.replace('\n', " / ");
            if stat.searchable() {
                ui.checkbox(&mut stat.enabled, text);
                if stat.option.is_none() {
                    bound(ui, "min", &mut stat.min, stat.value);
                    bound(ui, "max", &mut stat.max, stat.value);
                }
            } else {
                ui.label(RichText::new(text).color(MUTED))
                    .on_hover_text("The trade site has no filter for this line");
            }
        });
    }
    for line in &plan.unmatched {
        ui.label(RichText::new(line).color(MUTED))
            .on_hover_text("No trade stat matches this line");
    }
}

/// A bound: blank (off) or a number; a click on "min"/"max" turns it on at the item's value.
fn bound(ui: &mut Ui, label: &str, bound: &mut Option<f64>, value: Option<f64>) {
    match bound {
        Some(v) => {
            if ui
                .small_button(label)
                .on_hover_text("Click to remove this bound")
                .clicked()
            {
                *bound = None;
            } else {
                ui.add(egui::DragValue::new(v).speed(0.5));
            }
        }
        None => {
            if ui
                .small_button(RichText::new(label).color(MUTED))
                .on_hover_text("Click to add this bound")
                .clicked()
            {
                *bound = Some(value.unwrap_or(0.0));
            }
        }
    }
}
