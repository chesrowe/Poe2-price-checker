//! What the app asks of the helper ([`Job`], [`TraderAsk`]) and what comes
//! back ([`TraderAnswer`]).

use super::*;

/// The bit set in the id of a job the crafting simulator asks: its jobs
/// and the panel's don't replace each other.
pub const CRAFT: u64 = 1 << 63;

/// The bit set in the id of a Trader's job: each is kept (one a slot, or
/// a step of one), none replaces another.
pub const TRADER: u64 = 1 << 62;

/// One thing for the helper to do: load the build, and answer for the item
/// (none: only get PoB started and the build loaded, ahead of a check).
pub struct Job {
    /// Who asks: the panel's check id, or [`CRAFT`] and the simulator's
    /// count.
    pub id: u64,
    pub calc_dir: PathBuf,
    pub build: PathBuf,
    pub item: Option<String>,
    /// The skill PoB's numbers are for, by name (`pob_skill`); empty, or
    /// one the build doesn't have: the build's own main skill.
    pub skill: String,
    /// A Trader's job instead of an item's (its id has [`TRADER`] set).
    pub trader: Option<TraderAsk>,
}

impl Job {
    /// The app's cache (the helper's folder is in it).
    pub(super) fn cache_dir(&self) -> &Path {
        self.calc_dir.parent().unwrap_or(&self.calc_dir)
    }

    /// Whether it tries something on the build hundreds of times over, most
    /// often each over a whole skill rotation: minutes for PoB.
    pub(super) fn is_ranking(&self) -> bool {
        matches!(self.trader, Some(TraderAsk::Passives { .. }))
    }

    /// Whether it takes PoB more than a second or two: the jobs any quick
    /// one goes ahead of ([`next_job`]).
    pub(super) fn is_long(&self) -> bool {
        self.is_ranking()
            || matches!(
                self.trader,
                Some(
                    TraderAsk::Rotation(_)
                        | TraderAsk::Query { .. }
                        | TraderAsk::Uniques { .. }
                        | TraderAsk::Score { .. }
                )
            )
    }

