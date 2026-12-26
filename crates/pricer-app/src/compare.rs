//! `poe2-pricer compare`: a build and named variants of it (each a list of
//! PoB edits, as `pob-edit` takes them, and optionally its own rotation),
//! worked out side by side by Path of Building: chosen stats and the skill
//! rotation's DPS (single target and pack), each variant's deltas against
//! the base.
//!
//! Why it exists (Ches, 2026-12-19): variants such as "trap in weapon set 2"
//! used to be compared by copying the build file, editing the copy with
//! `pob-edit --save`, running `rotation` on each copy, and deleting the
//! copies' backups from the cache afterwards. The command line is used only
//! by agents (Ches uses the overlay's windows), so this is built for them:
//! JSON in (`--variants FILE|-`), JSON out (`--json`), deltas worked out,
//! and nothing left behind to clean up.
//!
//! How it leaves the real build alone: the build's text (its plan, the
//! edits not saved, included, as every other window sees it) is written to
//! a scratch file in a temporary folder, removed when the command ends.
//! PoB's helper loads that file, in "scratch" mode ([`Calc::scratch`]): no
//! edit is ever kept as a plan on disk, and nothing is saved, so no backup
//! is made either. Each variant starts from the base afresh
//! ([`Calc::reload`]): variants never see each other's edits. The kept
//! rotations file is read, never written.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result};
use pricer_core::Config;
use pricer_core::pob::{CalcBuild, Change, SkillAt, dps_number};
use pricer_core::rotation::{Rotation, Step};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::pob_calc::Calc;
use crate::rotation::Overrides;

/// The key the headline DPS (the build's own DPS stat, whatever PoB calls
/// it for the skill: `CombinedDPS`, `FullDPS`...) is reported under. A
/// fixed name rather than PoB's, so a variant that changes which stat PoB
/// leads with (another main skill) still lines up with the base.
pub const DPS_KEY: &str = "dps";

/// The stats shown when none are asked for: the headline DPS and the
/// three numbers survival is judged by in the optimizer.
const DEFAULT_STATS: [&str; 3] = ["Life", "EnergyShield", "TotalEHP"];

pub struct Request {
    pub config: Config,
    pub cache_dir: PathBuf,
    pub file: Option<PathBuf>,
    /// The skill PoB's numbers are for, by name (none: the config's).
    pub skill: Option<String>,
    /// `NAME=JSON`: the JSON a list of changes, or a variant object.
    pub variants: Vec<String>,
    /// A JSON file (or `-`, standard input) with a list of variants.
    pub variants_file: Option<PathBuf>,
    /// PoB output keys to report (none: [`DEFAULT_STATS`]).
    pub stats: Vec<String>,
    /// Every top-level number PoB has, too.
    pub all_stats: bool,
    /// The base rotation's steps (none: the build's kept rotation).
    pub steps: Vec<String>,
    /// Which kept rotation (none: the picked one).
    pub name: Option<String>,
    pub overrides: Overrides,
    /// Leave the rotation out (only PoB's stats).
    pub no_rotation: bool,
    /// The base is the build as saved, its plan (edits not saved) left out.
    pub saved: bool,
    pub json: bool,
}

/// One variant as given: its edits, and its own rotation settings, which
/// replace the base's for it (a trap variant puts the trap in the steps).
/// Unknown fields are refused: an agent's typo (`"change"`) would
/// otherwise silently compare the base with itself.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VariantSpec {
    pub name: String,
    #[serde(default)]
    pub changes: Vec<Change>,
    /// The rotation's steps for this variant, as `rotation --step` takes
    /// them (none: the base rotation's).
    #[serde(default)]
    pub steps: Option<Vec<String>>,
    #[serde(default)]
    pub filler: Option<String>,
    #[serde(default)]
    pub filler_unpoisoned: Option<String>,
    #[serde(default)]
    pub wait: bool,
    #[serde(default)]
    pub pack: Option<u32>,
    /// As `rotation --layout`.
    #[serde(default)]
    pub layout: Option<String>,
    #[serde(default)]
    pub no_triggers: bool,
    /// A number, or `"all"`.
    #[serde(default)]
    pub serpent_targets: Option<Value>,
    /// As `rotation --kills`: a life, `"pob"` or `"off"`.
    #[serde(default)]
    pub kills: Option<Value>,
    /// As `rotation --tough`: a multiple of the others' life, or `"off"`.
    #[serde(default)]
    pub tough: Option<Value>,
    /// As `rotation --enemy`.
    #[serde(default)]
    pub enemy: Option<String>,
    /// As `rotation --fight`: seconds, or `"off"`.
    #[serde(default)]
    pub fight: Option<Value>,
    /// As `rotation --opener`: the traps, `"off"` or `"on"`.
    #[serde(default)]
    pub opener: Option<String>,
}

