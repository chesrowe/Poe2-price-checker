//! The crafting simulator's window: a checked item, the orbs, and what
//! each could do to it. Opened from the panel's Craft button.
//!
//! Exact where the game's files say (tiers, ranges, levels, families, the
//! mods' text, the Greater and Perfect orbs' levels); where the game rolls,
//! the person picks the outcome, or rolls: an added mod by Craft of Exile's
//! community-estimated weights, a removed or fractured mod evenly.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use eframe::egui::{self, Color32, RichText, Ui};
use pricer_core::ParsedItem;
use pricer_core::craft::CurrencyDef;
use pricer_core::craft::abyss::Bone;
use pricer_core::craft::coe::CoeEssence;
use pricer_core::craft::forge::{ForgeSlot, Mark, Material};
use pricer_core::craft::kit::{Kit, Pool};
use pricer_core::craft::omens::{OmenKind, Target};
use pricer_core::craft::orbs::{self, Orb, OrbKind, Tier};
use pricer_core::craft::pool;
use pricer_core::craft::session::{self, Ask, Dice, Session};
use pricer_core::craft::vaal::{Corrupting, Outcome};
use pricer_core::craft::{Affix, ModDef};
use pricer_core::estimate::Confidence;
use pricer_core::item;
use pricer_core::price::Money;
use pricer_core::socketables;
use pricer_net::pricer::{Check, NinjaQuote, TradeQuote};

use super::look;
use super::panel::{BAD, MUTED, PRICE, PobCalc, SURE, money};
use super::textures::Icons;

pub const WINDOW_TITLE: &str = "Crafting simulator";

/// The game's colours for fractured and crafted mods' lines.
const FRACTURED: Color32 = Color32::from_rgb(163, 141, 109);
const CRAFTED: Color32 = Color32::from_rgb(184, 218, 242);
/// The ground of the game's item tooltips.
const TOOLTIP_GROUND: Color32 = Color32::from_rgb(10, 8, 7);
const MAGIC: Color32 = Color32::from_rgb(136, 136, 255);
const UNIQUE: Color32 = Color32::from_rgb(175, 96, 37);
/// The game's colour for enchantments and desecrated mods' marks.
const ENCHANTED: Color32 = Color32::from_rgb(184, 218, 242);
const DESECRATED: Color32 = Color32::from_rgb(170, 60, 60);

/// What was loaded for the simulator.
pub struct Loaded {
    pub kit: Kit,
    /// When Craft of Exile was last asked.
    pub checked: SystemTime,
    /// Craft of Exile couldn't be reached: this is the copy kept from before.
    pub stale: bool,
}

pub enum Load {
    NotAsked,
    Loading,
    Ready(Arc<Loaded>),
    Failed(String),
}

/// A mod the Add step offers, worked out once for each step.
struct Row {
    id: String,
    affix: Affix,
    title: String,
    lines: Vec<String>,
    chance: f64,
}

struct Opened {
    session: Session,
    pool: Pool,
    /// The checked item's copy, for the crafted item's ([`item_copy`]).
    copied: String,
    /// A slot of a Path of Building build can take the item.
    slotted: bool,
    /// The Add list for the step shown (cleared after every change).
    rows: Option<Vec<Row>>,
    /// The item as it was checked: what the crafted one is made from to
    /// be priced.
    found: ParsedItem,
}

/// The item priced after this long without a change: orbs used one after
/// another are priced once, when the clicking stops.
const PRICE_AFTER: Duration = Duration::from_millis(2500);

/// A price for the item, as the price check gives it.
#[derive(Debug, Clone)]
pub struct Price {
    /// What it would likely sell for (poe.ninja's price, for an item it
    /// prices).
    worth: Option<Money>,
    at_least: bool,
    confidence: Option<Confidence>,
    /// The cheapest listing, when there is no estimate.
    lowest: Option<Money>,
    /// How many listings the search matched.
    matching: Option<String>,
    /// The search on the trade site.
    url: Option<String>,
}

impl Price {
    pub fn of(check: &Check) -> Price {
        match check {
            Check::Ninja(q) => Price::ninja(q),
            Check::Trade(q) => Price::trade(q),
        }
    }

    pub fn ninja(q: &NinjaQuote) -> Price {
        Price {
            worth: Some(q.each.clone()),
            at_least: false,
            confidence: None,
            lowest: None,
            matching: None,
            url: None,
        }
    }

    pub fn trade(q: &TradeQuote) -> Price {
        let s = &q.summary;
        Price {
            worth: s.estimate.as_ref().map(|e| e.fair.clone()),
            at_least: s.estimate.as_ref().is_some_and(|e| e.at_least),
            confidence: s.estimate.as_ref().map(|e| e.confidence),
            lowest: s.lowest.clone(),
            matching: Some(if s.inexact {
                format!("{}+", s.total)
            } else {
                s.total.to_string()
            }),
            url: Some(q.url.clone()),
        }
    }

    fn json(&self) -> serde_json::Value {
        serde_json::json!({
            "worth": self.worth.as_ref().map(ToString::to_string),
            "at_least": self.at_least,
            "confidence": self.confidence.map(Confidence::text),
            "lowest": self.lowest.as_ref().map(ToString::to_string),
            "matching": self.matching,
        })
    }
}

/// Where the price of one state of the item is.
enum Priced {
    /// Asked for: the answer comes with this number.
    Asking(u64),
    Done(Result<Price, String>),
}

pub struct Craft {
    pub open: bool,
    pub load: Load,
    /// An item to open once the data is in.
    waiting: Option<ParsedItem>,
    opened: Option<Opened>,
    /// Why the item couldn't be opened, or the last orb was refused.
    problem: Option<String>,
    dice: Dice,
    /// Shows only the Add list's mods holding this.
    filter: String,
    /// The socket whose list of socketables is open.
    socket_picker: SocketPicker,
    /// The tier picked for each orb that has Greater and Perfect versions
    /// (Normal when not here): one button per orb uses the picked one.
    tiers: HashMap<OrbKind, Tier>,
    /// The orbs' pictures were asked for.
    art_asked: bool,
    /// The omens' pictures were (their names come with the data).
    omen_art_asked: bool,
    /// The base whose uniques' pictures were asked for (an Orb of Chance's
    /// list shows them).
    unique_art_base: Option<String>,
    /// Prices of the item as it has been, by the item (the checked item's
    /// JSON): going back to a state shows its price again, unasked.
    prices: HashMap<String, Priced>,
    /// The item last changed: it is priced once it rests.
    changed_at: Instant,
    next_price: u64,
    /// What Path of Building says the crafted item does to the build.
    pub pob: CraftPob,
    /// Starting from a base: the picker shown, its find box, the item
    /// level the new item gets.
    base_picker: bool,
    base_find: String,
    base_level: u32,
    /// "Put in build": the plan's changes for the app to send, how many
    /// are out, and PoB's last answer (the item worn, or why not).
    edits: Vec<crate::pob_calc::TraderAsk>,
    pub editing: usize,
    put: Option<Result<String, String>>,
}

/// The bit set in the id of the crafting window's plan changes (with
/// the app's plan bits), so their answers come back here.
pub const CRAFT_PLAN: u64 = 1 << 51;

/// Path of Building's answer for the item as crafted: asked again after
/// each orb (the newest only, when they come faster than PoB answers).
#[derive(Default)]
pub struct CraftPob {
    /// No build to ask about (none found, or none set in the Settings).
    pub no_build: bool,
    /// The item text last asked about, and its job's id.
    pub asked: Option<(u64, String)>,
    count: u64,
    pub answer: Option<PobCalc>,
    /// PoB's last answer (always `Got`), shown while it works out the next:
    /// the rows keep their place, so the orbs below don't jump up and back
    /// down with every click.
    before: Option<PobCalc>,
    /// A skill picked in the dropdown, for the app to keep (`pob_skill`).
    pub picked_skill: Option<String>,
}

impl CraftPob {
    /// What to draw: the answer, or while PoB works out a new one, the
    /// last it gave (`true`: out of date).
    fn shown(&self) -> Option<(&PobCalc, bool)> {
        match (&self.answer, &self.before) {
            (Some(PobCalc::Asking), Some(before)) => Some((before, true)),
            (answer, _) => answer.as_ref().map(|a| (a, false)),
        }
    }

    /// PoB asked about `text` as job `id`: its last answer stays shown
    /// until the new one comes.
    fn ask(&mut self, id: u64, text: String) {
        self.asked = Some((id, text));
        if let Some(got @ PobCalc::Got(_)) = self.answer.replace(PobCalc::Asking) {
            self.before = Some(got);
        }
    }

    /// The answer to job `id`, kept if it's the newest asked.
    fn answered(&mut self, id: u64, answer: PobCalc) {
        if self.asked.as_ref().is_some_and(|(asked, _)| *asked == id) {
            self.answer = Some(answer);
        }
    }

    /// Nothing to show (no build).
    pub fn forget_answer(&mut self) {
        self.answer = None;
        self.before = None;
    }

    /// Nothing asked or shown: a new item.
    fn clear(&mut self) {
        self.asked = None;
        self.forget_answer();
    }
}

impl Craft {
    pub fn new() -> Craft {
        let seed = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(1, |d| d.as_nanos() as u64);
        Craft {
            open: false,
            load: Load::NotAsked,
            waiting: None,
            opened: None,
            problem: None,
            dice: Dice::new(seed),
            filter: String::new(),
            socket_picker: SocketPicker::default(),
            tiers: HashMap::new(),
            art_asked: false,
            omen_art_asked: false,
            unique_art_base: None,
            prices: HashMap::new(),
            changed_at: Instant::now(),
            next_price: 1,
            pob: CraftPob::default(),
            base_picker: false,
            base_find: String::new(),
            base_level: 82,
            edits: Vec::new(),
            editing: 0,
            put: None,
        }
    }

    /// The plan's changes ("Put in build"), for the app to send.
    pub fn take_edits(&mut self) -> Vec<crate::pob_calc::TraderAsk> {
        std::mem::take(&mut self.edits)
    }

    /// PoB's answer to "Put in build".
    pub fn edit_answered(&mut self, answer: &Result<crate::pob_calc::TraderAnswer, String>) {
        self.editing = self.editing.saturating_sub(1);
        self.put = Some(match answer {
            Ok(_) => Ok(
                "Put in the build's plan: save or drop it in My character, on the Items tab"
                    .to_owned(),
            ),
            Err(e) => Err(e.clone()),
        });
    }

    /// No build to put an item in.
    pub fn put_refused(&mut self, why: &str) {
        self.put = Some(Err(why.to_owned()));
    }

    /// Opens a Normal item of `base` (by name), of item level `level`,
    /// as a price check of one would.
    fn open_base(&mut self, base: &pricer_core::craft::BaseDef, level: u32) {
        let text = format!(
            "Item Class: {}\nRarity: Normal\n{}\n--------\nItem Level: {level}\n",
            base.class, base.name
        );
        match pricer_core::parse::parse(&text) {
            Ok(mut item) => {
                item.copied = text;
                self.base_picker = false;
                self.open_item(item, None);
            }
            Err(e) => self.problem = Some(format!("{} couldn't be made: {e}", base.name)),
        }
    }

    /// The crafted item's copy text to ask Path of Building about, when it
    /// changed since last asked (and no orb is part way through); `None`
    /// otherwise. The id to ask with comes with it.
    pub fn wants_pob(&mut self) -> Option<(u64, String)> {
        let text = self.pob_due()?;
        self.pob.count += 1;
        let id = crate::pob_calc::CRAFT | self.pob.count;
        self.pob.ask(id, text.clone());
        Some((id, text))
    }

    /// The crafted item's copy text, when PoB hasn't been asked about it.
    fn pob_due(&self) -> Option<String> {
        let o = self.opened.as_ref().filter(|o| o.slotted)?;
        if !self.open || o.session.ask() != Ask::Orb {
            return None;
        }
        // A unique's mods are known only from PoB's list: without them PoB
        // would see none.
        if o.session.item.destroyed || unknown_unique(&o.session) {
            return None;
        }
        let text = item_copy(o);
        let asked = self.pob.asked.as_ref().is_some_and(|(_, t)| *t == text);
        (!asked).then_some(text)
    }

