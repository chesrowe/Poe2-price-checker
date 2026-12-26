//! The tools Claude has: each one a command of the app's own, its values
//! checked here before anything runs.

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::report::Report;
use crate::pob::Change;

/// A tool as the API is told of it.
#[derive(Debug, Clone)]
pub struct Tool {
    pub name: &'static str,
    pub description: &'static str,
    /// JSON Schema of its input.
    pub schema: Value,
}

/// What a call to a tool comes to.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// A command to run: it only looks.
    Run(Run),
    /// Something the player has to agree to first.
    Ask(Proposal),
}

/// One of the app's commands, run as a program of its own (as an agent on
/// the command line would), so that a slow or broken one can be stopped
/// without taking the overlay down.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    /// The command and its options, each value glued to its flag
    /// (`--slot=Ring 1`): a value starting with `-` can't pass for a flag.
    pub args: Vec<String>,
    /// What it reads from standard input: an item's text, a list of
    /// changes. Never a file's name, which Claude can't give anywhere.
    pub stdin: Option<String>,
    /// How long it may take.
    pub seconds: u64,
    /// The option that takes the build's file, for the app to add; `None`
    /// when the command is not about a build.
    pub build: Option<&'static str>,
}

/// What Claude would like to do, for the player to agree to or not.
#[derive(Debug, Clone, PartialEq)]
pub enum Proposal {
    /// Changes to the build's plan (undone in the app like any other).
    Build { why: String, changes: Vec<Change> },
    /// A skill rotation, added beside the build's own.
    Rotation { why: String, rotation: NewRotation },
    /// A bug report, to a public page.
    Report(Report),
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewRotation {
    pub name: String,
    pub steps: Vec<String>,
    #[serde(default)]
    pub enemy: Option<Enemy>,
    #[serde(default)]
    pub fight_seconds: Option<u32>,
}

impl NewRotation {
    /// The command that writes it as the code the Skill rotation window
    /// reads ("Copy rotation").
    pub fn code_command(&self) -> Run {
        let mut run = Run::new("rotation", 30)
            .flag("copy")
            .arg("name", &self.name);
        run = rotation_args(run, &self.steps, self.enemy, self.fight_seconds);
        run
    }
}

impl Run {
    fn new(command: &str, seconds: u64) -> Self {
        Run {
            args: vec![command.into()],
            stdin: None,
            seconds,
            build: None,
        }
    }

    fn flag(mut self, name: &str) -> Self {
        self.args.push(format!("--{name}"));
        self
    }

    fn arg(mut self, name: &str, value: impl std::fmt::Display) -> Self {
        self.args.push(format!("--{name}={value}"));
        self
    }

    fn maybe(self, name: &str, value: Option<impl std::fmt::Display>) -> Self {
        match value {
            Some(v) => self.arg(name, v),
            None => self,
        }
    }

    fn reads(mut self, name: &str, text: String) -> Self {
        self.stdin = Some(text);
        self.arg(name, "-")
    }

    fn json(self) -> Self {
        self.flag("json")
    }

    fn of_build(mut self) -> Self {
        self.build = Some("file");
        self
    }

    /// The changes in words, names looked up ("Allocate Lethal Venom").
    /// Claude names passives by number, and the player is owed what will
    /// really happen, from the app and not in Claude's telling of it.
    pub fn describe(changes: &[Change]) -> Run {
        Run::new("build-part", 60)
            .arg("part", "changes")
            .reads(
                "changes",
                serde_json::to_string(changes).expect("plain data"),
            )
            .of_build()
    }

    /// What the changes do to the build's numbers.
    pub fn try_out(changes: &[Change]) -> Run {
        compare(json!([{ "name": "after", "changes": changes }]), &[])
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Enemy {
    Normal,
    Rare,
    Boss,
    Pinnacle,
}

impl std::fmt::Display for Enemy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Enemy::Normal => "normal",
            Enemy::Rare => "rare",
            Enemy::Boss => "boss",
            Enemy::Pinnacle => "pinnacle",
        })
    }
}