impl VariantSpec {
    fn overrides(&self) -> Overrides {
        Overrides {
            filler: self.filler.clone(),
            filler_unpoisoned: self.filler_unpoisoned.clone(),
            wait: self.wait,
            pack: self.pack,
            layout: self.layout.clone(),
            no_triggers: self.no_triggers,
            serpent_targets: self.serpent_targets.as_ref().map(|v| match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            }),
            kills: self.kills.as_ref().map(|v| match v {
                Value::String(s) => s.clone(),
                Value::Bool(true) => "pob".into(),
                Value::Bool(false) => "off".into(),
                other => other.to_string(),
            }),
            tough: self.tough.as_ref().map(|v| match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            }),
            enemy: self.enemy.clone(),
            fight: self.fight.as_ref().map(|v| match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            }),
            opener: self.opener.clone(),
        }
    }
}

/// `NAME=JSON` from `--variant`: the JSON is a list of changes, or one
/// variant object (its `name` then may be left out: NAME gives it).
pub fn parse_variant_arg(arg: &str) -> Result<VariantSpec> {
    let (name, json) = arg
        .split_once('=')
        .with_context(|| format!("--variant {arg:?}: NAME=JSON, e.g. trap=[{{\"kind\":...}}]"))?;
    let name = name.trim();
    if name.is_empty() {
        anyhow::bail!("--variant {arg:?}: give it a name before the =");
    }
    let value: Value =
        serde_json::from_str(json.trim()).with_context(|| format!("--variant {name}: not JSON"))?;
    let spec = match value {
        Value::Array(_) => VariantSpec {
            name: name.to_owned(),
            changes: serde_json::from_value(value)
                .with_context(|| format!("--variant {name}: its changes"))?,
            steps: None,
            filler: None,
            filler_unpoisoned: None,
            wait: false,
            pack: None,
            layout: None,
            no_triggers: false,
            serpent_targets: None,
            kills: None,
            tough: None,
            enemy: None,
            fight: None,
            opener: None,
        },
        Value::Object(mut map) => {
            map.entry("name")
                .or_insert_with(|| Value::String(name.to_owned()));
            serde_json::from_value(Value::Object(map))
                .with_context(|| format!("--variant {name}"))?
        }
        _ => anyhow::bail!("--variant {name}: a list of changes, or a variant object"),
    };
    Ok(spec)
}

/// A variants file: a list of variant objects, or an object with a
/// `variants` list (room for more settings later without breaking files).
pub fn parse_variants_file(text: &str) -> Result<Vec<VariantSpec>> {
    // Parsed as a Value first, each variant on its own, so a bad
    // variant's error names it (an untagged enum of the two shapes would
    // only say "did not match any variant").
    let value: Value = serde_json::from_str(text).context("the variants file isn't JSON")?;
    let list = match &value {
        Value::Array(list) => list.clone(),
        Value::Object(map) => match map.get("variants") {
            Some(Value::Array(list)) => list.clone(),
            _ => anyhow::bail!("the variants file: a list of variants, or {{\"variants\": [...]}}"),
        },
        _ => anyhow::bail!("the variants file: a list of variants"),
    };
    let mut out = Vec::new();
    for (i, v) in list.into_iter().enumerate() {
        let label = v["name"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| format!("#{}", i + 1));
        out.push(
            serde_json::from_value::<VariantSpec>(v)
                .with_context(|| format!("the variant {label}"))?,
        );
    }
    Ok(out)
}

/// A number and its change from the base.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Delta {
    /// Variant minus base.
    pub abs: f64,
    /// Percent of the base (none: the base is 0).
    pub pct: Option<f64>,
}

pub fn delta(base: f64, now: f64) -> Delta {
    Delta {
        abs: now - base,
        pct: (base.abs() > f64::EPSILON).then(|| (now - base) / base.abs() * 100.0),
    }
}

