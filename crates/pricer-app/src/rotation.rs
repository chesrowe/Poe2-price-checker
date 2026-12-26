//! `poe2-pricer rotation`: the skill rotation's damage from the command
//! line. Path of Building works out each step's skill under the step's
//! own settings (Ambushing, the enemy Poisoned), and the rotation is
//! played out over time (see [`pricer_core::rotation`]). Each build's
//! rotation is kept in the cache (`pob-calc/rotations.json`), shared with
//! the Skill rotation window. Nothing is changed in the build.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use pricer_core::Config;
use pricer_core::pob::dps_number;
use pricer_core::rotation::{FIGHT_RANGE, Kept, Rotation, RotationWorked, Step};

/// Where each build's rotation is kept.
pub fn store(cache_dir: &Path) -> PathBuf {
    cache_dir.join("pob-calc").join("rotations.json")
}

pub fn read_kept(path: &Path) -> Kept {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| Kept::read(&t))
        .unwrap_or_default()
}

/// Keeps every build's rotations: written whole or not at all (a file
/// beside it, renamed over it). A kept file that can't be read (a newer
/// app's, or damaged) is read as no rotations; before it is written over it
/// is set aside as `rotations.unreadable-<time>.json`, never lost: until
/// the 2026-12-18 audit it was written over in place with only the rotation
/// just changed, every other build's gone.
pub fn write_kept(path: &Path, kept: &Kept) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if let Ok(old) = std::fs::read_to_string(path)
        && Kept::read(&old).is_none()
    {
        let aside = crate::pob_calc::files::set_aside(path, "unreadable")?;
        tracing::warn!(kept = %aside.display(), "the rotations kept couldn't be read; set aside");
    }
    let text = serde_json::to_string_pretty(kept)?;
    crate::pob_calc::files::write_replacing(path, &text)
        .with_context(|| format!("writing {}", path.display()))
}

/// The key a build's rotation is kept under.
pub fn build_key(path: &Path) -> String {
    path.display().to_string()
}

pub struct Request {
    pub config: Config,
    pub cache_dir: PathBuf,
    pub file: Option<PathBuf>,
    /// The steps (`Step::parse`); none: the build's kept rotation.
    pub steps: Vec<String>,
    /// The skill used while a step waits for its cooldown (none: the last
    /// step's).
    pub filler: Option<String>,
    /// The skill used instead while the enemy isn't Poisoned (`none`:
    /// none, the filler whatever the poison).
    pub filler_unpoisoned: Option<String>,
    /// Wait out cooldowns instead.
    pub wait: bool,
    /// Enemies in the pack (none: as kept, else one).
    pub pack: Option<u32>,
    /// Where the enemies stand ([`Overrides::layout`]).
    pub layout: Option<String>,
    /// Leave out the skills the steps trigger by themselves.
    pub no_triggers: bool,
    /// Enemies Viper's Bite's serpent reaches: a number, or `all`.
    pub serpent_targets: Option<String>,
    /// The enemies die: `pob` (PoB's normal monster's life), a life, or
    /// `off` ([`Overrides::kills`]).
    pub kills: Option<String>,
    /// One enemy's life as a multiple of the others' ([`Overrides::tough`]).
    pub tough: Option<String>,
    /// The kind of enemy ([`Overrides::enemy`]).
    pub enemy: Option<String>,
    /// How long the fight lasts ([`Overrides::fight`]).
    pub fight: Option<String>,
    /// Traps set before the boss wakes ([`Overrides::opener`]).
    pub opener: Option<String>,
    /// Which of the build's rotations (none: the picked one). With steps
    /// and `save`, a name it hasn't yet makes a new one.
    pub name: Option<String>,
    /// Print the rotation as a code to send ([`Rotation::code`]), only.
    pub copy: bool,
    /// The rotation in this code ([`Rotation::from_code`]) instead of the
    /// build's; with `save`, added beside the build's.
    pub paste: Option<String>,
    /// Keep the steps given as the build's rotation (and pick `name`).
    pub save: bool,
    pub json: bool,
}