    /// Path of Building's answer for the job `id`, kept if it's the newest.
    pub fn pob_answered(&mut self, id: u64, answer: PobCalc) {
        self.pob.answered(id, answer);
    }

    /// Opens the window on `item` (once the data is in), with the price
    /// the panel found for it, if any.
    pub fn open_item(&mut self, item: ParsedItem, price: Option<Price>) {
        self.open = true;
        self.problem = None;
        self.prices.clear();
        if let Some(p) = price {
            self.prices
                .insert(price_key(&checked_copy(&item)), Priced::Done(Ok(p)));
        }
        self.changed_at = Instant::now();
        self.waiting = Some(item);
        self.take_waiting();
    }

    /// The item to price now, and the number its answer comes with: once
    /// it has rested after a change, between orbs (not halfway through
    /// one), and when this state of it hasn't been priced.
    pub fn wants_price(&mut self) -> Option<(u64, ParsedItem)> {
        if !self.open || self.changed_at.elapsed() < PRICE_AFTER {
            return None;
        }
        let item = self.checked()?;
        let key = price_key(&item);
        if self.prices.contains_key(&key) {
            return None;
        }
        let n = self.next_price;
        self.next_price += 1;
        self.prices.insert(key, Priced::Asking(n));
        Some((n, item))
    }

    /// The price check's answer for the item asked about as `n`.
    pub fn priced(&mut self, n: u64, result: Result<Price, String>) {
        if let Some(p) = self
            .prices
            .values_mut()
            .find(|p| matches!(p, Priced::Asking(a) if *a == n))
        {
            *p = Priced::Done(result);
        }
    }

    /// The item in the simulator as the price check sees it (between orbs).
    fn checked(&self) -> Option<ParsedItem> {
        let Load::Ready(l) = &self.load else {
            return None;
        };
        let o = self.opened.as_ref()?;
        if o.session.ask() != Ask::Orb || o.session.item.destroyed {
            return None;
        }
        let entries = l.kit.entries(&o.pool);
        let tier = |id: &str| {
            let m = l.kit.find(id)?;
            Some(orbs::tier(m, &entries) as u32)
        };
        Some(pricer_core::craft::priced::as_checked(
            &o.found,
            &o.session.item,
            tier,
        ))
    }

    /// The item as it is now hasn't been priced: it will be once it rests.
    fn price_coming(&self) -> bool {
        self.checked()
            .is_some_and(|item| !self.prices.contains_key(&price_key(&item)))
    }

    /// Whether the data should be asked for now (it is noted as asked).
    pub fn wants_data(&mut self) -> bool {
        if self.open && matches!(self.load, Load::NotAsked) {
            self.load = Load::Loading;
            return true;
        }
        false
    }

    /// The orbs' pictures to extract from the game's files, once, when the
    /// window first opens; the omens' once the data names them.
    pub fn wants_art(&mut self) -> Option<Vec<String>> {
        if !self.open {
            return None;
        }
        let mut arts = Vec::new();
        if !self.art_asked {
            self.art_asked = true;
            arts.extend(
                session::orbs()
                    .into_iter()
                    .filter_map(|o| orb_art(o).map(str::to_owned)),
            );
        }
        if !self.omen_art_asked
            && let Load::Ready(l) = &self.load
        {
            self.omen_art_asked = true;
            arts.extend(
                l.kit
                    .data
                    .omens
                    .iter()
                    .chain(&l.kit.data.essences)
                    // The bones, the Orbs of Sacrifice and the reforging
                    // materials are drawn as currency too.
                    .chain(&l.kit.data.currencies)
                    .filter_map(|o| item_art(&o.name).map(str::to_owned)),
            );
        }
        if let Some(o) = &self.opened
            && self.unique_art_base.as_deref() != Some(o.session.base.name.as_str())
        {
            self.unique_art_base = Some(o.session.base.name.clone());
            arts.extend(
                o.session
                    .chance_uniques()
                    .into_iter()
                    .filter_map(|n| item_art(n).map(str::to_owned)),
            );
        }
        (!arts.is_empty()).then_some(arts)
    }

    pub fn loaded(&mut self, result: Result<Arc<Loaded>, String>) {
        self.load = match result {
            Ok(l) => Load::Ready(l),
            Err(e) => Load::Failed(e),
        };
        self.take_waiting();
    }

    /// Settings were saved (a contact email, a game folder): ask again
    /// next time, unless the data is in.
    pub fn settings_changed(&mut self) {
        if matches!(self.load, Load::Failed(_)) {
            self.load = Load::NotAsked;
        }
    }

    /// The data isn't being loaded, nor a price or Path of Building asked.
    pub fn settled(&self) -> bool {
        let asking = self.prices.values().any(|p| matches!(p, Priced::Asking(_)));
        (!matches!(self.load, Load::Loading | Load::NotAsked)
            && !asking
            && !matches!(self.pob.answer, Some(PobCalc::Asking))
            && self.pob_due().is_none()
            && self.edits.is_empty()
            && self.editing == 0)
            || !self.open
    }

    fn take_waiting(&mut self) {
        let Load::Ready(l) = &self.load else { return };
        let Some(item) = self.waiting.take() else {
            return;
        };
        match l.kit.open(&item) {
            Ok((session, pool)) => {
                let slotted = pricer_core::category::trade_category(&item)
                    .is_some_and(|c| !pricer_core::pob::slots_for(c).is_empty());
                self.opened = Some(Opened {
                    session,
                    pool,
                    copied: item.copied.clone(),
                    slotted,
                    rows: None,
                    found: item,
                });
                self.pob.clear();
                self.filter.clear();
            }
            Err(e) => {
                self.opened = None;
                self.problem = Some(e);
            }
        }
    }

    /// The simulator's state for the harness.
    pub fn state(&self) -> serde_json::Value {
        let load = match &self.load {
            Load::NotAsked => "not asked".to_owned(),
            Load::Loading => "loading".to_owned(),
            Load::Ready(_) => "ready".to_owned(),
            Load::Failed(e) => format!("failed: {e}"),
        };
        let session = self.opened.as_ref().map(|o| {
            let s = &o.session;
            // The base's essences, each with why the item refuses it (null:
            // it can be used now).
            let essences: serde_json::Map<String, serde_json::Value> = match &self.load {
                Load::Ready(l) => l
                    .kit
                    .data
                    .essences
                    .iter()
                    .filter_map(|d| Some((d, l.kit.coe.essence(&d.id)?)))
                    .filter(|(_, e)| !l.kit.coe.essence_mods(e, &s.base.id).is_empty())
                    .map(|(d, e)| {
                        let why = s.essence_mods(e, &l.kit.coe, &l.kit.data).err();
                        (d.name.clone(), serde_json::json!(why))
                    })
                    .collect(),
                _ => serde_json::Map::new(),
            };
            // The bones and Orbs of Sacrifice for the base, each with why the
            // item refuses it (null: it can be used now).
            let corrupting: serde_json::Map<String, serde_json::Value> = match &self.load {
                Load::Ready(l) => l
                    .kit
                    .data
                    .currencies
                    .iter()
                    .filter_map(|d| {
                        let why = if let Some(bone) = Bone::from_id(&d.id) {
                            (l.kit.coe.bone_slot(&s.base.id) == Some(bone.slot))
                                .then(|| s.bone_refuses(bone, &l.kit.coe))?
                        } else if let Some(Corrupting::Sacrifice(slot)) = Corrupting::from_id(&d.id)
                        {
                            (l.kit.coe.bone_slot(&s.base.id) == Some(slot))
                                .then(|| s.sacrifice_refuses(slot, &l.kit.coe))?
                        } else {
                            return None;
                        };
                        Some((d.name.clone(), serde_json::json!(why)))
                    })
                    .collect(),
                _ => serde_json::Map::new(),
            };
            // The reforging materials for the base, the same way.
            let (materials, forge_offers) = match &self.load {
                Load::Ready(l) => {
                    let entries = l.kit.entries(&o.pool);
                    (
                        materials(&l.kit, s)
                            .into_iter()
                            .map(|(d, m)| {
                                let why = s.material_refuses(m, &l.kit.data, &l.kit.coe, &entries);
                                (d.name.clone(), serde_json::json!(why))
                            })
                            .collect(),
                        if s.ask() == Ask::Forge {
                            s.forge_offers(&l.kit.data, &entries)
                                .iter()
                                .map(|e| e.m.id.clone())
                                .collect::<Vec<_>>()
                        } else {
                            Vec::new()
                        },
                    )
                }
                _ => (serde_json::Map::new(), Vec::new()),
            };
            let (outcomes, offers) = match &self.load {
                Load::Ready(l) => (
                    s.outcomes()
                        .iter()
                        .map(|(o, c)| serde_json::json!({ "outcome": o.label(), "chance": c }))
                        .collect::<Vec<_>>(),
                    s.reveal_offers(&l.kit.data)
                        .iter()
                        .map(|o| o.m.id.clone())
                        .collect::<Vec<_>>(),
                ),
                _ => (Vec::new(), Vec::new()),
            };
            serde_json::json!({
                "essences": essences,
                "bones_and_sacrifices": corrupting,
                "materials": materials,
                "can_reforge": s.can_reforge(),
                "forge_offers": forge_offers,
                "outcomes": outcomes,
                "reveal_offers": offers,
                "reveal_rolled": s.reveal_rolled(),
                "can_reveal": s.can_reveal(),
                "corrupted": s.item.corrupted,
                "enchants": s.item.enchants.iter().map(|e| &e.lines).collect::<Vec<_>>(),
                "added_sockets": s.item.added_sockets,
                "sockets": {
                    "count": s.item.socket_count(),
                    "own": s.item.sockets.own,
                    "max": s.item.sockets.max,
                    "category": s.item.sockets.category,
                    "filled": (0..s.item.socket_count() as usize)
                        .map(|i| s.item.in_socket(i))
                        .collect::<Vec<_>>(),
                    "rune_lines": s.item.rune_lines(),
                },
                "unique_lines": s.item.unique_lines.iter().map(|l| l.text()).collect::<Vec<_>>(),
                "base": s.base.name,
                "item_level": s.item.item_level,
                "rarity": session::rarity_name(s.item.rarity),
                "unique": s.item.unique,
                "destroyed": s.item.destroyed,
                "chance_uniques": s.chance_uniques(),
                "ask": format!("{:?}", s.ask()),
                "orb": s.orb.map(Orb::name),
                "using": s.using(),
                "mods": s.item.mods.iter().map(|m| serde_json::json!({
                    "id": m.id,
                    "name": m.name,
                    "lines": m.lines,
                    "values": m.values,
                    "fractured": m.fractured,
                    "crafted": m.crafted,
                    "desecrated": m.desecrated,
                    "unrevealed": m.veil.is_some(),
                    "mark": m.forge.map(Mark::label),
                })).collect::<Vec<_>>(),
                "slots": slots_json(s),
                "log": s.log,
                "used": s.used,
                "omens": s.omens.iter().map(|o| format!("{o:?}")).collect::<Vec<_>>(),
                "pool": o.pool.len(),
            })
        });
        let now = match self.now() {
            Now::Untouched => serde_json::json!("untouched"),
            Now::Midway => serde_json::json!("midway"),
            Now::Waiting => serde_json::json!("waiting"),
            Now::Asking => serde_json::json!("asking"),
            Now::Done(p) => p.json(),
            Now::Failed(e) => serde_json::json!({ "failed": e }),
            Now::Destroyed => serde_json::json!("destroyed"),
        };
        serde_json::json!({
            "open": self.open,
            "load": load,
            "problem": self.problem,
            "orb_tiers": OrbKind::ALL
                .iter()
                .filter(|k| k.tiered())
                .map(|&k| (Orb::new(k, Tier::Normal).name(), serde_json::json!(picked(&self.tiers, k).name())))
                .collect::<serde_json::Map<_, _>>(),
            "session": session,
            "price": {
                "found": match self.found_now() {
                    None => serde_json::Value::Null,
                    Some(Ok(p)) => p.json(),
                    Some(Err(e)) => serde_json::json!({ "failed": e }),
                },
                "now": now,
                "asked": self.next_price - 1,
            },
            "pob": self.pob.answer.as_ref().map(PobCalc::json),
            // While PoB works out a new answer, its last one stays drawn.
            "pob_stale": self.pob.shown().is_some_and(|(_, stale)| stale),
            "pob_item": self.pob.asked.as_ref().map(|(_, text)| text),
            "pob_no_build": self.pob.no_build,
            "base_picker": self.base_picker,
            "put": match &self.put {
                None => serde_json::Value::Null,
                Some(Ok(_)) => serde_json::json!("done"),
                Some(Err(e)) => serde_json::json!({ "failed": e }),
            },
            "editing": self.editing,
        })
    }
}

