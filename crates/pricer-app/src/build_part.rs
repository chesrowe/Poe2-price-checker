//! `poe2-pricer build-part`: one part of the build as short JSON, with the
//! numbers its changes are made by (a group's, a gem's, a passive's, an
//! item's id).
//!
//! It is for the chat with Claude (`ask`), and for agents. The windows get
//! PoB's whole answers, which for the skills include every gem there is and
//! for the tree every passive with where it is drawn: hundreds of pages, when
//! Claude has to read them and the player pays by the word. This gives what
//! a question about the build needs.
//!
//! `--part changes` turns changes the other way round, into words with the
//! names looked up here: what the player agrees to in the chat has to be
//! what the app will do, not Claude's telling of it.

use std::path::PathBuf;

use anyhow::{Context, Result};
use pricer_core::Config;
use pricer_core::pob::{Change, NewItem, SkillAt};
use pricer_core::pob_items::{BuildItem, ItemsInfo};
use pricer_core::pob_skills::SkillsInfo;
use pricer_core::pob_tree::{TreeLayout, TreeNode};
use serde_json::{Value, json};

use crate::pob_calc::Calc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Part {
    Skills,
    Items,
    Stats,
    Passives,
    Configuration,
    /// `--changes` in words.
    Changes,
}

pub struct Request {
    pub config: Config,
    pub cache_dir: PathBuf,
    pub file: Option<PathBuf>,
    pub part: Part,
    /// Only what has all these words; for passives, a search of the tree.
    pub words: Option<String>,
    /// A JSON list of changes (`-`: standard input).
    pub changes: Option<PathBuf>,
}

/// The most passives a search answers with: the words were too loose if
/// there are more.
const MOST_FOUND: usize = 40;

pub fn run(req: Request) -> Result<()> {
    let path = crate::trader::build_path(req.file.as_deref())?;
    let dir = crate::pob_calc::resolve(&req.cache_dir)?;
    let mut calc = Calc::start(&dir, &req.cache_dir.join("pob-calc"))?;
    let main = calc.load(&path)?.skill_named(&req.config.pob_skill);
    let words = Words::new(req.words.as_deref());
    let out = match req.part {
        Part::Skills => skills(&calc.skills(main)?, &words),
        Part::Items => items(&calc.items(main)?, &words),
        Part::Stats => stats(&mut calc, main, &words)?,
        Part::Passives => passives(&mut calc, main, &words)?,
        Part::Configuration => configuration(&mut calc, main, &words)?,
        Part::Changes => {
            let from = req.changes.context("--part changes needs --changes")?;
            let text = if from.as_os_str() == "-" {
                std::io::read_to_string(std::io::stdin()).context("reading standard input")?
            } else {
                std::fs::read_to_string(&from)
                    .with_context(|| format!("reading {}", from.display()))?
            };
            let changes: Vec<Change> = serde_json::from_str(&text).context("the changes")?;
            let names = Names {
                skills: calc.skills(main)?,
                items: calc.items(main)?,
                tree: calc.tree()?,
            };
            json!(changes.iter().map(|c| names.say(c)).collect::<Vec<_>>())
        }
    };
    println!("{}", serde_json::to_string_pretty(&out)?);
    Ok(())
}

/// Words to look for, each anywhere, in any case.
struct Words(Vec<String>);

impl Words {
    fn new(words: Option<&str>) -> Self {
        Words(
            words
                .unwrap_or_default()
                .to_lowercase()
                .split_whitespace()
                .map(str::to_owned)
                .collect(),
        )
    }

    fn any(&self) -> bool {
        !self.0.is_empty()
    }

    /// Everything, when there are no words.
    fn fit(&self, text: &str) -> bool {
        let text = text.to_lowercase();
        self.0.iter().all(|w| text.contains(w))
    }
}

fn skills(info: &SkillsInfo, words: &Words) -> Value {
    let groups: Vec<Value> = info
        .groups
        .iter()
        .enumerate()
        .map(|(i, g)| {
            let gems: Vec<Value> = g
                .gems
                .iter()
                .enumerate()
                .map(|(k, gem)| {
                    json!({
                        "gem": k + 1,
                        "name": gem.name,
                        "level": gem.level,
                        "quality": gem.quality,
                        "support": gem.support,
                        "enabled": gem.enabled,
                        "problem": gem.error,
                    })
                })
                .collect();
            json!({
                "group": i + 1,
                "label": g.label,
                "enabled": g.enabled,
                "main_skill": g.main,
                "in_weapon_sets": g.weapon_sets.iter().filter(|s| s.on).map(|s| s.set).collect::<Vec<_>>(),
                // PoB doesn't let these be changed.
                "comes_from_item": g.source,
                "gems": gems,
            })
        })
        .filter(|g| words.fit(&g.to_string()))
        .collect();
    json!({ "groups": groups })
}

fn item(i: &BuildItem) -> Value {
    json!({ "id": i.id, "name": i.name, "rarity": i.rarity, "base": i.base, "text": i.raw })
}