impl Request {
    /// The settings given, put on `rotation`.
    fn overrides(&self) -> Overrides {
        Overrides {
            filler: self.filler.clone(),
            filler_unpoisoned: self.filler_unpoisoned.clone(),
            wait: self.wait,
            pack: self.pack,
            layout: self.layout.clone(),
            no_triggers: self.no_triggers,
            serpent_targets: self.serpent_targets.clone(),
            kills: self.kills.clone(),
            tough: self.tough.clone(),
            enemy: self.enemy.clone(),
            fight: self.fight.clone(),
            opener: self.opener.clone(),
        }
    }

    /// The steps given, read.
    fn given_steps(&self) -> Result<Vec<Step>> {
        self.steps
            .iter()
            .map(|spec| Step::parse(spec).map_err(anyhow::Error::msg))
            .collect()
    }
}

/// `--copy`: the code of the steps given, or of the build's rotation (the
/// one named, else the picked one). Path of Building isn't started, and
/// steps given need no build either, so a rotation can be written for
/// someone else's build on a machine that has neither.
fn code(req: &Request) -> Result<String> {
    let name = req.name.as_deref().map(str::trim).unwrap_or_default();
    let mut rotation = if req.steps.is_empty() {
        let path = crate::trader::build_path(req.file.as_deref())?;
        let kept = read_kept(&store(&req.cache_dir));
        let key = build_key(&path);
        let names = kept.names(&key);
        // Kept::named falls back to the picked one: sending another
        // rotation than the one asked for would go unnoticed.
        if !name.is_empty() && !names.iter().any(|n| n == name) {
            anyhow::bail!(
                "this build has no rotation named {name:?}; its rotations: {}",
                names.join(", ")
            );
        }
        kept.named(&key, Some(name))
            .cloned()
            .context("no rotation is kept for this build: give its steps with --step")?
    } else {
        Rotation {
            name: name.to_owned(),
            steps: req.given_steps()?,
            ..Rotation::default()
        }
    };
    req.overrides().apply(&mut rotation)?;
    rotation
        .code()
        .map_err(|e| anyhow::anyhow!("this rotation can't be sent: {e}"))
}

pub fn run(req: Request) -> Result<()> {
    if req.copy {
        println!("{}", code(&req)?);
        return Ok(());
    }
    // Read before anything slow: a bad code is said at once.
    let pasted = match &req.paste {
        Some(text) => Some(Rotation::from_code(text)?),
        None => None,
    };
    let path = crate::trader::build_path(req.file.as_deref())?;
    let store = store(&req.cache_dir);
    let mut kept = read_kept(&store);
    let key = build_key(&path);
    let mut picked_other = false;
    let mut new_name = None;
    if let Some(name) = req.name.as_deref().map(str::trim) {
        let names = kept.names(&key);
        if name.is_empty() {
            anyhow::bail!("--name: give a name");
        }
        if names[0] == name {
            // Already the picked one.
        } else if kept.pick(&key, name) {
            picked_other = true;
        } else if req.steps.is_empty() {
            anyhow::bail!(
                "this build has no rotation named {name:?}; its rotations: {}",
                names.join(", ")
            );
        } else {
            new_name = Some(name.to_owned());
        }
    }
    let rotation = if let Some(r) = &pasted {
        r.clone()
    } else if req.steps.is_empty() {
        kept.builds.get(&key).cloned().unwrap_or_default()
    } else {
        let steps = req.given_steps()?;
        // A new name's steps start afresh; else the picked one keeps its name.
        let name = match &new_name {
            Some(n) => n.clone(),
            None => kept
                .builds
                .get(&key)
                .map(|r| r.name.clone())
                .unwrap_or_default(),
        };
        Rotation {
            name,
            steps,
            ..Rotation::default()
        }
    };
    let mut rotation = rotation;
    req.overrides().apply(&mut rotation)?;
    let dir = crate::pob_calc::resolve(&req.cache_dir)?;
    let mut calc = crate::pob_calc::Calc::start(&dir, &req.cache_dir.join("pob-calc"))?;
    let build = calc.load(&path)?.clone();
    if rotation.steps.is_empty() {
        let names: Vec<&str> = build.skills.iter().map(|s| s.name.as_str()).collect();
        anyhow::bail!(
            "no rotation is kept for this build: give its steps in order, e.g. \
             --step Shroud --step \"Viper Strike\" --step \"Viper's Bite+x2\"; its skills: {}",
            names.join(", ")
        );
    }
    let main = build.skill_named(&req.config.pob_skill);
    let worked = calc.work_rotation(&build, &rotation, main)?;
    let changed = !req.steps.is_empty()
        || req.filler.is_some()
        || req.filler_unpoisoned.is_some()
        || req.wait
        || req.pack.is_some()
        || req.layout.is_some()
        || req.serpent_targets.is_some()
        || req.kills.is_some()
        || req.tough.is_some()
        || req.enemy.is_some()
        || req.fight.is_some()
        || req.opener.is_some()
        || req.no_triggers;
    let changed = changed || picked_other || pasted.is_some();
    if req.save && pasted.is_some() {
        rotation.name = kept.add_pasted(&key, rotation.clone());
        write_kept(&store, &kept)?;
    } else if req.save && changed {
        if new_name.is_some() && kept.builds.contains_key(&key) {
            kept.add(&key);
        }
        kept.set_picked(&key, &rotation);
        write_kept(&store, &kept)?;
    }
    if req.json {
        println!("{}", serde_json::to_string_pretty(&worked)?);
        return Ok(());
    }
    print!("{}", report(&rotation, &worked));
    if req.save && changed {
        println!(
            "kept as this build's rotation {:?} ({})",
            rotation.shown_name(),
            store.display()
        );
    }
    Ok(())
}