/// The item as an untouched simulator would give it back for pricing.
fn checked_copy(item: &ParsedItem) -> ParsedItem {
    let mut c = item.clone();
    c.copied = String::new();
    c
}

/// A state of the item, to know it again.
fn price_key(item: &ParsedItem) -> String {
    serde_json::to_string(item).unwrap_or_default()
}

/// The crafted item's price, as shown.
enum Now {
    /// No orb has changed the item.
    Untouched,
    /// Halfway through an orb: priced once it is done.
    Midway,
    /// Priced once it rests.
    Waiting,
    Asking,
    Done(Price),
    Failed(String),
    /// An Orb of Chance destroyed it.
    Destroyed,
}

impl Craft {
    /// The price of the item as it came: the panel's, or the simulator's
    /// own when the panel had none.
    fn found_now(&self) -> Option<Result<Price, String>> {
        let o = self.opened.as_ref()?;
        match self.prices.get(&price_key(&checked_copy(&o.found)))? {
            Priced::Asking(_) => None,
            Priced::Done(r) => Some(r.clone()),
        }
    }

    fn now(&self) -> Now {
        let Some(o) = &self.opened else {
            return Now::Midway;
        };
        if o.session.item.destroyed {
            return Now::Destroyed;
        }
        let Some(item) = self.checked() else {
            return Now::Midway;
        };
        let key = price_key(&item);
        if key == price_key(&checked_copy(&o.found)) {
            return Now::Untouched;
        }
        match self.prices.get(&key) {
            None => Now::Waiting,
            Some(Priced::Asking(_)) => Now::Asking,
            Some(Priced::Done(Ok(p))) => Now::Done(p.clone()),
            Some(Priced::Done(Err(e))) => Now::Failed(e.clone()),
        }
    }
}

/// What the item was worth as it came, and is worth now: a trade search
/// for the crafted item, as a price check would make it.
fn price_box(ui: &mut Ui, icons: &mut Icons, found: Option<&Result<Price, String>>, now: &Now) {
    const ABOUT: &str = "The crafted item is priced the way a price check prices an item: a trade search for its modifiers. Its damage, attack speed and defences are worked out from the modifiers that change them. It is priced once you stop using orbs for a moment, and each state of the item only once.";
    let worth = |ui: &mut Ui, icons: &mut Icons, p: &Price| {
        match (&p.worth, &p.lowest) {
            (Some(w), _) => {
                if p.at_least {
                    ui.label(RichText::new("at least").color(MUTED));
                }
                money(ui, icons, w, PRICE, None);
                if let Some(c) = p.confidence {
                    ui.label(
                        RichText::new(format!("· {} confidence", c.text()))
                            .small()
                            .color(MUTED),
                    );
                }
            }
            (None, Some(l)) => {
                ui.label(RichText::new("lowest").color(MUTED));
                money(ui, icons, l, PRICE, None);
            }
            (None, None) => {
                ui.label(RichText::new("no listings").color(BAD));
            }
        }
        if let Some(m) = &p.matching {
            ui.label(
                RichText::new(format!("· {m} matching"))
                    .small()
                    .color(MUTED),
            );
        }
        if let Some(url) = &p.url {
            ui.hyperlink_to(RichText::new("trade").small(), url)
                .on_hover_text("Open the search on the trade site");
        }
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("As found").color(MUTED))
            .on_hover_text(ABOUT);
        match found {
            Some(Ok(p)) => worth(ui, icons, p),
            Some(Err(e)) => {
                ui.label(RichText::new(e).small().color(BAD));
            }
            None => {
                ui.spinner();
                ui.label(RichText::new("pricing...").small().color(MUTED));
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Crafted").color(MUTED))
            .on_hover_text(ABOUT);
        match now {
            Now::Untouched => {
                ui.label(
                    RichText::new("use an orb to see what it would be worth")
                        .small()
                        .color(MUTED),
                );
            }
            Now::Midway => {
                ui.label(
                    RichText::new("priced once the orb is done")
                        .small()
                        .color(MUTED),
                );
            }
            Now::Waiting | Now::Asking => {
                ui.spinner();
                ui.label(RichText::new("pricing...").small().color(MUTED));
            }
            Now::Done(p) => {
                worth(ui, icons, p);
                if let Some(d) = change(found.and_then(|f| f.as_ref().ok()), p) {
                    let color = if d.starts_with('+') { SURE } else { BAD };
                    ui.label(RichText::new(d).color(color));
                }
            }
            Now::Failed(e) => {
                ui.label(RichText::new(e).small().color(BAD));
            }
            Now::Destroyed => {
                ui.label(RichText::new("nothing: the item was destroyed").color(BAD));
            }
        }
    });
}

/// How much more (or less) the crafted item is worth, when both prices
/// are in one currency.
fn change(found: Option<&Price>, now: &Price) -> Option<String> {
    let a = found?.worth.as_ref()?;
    let b = now.worth.as_ref()?;
    if a.currency != b.currency || a.amount == b.amount {
        return None;
    }
    let d = Money {
        amount: (b.amount - a.amount).abs(),
        currency: a.currency.clone(),
    };
    Some(format!(
        "{}{d}",
        if b.amount > a.amount { "+" } else { "-" }
    ))
}

/// The window, while open.
pub fn window(
    ctx: &egui::Context,
    c: &mut Craft,
    icons: &mut Icons,
    fold: &mut super::title_bar::Fold,
) {
    let builder = super::title_bar::undecorated(egui::ViewportBuilder::default())
        .with_title(WINDOW_TITLE)
        .with_always_on_top()
        .with_inner_size([560.0, 760.0])
        .with_min_inner_size(fold.least([420.0, 360.0]));
    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("craft"),
        builder,
        |ui, _class| {
            let bar = super::title_bar::show(ui, WINDOW_TITLE, fold);
            if bar.closed {
                c.open = false;
                return;
            }
            if bar.folded {
                return;
            }
            egui::CentralPanel::default().show(ui, |ui| {
                // Both ways: at a high UI scale, rows can be wider than the window.
                egui::ScrollArea::both()
                    .auto_shrink([false, false])
                    .show(ui, |ui| contents(ui, c, icons, 420.0));
            });
            super::title_bar::resize_edges(ui);
        },
    );
}

/// The simulator: in its window, or in the panel for a harness run. The
/// Add list is at most `list_height` tall.
pub fn contents(ui: &mut Ui, c: &mut Craft, icons: &mut Icons, list_height: f32) {
    // No heading of its own: the window's title bar (or, in the panel,
    // its drag title) already names it.
    let loaded = match &c.load {
        Load::NotAsked | Load::Loading => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Reading the game's mods and Craft of Exile's weights...");
            });
            return;
        }
        Load::Failed(e) => {
            ui.colored_label(BAD, e);
            if ui.button("Try again").clicked() {
                c.load = Load::NotAsked;
            }
            return;
        }
        Load::Ready(l) => Arc::clone(l),
    };
    if let Some(why) = &c.problem {
        ui.colored_label(BAD, why);
    }
    if c.opened.is_none() {
        ui.label(
            "Price check an item, then press Craft on its panel to bring it here, \
             or start from a base:",
        );
        c.base_picker = true;
        base_picker(ui, c, &loaded);
        credits(ui, &loaded, None);
        return;
    };
    ui.horizontal(|ui| {
        if ui
            .selectable_label(c.base_picker, "New from a base...")
            .on_hover_text("Start again on a Normal item of any base")
            .clicked()
        {
            c.base_picker = !c.base_picker;
        }
    });
    if c.base_picker {
        base_picker(ui, c, &loaded);
        ui.separator();
    }
    let now = c.now();
    // Not asked yet: it will be once the item rests.
    if c.price_coming() {
        let left = PRICE_AFTER.saturating_sub(c.changed_at.elapsed());
        ui.ctx()
            .request_repaint_after(left + Duration::from_millis(50));
    }
    let found_price = c.found_now();
    let Some(o) = c.opened.as_mut() else {
        return;
    };
    let kit = &loaded.kit;
    let entries = kit.entries(&o.pool);

    let mut changed = false;
    changed |= item_box(ui, o, kit, &entries);
    if let Some(skill) = pob_line(ui, o, &c.pob) {
        // Asked again, for that skill.
        c.pob.picked_skill = Some(skill);
        c.pob.asked = None;
    }
    if o.slotted && !o.session.item.destroyed && !unknown_unique(&o.session) {
        ui.horizontal_wrapped(|ui| {
            let ready = o.session.ask() == Ask::Orb && c.editing == 0;
            if stable(ui, "craft-put-in-build", |ui| {
                ui.add_enabled(ready, egui::Button::new("Put in build").small())
            })
            .on_hover_text(
                "Into your build, worn in its slot, as a plan \
                 (every number in the app shows it until you save or drop it)",
            )
            .clicked()
            {
                c.edits.push(crate::pob_calc::TraderAsk::Edit(
                    pricer_core::pob::Change::AddItem {
                        item: pricer_core::pob::NewItem::Text { item: item_copy(o) },
                        wear: true,
                        slot: None,
                        active: false,
                    },
                ));
                c.put = None;
            }
            if c.editing > 0 {
                ui.spinner();
            }
            match &c.put {
                Some(Ok(note)) => {
                    ui.label(RichText::new(note).small().color(MUTED));
                }
                Some(Err(e)) => {
                    ui.colored_label(BAD, format!("Not put in: {e}"));
                }
                None => {}
            }
        });
    }
    ui.add_space(4.0);
    price_box(ui, icons, found_price.as_ref(), &now);
    ui.add_space(6.0);
    ui.separator();
    match o.session.ask() {
        Ask::Orb if o.session.item.destroyed => {
            ui.label(
                RichText::new("The item is gone: Undo or Start over to craft again.").color(MUTED),
            );
        }
        Ask::Orb => {
            // Only an orb or essence used changes the item: a frame without
            // a click must not (the item is priced once it rests).
            match orb_buttons(
                ui,
                &mut o.session,
                &mut c.tiers,
                kit,
                &entries,
                icons,
                &mut c.dice,
            ) {
                Some(Ok(())) => changed = true,
                Some(Err(why)) => c.problem = Some(why),
                None => {}
            }
            match socket_pickers(ui, &mut o.session, kit, &mut c.socket_picker) {
                Some(Ok(())) => changed = true,
                Some(Err(why)) => c.problem = Some(why),
                None => {}
            }
        }
        Ask::Mark => {
            ui.label(format!(
                "{}: pick the modifier to mark above. The bench later puts a new one in its place.",
                o.session.using().unwrap_or_default()
            ));
        }
        Ask::Add | Ask::Choose | Ask::Forge => {
            changed |= add_list(
                ui,
                o,
                kit,
                &entries,
                &mut c.dice,
                &mut c.filter,
                list_height,
            );
        }
        Ask::Remove | Ask::Fracture => {
            let what = if o.session.ask() == Ask::Remove {
                "remove"
            } else {
                "fracture"
            };
            ui.label(format!(
                "{}: pick the modifier to {what} above, or roll for it.",
                o.session.using().unwrap_or_default()
            ));
            if ui
                .button("Roll")
                .on_hover_text("Each modifier that can be picked is taken as equally likely: the game says only \"a random modifier\"")
                .clicked()
            {
                o.session.roll_mod(&kit.data, &entries, &mut c.dice);
                changed = true;
            }
        }
        Ask::Chance => {
            changed |= chance_list(ui, o, kit, &entries, icons, &mut c.dice);
        }
        Ask::Outcome => {
            changed |= outcome_list(ui, o, kit, &entries, &mut c.dice);
        }
        Ask::Enchant => {
            changed |= enchant_list(ui, o, kit, &entries, &mut c.dice);
        }
        Ask::Side => {
            changed |= side_buttons(ui, o, kit, &entries, &mut c.dice);
        }
        Ask::Reveal => {
            changed |= reveal_list(ui, o, kit, &entries, &mut c.dice, list_height);
        }
        Ask::Reroll => {
            ui.label("Divine Orb: set each value above, or roll them all.");
            ui.horizontal(|ui| {
                if ui.button("Roll values").clicked() {
                    o.session
                        .roll_values(&kit.data, &kit.descriptions, &mut c.dice);
                    changed = true;
                }
                if ui.button("Done").clicked() {
                    o.session.done(&kit.data, &entries);
                    changed = true;
                }
            });
        }
    }
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        if stable(ui, "craft-undo", |ui| {
            ui.add_enabled(o.session.can_undo(), egui::Button::new("Undo"))
        })
        .on_hover_text("Takes back the last orb")
        .clicked()
        {
            o.session.undo();
            changed = true;
        }
        if ui
            .button("Start over")
            .on_hover_text("Back to the item as it was checked")
            .clicked()
        {
            o.session.reset();
            changed = true;
        }
    });
    log(ui, &o.session);
    credits(ui, &loaded, Some(o.pool.missing));
    if changed {
        o.rows = None;
        c.problem = None;
        c.changed_at = Instant::now();
    }
}