fn items(info: &ItemsInfo, words: &Words) -> Value {
    let worn: Vec<Value> = info
        .slots
        .iter()
        .map(|s| json!({ "slot": s.slot, "item": s.item.as_ref().map(item) }))
        .filter(|s| words.fit(&s.to_string()))
        .collect();
    let on: Vec<u32> = info
        .slots
        .iter()
        .filter_map(|s| s.item.as_ref().map(|i| i.id))
        .collect();
    let spare: Vec<Value> = info
        .items
        .iter()
        .filter(|i| !on.contains(&i.id))
        .map(|i| {
            let mut v = item(i);
            v["goes_in"] = json!(i.slots);
            v
        })
        .filter(|i| words.fit(&i.to_string()))
        .collect();
    json!({ "worn": worn, "not_worn": spare })
}

fn stats(calc: &mut Calc, main: Option<SkillAt>, words: &Words) -> Result<Value> {
    let sheet = calc.sheet(main)?;
    let lines: Vec<Value> = sheet
        .lines
        .iter()
        .filter(|l| !l.label.trim().is_empty() || l.value.is_some())
        .map(|l| {
            let label = pricer_core::sheet::plain(&l.label);
            match &l.value {
                Some(v) => json!(format!("{label} {}", pricer_core::sheet::plain(v))),
                None => json!(label),
            }
        })
        .filter(|l| words.fit(&l.to_string()))
        .collect();
    Ok(json!({
        "numbers_are_for": sheet.build.main_name(),
        "level": sheet.level,
        "class": sheet.class,
        "ascendancy": sheet.ascendancy,
        "points": sheet.points.as_deref().map(pricer_core::sheet::plain),
        "stats": lines,
        "warnings": sheet.warnings,
    }))
}

fn passive(n: &TreeNode, taken: bool) -> Value {
    json!({
        "node": n.id,
        "name": n.name,
        "kind": n.kind,
        "stats": n.stats,
        "allocated": taken,
        "ascendancy": n.asc.unwrap_or(false),
    })
}

fn passives(calc: &mut Calc, main: Option<SkillAt>, words: &Words) -> Result<Value> {
    let tree = calc.tree()?;
    let alloc = calc.tree_alloc(main)?;
    let has = |n: &TreeNode| alloc.alloc.contains(&n.id);
    let points = alloc.points.as_deref().map(pricer_core::sheet::plain);
    if words.any() {
        let mut found: Vec<&TreeNode> = tree
            .nodes
            .iter()
            .filter(|n| !n.name.is_empty() && n.quest != Some(true))
            .filter(|n| words.fit(&format!("{} {}", n.name, n.stats.join(" "))))
            .collect();
        // The ones worth walking to first, whatever order the tree is in.
        found.sort_by_key(|n| (n.kind == "Normal", n.name.clone()));
        let more = found.len().saturating_sub(MOST_FOUND);
        found.truncate(MOST_FOUND);
        return Ok(json!({
            "points": points,
            "found": found.iter().map(|n| passive(n, has(n))).collect::<Vec<_>>(),
            "more_not_shown": more,
        }));
    }
    let (small, big): (Vec<&TreeNode>, Vec<&TreeNode>) = tree
        .nodes
        .iter()
        .filter(|n| has(n) && !n.kind.ends_with("Start"))
        .partition(|n| n.kind == "Normal");
    Ok(json!({
        "points": points,
        "allocated": big.iter().map(|n| passive(n, true)).collect::<Vec<_>>(),
        "small_passives": small.len(),
    }))
}

fn configuration(calc: &mut Calc, main: Option<SkillAt>, words: &Words) -> Result<Value> {
    let info = calc.config(main)?;
    let options: Vec<Value> = info
        .sections
        .iter()
        .flat_map(|s| &s.options)
        // All of them is pages. Without words, those the player has set.
        .filter(|o| words.any() || o.changed())
        .map(|o| {
            json!({
                "var": o.var,
                "label": pricer_core::sheet::plain(&o.label),
                "kind": o.kind,
                "value": o.current(),
                "choices": o.list,
            })
        })
        .filter(|o| words.fit(&o.to_string()))
        .collect();
    let custom: Vec<Value> = info
        .custom_mods
        .iter()
        .filter(|m| m.enabled && !m.text.trim().is_empty() && words.fit(&m.text))
        .map(|m| json!({ "title": m.title, "text": m.text }))
        .collect();
    Ok(json!({ "options": options, "custom_modifiers": custom }))
}

/// The build's names, to say changes in.
struct Names {
    skills: SkillsInfo,
    items: ItemsInfo,
    tree: TreeLayout,
}

impl Names {
    fn node(&self, id: u32) -> String {
        match self.tree.nodes.iter().find(|n| n.id == id) {
            Some(n) if n.stats.is_empty() => n.name.clone(),
            Some(n) => format!("{} ({})", n.name, n.stats.join("; ")),
            None => format!("a passive the tree doesn't have ({id})"),
        }
    }