    /// The PoB this job runs on, to tell a change (the app's copy switched
    /// to another version); empty with none yet.
    pub(super) fn install(&self) -> String {
        resolve(self.cache_dir())
            .map(|d| d.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

/// A search's result to compare with the build it was found on.
#[derive(Debug, Clone, PartialEq)]
pub struct CompareAsk {
    pub result: PlannerBuild,
    /// The skill the search went by (none: the one picked in the app), and
    /// weapon set 2's, when it searched both sets.
    pub skill: Option<String>,
    pub second: Option<String>,
}

/// What the Trader asks the helper.
#[derive(Debug, Clone)]
pub enum TraderAsk {
    /// The build's slots and the stats a search can weigh, in a weapon set
    /// (none: the one the build has in use).
    Info {
        weapon_set: Option<u8>,
    },
    /// PoB's weighted search for a slot.
    Query {
        slot: String,
        options: SearchOptions,
    },
    /// PoB's uniques that help most in a slot (of these kinds, for a
    /// weapon slot; none: the kind worn), without the ones in `skip`.
    Uniques {
        slot: String,
        kinds: Vec<String>,
        skip: Vec<String>,
        options: SearchOptions,
    },
    /// PoB's scores for listings in a slot.
    Score {
        slot: String,
        items: Vec<String>,
        options: SearchOptions,
    },
    /// A listing put in the build, and the build saved.
    Equip {
        slot: String,
        item: String,
    },
    /// The passives within this many points, and what each gives (the
    /// Next passives window's).
    Passives {
        depth: u32,
        /// Each passive's skill rotation DPS too (Rank by "Skill rotation
        /// DPS", or node power by it): slower, one PoB pass per step.
        rotation: bool,
        /// With `rotation`: which of the build's kept rotations, by name
        /// (none, or a name it no longer has: the Skill rotation window's
        /// picked one).
        rotation_name: Option<String>,
        /// With `rotation`: which small passives' too (the list shows
        /// them, or the tree glows by it).
        small: SmallRotation,
    },
    /// PoB's sidebar (the Character window's).
    Sheet,
    /// The build in a map with a waystone's mods (the panel's waystone
    /// check): one run for each set of changes (`map_effect::Asked::runs`).
    MapEffect(Vec<pricer_core::map_effect::Knobs>),
    /// The facts the Check-up window judges.
    Checkup,
    /// PoB's Calcs tab (the Calcs window's).
    Calcs,
    /// The skill rotation worked out (the Skill rotation window's).
    Rotation(pricer_core::rotation::Rotation),
    /// PoB's Configuration tab (the Configuration window's).
    Config,
    /// PoB's Skills tab: socket groups, gems, every gem it knows.
    Skills,
    /// PoB's Items tab: slots, the build's items.
    Items,
    /// PoB's tooltip for one of the build's items (worn in `slot`).
    ItemTooltip {
        id: u32,
        slot: Option<String>,
    },
    /// PoB's unique database or base lists, found (`Calc::item_db`).
    ItemDb {
        kind: String,
        find: String,
        kind_of: Option<String>,
    },
    /// PoB's tooltip for an item not in the build.
    NewItemTooltip(NewItem),
    /// The mods PoB's "Add modifier..." offers for an item's text.
    ItemMods {
        item: String,
    },
    /// What PoB lets go in the item's sockets; `id` the build's item it
    /// is (its own sockets not counted against socketables' limits).
    ItemRunes {
        item: String,
        id: Option<u32>,
    },
    /// The item's text as PoB writes it again.
    RewriteItem {
        item: String,
    },
    /// What the item can be anointed with.
    ItemAnoints {
        item: String,
    },
    /// The item's text anointed with a notable (`None`: the anoint off).
    AnointItem {
        item: String,
        notable: Option<String>,
    },
    /// The item's text with one of those mods added.
    AddItemMod {
        item: String,
        source: String,
        id: String,
    },
    /// PoB's Notes tab.
    Notes,
    /// PoB's build code for the build (plan included).
    BuildCode,
    /// The build (plan included) written as a PoE2 Build Planner file to
    /// the game's folder, named `name` (default: the build's name).
    Planner {
        name: Option<String>,
    },
    /// A search's result written there; the build and its plan stay as
    /// they are.
    PlannerBuild(Box<PlannerBuild>),
    /// A search's result against the build it was found on.
    Compare(Box<CompareAsk>),
    /// A search's result in the order to buy it.
    NextBuys(Box<NextBuysAsk>),
    /// PoB's passive tree: every node and link.
    Tree,
    /// What the build allocates.
    TreeAlloc,
    /// PoB's tooltip for a passive.
    NodeTooltip {
        id: u32,
        /// What it does to a skill rotation's DPS too, when the tree is
        /// ranked by one: its name ("": the Skill rotation window's pick).
        rotation: Option<String>,
    },
    /// A Configuration option set and kept (saved, or in the open plan).
    SetConfig(pricer_core::pob::Change),
    /// PoB's breakdown of a Calcs tab cell, by where it sits.
    CalcBreakdown {
        at: [u32; 4],
    },
    /// PoB's breakdown of a sidebar stat (by its key), for an actor.
    Breakdown {
        key: String,
        actor: Option<String>,
    },
    /// One change to the build in memory (a plan, until saved).
    Edit(pricer_core::pob::Change),
    Undo,
    Redo,
    /// The plan written to the build's file (`anyway`: over a file saved
    /// meanwhile).
    Save {
        anyway: bool,
    },
    /// The plan dropped: the build as its file has it.
    DropPlan,
    /// The goals and passive points the build has, for the optimizer.
    OptimizeFacts,
}

impl TraderAsk {
    /// Which window asked, for the log.
    pub fn what(&self) -> &'static str {
        match self {
            TraderAsk::Passives { .. } => "Next passives",
            TraderAsk::Sheet | TraderAsk::Breakdown { .. } => "Character",
            TraderAsk::MapEffect(_) => "Waystone check",
            TraderAsk::Checkup => "Check-up",
            TraderAsk::Calcs | TraderAsk::CalcBreakdown { .. } => "Calcs",
            TraderAsk::Rotation(_) => "Skill rotation",
            TraderAsk::Config | TraderAsk::SetConfig(_) => "Configuration",
            TraderAsk::Skills => "Skills",
            TraderAsk::OptimizeFacts => "Optimizer",
            TraderAsk::Items
            | TraderAsk::ItemTooltip { .. }
            | TraderAsk::ItemDb { .. }
            | TraderAsk::NewItemTooltip(_)
            | TraderAsk::ItemMods { .. }
            | TraderAsk::ItemRunes { .. }
            | TraderAsk::RewriteItem { .. }
            | TraderAsk::ItemAnoints { .. }
            | TraderAsk::AnointItem { .. }
            | TraderAsk::AddItemMod { .. } => "Items",
            TraderAsk::Notes
            | TraderAsk::BuildCode
            | TraderAsk::Planner { .. }
            | TraderAsk::PlannerBuild(_) => "Build",
            TraderAsk::Compare(_) => "Compare with my build",
            TraderAsk::NextBuys(_) => "Next buys",
            TraderAsk::Tree | TraderAsk::TreeAlloc | TraderAsk::NodeTooltip { .. } => {
                "Passive tree"
            }
            TraderAsk::Edit(_)
            | TraderAsk::Undo
            | TraderAsk::Redo
            | TraderAsk::Save { .. }
            | TraderAsk::DropPlan => "the build's plan",
            _ => "Trader",
        }
    }
}

#[derive(Debug, Clone)]
pub enum TraderAnswer {
    Info(TraderInfo),
    Query(Value),
    Uniques(Vec<UniquePick>),
    Scores(Vec<Score>),
    Passives(PassivesInfo),
    Sheet(SheetInfo),
    Breakdown(Breakdown),
    MapEffect(Box<pricer_core::map_effect::Answer>),
    Checkup(Box<checkup::Facts>),
    Calcs(CalcsInfo),
    Rotation(Box<pricer_core::rotation::RotationWorked>),
    Config(ConfigInfo),
    Skills(SkillsInfo),
    Items(ItemsInfo),
    ItemTooltip(Vec<String>),
    ItemDb(ItemDb),
    NewItemTooltip(Vec<String>),
    ItemMods(ItemMods),
    ItemRunes(ItemRunes),
    ItemAnoints(ItemAnoints),
    /// An item's text, as PoB writes it.
    ItemText(String),
    Notes(NotesInfo),
    BuildCode(String),
    /// The build written for the in-game planner: where, and what's in it.
    Planner(crate::planner::Sent),
    /// A search's result beside the build.
    Compared(Box<pricer_core::build_compare::BuildCompare>),
    /// The order to buy a result in: more than one answer to an ask, each
    /// with the steps settled so far, until one that isn't `working`.
    NextBuys(Box<pricer_core::next_buys::NextBuys>),
    Tree(Box<TreeLayout>),
    TreeAlloc(Box<TreeAlloc>),
    NodeTooltip(NodeTip),
    /// A Configuration option set: the build after it; the backup when
    /// it was saved (not when it joined an open plan).
    Configured {
        edited: Edited,
        backup: Option<PathBuf>,
    },
    /// Saved; the build's old text kept here.
    Equipped {
        backup: PathBuf,
    },
    /// An edit, undo or redo done: the build's facts after it.
    Edited(Edited),
    /// The plan saved; the build's old text kept here.
    Saved {
        backup: PathBuf,
    },
    /// The plan dropped: the build's facts as its file has them.
    Dropped(CalcBuild),
    Optimized(Box<pricer_core::optimize::OptimizeInfo>),
}