/// The item as the game draws it: its name in the rarity's header bar,
/// then (centred, on the tooltip's dark ground) its class and level, the
/// slots, and each mod with the advanced copy's line over it (`{ Prefix
/// Modifier "Glinting" (Tier: 9) }`), and the buttons the step in progress
/// needs (pick to remove or fracture; values for a Divine Orb).
fn item_box(ui: &mut Ui, o: &mut Opened, kit: &Kit, entries: &[pool::Entry]) -> bool {
    let rarity = match o.session.item.rarity {
        orbs::Rarity::Normal => item::Rarity::Normal,
        orbs::Rarity::Magic => item::Rarity::Magic,
        orbs::Rarity::Rare => item::Rarity::Rare,
        orbs::Rarity::Unique => item::Rarity::Unique,
    };
    look::with_dress(ui, &rarity, |ui| {
        egui::Frame::new()
            .fill(TOOLTIP_GROUND)
            .stroke(egui::Stroke::new(1.0, Color32::from_gray(45)))
            .inner_margin(egui::Margin::symmetric(6, 6))
            .show(ui, |ui| {
                look::heading(ui, &item_name(&o.session));
                ui.vertical_centered(|ui| {
                    let s = &o.session;
                    let mut facts = format!(
                        "{} {}, Item Level {}",
                        session::rarity_name(s.item.rarity),
                        s.base.class,
                        s.item.item_level
                    );
                    if s.item.corrupted {
                        facts.push_str(", Corrupted");
                    }
                    if s.item.added_sockets > 0 {
                        facts.push_str(&format!(
                            ", +{} socket past its limit",
                            s.item.added_sockets
                        ));
                    }
                    ui.label(RichText::new(facts).color(MUTED));
                    look::separator(ui);
                    let count = s.item.socket_count() as usize;
                    if count > 0 {
                        let filled = (0..count).filter(|&i| s.item.in_socket(i).is_some()).count();
                        let sockets = match count {
                            1 => "1 socket".to_owned(),
                            n => format!("{n} sockets"),
                        };
                        ui.label(
                            RichText::new(format!("{sockets}, {filled} filled"))
                                .small()
                                .color(MUTED),
                        )
                        .on_hover_text(
                            (0..count)
                                .map(|i| {
                                    format!("{}: {}", i + 1, s.item.in_socket(i).unwrap_or("empty"))
                                })
                                .collect::<Vec<_>>()
                                .join("\n"),
                        );
                        for line in s.item.rune_lines() {
                            ui.label(RichText::new(line).color(ENCHANTED))
                                .on_hover_text("From a socketed rune, soul core or idol");
                        }
                        look::separator(ui);
                    }
                    if !s.item.enchants.is_empty() {
                        for e in &s.item.enchants {
                            for line in &e.lines {
                                ui.label(RichText::new(line).color(ENCHANTED))
                                    .on_hover_text("A corruption enchantment");
                            }
                        }
                        look::separator(ui);
                    }
                    if s.item.destroyed {
                        ui.label(
                            RichText::new("Destroyed by the Orb of Chance (Undo takes it back)")
                                .color(BAD),
                        );
                        return false;
                    }
                    if s.item.unique.is_some() {
                        if s.item.unique_lines.is_empty() {
                            ui.label(
                                RichText::new(
                                    "Its modifiers aren't known (the app's list of uniques isn't in yet): it is priced by its name",
                                )
                                .small()
                                .color(MUTED),
                            );
                        } else {
                            for line in &s.item.unique_lines {
                                ui.label(RichText::new(line.text()).color(MAGIC))
                                    .on_hover_text(line.def.range_text());
                            }
                            ui.label(
                                RichText::new("Rolled from Path of Building's list; priced by its name")
                                    .small()
                                    .color(MUTED),
                            );
                        }
                        return false;
                    }
                    item_mods(ui, o, kit, entries)
                })
                .inner
            })
            .inner
    })
}

/// The base picker: the game's bases found by name (or class), and the
/// item level the new item gets; a click opens a Normal item of it.
fn base_picker(ui: &mut Ui, c: &mut Craft, loaded: &Loaded) {
    ui.horizontal_wrapped(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut c.base_find)
                .hint_text("Find a base: name or class")
                .desired_width(200.0),
        );
        ui.label("Item level");
        ui.add(egui::DragValue::new(&mut c.base_level).range(1..=100));
    });
    let find = c.base_find.trim().to_lowercase();
    if find.is_empty() {
        return;
    }
    let mut found: Vec<&pricer_core::craft::BaseDef> = loaded
        .kit
        .data
        .bases
        .iter()
        .filter(|b| b.name.to_lowercase().contains(&find) || b.class.to_lowercase().contains(&find))
        .collect();
    found.sort_by(|a, b| (a.drop_level, &a.name).cmp(&(b.drop_level, &b.name)));
    found.dedup_by(|a, b| a.name == b.name);
    let count = found.len();
    let mut picked = None;
    egui::ScrollArea::vertical()
        .id_salt("craft-base-list")
        .max_height(180.0)
        .show(ui, |ui| {
            for b in found.iter().take(60) {
                let r = stable(ui, ("craft-base", b.name.as_str()), |ui| {
                    ui.selectable_label(
                        false,
                        format!("{} ({}, level {})", b.name, b.class, b.drop_level),
                    )
                });
                if r.clicked() {
                    picked = Some((*b).clone());
                }
            }
        });
    if count > 60 {
        ui.label(
            RichText::new(format!("{count} found; the first 60 shown"))
                .small()
                .color(MUTED),
        );
    } else if count == 0 {
        ui.label(RichText::new("No base found").small().color(MUTED));
    }
    if let Some(base) = picked {
        let level = c.base_level;
        c.open_base(&base, level);
    }
}

/// The crafted item as the game would copy it.
fn item_copy(o: &Opened) -> String {
    pricer_core::craft::item::copy_text(&o.copied, &o.session.item)
}

/// What Path of Building says the item as crafted does to the build, in
/// each slot it could go in, against what's worn there.
fn pob_line(ui: &mut Ui, o: &Opened, pob: &CraftPob) -> Option<String> {
    // A unique whose mods aren't known, and a destroyed item: PoB isn't
    // asked about either.
    if !o.slotted || o.session.item.destroyed || unknown_unique(&o.session) {
        return None;
    }
    ui.add_space(4.0);
    if pob.no_build {
        ui.label(
            RichText::new("To see DPS changes, import your character (Settings, Character import)")
                .small()
                .color(MUTED),
        );
        return None;
    }
    let (answer, stale) = pob.shown()?;
    if !stale {
        return super::panel::pob_says(ui, answer);
    }
    // The last answer, greyed, with a spinner over its top right corner
    // (taking no room): the layout stays as it was.
    let shown = ui.add_enabled_ui(false, |ui| super::panel::pob_says(ui, answer));
    let rect = shown.response.rect;
    let side = 12.0;
    egui::Spinner::new().size(side).paint_at(
        ui,
        egui::Rect::from_min_size(
            egui::pos2(rect.right() - side, rect.top() + 2.0),
            egui::vec2(side, side),
        ),
    );
    None
}

/// The name the game gives the item: a magic one's mods' names around its
/// base ("Glinting Crone Knife of the Pupil"); a rare one's (made up in
/// game) isn't known, so its base.
fn item_name(s: &Session) -> String {
    if let Some(name) = &s.item.unique {
        return name.clone();
    }
    if s.item.rarity != orbs::Rarity::Magic {
        return s.base.name.clone();
    }
    let named = |a: Affix| {
        s.item
            .mods
            .iter()
            .find(|m| m.affix == a && !m.name.is_empty())
            .map(|m| m.name.as_str())
    };
    [
        named(Affix::Prefix),
        Some(s.base.name.as_str()),
        named(Affix::Suffix),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" ")
}