/// The command line's changes to a rotation's settings, shared by
/// `rotation` and `compare` (which applies them to the kept rotation, or
/// to the steps given, of each variant).
#[derive(Debug, Clone, Default)]
pub struct Overrides {
    pub filler: Option<String>,
    /// `none`: no filler for an unpoisoned enemy.
    pub filler_unpoisoned: Option<String>,
    pub wait: bool,
    pub pack: Option<u32>,
    /// Where the enemies stand (`loose`, `clump`, `line`, `adds`, `boss`,
    /// `@spacing`; pricer_core::pack_layout::Layout::parse), or `none`:
    /// the pack on one spot, reached by count, as before the grid.
    pub layout: Option<String>,
    pub no_triggers: bool,
    /// A number, or `all`.
    pub serpent_targets: Option<String>,
    /// The enemies die (Rotation::kills): `pob` (or `on`) at Path of
    /// Building's normal monster's life, a number for each one's life, or
    /// `off`: they never die.
    pub kills: Option<String>,
    /// One enemy of the pack has this many times the others' life
    /// (Rotation::tough; a rare, or the boss among adds), or `off`. Only
    /// counts when the enemies die.
    pub tough: Option<String>,
    /// The kind of enemy (Rotation::enemy): `normal`, `rare`, `boss`,
    /// `pinnacle`, or `config` for the build's Configuration.
    pub enemy: Option<String>,
    /// About how many seconds the boss lives (Rotation::fight), or `off`:
    /// the long run. Of no account when the enemies die.
    pub fight: Option<String>,
    /// The traps set before the boss wakes (Rotation::opener):
    /// `Shrapnel Trap x4, Poison Trap x3`, or `off` / `on` for the ones it
    /// has. Only counted with a fight's length.
    pub opener: Option<String>,
}