    fn group(&self, group: u32) -> String {
        match (group as usize)
            .checked_sub(1)
            .and_then(|i| self.skills.groups.get(i))
        {
            Some(g) => g.label.clone(),
            None => format!("group {group}"),
        }
    }

    fn gem(&self, group: u32, gem: u32) -> String {
        (group as usize)
            .checked_sub(1)
            .and_then(|i| self.skills.groups.get(i))
            .zip((gem as usize).checked_sub(1))
            .and_then(|(g, k)| g.gems.get(k))
            .map_or_else(|| format!("gem {gem} of group {group}"), |g| named(&g.name))
    }

    /// The change in a line for the player. Skills and gems are marked the
    /// way Claude's own answers mark them, for their icons.
    fn say(&self, change: &Change) -> String {
        let on = |b: bool| if b { "on" } else { "off" };
        match change {
            Change::Alloc { node, .. } => format!("Take the passive {}", self.node(*node)),
            Change::Dealloc { node } => format!("Refund the passive {}", self.node(*node)),
            Change::Gem {
                group,
                gem,
                level,
                quality,
                enabled,
            } => {
                let mut to = Vec::new();
                if let Some(l) = level {
                    to.push(format!("level {l}"));
                }
                if let Some(q) = quality {
                    to.push(format!("quality {q}"));
                }
                if let Some(e) = enabled {
                    to.push(on(*e).to_owned());
                }
                format!("Set {} to {}", self.gem(*group, *gem), to.join(", "))
            }
            Change::AddGem {
                group,
                name,
                replace,
            } => match (replace, group) {
                (Some(r), _) => format!(
                    "Swap {} for {} ({})",
                    self.gem(*group, *r),
                    named(name),
                    self.group(*group)
                ),
                (None, 0) => format!("Add {} as a new skill", named(name)),
                (None, _) => format!("Add {} to {}", named(name), self.group(*group)),
            },
            Change::RemoveGem { group, gem } => {
                format!(
                    "Take {} out of {}",
                    self.gem(*group, *gem),
                    self.group(*group)
                )
            }
            Change::Group { group, enabled, .. } => match enabled {
                Some(e) => format!("Turn {} {}", self.group(*group), on(*e)),
                None => format!("Change {}", self.group(*group)),
            },
            Change::Equip { slot, item } => {
                format!("Wear {} in {slot}", title(item))
            }
            Change::Unequip { slot } => format!("Wear nothing in {slot}"),
            Change::Wear { slot, id } => {
                let name = self.items.items.iter().find(|i| i.id == *id);
                format!(
                    "Wear {} in {slot}",
                    name.map_or("an item the build doesn't have", |i| &i.name)
                )
            }
            Change::AddItem {
                item, wear, slot, ..
            } => {
                let name = match item {
                    NewItem::Unique { name } | NewItem::Base { name } => name.clone(),
                    NewItem::Text { item } => title(item),
                };
                let into = slot
                    .as_ref()
                    .map(|s| format!(" in {s}"))
                    .unwrap_or_default();
                if *wear {
                    format!("Wear {name}{into}")
                } else {
                    format!("Add {name} to the build's items")
                }
            }
            Change::Config { var, value } => match value {
                Some(v) => format!("Set the Configuration's {var} to {v}"),
                None => format!("Set the Configuration's {var} back to its default"),
            },
            Change::Level { level } => format!("Set the character's level to {level}"),
            // Not offered to Claude (`ask::tools`'s `allowed`); an agent's
            // are shown as they are.
            other => serde_json::to_string(other).unwrap_or_default(),
        }
    }
}

fn named(gem: &str) -> String {
    format!("[[{gem}]]")
}

/// An item's name from its text: the game's has it after the rarity line.
fn title(item: &str) -> String {
    let mut lines = item.lines().map(str::trim).filter(|l| !l.is_empty());
    let after_rarity: Vec<&str> = lines
        .by_ref()
        .skip_while(|l| !l.to_lowercase().starts_with("rarity:"))
        .skip(1)
        .take(2)
        .take_while(|l| !l.starts_with("---"))
        .collect();
    if after_rarity.is_empty() {
        "an item written out by hand".into()
    } else {
        after_rarity.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_items_title_is_its_name_and_base() {
        let text =
            "Item Class: Rings\nRarity: Rare\nDoom Loop\nRuby Ring\n--------\n+80 to maximum Life";
        assert_eq!(title(text), "Doom Loop, Ruby Ring");
        assert_eq!(title("Rarity: Normal\nRuby Ring\n--------"), "Ruby Ring");
        assert_eq!(title("+80 to maximum Life"), "an item written out by hand");
    }

    #[test]
    fn words_are_looked_for_each_by_itself() {
        let w = Words::new(Some("Poison  damage"));
        assert!(w.fit("20% increased DAMAGE with Poison"));
        assert!(!w.fit("Poison"));
        assert!(Words::new(None).fit("") && !Words::new(None).any());
    }
}