/// The item's mods, centred as in the game, with the buttons the step in
/// progress needs.
fn item_mods(ui: &mut Ui, o: &mut Opened, kit: &Kit, entries: &[pool::Entry]) -> bool {
    let mut changed = false;
    let ask = o.session.ask();
    let (prefixes, suffixes, room) = slots(&o.session);
    if room == 0 {
        ui.label(RichText::new("No modifiers (a Normal item)").color(MUTED));
    } else {
        ui.label(
            RichText::new(format!(
                "Prefixes {prefixes} of {room} · Suffixes {suffixes} of {room}"
            ))
            .small()
            .color(MUTED),
        );
    }
    // What a Remove step can take (as the omens in use allow).
    let removable = match (ask, o.session.material()) {
        (Ask::Mark, Some(material)) => o.session.markable(material, entries),
        _ => o.session.pick_candidates(&kit.data),
    };
    let mut picked = None;
    let mut set: Option<(usize, Vec<i64>)> = None;
    // The mods come prefixes first; each group is followed by its open slots.
    let mut open_prefixes_shown = false;
    let empty = |ui: &mut Ui, affix: &str, n: usize| {
        for _ in 0..n {
            ui.label(
                RichText::new(format!("Open {affix} slot"))
                    .small()
                    .italics()
                    .color(MUTED),
            );
        }
    };
    for (i, m) in o.session.item.mods.iter().enumerate() {
        if m.affix == Affix::Suffix && !open_prefixes_shown {
            empty(ui, "prefix", room.saturating_sub(prefixes));
            open_prefixes_shown = true;
        }
        ui.add_space(3.0);
        let def = m.id.as_deref().and_then(|id| kit.find(id));
        // The advanced copy's line: `{ Fractured Prefix Modifier "Glinting"
        // (Tier: 9) }`.
        let mut kind = String::new();
        if m.fractured {
            kind.push_str("Fractured ");
        }
        if m.desecrated {
            kind.push_str("Desecrated ");
        }
        if m.crafted {
            kind.push_str("Crafted ");
        }
        let tier = def.map(|d| {
            if entries.iter().any(|e| e.m.id == d.id) {
                format!(" (Tier: {})", orbs::tier(d, entries))
            } else if m.desecrated {
                " (desecration's own)".to_owned()
            } else if kit
                .data
                .blood
                .pool(&o.session.base.id, None)
                .contains(&d.id.as_str())
            {
                " (Bloodforged)".to_owned()
            } else {
                " (an essence's)".to_owned()
            }
        });
        let title = if m.veil.is_some() {
            format!("{{ Unrevealed Desecrated {} Modifier }}", m.affix.label())
        } else if m.forge.is_some() && def.is_none() {
            format!("{{ Marked {} Modifier }}", m.affix.label())
        } else {
            format!(
                "{{ {kind}{} Modifier \"{}\"{} }}",
                m.affix.label(),
                m.name,
                tier.unwrap_or_default()
            )
        };
        ui.label(
            RichText::new(title)
                .small()
                .color(if m.desecrated { DESECRATED } else { MUTED }),
        );
        if def.is_none() && m.veil.is_none() && m.forge.is_none() {
            ui.label(RichText::new("not in the base's pool").small().color(BAD))
                .on_hover_text("Not one of the base's prefixes or suffixes (an essence or desecrated modifier, or one from an older patch): it takes a slot and can be removed, but can't be rolled again");
        }
        let colour = if m.veil.is_some() {
            MUTED
        } else if m.fractured || (m.forge.is_some() && def.is_none()) {
            FRACTURED
        } else if m.crafted {
            CRAFTED
        } else {
            MAGIC
        };
        for line in &m.lines {
            ui.label(RichText::new(line).color(colour));
        }
        // An Upgrading Forgemark sits on the modifier it keeps.
        if let Some(mark) = m.forge.filter(|_| def.is_some()) {
            ui.label(RichText::new(mark.label()).small().color(FRACTURED));
        }
        if matches!(ask, Ask::Remove | Ask::Fracture | Ask::Mark) && removable.contains(&i) {
            let label = match ask {
                Ask::Remove => "Remove",
                Ask::Mark => "Mark",
                _ => "Fracture",
            };
            if ui.small_button(label).clicked() {
                picked = Some(i);
            }
        }
        if ask == Ask::Reroll
            && !m.fractured
            && let Some(def) = def
        {
            let mut values = m.values.clone();
            let mut moved = false;
            for (v, s) in values.iter_mut().zip(&def.stats) {
                if s.min == s.max {
                    continue;
                }
                moved |= ui
                    .add(egui::DragValue::new(v).range(s.min.min(s.max)..=s.min.max(s.max)))
                    .on_hover_text(format!("{} to {}", s.min, s.max))
                    .changed();
            }
            if moved {
                set = Some((i, values));
            }
        }
    }
    if !open_prefixes_shown {
        empty(ui, "prefix", room.saturating_sub(prefixes));
    }
    empty(ui, "suffix", room.saturating_sub(suffixes));
    if let Some(i) = picked {
        changed |= if ask == Ask::Mark {
            o.session.mark(i, &kit.data, entries).is_ok()
        } else {
            o.session.pick_mod(i, &kit.data, entries).is_ok()
        };
    }
    if let Some((i, values)) = set {
        o.session
            .set_values(i, &values, &kit.data, &kit.descriptions);
        changed = true;
    }
    changed
}

/// The item's prefixes and suffixes, and how many of each it can have.
fn slots(s: &Session) -> (usize, usize, usize) {
    let count = |a| s.item.mods.iter().filter(|m| m.affix == a).count();
    let room = match s.item.rarity {
        orbs::Rarity::Normal | orbs::Rarity::Unique => 0,
        r => pool::slots(r == orbs::Rarity::Rare),
    };
    (count(Affix::Prefix), count(Affix::Suffix), room)
}

fn slots_json(s: &Session) -> serde_json::Value {
    let (prefixes, suffixes, room) = slots(s);
    serde_json::json!({ "prefixes": prefixes, "suffixes": suffixes, "room": room })
}

/// What an orb does, for its button's hover.
fn orb_does(kind: OrbKind) -> &'static str {
    match kind {
        OrbKind::Transmutation => "Normal to Magic, with one modifier",
        OrbKind::Augmentation => "Adds a modifier to a Magic item",
        OrbKind::Regal => "Magic to Rare, adding a modifier",
        OrbKind::Alchemy => "Normal to Rare, with four modifiers",
        OrbKind::Exalted => "Adds a modifier to a Rare item",
        OrbKind::Chaos => "Removes a modifier from a Rare item and adds one",
        OrbKind::Annulment => "Removes a modifier",
        OrbKind::Divine => "Rolls the modifiers' values again",
        OrbKind::Fracturing => "Fractures a modifier of a Rare item with at least four",
        OrbKind::Chance => "Makes a Normal item one of the uniques of its base, or destroys it",
        OrbKind::Vaal => {
            "Corrupts the item: no change, modifiers replaced, a corruption enchantment, or past its limits (a quarter each)"
        }
        OrbKind::Architect => {
            "On a corrupted item: a second corruption enchantment, or destroyed (half each)"
        }
        OrbKind::Artificer => {
            "Adds a rune socket, up to two on two-handed weapons and body armour, one on other weapons and armour"
        }
    }
}

/// A button per socket ("Socket 1: Greater Iron Rune"); the one pressed
/// opens a list, with a Find box, of the runes, soul cores, idols and
/// abyssal eyes that do something in the item, each one's effect on hover.
/// The one picked goes into that socket, over what's there (the game
/// destroys it). `Some` when one was picked: done, or why it was refused.
fn socket_pickers(
    ui: &mut Ui,
    s: &mut Session,
    kit: &Kit,
    picker: &mut SocketPicker,
) -> Option<Result<(), String>> {
    let count = s.item.socket_count() as usize;
    let category = s.item.sockets.category.clone()?;
    if count == 0 || s.item.destroyed {
        return None;
    }
    if picker.open.is_some_and(|i| i >= count) {
        picker.open = None;
    }
    ui.add_space(4.0);
    ui.label(RichText::new("Socket a rune, soul core or idol").strong())
        .on_hover_text(
            "Over what's in the socket: the game destroys it. A corrupted item still takes them.",
        );
    ui.horizontal_wrapped(|ui| {
        for i in 0..count {
            let now = s.item.in_socket(i).unwrap_or("empty");
            let open = picker.open == Some(i);
            if ui
                .selectable_label(open, format!("Socket {}: {now}", i + 1))
                .clicked()
            {
                picker.open = if open { None } else { Some(i) };
                picker.find.clear();
                picker.focus = picker.open.is_some();
            }
        }
    });
    let i = picker.open?;
    let mut fits = socketables::for_category(&category);
    fits.sort_by_key(|f| (kind_order(f.kind), f.name.as_str()));
    let wanted = picker.find.to_lowercase();
    let mut picked = None;
    ui.horizontal(|ui| {
        ui.label("Find:");
        let find = ui.add(egui::TextEdit::singleline(&mut picker.find).desired_width(160.0));
        if std::mem::take(&mut picker.focus) {
            find.request_focus();
        }
    });
    super::look::inner_scroll(
        ui,
        egui::ScrollArea::vertical()
            .id_salt(("craft socket list", i))
            .max_height(220.0),
        |ui| {
            for f in fits
                .iter()
                .filter(|f| wanted.is_empty() || f.name.to_lowercase().contains(&wanted))
            {
                let effects: Vec<String> = f
                    .effects_in(&category)
                    .map(|e| {
                        if e.bonded {
                            format!("Bonded: {}", e.text())
                        } else {
                            e.text()
                        }
                    })
                    .collect();
                // A limited one already in another socket ("Limited to: 1",
                // per character) is shown greyed, its reason on hover,
                // rather than refused only once clicked.
                let refused = s.item.socket_refuses(i, &f.name);
                let mut hover = format!("{} ({})", effects.join("\n"), f.kind.label());
                if let Some(l) = socketables::limit(&f.name) {
                    hover.push_str(&format!("\n{}", l.text()));
                }
                if ui
                    .add_enabled(
                        refused.is_none(),
                        egui::Button::selectable(
                            s.item.in_socket(i) == Some(f.name.as_str()),
                            &f.name,
                        ),
                    )
                    .on_hover_text(hover)
                    .on_disabled_hover_text(refused.unwrap_or_default())
                    .clicked()
                {
                    picked = Some(f.name.clone());
                }
            }
        },
    );
    let name = picked?;
    picker.open = None;
    picker.find.clear();
    Some(s.socket(i, &name, &kit.data))
}

/// Which socket's list is open, and its Find box.
#[derive(Default)]
struct SocketPicker {
    open: Option<usize>,
    find: String,
    /// The Find box takes the keyboard on the next frame (just opened).
    focus: bool,
}

/// Runes first, then soul cores, idols and abyssal eyes.
fn kind_order(k: socketables::Kind) -> u8 {
    match k {
        socketables::Kind::Rune => 0,
        socketables::Kind::SoulCore => 1,
        socketables::Kind::Idol => 2,
        socketables::Kind::AbyssalEye => 3,
        socketables::Kind::Other => 4,
    }
}

/// An orb's picture in the game's files (`Art/2DItems/...`), from EE2's
/// item list.
fn orb_art(orb: Orb) -> Option<&'static str> {
    item_art(&orb.name())
}

/// An item's picture by its name, from EE2's item list.
fn item_art(name: &str) -> Option<&'static str> {
    pricer_core::items::index()
        .find(name)
        .find_map(|i| i.art.as_deref())
}

/// The essences and alloys the base can take, as their pictures in two
/// rows: those that make a Magic item Rare, and those that remove a
/// modifier from a Rare one first. Each is greyed out, with the reason,
/// when the item refuses it; its name, the game's text and what it adds
/// show on hover. The one clicked, if any.
fn essence_buttons<'k>(
    ui: &mut Ui,
    s: &Session,
    kit: &'k Kit,
    icons: &mut Icons,
) -> Option<&'k CurrencyDef> {
    let usable: Vec<(&CurrencyDef, &CoeEssence)> = kit
        .data
        .essences
        .iter()
        .filter_map(|d| Some((d, kit.coe.essence(&d.id)?)))
        .filter(|(_, e)| !kit.coe.essence_mods(e, &s.base.id).is_empty())
        .collect();
    if usable.is_empty() {
        return None;
    }
    let mut used = None;
    ui.add_space(4.0);
    for (removes, heading, about) in [
        (
            false,
            "Essences",
            "Make a Magic item Rare, adding the essence's modifier",
        ),
        (
            true,
            "Perfect and Corrupted essences, alloys",
            "Remove a modifier from a Rare item (of the added one's side when that side is full), then add theirs",
        ),
    ] {
        let row: Vec<_> = usable
            .iter()
            .filter(|(_, e)| e.removes == removes)
            .collect();
        if row.is_empty() {
            continue;
        }
        ui.label(RichText::new(heading).strong())
            .on_hover_text(about);
        ui.horizontal_wrapped(|ui| {
            for (def, e) in row {
                let refused = s.essence_mods(e, &kit.coe, &kit.data).err();
                let texture = item_art(&def.name).and_then(|art| icons.item(ui.ctx(), art));
                let enabled = refused.is_none();
                // A stable id (see `stable`).
                let response = stable(
                    ui,
                    ("craft-essence", def.name.as_str()),
                    |ui| match &texture {
                        Some(t) => look::slot_button(ui, t, OMEN_ICON, enabled, false),
                        None => {
                            ui.add_enabled(enabled, egui::Button::new(def.name.as_str()).small())
                        }
                    },
                );
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Button, enabled, &def.name)
                });
                let adds: Vec<String> = kit
                    .coe
                    .essence_mods(e, &s.base.id)
                    .iter()
                    .filter_map(|id| kit.find(id))
                    .map(|m| orbs::range_lines(m, &kit.descriptions).join(", "))
                    .collect();
                let tooltip = |ui: &mut Ui| {
                    ui.label(RichText::new(&def.name).strong());
                    ui.label(&def.text);
                    if !adds.is_empty() {
                        ui.label(RichText::new(format!("Adds {}", adds.join(" or "))).color(MAGIC));
                    }
                    if let Some(why) = &refused {
                        ui.colored_label(BAD, why);
                    }
                };
                let response = if enabled {
                    response.on_hover_ui(tooltip)
                } else {
                    response.on_disabled_hover_ui(tooltip)
                };
                if response.clicked() {
                    used = Some(*def);
                }
            }
        });
    }
    used
}