/// The rotation's outcome for one variant, the numbers an agent compares.
#[derive(Debug, Clone, Default, Serialize)]
pub struct RotationOut {
    /// The steps, as `rotation` labels them (`Shroud -> Viper Strike+ambush`).
    pub label: String,
    pub dps: Option<f64>,
    pub pack: u32,
    pub pack_dps: Option<f64>,
    pub first_cycle_dps: Option<f64>,
    pub cycle_seconds: Option<f64>,
    /// Counted over a fight of about so many seconds (`fight`), and what
    /// the DPS comes to in the long run instead.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fight_seconds: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub long_dps: Option<f64>,
    /// The same fight without the traps set before it (`opener`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub no_opener_dps: Option<f64>,
    /// The DPS with each kind of those traps thrown first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub opener_first: Vec<(String, f64)>,
    /// When the enemies die (`kills`): seconds to kill a whole pack, and
    /// Plague Bursts a pack.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pack_seconds: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bursts_per_pack: Option<f64>,
    /// With a tough enemy (`tough`): seconds from its pack standing to
    /// its death.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tough_seconds: Option<f64>,
    /// On a pack: the same rotation's DPS on its main enemy alone, and
    /// (enemies dying) seconds to kill it alone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub one_target_dps: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub one_target_seconds: Option<f64>,
    /// Why there's no outcome (a step naming a skill the variant lacks...).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

/// One variant worked out.
#[derive(Debug, Clone, Default, Serialize)]
pub struct VariantOut {
    pub name: String,
    pub changes: Vec<Change>,
    /// Why it couldn't be worked out (a change PoB refused...): the rest
    /// of it is then empty.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The stat PoB's headline DPS is (`CombinedDPS`...).
    pub dps_stat: Option<String>,
    /// The skill the numbers are for.
    pub skill: Option<String>,
    /// The stats by key ([`DPS_KEY`] for the headline DPS).
    pub values: BTreeMap<String, Value>,
    /// Against the base: every number that differs (none for the base).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub deltas: BTreeMap<String, Delta>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotation: Option<RotationOut>,
    /// `dps` and `pack_dps` against the base's rotation.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub rotation_deltas: BTreeMap<String, Delta>,
    /// PoB's lines for what each change did, in order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub edit_lines: Vec<String>,
}

/// The whole answer.
#[derive(Debug, Clone, Serialize)]
pub struct Compared {
    pub build: String,
    /// The build's plan (edits not saved) was part of the base.
    pub plan: bool,
    /// The stat keys asked for, in order ([`DPS_KEY`] first).
    pub stats: Vec<String>,
    /// The base first, then each variant as given.
    pub variants: Vec<VariantOut>,
}

pub fn run(req: Request) -> Result<ExitCode> {
    // Everything read and checked before PoB starts: a typo costs nothing.
    let mut specs = Vec::new();
    if let Some(file) = &req.variants_file {
        let text = if file.as_os_str() == "-" {
            std::io::read_to_string(std::io::stdin()).context("reading the variants from stdin")?
        } else {
            std::fs::read_to_string(file).with_context(|| format!("reading {}", file.display()))?
        };
        specs.extend(parse_variants_file(&text)?);
    }
    for arg in &req.variants {
        specs.push(parse_variant_arg(arg)?);
    }
    check_names(&specs)?;
    let path = crate::trader::build_path(req.file.as_deref())?;
    let path = std::path::absolute(&path).unwrap_or(path);
    let calc_dir = req.cache_dir.join("pob-calc");

    let rotations = if req.no_rotation {
        None
    } else {
        Some(base_rotation(&req, &path)?)
    };
    // Each variant's rotation, checked now (a filler not among its steps).
    let mut variant_rotations = Vec::new();
    for spec in &specs {
        variant_rotations.push(match &rotations {
            Some(base) => Some(
                variant_rotation(base, spec)
                    .with_context(|| format!("the variant {}", spec.name))?,
            ),
            None => None,
        });
    }

    // The scratch copy: the build as every window sees it (its plan
    // included), in a folder of its own that goes when `scratch` drops.
    let plan_text = (!req.saved)
        .then(|| crate::pob_calc::plan_text(&calc_dir, &path))
        .flatten();
    let plan = plan_text.is_some();
    let xml = match plan_text {
        Some(x) => x,
        None => {
            std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?
        }
    };
    let scratch = tempfile::Builder::new()
        .prefix("poe2-pricer-compare-")
        .tempdir()
        .context("making a scratch folder")?;
    // The same file name, so PoB names the build as it does the real one.
    let copy = scratch
        .path()
        .join(path.file_name().unwrap_or("build.xml".as_ref()));
    std::fs::write(&copy, &xml).with_context(|| format!("writing {}", copy.display()))?;

    let stats: Vec<String> = if req.stats.is_empty() {
        DEFAULT_STATS.iter().map(|s| (*s).to_owned()).collect()
    } else {
        req.stats.clone()
    };
    let skill = req
        .skill
        .clone()
        .unwrap_or_else(|| req.config.pob_skill.clone());
    let dir = crate::pob_calc::resolve(&req.cache_dir)?;
    let start = || -> Result<Calc> {
        let mut calc = Calc::start(&dir, &calc_dir)?;
        calc.scratch();
        calc.copy_of(&path);
        Ok(calc)
    };
    let mut calc = start()?;

    let mut outs = Vec::new();
    let base_spec = VariantSpec {
        name: "base".into(),
        changes: Vec::new(),
        steps: None,
        filler: None,
        filler_unpoisoned: None,
        wait: false,
        pack: None,
        layout: None,
        no_triggers: false,
        serpent_targets: None,
        kills: None,
        tough: None,
        enemy: None,
        fight: None,
        opener: None,
    };
    let all =
        std::iter::once((&base_spec, rotations.clone())).chain(specs.iter().zip(variant_rotations));
    for (spec, rotation) in all {
        // A helper that stopped (PoB crashed on the last variant) is
        // started again: one bad variant mustn't sink the rest.
        if !calc.alive() {
            calc = start()?;
        }
        let out = match work_variant(
            &mut calc,
            &copy,
            spec,
            rotation.as_ref(),
            &skill,
            &stats,
            req.all_stats,
        ) {
            Ok(o) => o,
            Err(e) => VariantOut {
                name: spec.name.clone(),
                changes: spec.changes.clone(),
                error: Some(format!("{e:#}")),
                ..VariantOut::default()
            },
        };
        outs.push(out);
    }
    fill_deltas(&mut outs);
    let failed = outs.iter().any(|o| o.error.is_some());
    let mut keys = vec![DPS_KEY.to_owned()];
    keys.extend(stats);
    let compared = Compared {
        build: path.display().to_string(),
        plan,
        stats: keys,
        variants: outs,
    };
    if req.json {
        println!("{}", serde_json::to_string_pretty(&compared)?);
    } else {
        print!("{}", report(&compared, req.all_stats));
    }
    drop(calc);
    // Removed here rather than on drop so a failure to remove is seen
    // (in the log): the folder is the system's temp, so it isn't lost.
    if let Err(e) = scratch.close() {
        tracing::warn!(error = %e, "removing the scratch folder");
    }
    Ok(if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

/// Names must be unique and not `base` (the base's own row): `--json`'s
/// readers find variants by name.
fn check_names(specs: &[VariantSpec]) -> Result<()> {
    if specs.is_empty() {
        anyhow::bail!(
            "no variants: give --variant NAME=JSON (a list of pob-edit changes) or --variants FILE"
        );
    }
    let mut seen = std::collections::HashSet::new();
    for s in specs {
        let name = s.name.trim();
        if name.is_empty() {
            anyhow::bail!("a variant has no name");
        }
        if name.eq_ignore_ascii_case("base") {
            anyhow::bail!("\"base\" is the build itself: name the variant something else");
        }
        if !seen.insert(name.to_owned()) {
            anyhow::bail!("two variants are named {name:?}");
        }
    }
    Ok(())
}

/// The base rotation: the steps given, or the build's kept one (the
/// picked one, or `--name`), with the command line's settings put on it.
/// An empty rotation (none kept, none given) means stats only.
fn base_rotation(req: &Request, path: &Path) -> Result<Rotation> {
    let mut kept = crate::rotation::read_kept(&crate::rotation::store(&req.cache_dir));
    let key = crate::rotation::build_key(path);
    if let Some(name) = req.name.as_deref().map(str::trim) {
        // Picked in memory only: the kept file is never written here.
        let names = kept.names(&key);
        if names.first().map(String::as_str) != Some(name) && !kept.pick(&key, name) {
            anyhow::bail!(
                "this build has no rotation named {name:?}; its rotations: {}",
                names.join(", ")
            );
        }
    }
    let mut rotation = kept.builds.get(&key).cloned().unwrap_or_default();
    if !req.steps.is_empty() {
        rotation.steps = parse_steps(&req.steps)?;
        // The kept fillers may not be among the new steps.
        rotation.filler = None;
        rotation.filler_unpoisoned = None;
    }
    req.overrides.apply(&mut rotation)?;
    Ok(rotation)
}

/// A variant's rotation: the base's, its steps replaced when it gives
/// them, then its own settings.
fn variant_rotation(base: &Rotation, spec: &VariantSpec) -> Result<Rotation> {
    let mut rotation = base.clone();
    if let Some(steps) = &spec.steps {
        rotation.steps = parse_steps(steps)?;
        // The base's fillers are kept when they're still among the steps
        // (a trap step added before the same VS/Bite filler is the usual
        // variant); dropped when not, rather than refusing the variant.
        if let Some(f) = &rotation.filler
            && !rotation.steps.iter().any(|s| s.skill == *f)
        {
            rotation.filler = None;
        }
        if let Some(f) = &rotation.filler_unpoisoned
            && !rotation.steps.iter().any(|s| s.skill == *f)
        {
            rotation.filler_unpoisoned = None;
        }
    }
    spec.overrides().apply(&mut rotation)?;
    Ok(rotation)
}

fn parse_steps(specs: &[String]) -> Result<Vec<Step>> {
    specs
        .iter()
        .map(|s| Step::parse(s).map_err(anyhow::Error::msg))
        .collect()
}

/// The skill by name in `build` (none: the build's own main skill). Looked
/// up again after the edits: adding or removing a group moves skills.
fn main_of(build: &CalcBuild, skill: &str) -> Option<SkillAt> {
    build.skill_named(skill)
}

fn work_variant(
    calc: &mut Calc,
    copy: &Path,
    spec: &VariantSpec,
    rotation: Option<&Rotation>,
    skill: &str,
    stats: &[String],
    all: bool,
) -> Result<VariantOut> {
    let mut build = calc.reload(copy)?.clone();
    let mut edit_lines = Vec::new();
    for change in &spec.changes {
        let main = main_of(&build, skill);
        let edited = calc.edit(change, main).with_context(|| {
            format!(
                "the change {}",
                serde_json::to_string(change).unwrap_or_default()
            )
        })?;
        edit_lines.extend(edited.lines.iter().map(|l| l.text.clone()));
        build = edited.build;
    }
    let main = main_of(&build, skill);
    let (facts, mut values) = calc.output(stats, all, main)?;
    if let Some(dps) = facts.dps {
        values.insert(DPS_KEY.to_owned(), Value::from(dps));
    }
    let rotation = match rotation {
        Some(r) if !r.steps.is_empty() => {
            let worked = calc.work_rotation(&facts, r, main)?;
            let label = r
                .steps
                .iter()
                .map(Step::label)
                .collect::<Vec<_>>()
                .join(" -> ");
            Some(match &worked.result {
                Some(res) => RotationOut {
                    label,
                    dps: Some(res.dps),
                    pack: res.pack,
                    pack_dps: Some(res.pack_dps),
                    first_cycle_dps: Some(res.first_cycle_dps),
                    cycle_seconds: Some(res.cycle_seconds),
                    fight_seconds: res.fight.map(|f| f.seconds),
                    long_dps: res.fight.and_then(|f| f.long_dps),
                    no_opener_dps: res.fight.and_then(|f| f.no_opener_dps),
                    opener_first: res.opener_first.clone(),
                    pack_seconds: res.kills.as_ref().and_then(|k| k.pack_seconds),
                    bursts_per_pack: res.kills.as_ref().and_then(|k| k.bursts_per_pack),
                    tough_seconds: res.kills.as_ref().and_then(|k| k.tough_seconds),
                    one_target_dps: res.one_target.as_ref().map(|o| o.dps),
                    one_target_seconds: res.one_target.as_ref().and_then(|o| o.seconds),
                    problem: None,
                    notes: res.notes.clone(),
                },
                None => RotationOut {
                    label,
                    pack: r.pack(),
                    problem: Some(
                        worked
                            .problem
                            .clone()
                            .unwrap_or_else(|| "nothing worked out".into()),
                    ),
                    ..RotationOut::default()
                },
            })
        }
        _ => None,
    };
    Ok(VariantOut {
        name: spec.name.clone(),
        changes: spec.changes.clone(),
        error: None,
        dps_stat: facts.dps_stat.clone(),
        skill: facts.main_name().map(str::to_owned),
        values,
        deltas: BTreeMap::new(),
        rotation,
        rotation_deltas: BTreeMap::new(),
        edit_lines,
    })
}

/// Each variant's deltas against the base (the first): every number that
/// differs, and the rotation's single-target and pack DPS.
pub fn fill_deltas(outs: &mut [VariantOut]) {
    let Some((base, rest)) = outs.split_first_mut() else {
        return;
    };
    if base.error.is_some() {
        return;
    }
    for v in rest.iter_mut().filter(|v| v.error.is_none()) {
        for (key, now) in &v.values {
            if let (Some(b), Some(n)) = (base.values.get(key).and_then(Value::as_f64), now.as_f64())
                && (n - b).abs() > 1e-9 * b.abs().max(1.0)
            {
                v.deltas.insert(key.clone(), delta(b, n));
            }
        }
        if let (Some(br), Some(vr)) = (&base.rotation, &v.rotation) {
            if let (Some(b), Some(n)) = (br.dps, vr.dps) {
                v.rotation_deltas.insert("dps".into(), delta(b, n));
            }
            if let (Some(b), Some(n)) = (br.pack_dps, vr.pack_dps) {
                v.rotation_deltas.insert("pack_dps".into(), delta(b, n));
            }
            if let (Some(b), Some(n)) = (br.pack_seconds, vr.pack_seconds) {
                v.rotation_deltas.insert("pack_seconds".into(), delta(b, n));
            }
        }
    }
}

/// `12,345 (+5.3%)`. `base` is the first column's value: without one there
/// is no change to work out, which isn't the same as no change.
fn cell(value: Option<f64>, d: Option<&Delta>, is_base: bool, base: Option<f64>) -> String {
    let Some(v) = value else {
        return "-".into();
    };
    let shown = number(v);
    match (is_base, d.and_then(|d| d.pct)) {
        (true, _) => shown,
        (false, Some(p)) => format!("{shown} ({p:+.1}%)"),
        (false, None) if d.is_some() || base.is_none() => format!("{shown} (new)"),
        (false, None) => format!("{shown} (=)"),
    }
}

/// PoB's way with big numbers (dps_number), decimals kept for small ones
/// (a resistance, a speed).
fn number(v: f64) -> String {
    if v.abs() >= 1000.0 {
        dps_number(v)
    } else if v.fract().abs() < 1e-9 {
        format!("{v:.0}")
    } else {
        format!("{v:.2}")
    }
}

/// The comparison as a table: a row per stat, a column per variant.
pub fn report(c: &Compared, all: bool) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "build: {}{}",
        c.build,
        if c.plan {
            " (with its plan: edits not saved)"
        } else {
            ""
        }
    );
    let ok: Vec<&VariantOut> = c.variants.iter().filter(|v| v.error.is_none()).collect();
    let mut rows: Vec<(String, Vec<String>)> = Vec::new();
    // The stats asked for, then (with --all-stats) every other one some
    // variant changed: the full list would be hundreds of rows.
    let mut keys: Vec<String> = c.stats.clone();
    if all {
        let mut moved: Vec<String> = ok
            .iter()
            .flat_map(|v| v.deltas.keys().cloned())
            .filter(|k| !keys.contains(k))
            .collect();
        moved.sort();
        moved.dedup();
        keys.extend(moved);
    }
    for key in &keys {
        let label = if key == DPS_KEY {
            let stat = ok
                .first()
                .and_then(|v| v.dps_stat.clone())
                .unwrap_or_default();
            format!("DPS ({stat})")
        } else {
            key.clone()
        };
        let cells = ok
            .iter()
            .enumerate()
            .map(|(i, v)| match v.values.get(key) {
                Some(Value::Bool(b)) => b.to_string(),
                val => cell(
                    val.and_then(Value::as_f64),
                    v.deltas.get(key),
                    i == 0,
                    ok[0].values.get(key).and_then(Value::as_f64),
                ),
            })
            .collect();
        rows.push((label, cells));
    }
    if ok.iter().any(|v| v.rotation.is_some()) {
        let pack = ok
            .iter()
            .filter_map(|v| v.rotation.as_ref().map(|r| r.pack))
            .max()
            .unwrap_or(1);
        let base = ok[0].rotation.as_ref();
        let mut single = Vec::new();
        let mut packs = Vec::new();
        for (i, v) in ok.iter().enumerate() {
            let r = v.rotation.as_ref();
            single.push(cell(
                r.and_then(|r| r.dps),
                v.rotation_deltas.get("dps"),
                i == 0,
                base.and_then(|r| r.dps),
            ));
            packs.push(cell(
                r.and_then(|r| r.pack_dps),
                v.rotation_deltas.get("pack_dps"),
                i == 0,
                base.and_then(|r| r.pack_dps),
            ));
        }
        rows.push(("rotation DPS".into(), single));
        if pack > 1 {
            rows.push((format!("rotation DPS, pack of {pack}"), packs));
        }
        // When the enemies die: how long a pack takes (lower is better).
        if ok.iter().any(|v| {
            v.rotation
                .as_ref()
                .is_some_and(|r| r.pack_seconds.is_some())
        }) {
            let secs = ok
                .iter()
                .enumerate()
                .map(|(i, v)| {
                    cell(
                        v.rotation.as_ref().and_then(|r| r.pack_seconds),
                        v.rotation_deltas.get("pack_seconds"),
                        i == 0,
                        base.and_then(|r| r.pack_seconds),
                    )
                })
                .collect();
            rows.push((format!("seconds to kill a pack of {pack}"), secs));
        }
    }
    let label_w = rows
        .iter()
        .map(|(l, _)| l.chars().count())
        .max()
        .unwrap_or(4);
    let widths: Vec<usize> = ok
        .iter()
        .enumerate()
        .map(|(i, v)| {
            rows.iter()
                .map(|(_, c)| c[i].chars().count())
                .chain(std::iter::once(v.name.chars().count()))
                .max()
                .unwrap_or(4)
        })
        .collect();
    let _ = write!(out, "{:<label_w$}", "");
    for (v, w) in ok.iter().zip(&widths) {
        let _ = write!(out, "  {:>w$}", v.name);
    }
    out.push('\n');
    for (label, cells) in &rows {
        let _ = write!(out, "{label:<label_w$}");
        for (c, w) in cells.iter().zip(&widths) {
            let _ = write!(out, "  {c:>w$}");
        }
        out.push('\n');
    }
    for v in &c.variants {
        if let Some(e) = &v.error {
            let _ = writeln!(out, "{}: failed: {e}", v.name);
            continue;
        }
        if let Some(r) = &v.rotation {
            let _ = writeln!(out, "{} rotation: {}", v.name, r.label);
            if let Some(p) = &r.problem {
                let _ = writeln!(out, "  no outcome: {p}");
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On a clone of PoB's source (`POE2_PRICER_POB_DIR`, after `cargo
    /// build -p pricer-app` for the helper): a variant's edits show in its
    /// numbers, the next variant starts from the base again, and nothing
    /// is written: the build, no plan, no backup.
    #[test]
    #[ignore]
    fn variants_on_a_copy_of_pobs_source_leave_nothing_behind() {
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = crate::pob_calc::find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let calc_dir = cache.path().join("pob-calc");
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let build = cache.path().join("b.xml");
        std::fs::copy(&fixture, &build).unwrap();
        let before = std::fs::read(&build).unwrap();
        let mut calc = Calc::start(&pob, &calc_dir).unwrap();
        calc.scratch();
        let stats = vec!["Life".to_owned()];
        let base_spec = parse_variant_arg("base=[]").unwrap();
        let low = parse_variant_arg(r#"low=[{"kind":"level","level":40}]"#).unwrap();
        let rotation = rot(&["Fragmentation Rounds", "Crossbow Shot+x2"], None);
        let mut outs = Vec::new();
        for spec in [&base_spec, &low, &base_spec] {
            outs.push(
                work_variant(&mut calc, &build, spec, Some(&rotation), "", &stats, false).unwrap(),
            );
        }
        let life = |o: &VariantOut| o.values["Life"].as_f64().unwrap();
        assert!(life(&outs[1]) < life(&outs[0]));
        assert_eq!(
            life(&outs[2]),
            life(&outs[0]),
            "the base again after a variant"
        );
        assert!(outs[0].rotation.as_ref().unwrap().dps.unwrap() > 0.0);
        drop(calc);
        assert_eq!(std::fs::read(&build).unwrap(), before);
        assert!(!calc_dir.join("plans").exists(), "a plan was kept");
        assert!(!calc_dir.join("backups").exists(), "a backup was made");
    }

    #[test]
    fn a_variant_arg_is_a_list_of_changes_or_an_object() {
        let v = parse_variant_arg(r#"lvl90=[{"kind":"level","level":90}]"#).unwrap();
        assert_eq!(v.name, "lvl90");
        assert_eq!(v.changes, vec![Change::Level { level: 90 }]);
        assert!(v.steps.is_none());
        let v = parse_variant_arg(
            r#"trap={"changes":[{"kind":"add_gem","group":0,"name":"Poison Trap"}],"steps":["Poison Trap","Viper Strike"],"pack":5}"#,
        )
        .unwrap();
        assert_eq!(v.name, "trap");
        assert_eq!(v.changes.len(), 1);
        assert_eq!(v.steps.as_deref().map(<[String]>::len), Some(2));
        assert_eq!(v.pack, Some(5));
    }

    /// A typo in a field must fail, not compare the base with itself.
    #[test]
    fn an_unknown_field_is_refused() {
        let e = parse_variant_arg(r#"x={"change":[{"kind":"level","level":90}]}"#).unwrap_err();
        assert!(format!("{e:#}").contains("unknown field"), "{e:#}");
        let e = parse_variant_arg(r#"x=[{"kind":"levl","level":90}]"#).unwrap_err();
        assert!(format!("{e:#}").contains("changes"), "{e:#}");
        assert!(parse_variant_arg("no-equals").is_err());
        assert!(parse_variant_arg("=[]").is_err());
    }

    #[test]
    fn a_variants_file_is_a_list_or_wrapped_and_errors_name_the_variant() {
        let list =
            r#"[{"name":"a","changes":[]},{"name":"b","changes":[{"kind":"level","level":3}]}]"#;
        let v = parse_variants_file(list).unwrap();
        assert_eq!(v.len(), 2);
        let wrapped = format!(r#"{{"variants": {list}}}"#);
        assert_eq!(parse_variants_file(&wrapped).unwrap().len(), 2);
        let bad = r#"[{"name":"ok"},{"name":"broken","changes":[{"kind":"nope"}]}]"#;
        let e = parse_variants_file(bad).unwrap_err();
        assert!(format!("{e:#}").contains("broken"), "{e:#}");
    }

    #[test]
    fn names_are_unique_and_not_base() {
        let v = |n: &str| parse_variant_arg(&format!("{n}=[]")).unwrap();
        assert!(check_names(&[v("a"), v("b")]).is_ok());
        assert!(check_names(&[v("a"), v("a")]).is_err());
        assert!(check_names(&[v("Base")]).is_err());
        assert!(check_names(&[]).is_err());
    }

    fn rot(steps: &[&str], filler: Option<&str>) -> Rotation {
        Rotation {
            steps: steps.iter().map(|s| Step::parse(s).unwrap()).collect(),
            filler: filler.map(str::to_owned),
            ..Rotation::default()
        }
    }

    #[test]
    fn a_variants_steps_replace_the_bases_keeping_fillers_still_among_them() {
        let base = rot(
            &["Shroud", "Viper Strike", "Viper's Bite"],
            Some("Viper's Bite"),
        );
        let mut spec = parse_variant_arg(r#"t={"steps":["Poison Trap","Viper's Bite"]}"#).unwrap();
        let r = variant_rotation(&base, &spec).unwrap();
        assert_eq!(r.steps.len(), 2);
        assert_eq!(r.filler.as_deref(), Some("Viper's Bite"));
        spec.steps = Some(vec!["Poison Trap".into()]);
        let r = variant_rotation(&base, &spec).unwrap();
        assert_eq!(r.filler, None);
        // No steps of its own: the base's, its own pack on them.
        let spec = parse_variant_arg(r#"p={"pack":5}"#).unwrap();
        let r = variant_rotation(&base, &spec).unwrap();
        assert_eq!(r.steps.len(), 3);
        assert_eq!(r.pack, 5);
        // A filler that isn't a step is refused, before PoB starts.
        let spec = parse_variant_arg(r#"f={"filler":"Spark"}"#).unwrap();
        assert!(variant_rotation(&base, &spec).is_err());
    }

    fn out(name: &str, dps: f64, life: f64, rot: Option<(f64, f64)>) -> VariantOut {
        VariantOut {
            name: name.into(),
            dps_stat: Some("CombinedDPS".into()),
            values: BTreeMap::from([
                (DPS_KEY.to_owned(), Value::from(dps)),
                ("Life".to_owned(), Value::from(life)),
            ]),
            rotation: rot.map(|(d, p)| RotationOut {
                label: "A -> B".into(),
                dps: Some(d),
                pack: 5,
                pack_dps: Some(p),
                ..RotationOut::default()
            }),
            ..VariantOut::default()
        }
    }

    #[test]
    fn deltas_hold_what_changed_against_the_base() {
        let mut outs = vec![
            out("base", 1000.0, 500.0, Some((2000.0, 8000.0))),
            out("a", 1100.0, 500.0, Some((1800.0, 9000.0))),
            VariantOut {
                name: "broken".into(),
                error: Some("PoB said no".into()),
                ..VariantOut::default()
            },
        ];
        fill_deltas(&mut outs);
        assert!(outs[0].deltas.is_empty());
        let a = &outs[1];
        assert_eq!(a.deltas.len(), 1, "Life didn't change: {:?}", a.deltas);
        let d = a.deltas[DPS_KEY];
        assert!((d.abs - 100.0).abs() < 1e-9);
        assert!((d.pct.unwrap() - 10.0).abs() < 1e-9);
        assert!((a.rotation_deltas["dps"].pct.unwrap() + 10.0).abs() < 1e-9);
        assert!((a.rotation_deltas["pack_dps"].pct.unwrap() - 12.5).abs() < 1e-9);
        assert!(outs[2].deltas.is_empty());
        assert_eq!(delta(0.0, 5.0).pct, None);
    }

    /// A number the base has none of read "(=)" beside the base's "-"
    /// (audit of 2026-12-26).
    #[test]
    fn a_number_the_base_lacks_isnt_called_equal() {
        let mut outs = vec![
            out("base", 1000.0, 500.0, None),
            out("rotates", 1000.0, 500.0, Some((1800.0, 9000.0))),
        ];
        outs[0].rotation = None;
        fill_deltas(&mut outs);
        let c = Compared {
            build: "b.xml".into(),
            plan: false,
            stats: vec![DPS_KEY.into()],
            variants: outs,
        };
        let text = report(&c, false);
        let row = text.lines().find(|l| l.contains("rotation DPS")).unwrap();
        assert!(!row.contains("(=)"), "{text}");
        assert!(row.contains("(new)"), "{text}");
    }

    #[test]
    fn the_report_is_a_table_with_deltas_and_failures_below() {
        let mut outs = vec![
            out("base", 1000.0, 500.0, Some((2000.0, 8000.0))),
            out("trap", 1100.0, 500.0, Some((1800.0, 9000.0))),
            VariantOut {
                name: "broken".into(),
                error: Some("PoB said no".into()),
                ..VariantOut::default()
            },
        ];
        fill_deltas(&mut outs);
        let c = Compared {
            build: "b.xml".into(),
            plan: false,
            stats: vec![DPS_KEY.into(), "Life".into()],
            variants: outs,
        };
        let text = report(&c, false);
        assert!(text.contains("DPS (CombinedDPS)"), "{text}");
        assert!(text.contains("1,100 (+10.0%)"), "{text}");
        assert!(text.contains("500 (=)"), "{text}");
        assert!(text.contains("rotation DPS, pack of 5"), "{text}");
        assert!(text.contains("9,000 (+12.5%)"), "{text}");
        assert!(text.contains("broken: failed: PoB said no"), "{text}");
        // The JSON keeps every field an agent reads.
        let json = serde_json::to_value(&c).unwrap();
        assert_eq!(json["variants"][1]["deltas"]["dps"]["pct"], 10.0);
        assert_eq!(json["variants"][1]["rotation"]["pack_dps"], 9000.0);
        assert_eq!(json["variants"][2]["error"], "PoB said no");
    }
}