impl Overrides {
    /// The settings put on `rotation`, checked (a filler must be one of
    /// its steps, a pack 1 to PACK_MAX enemies).
    pub fn apply(&self, rotation: &mut Rotation) -> Result<()> {
        if self.filler.is_some() {
            rotation.filler = self.filler.clone();
            rotation.wait = false;
        }
        if let Some(name) = &self.filler_unpoisoned {
            rotation.filler_unpoisoned = (!name.eq_ignore_ascii_case("none")).then(|| name.clone());
            rotation.wait = false;
        }
        if self.wait {
            rotation.wait = true;
        }
        if self.no_triggers {
            rotation.no_triggers = true;
        }
        if let Some(n) = self.pack {
            if !(1..=pricer_core::rotation::PACK_MAX).contains(&n) {
                anyhow::bail!("--pack: 1 to {} enemies", pricer_core::rotation::PACK_MAX);
            }
            rotation.pack = n;
            // A pack size alone: on one spot, as before the grid (a
            // layout sets its own size).
            rotation.layout = None;
        }
        if let Some(l) = &self.layout {
            rotation.layout = match l.trim().to_ascii_lowercase().as_str() {
                "none" | "stacked" | "off" => None,
                _ => Some(
                    pricer_core::pack_layout::Layout::parse(l)
                        .map_err(|e| anyhow::anyhow!("--layout {e}"))?,
                ),
            };
        }
        if let Some(k) = &self.kills {
            match k.trim().to_ascii_lowercase().as_str() {
                "off" | "no" | "false" => {
                    rotation.kills = false;
                    rotation.enemy_life = None;
                }
                "on" | "pob" | "yes" | "true" | "" => {
                    rotation.kills = true;
                    rotation.enemy_life = None;
                }
                n => {
                    let life: f64 = n
                        .replace(',', "")
                        .parse()
                        .ok()
                        .filter(|l: &f64| l.is_finite() && *l >= 1.0)
                        .ok_or_else(|| {
                            anyhow::anyhow!("--kills: an enemy's life (1 or more), pob, or off")
                        })?;
                    rotation.kills = true;
                    rotation.enemy_life = Some(life.round());
                }
            }
        }
        if let Some(t) = &self.tough {
            rotation.tough = match t.trim().to_ascii_lowercase().as_str() {
                "off" | "no" | "none" | "1" => None,
                n => Some(
                    n.trim_end_matches('x')
                        .parse()
                        .ok()
                        .filter(|t: &f64| t.is_finite() && (1.0..=1000.0).contains(t))
                        .ok_or_else(|| {
                            anyhow::anyhow!(
                                "--tough: how many times the others' life (1 to 1000), or off"
                            )
                        })?,
                ),
            };
        }
        if let Some(e) = &self.enemy {
            rotation.enemy = if e.trim().eq_ignore_ascii_case("config") {
                None
            } else {
                Some(pricer_core::rotation::Enemy::parse(e).ok_or_else(|| {
                    anyhow::anyhow!("--enemy: normal, rare, boss, pinnacle or config")
                })?)
            };
        }
        if let Some(f) = &self.fight {
            // A length given by hand isn't the boss timer's any more.
            rotation.fight_timed = false;
            rotation.fight = match f.trim().to_ascii_lowercase().as_str() {
                "off" | "no" | "none" | "long" => None,
                n => Some(
                    n.trim_end_matches('s')
                        .trim()
                        .parse()
                        .ok()
                        .filter(|s: &f64| (FIGHT_RANGE.0..=FIGHT_RANGE.1).contains(s))
                        .ok_or_else(|| {
                            anyhow::anyhow!(
                                "--fight: how many seconds the boss lives ({} to {}), or off",
                                FIGHT_RANGE.0,
                                FIGHT_RANGE.1
                            )
                        })?,
                ),
            };
        }
        if let Some(o) = &self.opener {
            match (o.trim().to_ascii_lowercase().as_str(), &mut rotation.opener) {
                ("off" | "none", Some(kept)) => kept.off = true,
                ("off" | "none", None) => {}
                ("on", Some(kept)) => kept.off = false,
                ("on", None) => anyhow::bail!(
                    "--opener on: this rotation has no traps to set: name them, e.g. \"Shrapnel Trap x4, Poison Trap x3\""
                ),
                (_, opener) => {
                    *opener = Some(
                        pricer_core::rotation::Opener::parse(o)
                            .map_err(|e| anyhow::anyhow!("--opener {e}"))?,
                    );
                }
            }
            // Said rather than silently worth nothing.
            if rotation.opener.as_ref().is_some_and(|o| !o.off) && rotation.opener_given().is_none()
            {
                anyhow::bail!(
                    "--opener: traps set before the fight count only in a boss fight with a length: give --fight SECONDS (and not --kills)"
                );
            }
        }
        if let Some(n) = &self.serpent_targets {
            rotation.serpent_targets = match n.trim() {
                "all" | "pack" => 0,
                n => n
                    .parse()
                    .ok()
                    .filter(|n| (1..=pricer_core::rotation::PACK_MAX).contains(n))
                    .ok_or_else(|| {
                        anyhow::anyhow!(
                            "--serpent-targets: 1 to {} enemies, or all",
                            pricer_core::rotation::PACK_MAX
                        )
                    })?,
            };
        }
        if let Some(name) = &rotation.filler
            && !rotation.steps.iter().any(|s| s.skill == *name)
        {
            anyhow::bail!("the filler {name:?} isn't one of the rotation's steps");
        }
        if let Some(name) = &rotation.filler_unpoisoned
            && !rotation.steps.iter().any(|s| s.skill == *name)
        {
            anyhow::bail!(
                "the filler for an unpoisoned enemy {name:?} isn't one of the rotation's steps"
            );
        }
        Ok(())
    }
}