/// The side of an omen's button picture, in points.
const OMEN_ICON: f32 = 32.0;

/// The omens as their pictures: a click makes one active (highlighted) or
/// not; the active ones change the next orb of their kind. The name and
/// the game's text show on hover.
fn omen_buttons(ui: &mut Ui, s: &mut Session, kit: &Kit, icons: &mut Icons) {
    if kit.data.omens.is_empty() {
        return;
    }
    ui.add_space(4.0);
    ui.label(RichText::new("Omens").strong())
        .on_hover_text("An active omen changes the next orb of its kind, and is used up by it");
    let mut toggled = None;
    ui.horizontal_wrapped(|ui| {
        for kind in OmenKind::ALL {
            let Some(def) = kit.data.omens.iter().find(|o| o.id == kind.id()) else {
                continue;
            };
            let active = s.omens.contains(&kind);
            let texture = item_art(&def.name).and_then(|art| icons.item(ui.ctx(), art));
            // A stable id (see `stable`).
            let response = stable(ui, ("craft-omen", def.name.as_str()), |ui| match &texture {
                Some(t) => look::slot_button(ui, t, OMEN_ICON, true, active),
                None => ui.add(
                    egui::Button::new(def.name.trim_start_matches("Omen of "))
                        .small()
                        .selected(active),
                ),
            });
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::Button, true, active, &def.name)
            });
            let response = response.on_hover_ui(|ui| {
                ui.label(RichText::new(&def.name).strong());
                ui.label(&def.text);
                let rivals: Vec<&str> = s
                    .omens
                    .iter()
                    .filter(|o| o.rivals(kind))
                    .filter_map(|o| kit.data.omens.iter().find(|d| d.id == o.id()))
                    .map(|d| d.name.as_str())
                    .collect();
                if active {
                    ui.colored_label(PRICE, "Active: click to put it away");
                } else if !rivals.is_empty() {
                    ui.colored_label(MUTED, format!("Replaces {}", rivals.join(", ")));
                }
            });
            if response.clicked() {
                toggled = Some(kind);
            }
        }
    });
    if let Some(kind) = toggled {
        s.toggle_omen(kind, &kit.data);
    }
    let active: Vec<&str> = s
        .omens
        .iter()
        .filter_map(|o| kit.data.omens.iter().find(|d| d.id == o.id()))
        .map(|d| d.name.as_str())
        .collect();
    let text = if active.is_empty() {
        "No omen active".to_owned()
    } else {
        format!("Active: {}", active.join(", "))
    };
    ui.label(RichText::new(text).small().color(MUTED));
}

/// The side of an orb's button picture, in points.
const ORB_ICON: f32 = 40.0;

/// The orb of `kind` at the tier picked for it.
fn picked(tiers: &HashMap<OrbKind, Tier>, kind: OrbKind) -> Orb {
    Orb::new(kind, tiers.get(&kind).copied().unwrap_or(Tier::Normal))
}

/// The tier marks' row under each orb, in points.
const TIER_ROW: f32 = 12.0;

/// A tier's colour: white for the plain orb, blue for Greater, gold for
/// Perfect (the game's own magic and unique colours).
fn tier_colour(tier: Tier) -> Color32 {
    match tier {
        Tier::Normal => Color32::from_gray(200),
        Tier::Greater => Color32::from_rgb(120, 150, 255),
        Tier::Perfect => Color32::from_rgb(230, 190, 90),
    }
}

fn tier_word(tier: Tier) -> &'static str {
    match tier {
        Tier::Normal => "Normal",
        Tier::Greater => "Greater",
        Tier::Perfect => "Perfect",
    }
}

/// The orbs as their pictures (their names until the pictures are
/// extracted), one button per orb: an orb with Greater and Perfect
/// versions shows the picked one, with a mark per tier under it to pick
/// another (or the mouse wheel over the orb). A refused orb is greyed out
/// with the reason; the name shows on hover. Says whether one was used
/// (nothing when none was clicked), and why, when it was refused.
fn orb_buttons(
    ui: &mut Ui,
    s: &mut Session,
    tiers: &mut HashMap<OrbKind, Tier>,
    kit: &Kit,
    entries: &[pool::Entry],
    icons: &mut Icons,
    dice: &mut Dice,
) -> Option<Result<(), String>> {
    ui.label(RichText::new("Use an orb").strong());
    let mut used = None;
    ui.horizontal_wrapped(|ui| {
        for kind in OrbKind::ALL {
            // The tiers the game's files give (a plain orb always).
            let offered: Vec<(Tier, u32)> = [Tier::Normal, Tier::Greater, Tier::Perfect]
                .into_iter()
                .filter(|&t| kind.tiered() || t == Tier::Normal)
                .filter_map(|t| Some((t, Orb::new(kind, t).min_level(&kit.data)?)))
                .collect();
            if offered.is_empty() {
                continue;
            }
            if !offered.iter().any(|&(t, _)| t == picked(tiers, kind).tier) {
                tiers.remove(&kind);
            }
            let orb = picked(tiers, kind);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                if let Some(o) = orb_button(ui, s, orb, &offered, tiers, kit, icons) {
                    used = Some(o);
                }
                tier_marks(ui, kind, &offered, tiers);
            });
        }
    });
    omen_buttons(ui, s, kit, icons);
    let essence = essence_buttons(ui, s, kit, icons);
    if let Some(done) = abyss_buttons(ui, s, kit, entries, icons, dice) {
        return Some(done);
    }
    if let Some(done) = reforging_buttons(ui, s, kit, entries, icons) {
        return Some(done);
    }
    if let Some(def) = essence
        && let Some(e) = kit.coe.essence(&def.id)
    {
        return Some(s.use_essence(def, e, &kit.coe, &kit.data, entries));
    }
    let orb = used?;
    Some(s.use_orb(orb, &kit.data, entries))
}

/// One orb's button; `Some` when it was clicked. The wheel over it steps
/// through its tiers.
fn orb_button(
    ui: &mut Ui,
    s: &Session,
    orb: Orb,
    offered: &[(Tier, u32)],
    tiers: &mut HashMap<OrbKind, Tier>,
    kit: &Kit,
    icons: &mut Icons,
) -> Option<Orb> {
    let level = offered
        .iter()
        .find(|&&(t, _)| t == orb.tier)
        .map_or(0, |&(_, l)| l);
    let refused = s.item.refuses(orb, &kit.data);
    let name = orb.name();
    let mut does = orb_does(orb.kind).to_owned();
    if level > 0 {
        does.push_str(&format!(
            "; the modifiers it adds are of level {level} or more"
        ));
    }
    let texture = orb_art(orb).and_then(|art| icons.item(ui.ctx(), art));
    let enabled = refused.is_none();
    // A stable id (see `stable`).
    let response = stable(ui, ("craft-orb", name.as_str()), |ui| match &texture {
        Some(t) => look::slot_button(ui, t, ORB_ICON, enabled, false),
        None => ui.add_enabled(enabled, egui::Button::new(name.as_str()).small()),
    });
    // A picture has no text: the name is its label for screen readers and
    // the harness.
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &name));
    // The wheel picks the tier: down for the next, up for the one before.
    if offered.len() > 1 && ui.rect_contains_pointer(response.rect) {
        // The wheel's own clicks, not egui's smoothed scrolling (which
        // spreads one click over frames); that is held back so the window
        // doesn't scroll too.
        let dy: f32 = ui.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::MouseWheel { delta, .. } => Some(delta.y),
                    _ => None,
                })
                .sum()
        });
        ui.input_mut(|i| i.smooth_scroll_delta = egui::Vec2::ZERO);
        if dy != 0.0 {
            let at = offered
                .iter()
                .position(|&(t, _)| t == orb.tier)
                .unwrap_or(0);
            let next = if dy < 0.0 {
                (at + 1).min(offered.len() - 1)
            } else {
                at.saturating_sub(1)
            };
            tiers.insert(orb.kind, offered[next].0);
        }
    }
    let with: Vec<&str> = s
        .omens
        .iter()
        .filter(|o| o.target() == Target::Orb(orb.kind))
        .filter_map(|o| kit.data.omens.iter().find(|d| d.id == o.id()))
        .map(|d| d.name.as_str())
        .collect();
    let tooltip = |ui: &mut Ui, why: Option<&str>| {
        ui.label(RichText::new(&name).strong());
        ui.label(&does);
        if !with.is_empty() {
            ui.colored_label(PRICE, format!("With {}", with.join(", ")));
        }
        if let Some(why) = why {
            ui.colored_label(BAD, why);
        }
        if offered.len() > 1 {
            ui.label(
                RichText::new(
                    "Pick Normal, Greater or Perfect with the marks below, or the mouse wheel",
                )
                .small()
                .color(MUTED),
            );
        }
    };
    let response = match &refused {
        Some(why) => response.on_disabled_hover_ui(|ui| tooltip(ui, Some(why))),
        None => response.on_hover_ui(|ui| tooltip(ui, None)),
    };
    response.clicked().then_some(orb)
}

/// The marks under an orb, one per tier, the picked one lit: a click
/// picks that tier. An orb with one tier gets the same room, empty, so
/// the buttons stay in line.
fn tier_marks(
    ui: &mut Ui,
    kind: OrbKind,
    offered: &[(Tier, u32)],
    tiers: &mut HashMap<OrbKind, Tier>,
) {
    let width = ui.min_rect().width().max(ORB_ICON);
    let (row, _) = ui.allocate_exact_size(egui::vec2(width, TIER_ROW), egui::Sense::hover());
    if offered.len() < 2 {
        return;
    }
    let step = 14.0;
    let first = row.center().x - step * (offered.len() - 1) as f32 / 2.0;
    let now = picked(tiers, kind).tier;
    for (i, &(tier, level)) in offered.iter().enumerate() {
        let centre = egui::pos2(first + step * i as f32, row.center().y);
        let rect = egui::Rect::from_center_size(centre, egui::vec2(step, TIER_ROW));
        let id = ui.scope_id().with(("tier", kind as u8, i));
        let response = ui.interact(rect, id, egui::Sense::click());
        let orb = Orb::new(kind, tier);
        let label = format!("Tier: {}", orb.name());
        let on = tier == now;
        response
            .widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, &label));
        let colour = tier_colour(tier);
        let r = if response.hovered() { 5.0 } else { 4.5 };
        let diamond = vec![
            centre + egui::vec2(0.0, -r),
            centre + egui::vec2(r, 0.0),
            centre + egui::vec2(0.0, r),
            centre + egui::vec2(-r, 0.0),
        ];
        let (fill, edge) = if on {
            (colour, Color32::from_gray(20))
        } else {
            (Color32::from_gray(35), colour.gamma_multiply(0.6))
        };
        ui.painter().add(egui::Shape::convex_polygon(
            diamond,
            fill,
            egui::Stroke::new(1.0, edge),
        ));
        let response = response.on_hover_ui(|ui| {
            ui.label(RichText::new(orb.name()).strong());
            if level > 0 {
                ui.label(format!(
                    "{}: adds modifiers of level {level} or more",
                    tier_word(tier)
                ));
            } else {
                ui.label(format!("{}: adds modifiers of any level", tier_word(tier)));
            }
        });
        if response.clicked() {
            if tier == Tier::Normal {
                tiers.remove(&kind);
            } else {
                tiers.insert(kind, tier);
            }
        }
    }
}