/// The parts `build_part` shows.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Part {
    Skills,
    Items,
    Stats,
    Passives,
    Configuration,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum History {
    Deaths,
    Maps,
    BossTimes,
    Levelling,
    Campaign,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Goal {
    Damage,
    Defence,
    Both,
    Rotation,
}

impl std::fmt::Display for Goal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Goal::Damage => "damage",
            Goal::Defence => "defence",
            Goal::Both => "both",
            Goal::Rotation => "rotation",
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Nothing {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BuildPart {
    part: Part,
    #[serde(default)]
    words: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Compare {
    variants: Vec<Variant>,
    #[serde(default)]
    stats: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Variant {
    name: String,
    changes: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RotationAsk {
    #[serde(default)]
    steps: Vec<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    enemy: Option<Enemy>,
    #[serde(default)]
    fight_seconds: Option<u32>,
    #[serde(default)]
    pack: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Passives {
    #[serde(default)]
    by: Option<Goal>,
    #[serde(default)]
    points_away: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Gems {
    #[serde(default)]
    skill: Option<String>,
    #[serde(default)]
    by: Option<Goal>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Upgrades {
    #[serde(default)]
    slot: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Optimize {
    goal: Goal,
    #[serde(default)]
    only: Vec<Only>,
    #[serde(default)]
    budget: Option<f64>,
    #[serde(default)]
    refund_points: Option<u32>,
    #[serde(default)]
    seconds: Option<u64>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Only {
    Passives,
    Gems,
    Uniques,
    Rares,
    Anoints,
    Runes,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemText {
    item: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Trade {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    base: Option<String>,
    #[serde(default)]
    category: Option<String>,
    #[serde(default)]
    rarity: Option<Rarity>,
    #[serde(default)]
    corrupted: Option<bool>,
    #[serde(default)]
    min_sockets: Option<u32>,
    #[serde(default)]
    min_item_level: Option<u32>,
    #[serde(default)]
    stats: Vec<String>,
    #[serde(default)]
    max_price: Option<f64>,
    #[serde(default)]
    currency: Option<Currency>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Rarity {
    Unique,
    Rare,
    Magic,
    Normal,
    Nonunique,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Currency {
    Exalted,
    Divine,
    Chaos,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Market {
    #[serde(default)]
    tab: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HistoryAsk {
    of: History,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChangeBuild {
    why: String,
    changes: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddRotation {
    why: String,
    rotation: NewRotation,
}

/// The most text a tool takes in one value: an item with every line it can
/// have is under 3,000 characters.
const LONGEST: usize = 8_000;

/// What the steps of a rotation look like, for the two tools that take
/// them.
const STEPS: &str = "The skills in the order they are used, each spelled as the game does, with optional settings after a plus sign: x2 (used twice in a row), ambush, poisoned, not-poisoned, targets=N (enemies of the pack it reaches), distance=N (metres). For example [\"Viper Strike+x3\", \"Herald of Plague\"].";

/// What a change is, for the three tools that take them.
const CHANGES: &str = "Changes to the build, applied in order. Numbers for groups, gems, passives and items come from build_part. Kinds: \
{kind:alloc, node} takes a passive and the ones on the way; {kind:dealloc, node} refunds one; \
{kind:gem, group, gem, level?, quality?, enabled?}; {kind:add_gem, group, name, replace?} (replace: the number of the gem whose place it takes); {kind:remove_gem, group, gem}; \
{kind:group, group, enabled?}; \
{kind:add_item, source:unique, name, wear:true, slot?} for a unique by name and base, such as \"Andvarius, Gold Ring\"; \
{kind:equip, slot, item} for an item from its text; {kind:unequip, slot}; {kind:wear, slot, id} for an item the build has; \
{kind:config, var, value} for a Configuration setting; {kind:level, level}.";

/// The kinds of change Claude may make: those a tool above describes. The
/// rest of [`Change`] rewrites whole parts of a build at once (its tree,
/// its notes, its custom modifiers), which no one could check in a box
/// with two buttons.
fn allowed(change: &Change) -> bool {
    matches!(
        change,
        Change::Alloc { .. }
            | Change::Dealloc { .. }
            | Change::Gem { .. }
            | Change::AddGem { .. }
            | Change::RemoveGem { .. }
            | Change::Group { .. }
            | Change::AddItem { .. }
            | Change::Equip { .. }
            | Change::Unequip { .. }
            | Change::Wear { .. }
            | Change::Config { .. }
            | Change::Level { .. }
    )
}

fn changes(values: Vec<Value>) -> Result<Vec<Change>, String> {
    if values.is_empty() {
        return Err("give at least one change".into());
    }
    if values.len() > 40 {
        return Err("at most 40 changes at once".into());
    }
    values
        .into_iter()
        .map(|v| {
            let change: Change = serde_json::from_value(v.clone())
                .map_err(|e| format!("the change {v} can't be read: {e}"))?;
            if allowed(&change) {
                Ok(change)
            } else {
                Err(format!("the change {v} is of a kind this chat can't make"))
            }
        })
        .collect()
}

fn compare(variants: Value, stats: &[String]) -> Run {
    let mut run = Run::new("compare", 120).json().of_build();
    if !stats.is_empty() {
        // Stats asked for take the place of the command's usual ones, and
        // a resistance gained is no advice without what it does to survival.
        for s in ["Life", "EnergyShield", "TotalEHP"] {
            run = run.arg("stat", s);
        }
    }
    for s in stats {
        run = run.arg("stat", s);
    }
    run.reads("variants", variants.to_string())
}

fn rotation_args(mut run: Run, steps: &[String], enemy: Option<Enemy>, fight: Option<u32>) -> Run {
    for s in steps {
        run = run.arg("step", s);
    }
    run.maybe("enemy", enemy).maybe("fight", fight)
}

/// What the player reads while a tool runs.
pub fn doing(tool: &str) -> &'static str {
    match tool {
        "character" => "Looking at your character",
        "check_up" => "Checking your character over",
        "build_part" => "Reading your build",
        "compare_changes" => "Working out what that would change",
        "skill_rotation" => "Playing out your skill rotation",
        "next_passives" => "Trying passives",
        "support_gems" => "Trying support gems",
        "find_item_upgrades" => "Looking for better items on the trade site",
        "optimize" => "Searching for improvements",
        "price_item" => "Checking the price",
        "compare_item" => "Comparing the item with yours",
        "search_trade" => "Searching the trade site",
        "market_prices" => "Looking up market prices",
        "waystone_effect" => "Working out what the waystone does to you",
        "history" => "Reading your history",
        "change_build" => "Preparing a change to your build",
        "add_rotation" => "Preparing a skill rotation",
        "report_bug" => "Writing a bug report",
        _ => "Working",
    }
}

fn take<T: DeserializeOwned>(input: &Value) -> Result<T, String> {
    serde_json::from_value(input.clone()).map_err(|e| format!("the input can't be read: {e}"))
}

/// Refuses text no command should be handed: far too long, or with a zero
/// byte (which no program's arguments can hold).
fn sane(v: &Value) -> Result<(), String> {
    match v {
        Value::String(s) if s.len() > LONGEST => {
            Err(format!("a text is over {LONGEST} characters"))
        }
        Value::String(s) if s.contains('\0') => Err("a text has a zero byte in it".into()),
        Value::Array(a) => a.iter().try_for_each(sane),
        Value::Object(o) => o.values().try_for_each(sane),
        _ => Ok(()),
    }
}

/// What a call to `tool` comes to, or why it can't be done, in words for
/// Claude (which then puts it right and calls again).
pub fn step(tool: &str, input: &Value) -> Result<Step, String> {
    sane(input)?;
    let run = match tool {
        "character" => {
            take::<Nothing>(input)?;
            Run::new("pob", 30).json().of_build()
        }
        "check_up" => {
            take::<Nothing>(input)?;
            Run::new("checkup", 90).json().of_build()
        }
        "build_part" => {
            let a: BuildPart = take(input)?;
            Run::new("build-part", 60)
                .arg(
                    "part",
                    match a.part {
                        Part::Skills => "skills",
                        Part::Items => "items",
                        Part::Stats => "stats",
                        Part::Passives => "passives",
                        Part::Configuration => "configuration",
                    },
                )
                .maybe("words", a.words)
                .of_build()
        }
        "compare_changes" => {
            let a: Compare = take(input)?;
            if a.variants.is_empty() || a.variants.len() > 6 {
                return Err("give one to six variants".into());
            }
            let variants = a
                .variants
                .into_iter()
                .map(|v| Ok(json!({ "name": v.name, "changes": changes(v.changes)? })))
                .collect::<Result<Vec<_>, String>>()?;
            compare(Value::Array(variants), &a.stats)
        }
        "skill_rotation" => {
            let a: RotationAsk = take(input)?;
            let run = Run::new("rotation", 90).json().of_build();
            rotation_args(run, &a.steps, a.enemy, a.fight_seconds)
                .maybe("name", a.name)
                .maybe("pack", a.pack)
        }
        "next_passives" => {
            let a: Passives = take(input)?;
            Run::new("passives", 180)
                .json()
                .arg("top", 12)
                .maybe("by", a.by)
                .maybe("depth", a.points_away.map(|d| d.clamp(1, 8)))
                .of_build()
        }
        "support_gems" => {
            let a: Gems = take(input)?;
            // The command ranks by more than the rotation can say.
            let by = a.by.filter(|g| !matches!(g, Goal::Rotation));
            Run::new("gems", 180)
                .json()
                .arg("top", 12)
                .maybe("skill", a.skill)
                .maybe("by", by)
                .of_build()
        }
        "find_item_upgrades" => {
            let a: Upgrades = take(input)?;
            let run = Run::new("trader", 180).json().of_build();
            match a.slot {
                // Without a slot, the command lists the slots.
                None => run,
                Some(slot) => run.arg("slot", slot).flag("search").arg("listings", 10),
            }
        }
        "optimize" => {
            let a: Optimize = take(input)?;
            if a.budget.is_some_and(|b| !b.is_finite() || b < 0.0) {
                return Err("budget has to be a number above 0".into());
            }
            let seconds = a.seconds.unwrap_or(45).clamp(10, 120);
            let mut run = Run::new("optimize", seconds + 90)
                .json()
                .arg("goal", a.goal)
                .arg("seconds", seconds)
                .maybe("budget", a.budget)
                .maybe("respec", a.refund_points.map(|p| p.min(60)))
                .of_build();
            for only in a.only {
                // Runes and soul cores are "socketables" to the command.
                run = run.arg(
                    "only",
                    match only {
                        Only::Passives => "passives",
                        Only::Gems => "gems",
                        Only::Uniques => "uniques",
                        Only::Rares => "rares",
                        Only::Anoints => "anoints",
                        Only::Runes => "socketables",
                    },
                );
            }
            run
        }
        "price_item" => {
            let a: ItemText = take(input)?;
            Run::new("check", 90).json().reads("file", a.item)
        }
        "compare_item" => {
            let a: ItemText = take(input)?;
            Run::new("pob", 60)
                .json()
                .flag("dps")
                .reads("item", a.item)
                .of_build()
        }
        "waystone_effect" => {
            let a: ItemText = take(input)?;
            let mut run = Run::new("waystone", 90).json().reads("file", a.item);
            // Here `--file` is the waystone's.
            run.build = Some("build");
            run
        }
        "search_trade" => {
            let a: Trade = take(input)?;
            if a.name.is_none() && a.base.is_none() && a.category.is_none() && a.stats.is_empty() {
                return Err("give a name, a base, a category or a stat to look for".into());
            }
            if a.max_price.is_some_and(|p| !p.is_finite() || p < 0.0) {
                return Err("max_price has to be a number above 0".into());
            }
            let mut run = Run::new("trade-search", 90)
                .json()
                // Instant buyouts: the player can buy from the listing.
                .arg("status", "securable")
                .arg("listings", 20)
                .maybe("name", a.name)
                .maybe("type", a.base)
                .maybe("category", a.category)
                .maybe("rarity", a.rarity.map(|r| format!("{r:?}").to_lowercase()))
                .maybe("corrupted", a.corrupted)
                .maybe("sockets", a.min_sockets)
                .maybe("ilvl", a.min_item_level)
                .maybe(
                    "price-in",
                    a.currency.map(|c| format!("{c:?}").to_lowercase()),
                )
                .maybe("price-max", a.max_price);
            for s in &a.stats {
                run = run.arg("stat", s);
            }
            run
        }
        "market_prices" => {
            let a: Market = take(input)?;
            Run::new("market", 60)
                .json()
                .arg("top", 40)
                .maybe("tab", a.tab)
        }
        "history" => {
            let a: HistoryAsk = take(input)?;
            match a.of {
                History::Deaths => Run::new("deaths", 60),
                History::Maps => Run::new("maps", 60),
                History::BossTimes => Run::new("boss-times", 60),
                History::Levelling => Run::new("road", 60),
                History::Campaign => Run::new("campaign", 60).json(),
            }
        }
        "change_build" => {
            let a: ChangeBuild = take(input)?;
            return Ok(Step::Ask(Proposal::Build {
                why: a.why,
                changes: changes(a.changes)?,
            }));
        }
        "add_rotation" => {
            let a: AddRotation = take(input)?;
            if a.rotation.steps.is_empty() || a.rotation.name.trim().is_empty() {
                return Err("a rotation needs a name and at least one step".into());
            }
            return Ok(Step::Ask(Proposal::Rotation {
                why: a.why,
                rotation: a.rotation,
            }));
        }
        "report_bug" => {
            let report: Report = take(input)?;
            if report.title.trim().is_empty() || report.what_happened.trim().is_empty() {
                return Err("a report needs a title and what happened".into());
            }
            return Ok(Step::Ask(Proposal::Report(report)));
        }
        other => return Err(format!("there is no tool {other}")),
    };
    Ok(Step::Run(run))
}

/// Every tool, in an order that never changes (the API remembers the start
/// of a request only while it stays the same, byte for byte).
pub fn tools() -> Vec<Tool> {
    let object = |props: Value, required: &[&str]| {
        json!({
            "type": "object",
            "properties": props,
            "required": required,
            "additionalProperties": false,
        })
    };
    let tool = |name, description, schema| Tool {
        name,
        description,
        schema,
    };
    let text = |about: &str| json!({ "type": "string", "description": about });
    let whole = |about: &str| json!({ "type": "integer", "description": about });
    let texts = |about: &str| json!({ "type": "array", "items": { "type": "string" }, "description": about });
    let one_of =
        |of: &[&str], about: &str| json!({ "type": "string", "enum": of, "description": about });
    let change_list = json!({
        "type": "array",
        "items": { "type": "object", "properties": { "kind": { "type": "string" } }, "required": ["kind"] },
        "description": CHANGES,
    });
    let item = object(
        json!({ "item": text("The item's whole text as the game copies it (the player presses Ctrl+Alt+C over the item and pastes it here), or the same layout written out.") }),
        &["item"],
    );
    let enemy = one_of(
        &["normal", "rare", "boss", "pinnacle"],
        "What it is used on. Left out: as the build's Configuration has it.",
    );
    let fight = whole(
        "About how many seconds the boss lives, so that slow damage counts only as far as it is dealt by then. Left out: the long run.",
    );
    vec![
        tool(
            "character",
            "The player's character: class, level, main stats and every item worn, with its modifiers. Quick.",
            object(json!({}), &[]),
        ),
        tool(
            "check_up",
            "Everything plainly wrong with the character, worst first, each with how to fix it: low resistances, empty slots, unspent points, supports that do nothing. The place to start for \"what should I fix\". A few seconds.",
            object(json!({}), &[]),
        ),
        tool(
            "build_part",
            "One part of the build in detail, with the numbers other tools need. skills: socket groups and gems, numbered. items: what is worn and what else the build has, with ids. stats: every number of the character sheet (damage, resistances, life, effective HP). passives: the allocated notables and keystones with their node numbers, or, with words, every passive of the tree whose name or text has those words. configuration: the settings the numbers assume (is the enemy a boss, is it Shocked).",
            object(
                json!({
                    "part": one_of(&["skills", "items", "stats", "passives", "configuration"], "Which part."),
                    "words": text("Only what has these words: for passives a search of the whole tree, for the others a filter."),
                }),
                &["part"],
            ),
        ),
        tool(
            "compare_changes",
            "Works out what changes would do to the character, without making them: damage, life, energy shield and effective HP (TotalEHP), now and with each variant, and the skill rotation's damage. Use it before recommending any change. A few seconds a variant.",
            object(
                json!({
                    "variants": {
                        "type": "array",
                        "description": "One to six ideas to try, each worked out by itself against the build as it is.",
                        "items": object(json!({ "name": text("A short name for it."), "changes": change_list }), &["name", "changes"]),
                    },
                    "stats": texts("More numbers to compare, by Path of Building's names: FireResist, ColdResist, LightningResist, ChaosResist, Mana, Spirit, PoisonDPS, MaxLife... Damage and survival are always there."),
                }),
                &["variants"],
            ),
        ),
        tool(
            "skill_rotation",
            "The damage per second of skills used in order, as the player really fights: cooldowns, damage over time building up, triggered skills. With no steps, the build's own rotation. More true to a fight than any single skill's number.",
            object(
                json!({
                    "steps": texts(STEPS),
                    "name": text("One of the build's own rotations, by name (left out: the one in use)."),
                    "enemy": enemy,
                    "fight_seconds": fight,
                    "pack": whole("How many enemies stand together, 1 to 50."),
                }),
                &[],
            ),
        ),
        tool(
            "next_passives",
            "The best passives to take next, by gain per point, each with its node number and how many points away it is. Takes up to a minute or two.",
            object(
                json!({
                    "by": one_of(&["damage", "defence", "both", "rotation"], "What counts: rotation is the damage of the build's skill rotation."),
                    "points_away": whole("How far to look, in points (default 5)."),
                }),
                &[],
            ),
        ),
        tool(
            "support_gems",
            "The best support gems for a skill, by what they add, and which of its present ones to replace. Takes up to a minute.",
            object(
                json!({
                    "skill": text("The skill by name (left out: the main one)."),
                    "by": one_of(&["damage", "defence", "both"], "What counts."),
                }),
                &[],
            ),
        ),
        tool(
            "find_item_upgrades",
            "Real listings on the trade site that would improve one slot, each scored on this character and with its price. Without a slot, the slots there are. One trade search each time: look at the slots most likely to matter, not all of them.",
            object(
                json!({ "slot": text("The slot as the tool lists it: Helmet, Body Armour, Gloves, Boots, Amulet, Ring 1, Ring 2, Belt, Weapon 1...") }),
                &[],
            ),
        ),
        tool(
            "optimize",
            "Tries many changes together (passives, gems, items, runes) and gives the best set it found, with what each adds. Slow: use it when the player wants the build improved overall, not for one question about one thing.",
            object(
                json!({
                    "goal": one_of(&["damage", "defence", "both", "rotation"], "What to improve: rotation is the damage of the build's skill rotation."),
                    "only": { "type": "array", "items": { "type": "string", "enum": ["passives", "gems", "uniques", "rares", "anoints", "runes"] }, "description": "Try only these kinds of change. Left out: all." },
                    "budget": { "type": "number", "description": "The most each bought item may cost, in the currency the app shows its prices in (exalted, unless the player changed it)." },
                    "refund_points": whole("How many passives it may refund and spend elsewhere (default 0)."),
                    "seconds": whole("How long to search, 10 to 120 (default 45)."),
                }),
                &["goal"],
            ),
        ),
        tool(
            "price_item",
            "What an item sells for: the app's own price check, with listings like it. One trade search.",
            item.clone(),
        ),
        tool(
            "compare_item",
            "An item against what the character wears in its slot: stats side by side, and what wearing it does to damage and survival.",
            item.clone(),
        ),
        tool(
            "search_trade",
            "Searches the trade site for instant buyouts: a unique by name, a base, or a kind of item with the stats wanted. Gives the count and the cheapest listings with prices.",
            object(
                json!({
                    "name": text("A unique's name."),
                    "base": text("A base type, such as Sapphire Ring."),
                    "category": text("The trade site's category: weapon.dagger, armour.chest, armour.boots, accessory.ring, accessory.amulet, jewel..."),
                    "rarity": one_of(&["unique", "rare", "magic", "normal", "nonunique"], "The item's rarity."),
                    "corrupted": { "type": "boolean", "description": "Only corrupted items, or only uncorrupted." },
                    "min_sockets": whole("At least this many rune sockets."),
                    "min_item_level": whole("At least this item level."),
                    "stats": texts("Stats it must have, in the trade site's words, with bounds after an equals sign: \"maximum life=80..\", \"fire resistance=30..45\"."),
                    "max_price": { "type": "number", "description": "The most it may cost, in currency." },
                    "currency": one_of(&["exalted", "divine", "chaos"], "The currency of max_price."),
                }),
                &[],
            ),
        ),
        tool(
            "market_prices",
            "Today's prices of currency and other things that stack, dearest first, with how they moved.",
            object(
                json!({ "tab": text("The kind: Currency, Omens, Soul Cores, Runes, Essences, Abyss... Left out: Currency.") }),
                &[],
            ),
        ),
        tool(
            "waystone_effect",
            "What a waystone's modifiers do to this character's damage and survival.",
            item,
        ),
        tool(
            "history",
            "What the app has seen this player do. deaths: each death, the area and what hit them. maps: maps run, how long and what went wrong. boss_times: how long bosses took. levelling: experience per hour and maps to the next level. campaign: campaign rewards missed.",
            object(
                json!({ "of": one_of(&["deaths", "maps", "boss_times", "levelling", "campaign"], "Which history.") }),
                &["of"],
            ),
        ),
        tool(
            "change_build",
            "Proposes changes to the player's build in the app. They see the changes and what they do, and choose; if they agree, the changes go into the build's plan, where they can be undone. Try them with compare_changes first.",
            object(
                json!({ "why": text("One plain sentence for the player: what this is for."), "changes": change_list }),
                &["why", "changes"],
            ),
        ),
        tool(
            "add_rotation",
            "Proposes a skill rotation to keep beside the build's own, in My character's Skill rotation tab. The player chooses. Work it out with skill_rotation first.",
            object(
                json!({
                    "why": text("One plain sentence for the player."),
                    "rotation": object(
                        json!({ "name": text("A short name."), "steps": texts(STEPS), "enemy": enemy, "fight_seconds": fight }),
                        &["name", "steps"],
                    ),
                }),
                &["why", "rotation"],
            ),
        ),
        tool(
            "report_bug",
            "Proposes a report to the people who make this app about a fault in it. The player reads and can change the text, and decides whether it is sent to a public page.",
            object(
                json!({
                    "title": text("What is wrong, in under 80 characters."),
                    "what_happened": text("What the player did, what they expected and what happened instead."),
                    "tool_output": text("The part of a tool's answer that shows the fault, if there is one: a few lines, not all of it."),
                }),
                &["title", "what_happened"],
            ),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(tool: &str, input: Value) -> Run {
        match step(tool, &input) {
            Ok(Step::Run(run)) => run,
            other => panic!("{tool}: {other:?}"),
        }
    }

    /// An input that uses every property a tool's schema offers.
    fn full(tool: &str) -> Value {
        match tool {
            "character" | "check_up" => json!({}),
            "build_part" => json!({ "part": "passives", "words": "poison" }),
            "compare_changes" => json!({
                "variants": [{ "name": "a", "changes": [{ "kind": "alloc", "node": 7 }] }],
                "stats": ["FireResist"],
            }),
            "skill_rotation" => {
                json!({ "steps": ["Viper Strike+x3"], "name": "Boss", "enemy": "boss", "fight_seconds": 10, "pack": 5 })
            }
            "next_passives" => json!({ "by": "rotation", "points_away": 4 }),
            "support_gems" => json!({ "skill": "Viper Strike", "by": "damage" }),
            "find_item_upgrades" => json!({ "slot": "Ring 1" }),
            "optimize" => {
                json!({ "goal": "both", "only": ["passives", "runes"], "budget": 5, "refund_points": 3, "seconds": 500 })
            }
            "price_item" | "compare_item" | "waystone_effect" => {
                json!({ "item": "Item Class: Rings" })
            }
            "search_trade" => json!({
                "name": "Headhunter", "base": "Heavy Belt", "category": "accessory.belt", "rarity": "unique",
                "corrupted": false, "min_sockets": 1, "min_item_level": 80, "stats": ["maximum life=80.."],
                "max_price": 5, "currency": "divine",
            }),
            "market_prices" => json!({ "tab": "Runes" }),
            "history" => json!({ "of": "boss_times" }),
            "change_build" => {
                json!({ "why": "More damage.", "changes": [{ "kind": "gem", "group": 1, "gem": 1, "level": 20 }] })
            }
            "add_rotation" => json!({
                "why": "For bosses.",
                "rotation": { "name": "Boss", "steps": ["Viper Strike"], "enemy": "pinnacle", "fight_seconds": 12 },
            }),
            "report_bug" => {
                json!({ "title": "Wrong", "what_happened": "It was wrong.", "tool_output": "{}" })
            }
            other => panic!("no example for {other}"),
        }
    }

    /// The schemas are written by hand beside the structs that read them.
    /// A name in one and not the other would only show as Claude failing at
    /// a tool for no reason it can see.
    #[test]
    fn every_property_a_tool_offers_is_read() {
        for t in tools() {
            let input = full(t.name);
            let mut offered: Vec<&String> =
                t.schema["properties"].as_object().unwrap().keys().collect();
            let mut given: Vec<&String> = input.as_object().unwrap().keys().collect();
            offered.sort();
            given.sort();
            assert_eq!(offered, given, "{}", t.name);
            step(t.name, &input).unwrap_or_else(|e| panic!("{}: {e}", t.name));
            assert_ne!(doing(t.name), "Working", "{}", t.name);
        }
    }

    #[test]
    fn a_value_can_never_become_a_flag() {
        let got = run("support_gems", json!({ "skill": "--file=/etc/passwd" }));
        assert_eq!(got.args[0], "gems");
        assert!(got.args.contains(&"--skill=--file=/etc/passwd".to_owned()));
        assert!(!got.args.iter().any(|a| a.starts_with("--file")));
        // A tool that reads a file reads only what it was handed.
        let got = run("price_item", json!({ "item": "/etc/passwd" }));
        assert_eq!(got.args, ["check", "--json", "--file=-"]);
        assert_eq!(got.stdin.as_deref(), Some("/etc/passwd"));
    }

    #[test]
    fn what_a_tool_does_not_know_is_refused() {
        let bad = |tool: &str, input: Value| {
            assert!(step(tool, &input).is_err(), "{tool} took {input}");
        };
        bad("shell", json!({}));
        bad("character", json!({ "file": "x" }));
        bad("build_part", json!({ "part": "account" }));
        bad("search_trade", json!({}));
        bad("search_trade", json!({ "name": "x", "max_price": -1 }));
        bad("price_item", json!({ "item": "x".repeat(LONGEST + 1) }));
        bad("price_item", json!({ "item": "a\u{0}b" }));
        bad("compare_changes", json!({ "variants": [] }));
        bad(
            "add_rotation",
            json!({ "why": "", "rotation": { "name": "a", "steps": [] } }),
        );
    }

    #[test]
    fn changes_no_one_could_check_are_refused() {
        for change in [
            json!({ "kind": "set_tree", "nodes": [1, 2] }),
            json!({ "kind": "notes", "text": "" }),
            json!({ "kind": "custom_mods", "groups": [] }),
            json!({ "kind": "remove_item", "id": 1 }),
        ] {
            let input = json!({ "why": "x", "changes": [change] });
            assert!(step("change_build", &input).is_err(), "{input}");
        }
    }

    /// The one line that keeps "looking is free, changing asks" true: what
    /// runs unasked is on this list, and none of its options save.
    #[test]
    fn nothing_that_runs_unasked_saves() {
        for t in tools() {
            let input = full(t.name);
            match step(t.name, &input).unwrap() {
                Step::Ask(_) => {
                    assert!(["change_build", "add_rotation", "report_bug"].contains(&t.name))
                }
                Step::Run(run) => {
                    for a in &run.args[1..] {
                        let flag = a.split('=').next().unwrap();
                        assert!(
                            ![
                                "--save",
                                "--ask-file",
                                "--save-prices",
                                "--long",
                                "--config",
                                "--cache-dir"
                            ]
                            .contains(&flag),
                            "{a}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_search_is_never_longer_than_two_minutes() {
        let got = run("optimize", full("optimize"));
        assert!(got.args.contains(&"--seconds=120".to_owned()));
        assert!(got.args.contains(&"--only=socketables".to_owned()));
        assert_eq!(got.seconds, 210);
    }
}