/// The rotation's outcome as text.
pub fn report(rotation: &Rotation, worked: &RotationWorked) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let Some(r) = &worked.result else {
        let _ = writeln!(
            out,
            "no outcome: {}",
            worked.problem.as_deref().unwrap_or("nothing worked out")
        );
        return out;
    };
    let labels: Vec<String> = rotation.steps.iter().map(Step::label).collect();
    if rotation.name.is_empty() {
        let _ = writeln!(out, "rotation: {}", labels.join(" -> "));
    } else {
        let _ = writeln!(out, "rotation {:?}: {}", rotation.name, labels.join(" -> "));
    }
    if let (false, Some(u)) = (rotation.wait, &rotation.filler_unpoisoned) {
        let _ = writeln!(
            out,
            "  while a cooldown runs: {u} when the enemy isn't Poisoned, else {}",
            rotation
                .filler
                .clone()
                .unwrap_or_else(|| "the last step's skill".into())
        );
    }
    if rotation.wait {
        let _ = writeln!(out, "  cooldowns are waited out");
    }
    if let Some(e) = rotation.enemy {
        let _ = writeln!(out, "  against: {}", e.label());
    }
    let when = match r.fight {
        Some(f) => format!("over a fight of about {:.0} s", f.seconds),
        None => "once built up".into(),
    };
    let _ = writeln!(
        out,
        "  {} DPS {when} (first cycle {}), a cycle every {:.2} s{}",
        dps_number(r.dps),
        dps_number(r.first_cycle_dps),
        r.cycle_seconds,
        if r.waiting > 0.005 {
            format!(", {:.2} s of it waiting on cooldowns", r.waiting)
        } else {
            String::new()
        }
    );
    if let Some(long) = r.fight.and_then(|f| f.long_dps) {
        let _ = writeln!(out, "  {} DPS in the long run", dps_number(long));
    }
    if let Some(without) = r.fight.and_then(|f| f.no_opener_dps) {
        let _ = writeln!(
            out,
            "  {} DPS without the traps set before the fight ({})",
            dps_number(without),
            rotation
                .opener_given()
                .map(|o| o.label())
                .unwrap_or_default()
        );
    }
    if !r.opener_first.is_empty() {
        let orders: Vec<String> = r
            .opener_first
            .iter()
            .map(|(trap, dps)| format!("{trap} {}", dps_number(*dps)))
            .collect();
        let _ = writeln!(out, "  thrown first: {}", orders.join(" · "));
    }
    if r.pack > 1 {
        let _ = writeln!(
            out,
            "  {} DPS to a pack of {} (the main target's {} counted in){}",
            dps_number(r.pack_dps),
            r.pack,
            dps_number(r.dps),
            match &r.layout {
                Some(l) => format!(", standing as: {}", l.label()),
                None => ", all on one spot".into(),
            }
        );
    }
    if let Some(k) = &r.kills {
        let _ = writeln!(
            out,
            "  enemies die ({}): {}{}",
            match k.lives {
                Some((least, most)) => format!(
                    "{} life on average, {} to {}",
                    dps_number(k.life),
                    dps_number(least),
                    dps_number(most)
                ),
                None => format!("{} life each", dps_number(k.life)),
            },
            match k.pack_seconds {
                Some(s) => format!("a pack of {} every {s:.2} s", r.pack),
                None if k.tough_life.is_some() => "no whole pack died".into(),
                None => "none died".into(),
            },
            match k.bursts_per_pack {
                Some(b) if b > 0.0 => format!(", {b:.1} Plague Bursts a pack"),
                _ => String::new(),
            }
        );
        if let Some(t) = k.tough_life {
            let _ = writeln!(
                out,
                "  the tough one ({} life): {}",
                dps_number(t),
                match k.tough_seconds {
                    Some(s) => format!("dies {s:.2} s after its pack stands"),
                    None => "never died".into(),
                }
            );
        }
    }
    // A pack set beside the same rotation on its main enemy alone.
    if let Some(one) = &r.one_target {
        let _ = writeln!(
            out,
            "  on one target alone: {} DPS{}",
            dps_number(one.dps),
            match (one.life, one.seconds) {
                (Some(l), Some(s)) =>
                    format!(", one of {} life dies every {s:.2} s", dps_number(l)),
                (Some(l), None) => format!(", one of {} life never died", dps_number(l)),
                _ => String::new(),
            }
        );
    }
    let mut parts = vec![format!("hits {}", dps_number(r.hit_dps))];
    for (kind, dps) in &r.ailment_dps {
        if *dps >= 0.05 {
            parts.push(format!("{kind} {}", dps_number(*dps)));
        }
    }
    let _ = writeln!(out, "  {}", parts.join(" · "));
    let w = r
        .steps
        .iter()
        .map(|s| s.label.chars().count())
        .max()
        .unwrap_or(4)
        .max(4);
    let pack_head = if r.pack > 1 { "  pack DPS" } else { "" };
    let _ = writeln!(
        out,
        "  {:<w$} {:>6} {:>9} {:>10} {:>9} {:>12}{pack_head}  under",
        "step", "uses", "time", "hit/use", "hit DPS", "ailment DPS"
    );
    for s in &r.steps {
        let time = match (s.use_time, s.cooldown) {
            (t, Some(cd)) if t > 0.0 => format!("{t:.2}s/{cd:.1}"),
            (t, _) if t > 0.0 => format!("{t:.2}s"),
            _ => "trig.".into(),
        };
        // On a layout, how many each step's area reached a use.
        let pack = match (r.pack > 1, &r.layout) {
            (true, Some(_)) => format!(" {:>9} ({:.1} hit)", dps_number(s.pack_dps), s.reached),
            (true, None) => format!(" {:>9}", dps_number(s.pack_dps)),
            _ => String::new(),
        };
        let _ = writeln!(
            out,
            "  {:<w$} {:>6.1} {:>9} {:>10} {:>9} {:>12}{pack}  {}",
            s.label,
            // Thrown once a fight, not once a cycle.
            match s.before_fight {
                0 => s.uses_per_cycle,
                n => f64::from(n),
            },
            time,
            dps_number(s.hit),
            dps_number(s.hit_dps),
            dps_number(s.ailment_dps),
            s.conditions.join(", ")
        );
    }
    if !worked.alone.is_empty() {
        let each: Vec<String> = worked
            .alone
            .iter()
            .map(|(name, dps, pack)| {
                if r.pack > 1 {
                    format!("{name} {} (pack {})", dps_number(*dps), dps_number(*pack))
                } else {
                    format!("{name} {}", dps_number(*dps))
                }
            })
            .collect();
        let _ = writeln!(out, "  each used alone: {}", each.join(" · "));
    }
    for step in &rotation.steps {
        if !step.effects.is_empty() {
            let then: Vec<String> = step.effects.iter().map(|e| e.label()).collect();
            let _ = writeln!(out, "  {} leaves: {}", step.skill, then.join("; "));
        }
    }
    for note in &r.notes {
        let _ = writeln!(out, "  note: {note}");
    }
    if !worked.unknown_settings.is_empty() {
        let _ = writeln!(
            out,
            "  note: this Path of Building has no setting {} (a patch turned off?): those steps are worked out without it",
            worked.unknown_settings.join(", ")
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Audit (2026-12-18): a kept file that couldn't be read was read as
    /// no rotations and written over, every build's rotations lost. It is
    /// set aside first.
    #[test]
    fn an_unreadable_kept_file_is_set_aside_not_lost() {
        let dir = tempfile::tempdir().unwrap();
        let path = store(dir.path());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, r#"{"builds": {"a": {"steps": [{"lasts": null"#).unwrap();
        assert!(read_kept(&path).builds.is_empty());
        write_kept(&path, &Kept::default()).unwrap();
        let aside: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("rotations.unreadable-")
            })
            .collect();
        assert_eq!(aside.len(), 1);
        assert!(
            std::fs::read_to_string(aside[0].path())
                .unwrap()
                .contains("lasts")
        );
        // The new one reads.
        assert!(Kept::read(&std::fs::read_to_string(&path).unwrap()).is_some());
    }
}