/// The mods the Add step can add, with Craft of Exile's estimated chance
/// of each; one is picked, or rolled by the weights.
/// An Orb of Chance's outcome, picked: each unique made on the base (its
/// picture beside it), or the item destroyed. The game keeps which and how
/// likely on its servers, so there is no roll.
fn chance_list(
    ui: &mut Ui,
    o: &mut Opened,
    kit: &Kit,
    entries: &[pool::Entry],
    icons: &mut Icons,
    dice: &mut Dice,
) -> bool {
    let uniques = o.session.chance_uniques();
    ui.label(if uniques.is_empty() {
        "Orb of Chance: no unique is made on this base, so it can only destroy the item."
            .to_owned()
    } else {
"Orb of Chance: pick what it made. The odds aren't known (the game keeps them on its servers), and a unique that only drops from a boss can't be made this way.".to_owned()
    });
    let mut picked: Option<Option<&str>> = None;
    for name in &uniques {
        ui.horizontal(|ui| {
            if let Some(t) = item_art(name).and_then(|art| icons.item(ui.ctx(), art)) {
                ui.add(egui::Image::new(&t).fit_to_exact_size(egui::vec2(24.0, 24.0)));
            }
            if ui.button(RichText::new(*name).color(UNIQUE)).clicked() {
                picked = Some(Some(name));
            }
        });
    }
    if ui
        .button(RichText::new("Destroyed").color(BAD))
        .on_hover_text("The orb failed: the item is gone")
        .clicked()
    {
        picked = Some(None);
    }
    match picked {
        Some(outcome) => o
            .session
            .chance(outcome, &kit.uniques, &kit.data, entries, dice)
            .is_ok(),
        None => false,
    }
}

fn add_list(
    ui: &mut Ui,
    o: &mut Opened,
    kit: &Kit,
    entries: &[pool::Entry],
    dice: &mut Dice,
    filter: &mut String,
    height: f32,
) -> bool {
    let rows = o.rows.get_or_insert_with(|| {
        let addable = if o.session.ask() == Ask::Forge {
            o.session.forge_offers(&kit.data, entries)
        } else {
            o.session.addable(&kit.data, entries)
        };
        let chances = pool::chances(&addable);
        let blood = matches!(o.session.forging(), Some(Mark::Blood(_)));
        addable
            .iter()
            .zip(chances)
            .map(|(e, chance)| Row {
                id: e.m.id.clone(),
                affix: e.m.affix,
                title: title(e.m, entries, blood),
                lines: orbs::range_lines(e.m, &kit.descriptions),
                chance,
            })
            .collect()
    });
    let mut changed = false;
    let using = o.session.using().unwrap_or_default();
    let essence = o.session.essence.is_some();
    let forging = o.session.ask() == Ask::Forge;
    // A Bloodmark's results are taken as equally likely.
    let blood = forging && matches!(o.session.forging(), Some(Mark::Blood(_)));
    ui.label(if forging {
        let mark = o.session.forging().map(Mark::label).unwrap_or_default();
        format!(
            "Reforging Bench, {mark}: pick the modifier it became ({} can be), or roll for one.",
            rows.len()
        )
    } else if o.session.ask() == Ask::Choose {
        format!(
            "{using}: pick which modifier it adds (it removes one first, to make room), or roll: each is as likely."
        )
    } else if essence {
        format!("{using}: pick the modifier it adds, or roll: each is as likely.")
    } else {
        format!(
            "{using}: pick the modifier it adds ({} can be), or roll for one.",
            rows.len()
        )
    });
    let mut picked: Option<String> = None;
    ui.horizontal(|ui| {
        if ui
            .button("Roll")
            .on_hover_text(if essence {
                "Picks one of the essence's modifiers, each as likely"
            } else if blood {
                "Picks one of the vial's modifiers, each as likely: nobody knows the real chances"
            } else {
                "Picks by Craft of Exile's estimated weights"
            })
            .clicked()
        {
            if forging {
                o.session
                    .roll_forge(&kit.data, entries, &kit.descriptions, dice);
            } else {
                o.session
                    .roll_add(&kit.data, entries, &kit.descriptions, dice);
            }
            changed = true;
        }
        ui.label("Find:");
        ui.add(egui::TextEdit::singleline(filter).desired_width(160.0));
    });
    let wanted = filter.to_lowercase();
    let add_label = if forging || o.session.ask() == Ask::Choose {
        "Pick"
    } else {
        "Add"
    };
    let chance_about = if essence {
        "Each of the essence's modifiers that fits is as likely"
    } else if blood {
        "Even odds: the game doesn't say how likely each is, and nobody has worked it out"
    } else if forging {
        "Craft of Exile's estimate for an orb: the bench is taken to pick the same way"
    } else {
        "Craft of Exile's estimate, among the modifiers that can be added now"
    };
    super::look::inner_scroll(
        ui,
        egui::ScrollArea::vertical()
            .id_salt("craft add list")
            .max_height(height),
        |ui| {
            for affix in [Affix::Prefix, Affix::Suffix] {
                let shown: Vec<&Row> = rows
                    .iter()
                    .filter(|r| r.affix == affix)
                    .filter(|r| {
                        wanted.is_empty()
                            || r.title.to_lowercase().contains(&wanted)
                            || r.lines.iter().any(|l| l.to_lowercase().contains(&wanted))
                    })
                    .collect();
                if shown.is_empty() {
                    continue;
                }
                ui.label(
                    RichText::new(if affix == Affix::Prefix {
                        "Prefixes"
                    } else {
                        "Suffixes"
                    })
                    .strong(),
                );
                for r in shown {
                    ui.horizontal(|ui| {
                        if ui.small_button(add_label).clicked() {
                            picked = Some(r.id.clone());
                        }
                        ui.label(RichText::new(format!("{:.2}%", r.chance)).color(PRICE))
                            .on_hover_text(chance_about);
                        ui.label(RichText::new(&r.title).small().color(MUTED));
                    });
                    for line in &r.lines {
                        ui.label(line);
                    }
                }
            }
        },
    );
    if let Some(id) = picked
        && let Some(m) = kit.find(&id)
    {
        let (data, d) = (&kit.data, &kit.descriptions);
        changed |= if forging {
            o.session.forge(m, data, entries, d, dice).is_ok()
        } else {
            o.session.add(m, data, entries, d, dice).is_ok()
        };
    }
    changed
}

/// `Tier 3 "of the Wrestler", level 44`.
fn title(m: &ModDef, entries: &[pool::Entry], blood: bool) -> String {
    if blood {
        return format!("Bloodforged \"{}\", level {}", m.name, m.level);
    }
    if !entries.iter().any(|e| e.m.id == m.id) {
        // An essence's own mod: no tier among the base's.
        return format!("\"{}\" (an essence's), level {}", m.name, m.level);
    }
    format!(
        "Tier {} \"{}\", level {}",
        orbs::tier(m, entries),
        m.name,
        m.level
    )
}

fn log(ui: &mut Ui, s: &Session) {
    if s.log.is_empty() {
        return;
    }
    ui.add_space(4.0);
    ui.label(RichText::new("What was done").strong());
    for line in s.log.iter().rev().take(12) {
        ui.label(RichText::new(line).small());
    }
    let used: Vec<String> = s.used.iter().map(|(n, c)| format!("{c} × {n}")).collect();
    ui.label(
        RichText::new(format!("Used: {}", used.join(", ")))
            .small()
            .color(MUTED),
    );
}

fn credits(ui: &mut Ui, l: &Loaded, missing: Option<usize>) {
    ui.add_space(8.0);
    ui.separator();
    let checked = l.checked.elapsed().map(|d| d.as_secs() / 3600).map_or_else(
        |_| "just now".to_owned(),
        |h| match h {
            0 => "within the hour".to_owned(),
            1 => "an hour ago".to_owned(),
            h => format!("{h} hours ago"),
        },
    );
    let mut text = format!(
        "Which modifiers each base rolls, and the chances, are Craft of Exile's community estimates \
         (patch {}, checked {checked}), from the Prohibited Library's research. The game doesn't \
         publish its weights. Tiers, ranges, levels and wording come from the game's own files.",
        l.kit.coe.patch
    );
    if l.stale {
        text.push_str(" Craft of Exile couldn't be reached: this is the copy kept from before.");
    }
    if let Some(n) = missing.filter(|&n| n > 0) {
        text.push_str(&format!(
            " {n} of Craft of Exile's modifiers for this base aren't prefixes or suffixes in the game's files and are left out."
        ));
    }
    ui.label(RichText::new(text).small().color(MUTED));
    ui.hyperlink_to(
        RichText::new("Craft of Exile").small(),
        pricer_core::craft::coe::SITE,
    );
}

/// A unique whose mods aren't known (Path of Building's list wasn't
/// found, or doesn't have it): priced by its name, not asked of PoB.
fn unknown_unique(s: &Session) -> bool {
    s.item.unique.is_some() && s.item.unique_lines.is_empty()
}

/// A Vaal Orb's or Architect's Orb's outcome: each with its chance, picked
/// or rolled.
fn outcome_list(
    ui: &mut Ui,
    o: &mut Opened,
    kit: &Kit,
    entries: &[pool::Entry],
    dice: &mut Dice,
) -> bool {
    let using = o.session.using().unwrap_or_default();
    ui.label(format!(
        "{using}: pick what it did, or roll (each outcome's chance is Craft of Exile's)."
    ));
    let mut picked = None;
    for (outcome, chance) in o.session.outcomes() {
        ui.horizontal(|ui| {
            let colour = if outcome == Outcome::Destroyed {
                BAD
            } else {
                Color32::from_gray(220)
            };
            if ui
                .button(RichText::new(outcome.label()).color(colour))
                .clicked()
            {
                picked = Some(outcome);
            }
            ui.label(RichText::new(format!("{chance:.1}%")).color(MUTED));
        });
    }
    let rolled = ui
        .button("Roll")
        .on_hover_text("Picks an outcome by its chance")
        .clicked();
    if let Some(outcome) = picked {
        return o
            .session
            .pick_outcome(outcome, &kit.data, &kit.coe, entries, dice)
            .is_ok();
    }
    rolled
        && o.session
            .roll_outcome(&kit.data, &kit.coe, entries, dice)
            .is_some()
}

/// The corruption enchantments the item can get, with Craft of Exile's
/// chance of each; one is picked or rolled.
fn enchant_list(
    ui: &mut Ui,
    o: &mut Opened,
    kit: &Kit,
    entries: &[pool::Entry],
    dice: &mut Dice,
) -> bool {
    let using = o.session.using().unwrap_or_default();
    let enchants = o.session.enchants(&kit.data, &kit.coe);
    let chances = pool::chances(&enchants);
    ui.label(format!(
        "{using}: pick the corruption enchantment it added, or roll for one."
    ));
    let mut picked: Option<&ModDef> = None;
    let rolled = ui
        .button("Roll")
        .on_hover_text("Picks by Craft of Exile's estimated weights")
        .clicked();
    for (e, chance) in enchants.iter().zip(chances) {
        ui.horizontal(|ui| {
            if ui.button("Add").clicked() {
                picked = Some(e.m);
            }
            ui.label(RichText::new(format!("{chance:.1}%")).color(MUTED));
            ui.label(
                RichText::new(orbs::range_lines(e.m, &kit.descriptions).join(", "))
                    .color(ENCHANTED),
            );
        });
    }
    if let Some(m) = picked {
        return o
            .session
            .add_enchant(m, &kit.data, &kit.coe, entries, &kit.descriptions, dice)
            .is_ok();
    }
    rolled
        && o.session
            .roll_enchant(&kit.data, &kit.coe, entries, &kit.descriptions, dice)
            .is_some()
}

/// Which side a desecration's Unrevealed modifier went on, when both
/// were free.
fn side_buttons(
    ui: &mut Ui,
    o: &mut Opened,
    kit: &Kit,
    entries: &[pool::Entry],
    dice: &mut Dice,
) -> bool {
    let using = o.session.using().unwrap_or_default();
    ui.label(format!(
        "{using}: pick the side its Unrevealed modifier went on, or roll (each is as likely)."
    ));
    let mut changed = false;
    ui.horizontal(|ui| {
        for (word, side) in [("Prefix", Affix::Prefix), ("Suffix", Affix::Suffix)] {
            if ui.button(word).clicked() {
                changed |= o.session.pick_side(side, &kit.data, entries).is_ok();
            }
        }
        if ui.button("Roll").clicked() {
            changed |= o.session.roll_side(&kit.data, entries, dice).is_some();
        }
    });
    changed
}

/// Revealing at the Well of Souls: the options rolled (three of the mods
/// that could be offered), then one picked. Before they're rolled, every
/// mod that could be offered is listed, to pick from directly.
fn reveal_list(
    ui: &mut Ui,
    o: &mut Opened,
    kit: &Kit,
    entries: &[pool::Entry],
    dice: &mut Dice,
    height: f32,
) -> bool {
    let rolled = o.session.reveal_rolled();
    let left = o.session.reveal_rolls_left();
    ui.label(if rolled {
        "Well of Souls: pick the option you take (the game shows three)."
    } else {
        "Well of Souls: roll the three options the game shows, or pick any modifier that could be offered."
    });
    let mut changed = false;
    ui.horizontal(|ui| {
        let roll_label = if rolled { "Roll the options again" } else { "Roll the options" };
        if left > 0
            && ui
                .button(roll_label)
                .on_hover_text("A desecrated modifier first, by its weight (more with an Omen of Abyssal Echoes), then the base's own, by theirs")
                .clicked()
        {
            changed |= o.session.roll_reveal(&kit.data, dice).is_ok();
        }
        if ui
            .button("Roll a pick")
            .on_hover_text("Rolls the options if they weren't, then takes one of them, each as likely")
            .clicked()
        {
            changed |= o
                .session
                .roll_reveal_pick(&kit.data, entries, &kit.descriptions, dice)
                .is_some();
        }
    });
    if changed {
        return true;
    }
    let offers = o.session.reveal_offers(&kit.data);
    let mut picked: Option<&ModDef> = None;
    egui::ScrollArea::vertical()
        .id_salt("reveal")
        .max_height(height)
        .show(ui, |ui| {
            for offer in &offers {
                ui.horizontal(|ui| {
                    if ui.button("Pick").clicked() {
                        picked = Some(offer.m);
                    }
                    let mut tag = String::new();
                    if offer.desecrated {
                        tag.push_str("Desecrated");
                        if let Some(lich) = offer.lich {
                            tag.push_str(&format!(" ({})", lich.name()));
                        }
                    }
                    if !tag.is_empty() {
                        ui.label(RichText::new(tag).color(DESECRATED));
                    }
                    ui.label(
                        RichText::new(orbs::range_lines(offer.m, &kit.descriptions).join(", "))
                            .color(MAGIC),
                    )
                    .on_hover_text(format!("\"{}\", level {}", offer.m.name, offer.m.level));
                });
            }
        });
    match picked {
        Some(m) => o
            .session
            .reveal(m, &kit.data, entries, &kit.descriptions, dice)
            .is_ok(),
        None => false,
    }
}

/// The Abyss's currency for the base's slot (its bones, and its Orb of
/// Sacrifice), and the Well of Souls when a modifier is Unrevealed. Like
/// [`orb_buttons`], says whether one was used, and why when refused.
fn abyss_buttons(
    ui: &mut Ui,
    s: &mut Session,
    kit: &Kit,
    entries: &[pool::Entry],
    icons: &mut Icons,
    dice: &mut Dice,
) -> Option<Result<(), String>> {
    let slot = kit.coe.bone_slot(&s.base.id)?;
    let mut bones: Vec<(&CurrencyDef, Bone)> = Vec::new();
    let mut sacrifice: Option<&CurrencyDef> = None;
    for def in &kit.data.currencies {
        if let Some(bone) = Bone::from_id(&def.id) {
            if bone.slot == slot {
                bones.push((def, bone));
            }
        } else if Corrupting::from_id(&def.id) == Some(Corrupting::Sacrifice(slot)) {
            sacrifice = Some(def);
        }
    }
    if bones.is_empty() && sacrifice.is_none() && !s.can_reveal() {
        return None;
    }
    ui.add_space(4.0);
    ui.label(RichText::new("Abyss and corruption").strong()).on_hover_text(
        "Bones desecrate (add an Unrevealed modifier, revealed at the Well of Souls); an Orb of Sacrifice upgrades a corruption enchantment and removes a modifier",
    );
    let mut used = None;
    ui.horizontal_wrapped(|ui| {
        for (def, bone) in &bones {
            let refused = s.bone_refuses(*bone, &kit.coe);
            if currency_button(ui, def, refused.as_deref(), icons) {
                used = Some(s.use_bone(def, *bone, &kit.data, &kit.coe, entries));
            }
        }
        if let Some(def) = sacrifice {
            let refused = s.sacrifice_refuses(slot, &kit.coe);
            if currency_button(ui, def, refused.as_deref(), icons) {
                used = Some(s.use_sacrifice(
                    def,
                    slot,
                    &kit.data,
                    &kit.coe,
                    entries,
                    &kit.descriptions,
                    dice,
                ));
            }
        }
    });
    if s.can_reveal()
        && ui
            .button("Reveal at the Well of Souls")
            .on_hover_text(
                "Reveals the first Unrevealed modifier: the game offers three to pick from",
            )
            .clicked()
    {
        used = Some(s.start_reveal(&kit.data, &kit.coe));
    }
    used
}

/// The reforging materials for the session's base: Iron, Hide or Gold, and
/// the Bloodvials that have modifiers for it (every vial while that list
/// isn't in, so the button says so).
fn materials<'k>(kit: &'k Kit, s: &Session) -> Vec<(&'k CurrencyDef, Material)> {
    let slot = ForgeSlot::of(&s.base, &kit.coe);
    let blood = &kit.data.blood;
    let mut out: Vec<(&CurrencyDef, Material)> = kit
        .data
        .currencies
        .iter()
        .filter_map(|d| Some((d, Material::from_id(&d.id)?)))
        .filter(|(_, m)| match m.mark {
            Mark::Blood(v) => {
                slot.is_some() && (blood.is_empty() || !blood.pool(&s.base.id, Some(v)).is_empty())
            }
            _ => slot.is_some() && m.slot == slot,
        })
        .collect();
    // Weakest first, the Bloodvials last, whatever order the game keeps.
    out.sort_by_key(|(_, m)| match m.mark {
        Mark::Upgrade => 0,
        Mark::Forge(Tier::Normal) => 1,
        Mark::Forge(Tier::Greater) => 2,
        Mark::Forge(Tier::Perfect) => 3,
        Mark::Blood(_) => 4,
    });
    out
}

/// The reforging materials, and the Reforging Bench once the item has a
/// mark. As [`abyss_buttons`].
fn reforging_buttons(
    ui: &mut Ui,
    s: &mut Session,
    kit: &Kit,
    entries: &[pool::Entry],
    icons: &mut Icons,
) -> Option<Result<(), String>> {
    let offered = materials(kit, s);
    if offered.is_empty() && !s.can_reforge() {
        return None;
    }
    ui.add_space(4.0);
    ui.label(RichText::new("Reforging").strong()).on_hover_text(
        "Mark the modifiers you don't want, as many as you like, then reforge: every mark becomes a \
         new Fractured modifier on its side. An item can be reforged once. A Bloodvial marks one \
         suffix, which becomes a Bloodforged modifier.",
    );
    let mut used = None;
    ui.horizontal_wrapped(|ui| {
        for (def, material) in offered {
            let refused = s.material_refuses(material, &kit.data, &kit.coe, entries);
            if currency_button(ui, def, refused.as_deref(), icons) {
                used = Some(s.use_material(def, material, &kit.data, &kit.coe, entries));
            }
        }
    });
    if s.can_reforge()
        && ui
            .button("Reforge at the bench")
            .on_hover_text(
                "Every mark becomes a Fractured modifier, which nothing can change again",
            )
            .clicked()
    {
        used = Some(s.start_reforge(&kit.data, entries));
    }
    used
}

/// A currency's button (its picture, or its name), greyed out with the
/// reason when refused; the name and the game's text on hover. Whether it
/// was clicked.
fn currency_button(
    ui: &mut Ui,
    def: &CurrencyDef,
    refused: Option<&str>,
    icons: &mut Icons,
) -> bool {
    let texture = item_art(&def.name).and_then(|art| icons.item(ui.ctx(), art));
    let enabled = refused.is_none();
    // A stable id (see `stable`).
    let response = stable(
        ui,
        ("craft-currency", def.name.as_str()),
        |ui| match &texture {
            Some(t) => look::slot_button(ui, t, OMEN_ICON, enabled, false),
            None => ui.add_enabled(enabled, egui::Button::new(def.name.as_str()).small()),
        },
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &def.name));
    let tooltip = |ui: &mut Ui| {
        ui.label(RichText::new(&def.name).strong());
        ui.label(&def.text);
        if let Some(why) = refused {
            ui.colored_label(BAD, why);
        }
    };
    let response = if enabled {
        response.on_hover_ui(tooltip)
    } else {
        response.on_disabled_hover_ui(tooltip)
    };
    response.clicked()
}

/// Shows `add` in a scope whose id is `key` alone, so the widgets in it keep
/// their ids however the layout around them changes (`push_id` mixes in
/// the parent's automatic ids, which move). `key` must be unique in a frame.
pub(super) fn stable<R>(
    ui: &mut Ui,
    key: impl std::hash::Hash + std::fmt::Debug,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    ui.scope_builder(egui::UiBuilder::new().scope_id(egui::Id::unique(key)), add)
        .inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use pricer_core::pob::{CalcAnswer, CalcBuild};

    fn got(dps: f64) -> PobCalc {
        PobCalc::Got(Box::new(CalcAnswer {
            build: CalcBuild {
                dps: Some(dps),
                ..CalcBuild::default()
            },
            slots: Vec::new(),
        }))
    }

    fn dps(shown: Option<(&PobCalc, bool)>) -> Option<(Option<f64>, bool)> {
        shown.map(|(calc, stale)| match calc {
            PobCalc::Got(a) => (a.build.dps, stale),
            _ => (None, stale),
        })
    }

    /// Undo or an orb asks PoB again: its last answer stays drawn (out of
    /// date) instead of a one-line "working" row, so the orbs below don't
    /// jump up ~80 points and back down when the answer comes (seen as
    /// harness clicks landing on the "As found" row after Undo).
    #[test]
    fn the_last_answer_stays_shown_while_pob_works_out_the_next() {
        let mut pob = CraftPob::default();
        pob.ask(1, "first".into());
        // Nothing to keep yet: the "working" row.
        assert!(matches!(pob.shown(), Some((PobCalc::Asking, false))));
        pob.answered(1, got(100.0));
        assert_eq!(dps(pob.shown()), Some((Some(100.0), false)));

        pob.ask(2, "second".into());
        assert_eq!(dps(pob.shown()), Some((Some(100.0), true)));
        // An answer to an older job doesn't count.
        pob.answered(1, got(50.0));
        assert_eq!(dps(pob.shown()), Some((Some(100.0), true)));
        pob.answered(2, got(120.0));
        assert_eq!(dps(pob.shown()), Some((Some(120.0), false)));

        // Asked twice before an answer: still the last answer.
        pob.ask(3, "third".into());
        pob.ask(4, "fourth".into());
        assert_eq!(dps(pob.shown()), Some((Some(120.0), true)));

        // A failure shows; a new item shows nothing of the old one.
        pob.answered(4, PobCalc::Failed("boom".into()));
        assert!(matches!(pob.shown(), Some((PobCalc::Failed(_), false))));
        pob.clear();
        assert!(pob.shown().is_none());
        pob.ask(5, "new item".into());
        assert!(matches!(pob.shown(), Some((PobCalc::Asking, false))));
    }
}
