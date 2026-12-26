//! [`Calc`]: one helper process, asked one thing at a time over its pipes:
//! a method for each of the driver's ops.

use super::*;

/// How long PoB may take to start (it loads all its data), to read a
/// build, and to answer for an item.
const START_TIMEOUT: Duration = Duration::from_secs(90);

const LOAD_TIMEOUT: Duration = Duration::from_secs(60);

const COMPARE_TIMEOUT: Duration = Duration::from_secs(30);

/// PoB weighs every mod a slot can roll, a calculation each: a big build
/// takes a while. Scoring a hundred listings is a calculation each too.
const QUERY_TIMEOUT: Duration = Duration::from_secs(240);

const SCORE_TIMEOUT: Duration = Duration::from_secs(180);

/// A calculation for each passive within reach (a few hundred).
const PASSIVES_TIMEOUT: Duration = Duration::from_secs(240);

/// A calculation for each support gem in each place (several hundred).
const GEMS_TIMEOUT: Duration = Duration::from_secs(300);

/// The longest the optimizer may go without a word (a step of its search).
const OPTIMIZE_STEP_TIMEOUT: Duration = Duration::from_secs(1800);

/// PoB's answer to an import.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct Imported {
    /// The build's new text.
    pub xml: String,
    /// The Import tab's status line ("Items and skills successfully imported.").
    #[serde(default)]
    pub status: String,
    /// Any message PoB would have shown (unrecognised gems).
    #[serde(default)]
    pub messages: Vec<String>,
    /// Those messages' lines after the first: the gems PoB doesn't know,
    /// by name, which it left out of the build.
    #[serde(default)]
    pub skipped: Vec<String>,
    #[serde(flatten)]
    pub build: CalcBuild,
}

/// PoB's printed lines kept to explain a stop.
const KEEP_PRINTED: usize = 6;

/// A running helper.
pub struct Calc {
    pub(super) child: Child,
    pub(super) stdin: ChildStdin,
    pub(super) lines: Receiver<String>,
    /// PoB's last few printed lines: why it stopped, if it did.
    pub(super) printed: Arc<Mutex<VecDeque<String>>>,
    /// Stopped by us (a late answer): not to be used again.
    pub(super) stopped: bool,
    /// The PoB it runs ([`Job::install`], to tell a change).
    pub install: String,
    /// The build loaded, by file and modified time.
    pub(super) loaded: Option<(PathBuf, SystemTime)>,
    pub build: Option<CalcBuild>,
    /// PoB's settings folder (backups of saved builds go in it).
    pub(super) calc_dir: PathBuf,
    /// The PoB folder it runs (where its tree's art is).
    pub(super) pob_dir: PathBuf,
    /// The edits held in PoB's copy of the loaded build.
    pub(super) edits: Edits,
    /// The patches turned off when it started.
    pub(super) patches_off: String,
    /// Edits are never kept as a plan on disk ([`Calc::scratch`]).
    pub(super) scratch: bool,
    /// The build its files are copies of ([`Calc::copy_of`]).
    pub(super) copy_of: Option<PathBuf>,
    /// The rotation last settled on the build as it is, kept while only
    /// asks in [`KEEPS_SETTLED`] follow: settling takes PoB a few rounds,
    /// which each passive hovered would otherwise wait for again.
    pub(super) settled: Option<Settled>,
    /// Whether what it is working out is no longer wanted: asked between a
    /// ranking's rotations ([`Calc::ask_playing`]), which is stopped then.
    pub(super) unwanted: Option<Box<dyn Fn() -> bool + Send>>,
}

/// The helper's asks that leave the build as it was, after which a settled
/// rotation still holds. Named rather than the ones that change it: an op
/// forgotten here costs a second, one forgotten there gives wrong numbers.
const KEEPS_SETTLED: [&str; 5] = [
    "node_rotation",
    "node_tooltip",
    "rotation",
    "tree",
    "tree_alloc",
];

/// A rotation settled on the loaded build ([`Calc::settled_rotation`]).
#[derive(Clone)]
pub(super) struct Settled {
    /// The skill the build was worked out for.
    pub(super) main: Option<SkillAt>,
    rotating: Rotating,
    /// Its DPS as the build is, as [`rotation_dps`] counts it.
    pub(super) dps: f64,
}

impl Calc {
    /// Starts the helper with the PoB install at `pob_dir`, PoB's settings
    /// kept in `calc_dir`, and waits until PoB has started.
    pub fn start(pob_dir: &Path, calc_dir: &Path) -> Result<Calc> {
        Calc::start_with(pob_dir, calc_dir, false)
    }

    /// [`Calc::start`], the helper at a lower priority than everything
    /// else when `low` (Windows' "below normal"): the long search's
    /// workers run for days beside the game, and must leave it the CPU
    /// whenever it wants it.
    pub fn start_with(pob_dir: &Path, calc_dir: &Path, low: bool) -> Result<Calc> {
        std::fs::create_dir_all(calc_dir)
            .with_context(|| format!("creating {}", calc_dir.display()))?;
        let calc_dir = std::fs::canonicalize(calc_dir).unwrap_or_else(|_| calc_dir.to_owned());
        let exe = helper_exe()?;
        let patches_off = patches_off();
        let mut command = Command::new(exe);
        command
            .arg("pob-calc")
            .arg("--pob-dir")
            .arg(pob_dir)
            .current_dir(pob_dir)
            .env("POE2_PRICER_CALC_DIR", plain(&calc_dir))
            .env(PATCHES_OFF_VAR, &patches_off)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        command.creation_flags(if low {
            CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS
        } else {
            CREATE_NO_WINDOW
        });
        #[cfg(not(windows))]
        let _ = low;
        let mut child = command
            .spawn()
            .context("starting the Path of Building helper")?;
        // Bound to this program: if it ends while PoB is stuck, Windows
        // ends the helper too.
        if let Err(e) = bind_to_us(&child) {
            tracing::warn!(error = %e, "the PoB helper isn't bound to the app");
        }
        let stdin = child.stdin.take().context("no helper stdin")?;
        let stdout = child.stdout.take().context("no helper stdout")?;
        let stderr = child.stderr.take().context("no helper stderr")?;
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for line in lossy_lines(stdout) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        // What PoB prints, in our log; the last lines kept for errors.
        let printed = Arc::new(Mutex::new(VecDeque::new()));
        let kept = Arc::clone(&printed);
        std::thread::spawn(move || {
            for line in lossy_lines(stderr) {
                tracing::debug!(target: "pob", "{line}");
                if let Ok(mut kept) = kept.lock() {
                    if kept.len() == KEEP_PRINTED {
                        kept.pop_front();
                    }
                    kept.push_back(line);
                }
            }
        });
        let mut calc = Calc {
            child,
            stdin,
            lines,
            printed,
            stopped: false,
            install: String::new(),
            loaded: None,
            build: None,
            calc_dir: calc_dir.clone(),
            pob_dir: std::fs::canonicalize(pob_dir).unwrap_or_else(|_| pob_dir.to_owned()),
            edits: Edits::default(),
            patches_off: patches_off.clone(),
            scratch: false,
            copy_of: None,
            settled: None,
            unwanted: None,
        };
        calc.answer(START_TIMEOUT)
            .context("Path of Building didn't start")?;
        Ok(calc)
    }

    /// The next answer, or an error if it says one, or none comes in time
    /// (then the helper is stopped: it can't be trusted to be in step).
    pub(super) fn answer(&mut self, timeout: Duration) -> Result<Value> {
        let line = match self.lines.recv_timeout(timeout) {
            Ok(line) => line,
            Err(RecvTimeoutError::Timeout) => {
                self.stop();
                bail!("no answer within {}s", timeout.as_secs());
            }
            Err(RecvTimeoutError::Disconnected) => {
                return Err(self.why_stopped());
            }
        };
        let v: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(_) => {
                // Out of step with its answers: not to be trusted again.
                self.stop();
                bail!("not an answer: {}", short(&line));
            }
        };
        if v["ok"].as_bool() != Some(true) {
            bail!(
                "{}",
                v["error"].as_str().unwrap_or("Path of Building said no")
            );
        }
        Ok(v)
    }

    /// Sends the helper one line. A line it can't be sent means its
    /// program ended (memory ran out while it worked): said as that.
    pub(super) fn send(&mut self, mut line: String) -> Result<()> {
        line.push('\n');
        self.stdin
            .write_all(line.as_bytes())
            .and_then(|()| self.stdin.flush())
            .map_err(|_| self.why_stopped())
    }

    /// The helper closed its end: waits for it to be gone, and says why it
    /// went. All it printed goes to the log, for whoever looks into it.
    fn why_stopped(&mut self) -> anyhow::Error {
        // It is ending, or must be made to.
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while matches!(self.child.try_wait(), Ok(None)) && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let status = self.child.wait().map(|s| s.to_string()).unwrap_or_default();
        self.stopped = true;
        // The reader may still hold the last lines for a moment.
        std::thread::sleep(Duration::from_millis(100));
        let printed: Vec<String> = self
            .printed
            .lock()
            .map(|p| p.iter().cloned().collect())
            .unwrap_or_default();
        tracing::warn!(%status, printed = printed.join("\n"), "the PoB helper stopped");
        stopped::HelperStopped::new(status, &printed).into()
    }

    pub(super) fn ask(&mut self, request: Value, timeout: Duration) -> Result<Value> {
        let op = request["op"].as_str().unwrap_or_default();
        if !KEEPS_SETTLED.contains(&op) {
            self.settled = None;
        }
        let line = request.to_string();
        self.send(line)?;
        self.answer(timeout)
    }

    /// Loads the build file, unless it's the one loaded and unchanged, or
    /// the one loaded with edits not yet saved (kept: [`Calc::save`] says
    /// if the file changed meanwhile). Another build drops those edits.
    pub fn load(&mut self, path: &Path) -> Result<&CalcBuild> {
        // PoB runs in its own folder: a relative path would mean another file.
        let path =
            &std::path::absolute(path).with_context(|| format!("the build {}", path.display()))?;
        let modified = std::fs::metadata(path)
            .and_then(|m| m.modified())
            .with_context(|| format!("reading {}", path.display()))?;
        let same = self.loaded.as_ref().is_some_and(|(p, _)| p == path);
        let current = self
            .loaded
            .as_ref()
            .is_some_and(|(p, t)| p == path && (*t == modified || self.edits.unsaved));
        // Another build: the plan on this one is kept for when it's back.
        if self.edits.unsaved
            && !same
            && self.build.is_some()
            && let Some((old, _)) = self.loaded.clone()
            && let Err(e) = self.keep_plan(&old)
        {
            tracing::warn!(error = format!("{e:#}"), build = %old.display(), "keeping a plan");
        }
        if !current || self.build.is_none() {
            self.loaded = None;
            let name = path.file_stem().map(|s| s.to_string_lossy().into_owned());
            // A plan kept for this build comes back in its place, on the
            // file as it was when the plan began (a save then sees an
            // import since).
            let plan = std::fs::read_to_string(self.plan_file(path)).ok();
            let planned = plan.is_some();
            let base = planned
                .then(|| read_time(&self.plan_file(path).with_extension("base")))
                .flatten();
            // Read here and sent whole: LuaJIT would open the path in the
            // ANSI code page, which can't name a folder like "Документы".
            let xml = match plan {
                Some(xml) => xml,
                None => std::fs::read_to_string(path)
                    .with_context(|| format!("reading {}", path.display()))?,
            };
            // What the gems the import left out need: the build doesn't
            // say, and the game counts it (patches/unknown_gems.lua).
            let unknown_needs: pricer_core::account::Needs =
                crate::gem_sockets::of(&self.calc_dir, self.copy_of.as_deref().unwrap_or(path))
                    .iter()
                    .map(|s| s.unknown_needs)
                    .sum();
            let answer = self
                .ask(
                    json!({ "op": "load", "path": plain(path), "xml": xml, "name": name,
                        "planned": planned, "unknown_needs": unknown_needs }),
                    LOAD_TIMEOUT,
                )
                .and_then(|v| serde_json::from_value(v).context("PoB's build answer"));
            let build = match answer {
                Ok(build) => build,
                // PoB itself refused the kept plan (the helper still runs:
                // a stopped or timed-out helper says nothing about the
                // plan, which is then left alone). The plan is set aside,
                // kept to look at, and the build loads from its file.
                // Audit: the load failed every time, and dropping the
                // plan needs a loaded build, so the build could never be
                // opened again until the plan was removed by hand.
                Err(e) if planned && self.alive() => {
                    let file = self.plan_file(path);
                    let aside = files::set_aside(&file, "unreadable")?;
                    let _ = std::fs::remove_file(file.with_extension("base"));
                    tracing::warn!(
                        error = format!("{e:#}"),
                        kept = %aside.display(),
                        "PoB couldn't load the plan kept for this build; set it aside"
                    );
                    return self.load(path);
                }
                Err(e) => return Err(e),
            };
            self.build = Some(build);
            self.loaded = Some((path.to_owned(), base.unwrap_or(modified)));
            self.edits = Edits {
                unsaved: planned,
                ..Edits::default()
            };
        }
        self.build.as_ref().context("no build")
    }

    /// What equipping the item (the game's copy text) gives in each slot it
    /// can go in, by PoB's calculation, for the skill `main` (one of the
    /// loaded build's skills; `None`: the build's own main skill), and the
    /// build's facts for that skill. The skill is picked only in PoB's copy
    /// of the build in memory, never saved.
    pub fn compare(
        &mut self,
        item_text: &str,
        main: Option<SkillAt>,
    ) -> Result<(Vec<CalcSlot>, CalcBuild)> {
        let mut request = json!({ "op": "compare", "item": item_text });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        let slots = serde_json::from_value(v["slots"].clone()).context("PoB's item answer")?;
        let build: CalcBuild = serde_json::from_value(v).context("PoB's item answer")?;
        Ok((slots, build))
    }

    /// The build at `path` with `character` (GGG's API's) imported by
    /// PoB's own import code: items and skills, and the passive tree when
    /// `tree`. The build's new text, for the caller to save; the build
    /// loaded is then PoB's in-memory copy, not the file's.
    pub fn import(&mut self, path: &Path, character: &Value, tree: bool) -> Result<Imported> {
        self.load(path)?;
        // The loaded build changes: the next load reads the file again.
        // The caller saves PoB's text, edits and all.
        self.loaded = None;
        self.edits = Edits::default();
        let v = self.ask(
            json!({ "op": "import", "character": character, "tree": tree }),
            LOAD_TIMEOUT,
        )?;
        let imported: Imported =
            serde_json::from_value(v.clone()).context("PoB's import answer")?;
        self.build = serde_json::from_value(v).ok();
        Ok(imported)
    }

    /// A new build named `name` with `character` imported into it, as
    /// [`Calc::import`] does: the build's text, for the caller to save.
    pub fn import_new(&mut self, name: &str, character: &Value, tree: bool) -> Result<Imported> {
        self.loaded = None;
        self.build = None;
        self.edits = Edits::default();
        self.ask(
            json!({ "op": "load", "new": true, "name": name }),
            LOAD_TIMEOUT,
        )?;
        let v = self.ask(
            json!({ "op": "import", "character": character, "tree": tree }),
            LOAD_TIMEOUT,
        )?;
        let imported: Imported =
            serde_json::from_value(v.clone()).context("PoB's import answer")?;
        self.build = serde_json::from_value(v).ok();
        Ok(imported)
    }

    /// The Trader's facts: the build's slots and what each wears, and the
    /// stats a search can be told by, for the skill `main`.
    pub fn trader(&mut self, main: Option<SkillAt>, weapon_set: Option<u8>) -> Result<TraderInfo> {
        let mut request = json!({ "op": "trader" });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        // The weapon set's slots and numbers (none: the one in use).
        if let Some(w) = weapon_set {
            request["weapon_set"] = json!(w);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's Trader answer")
    }

    /// PoB's weighted search for `slot` ("Find best"): each mod the slot can
    /// roll weighted by what PoB says it adds, one at a time. With the
    /// skill rotation's DPS in the weights, `rotation` is the build's
    /// rotation it is played out from (see [`Calc::trader_rotation`]).
    pub fn trade_query(
        &mut self,
        slot: &str,
        options: &SearchOptions,
        main: Option<SkillAt>,
        rotation: Option<&pricer_core::rotation::Rotation>,
    ) -> Result<Value> {
        let mut request = options.query_request(slot);
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let rotating = self.trader_rotation(&mut request, options, rotation, main)?;
        let v = self.ask_rotating(request, QUERY_TIMEOUT, rotating)?;
        let query = v.get("query").cloned().context("PoB made no search")?;
        Ok(query)
    }

    /// PoB's score for each listing (its item text) in `slot`, in order;
    /// `rotation` as for [`Calc::trade_query`].
    pub fn trade_score(
        &mut self,
        slot: &str,
        items: &[String],
        options: &SearchOptions,
        main: Option<SkillAt>,
        rotation: Option<&pricer_core::rotation::Rotation>,
    ) -> Result<Vec<Score>> {
        let mut request = json!({
            "op": "trade_score",
            "slot": slot,
            "items": items,
            "weights": options.weights,
            "augments": options.augments.pob_name(),
        });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        // Scored in the weapon set searched in.
        if let Some(w) = options.weapon_set {
            request["weapon_set"] = json!(w);
        }
        let rotating = self.trader_rotation(&mut request, options, rotation, main)?;
        let v = self.ask_rotating(request, SCORE_TIMEOUT, rotating)?;
        let scores: Vec<Score> =
            serde_json::from_value(v["scores"].clone()).context("PoB's scores")?;
        Ok(scores)
    }

    /// The build's numbers by the Trader's weights, kept in the helper for
    /// [`Calc::trade_worn`] to compare with once an item is worn.
    pub fn trade_worn_mark(
        &mut self,
        options: &SearchOptions,
        main: Option<SkillAt>,
        rotation: Option<&pricer_core::rotation::Rotation>,
    ) -> Result<()> {
        self.ask_worn(true, options, main, rotation).map(|_| ())
    }

    /// What the build, as edited since [`Calc::trade_worn_mark`], gained by
    /// the Trader's weights; `rotation` as for [`Calc::trade_query`],
    /// settled anew on the build as it is now.
    pub fn trade_worn(
        &mut self,
        options: &SearchOptions,
        main: Option<SkillAt>,
        rotation: Option<&pricer_core::rotation::Rotation>,
    ) -> Result<pricer_core::upgrade_watch::Worn> {
        let v = self.ask_worn(false, options, main, rotation)?;
        serde_json::from_value(v).context("PoB's numbers for the item worn")
    }

    fn ask_worn(
        &mut self,
        mark: bool,
        options: &SearchOptions,
        main: Option<SkillAt>,
        rotation: Option<&pricer_core::rotation::Rotation>,
    ) -> Result<Value> {
        let mut request = json!({
            "op": "trade_worn",
            "mark": mark,
            "weights": options.weights,
        });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        if let Some(w) = options.weapon_set {
            request["weapon_set"] = json!(w);
        }
        let rotating = self.trader_rotation(&mut request, options, rotation, main)?;
        self.ask_rotating(request, SCORE_TIMEOUT, rotating)
    }

    /// PoB's uniques that help most in `slot`, best first
    /// (driver.lua's `trade_uniques`): of these `kinds` for a weapon slot
    /// (none: the kind worn), without the ones named in `skip`; `rotation`
    /// as for [`Calc::trade_query`].
    pub fn trade_uniques(
        &mut self,
        slot: &str,
        kinds: &[String],
        skip: &[String],
        options: &SearchOptions,
        main: Option<SkillAt>,
        rotation: Option<&pricer_core::rotation::Rotation>,
    ) -> Result<Vec<UniquePick>> {
        // The options a weighted search goes by: the same weights, level,
        // augments and weapon set.
        let mut request = options.query_request(slot);
        request["op"] = json!("trade_uniques");
        request["kinds"] = json!(kinds);
        request["skip"] = json!(skip);
        request["most"] = json!(pricer_core::trader::UNIQUES_LOOKED_UP);
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let rotating = self.trader_rotation(&mut request, options, rotation, main)?;
        let v = self.ask_rotating(request, SCORE_TIMEOUT, rotating)?;
        serde_json::from_value(v["uniques"].clone()).context("PoB's uniques")
    }

    /// For a Trader op whose weights count the skill rotation's DPS: the
    /// rotation settled once on the build as it is (each step's settings,
    /// as the optimizer's rotation goal does), its steps put in `request`
    /// for driver.lua, and what [`Calc::ask_rotating`] needs to play out
    /// each calculation PoB asks about. None when the weights don't count
    /// it. Refused when they do and there is no rotation to play, or it
    /// can't be worked out: a search weighted by a rotation that isn't
    /// there would be weighted by nothing, and look like PoB's own.
    fn trader_rotation(
        &mut self,
        request: &mut Value,
        options: &SearchOptions,
        rotation: Option<&pricer_core::rotation::Rotation>,
        main: Option<SkillAt>,
    ) -> Result<Option<Rotating>> {
        if !options.wants_rotation() {
            return Ok(None);
        }
        let Some(rotation) = rotation else {
            bail!(
                "no skill rotation is kept for this build: make one in the Skill rotation window, \
                 or take \"Skill rotation DPS\" out of the search weights"
            );
        };
        if rotation.steps.is_empty() {
            bail!(
                "the rotation \"{}\" has no steps: add some in the Skill rotation window",
                rotation.shown_name()
            );
        }
        let build = self.build.clone().context("no build loaded")?;
        let (worked, steps) = self.settle_rotation(&build, rotation, main, None)?;
        if let Some(problem) = worked.problem {
            bail!("the skill rotation: {problem}");
        }
        request["rotation_steps"] = json!(steps);
        Ok(Some((
            rotation.clone(),
            rotation.played_with(&build),
            steps,
        )))
    }

    /// Asks the helper, answering each rotation's numbers it sends back
    /// on the way (driver.lua's make_rotation_dps waits on its stdin for
    /// the rotation's DPS, so exactly one line must go back for each,
    /// 0 when they can't be played out) until its real answer comes.
    ///
    /// The first numbers asked for are the build's own (driver.lua works
    /// the base out before any try). If those can't be played out, or
    /// deal nothing, every try's gain would be measured against nothing:
    /// the answer is refused with the reason, rather than shown as a
    /// search or scores that mean nothing.
    fn ask_rotating(
        &mut self,
        request: Value,
        timeout: Duration,
        rotating: Option<Rotating>,
    ) -> Result<Value> {
        let (v, base) = self.ask_playing(request, timeout, rotating.as_ref())?;
        match base {
            Some(Err(why)) => bail!("the skill rotation: {why}"),
            Some(Ok(dps)) if dps <= 0.0 => bail!("the skill rotation: {NO_ROTATION_DAMAGE}"),
            _ => Ok(v),
        }
    }

    /// Sends `request` and answers each rotation DPS the helper asks for
    /// on the way (0 for one that can't be played out: a line must always
    /// go back). The helper's answer, and what its first ask came to.
    fn ask_playing(
        &mut self,
        request: Value,
        timeout: Duration,
        rotating: Option<&Rotating>,
    ) -> Result<(Value, Option<Result<f64, String>>)> {
        let line = request.to_string();
        self.send(line)?;
        let mut first: Option<Result<f64, String>> = None;
        loop {
            // Each line back is its own wait: a long search's many tries
            // aren't held to one answer's time.
            let v = self.answer(timeout)?;
            if v["rotation_numbers"].as_bool() != Some(true) {
                return Ok((v, first));
            }
            // The build changed, or another ranking was asked for: minutes
            // of this one may be left. The helper is in the middle of it,
            // so it is ended; the next ask starts another.
            if self.unwanted.as_ref().is_some_and(|u| u()) {
                self.stop();
                bail!("{GIVEN_UP}");
            }
            let worked = match rotating {
                Some((rotation, played, steps)) => {
                    rotation_dps(rotation, played, steps, &v["steps"])
                }
                None => Err("no rotation was sent".to_owned()),
            };
            let dps = worked.clone().unwrap_or(0.0);
            first.get_or_insert(worked);
            let back = json!({ "dps": dps }).to_string();
            self.send(back)?;
        }
    }

    /// The passives within `depth` points of the build's tree, and what
    /// each (with the passives on the way) gives, by PoB's calculation for
    /// the skill `main`. Nothing is allocated.
    pub fn passives(&mut self, depth: u32, main: Option<SkillAt>) -> Result<PassivesInfo> {
        self.passives_with(depth, main, None)
    }

    /// [`Calc::passives`], each passive's skill rotation DPS too when
    /// `rotation` is given (the build's kept rotation, and which small
    /// passives get it: [`SmallRotation`]). The rotation is settled once for the build as it is, as the
    /// optimizer's rotation goal does, and the helper asks for each
    /// passive's DPS as it goes ([`rotation_dps`]: the playing out is
    /// pricer-core's). A rotation that can't be settled leaves the list
    /// without it, the problem said (`rotation_problem`), rather than no
    /// list at all.
    pub fn passives_with(
        &mut self,
        depth: u32,
        main: Option<SkillAt>,
        rotation: Option<(&pricer_core::rotation::Rotation, SmallRotation)>,
    ) -> Result<PassivesInfo> {
        let mut request = json!({ "op": "passives", "depth": depth });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let mut rotating = None;
        let mut problem = None;
        if let Some((rotation, small)) = rotation.filter(|(r, _)| !r.steps.is_empty()) {
            match self.settled_rotation(rotation, main) {
                Ok(settled) => {
                    request["rotation_steps"] = json!(settled.rotating.2);
                    request["rotation_small"] = json!(small == SmallRotation::WithWay);
                    request["rotation_small_own"] = json!(small != SmallRotation::No);
                    rotating = Some(settled.rotating);
                }
                Err(e) => problem = Some(e.to_string()),
            }
        }
        // Why the build's own rotation (the first numbers the helper asks
        // for: driver.lua works the build out as it is before any passive)
        // came to nothing. The helper only hears 0 and says "the rotation
        // deals no damage", which told Ches nothing (2026-12-21); the
        // simulation's own reason is put in its place below.
        let (v, base) = self.ask_playing(request, PASSIVES_TIMEOUT, rotating.as_ref())?;
        let base_problem = base.and_then(Result::err);
        let mut info: PassivesInfo = serde_json::from_value(v).context("PoB's passives answer")?;
        if info.rotation_problem.is_none() {
            info.rotation_problem = problem;
        }
        if info.rotation_problem.as_deref() == Some(NO_ROTATION_DAMAGE)
            && let Some(why) = base_problem
        {
            info.rotation_problem = Some(why);
        }
        Ok(info)
    }

    /// `rotation` settled on the build as it is, or the one kept from the
    /// last ask when it is the same. An error says why it can't be.
    fn settled_rotation(
        &mut self,
        rotation: &pricer_core::rotation::Rotation,
        main: Option<SkillAt>,
    ) -> Result<Settled> {
        if let Some(s) = &self.settled
            && s.main == main
            && s.rotating.0 == *rotation
        {
            return Ok(s.clone());
        }
        let build = self.build.clone().context("no build loaded")?;
        let (worked, steps) = self.settle_rotation(&build, rotation, main, None)?;
        if let Some(problem) = worked.problem {
            bail!(problem);
        }
        let settled = Settled {
            main,
            rotating: (rotation.clone(), rotation.played_with(&build), steps),
            dps: worked.result.map_or(0.0, |r| headline_dps(rotation, &r)),
        };
        self.settled = Some(settled.clone());
        Ok(settled)
    }

    /// What passive `id` does to `rotation`'s DPS, for its tooltip; `None`
    /// for a node it says nothing of (a jewel socket, a class start). A
    /// rotation that can't be worked out is said in the answer
    /// (`problem`), so the rest of the tooltip still shows.
    pub fn node_rotation(
        &mut self,
        id: u32,
        main: Option<SkillAt>,
        rotation: &pricer_core::rotation::Rotation,
    ) -> Option<RotationChange> {
        let about = RotationChange {
            name: rotation.shown_name(),
            kills: rotation.kills,
            fight: rotation.fight_given(),
            ..RotationChange::default()
        };
        let mut work = || -> Result<Option<RotationChange>> {
            if rotation.steps.is_empty() {
                bail!("it has no steps: add some in the Skill rotation window");
            }
            let settled = self.settled_rotation(rotation, main)?;
            if settled.dps <= 0.0 {
                bail!(NO_ROTATION_DAMAGE);
            }
            let mut request = json!({
                "op": "node_rotation",
                "id": id,
                "rotation_steps": settled.rotating.2,
            });
            if let Some(at) = main {
                request["main"] = json!(at);
            }
            let (v, first) = self.ask_playing(request, COMPARE_TIMEOUT, Some(&settled.rotating))?;
            // The helper only hears 0 for a play-out that failed, which
            // would read as the passive losing all the damage.
            if let Some(Err(why)) = first {
                bail!(why);
            }
            if v["skip"].as_bool() == Some(true) {
                return Ok(None);
            }
            Ok(Some(RotationChange {
                base: settled.dps,
                after: v["after"].as_f64(),
                with_way: v["with_way"].as_f64(),
                points: v["points"].as_u64().unwrap_or(0) as u32,
                taking_back: v["taking_back"].as_bool() == Some(true),
                ..about.clone()
            }))
        };
        work().unwrap_or_else(|e| {
            Some(RotationChange {
                problem: Some(format!("{e:#}")),
                ..about.clone()
            })
        })
    }

    /// PoB's sidebar for the loaded build (plan included), for the skill
    /// `main`: the Character window's.
    pub fn sheet(&mut self, main: Option<SkillAt>) -> Result<SheetInfo> {
        let mut request = json!({ "op": "stats" });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's sidebar answer")
    }

    /// What the Check-up window judges (`pricer_core::checkup`), for the
    /// skill `main`: the loaded build's, plan included.
    pub fn checkup(&mut self, main: Option<SkillAt>) -> Result<checkup::Facts> {
        let mut request = json!({ "op": "checkup" });
        // PoB keeps no count of support sockets; the import noted them.
        if let Some((build, _)) = &self.loaded {
            let build = self.copy_of.as_deref().unwrap_or(build);
            request["gem_sockets"] = json!(crate::gem_sockets::of(&self.calc_dir, build));
        }
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's check-up answer")
    }

    /// The sidebar's stats as numbers, for the skill `main`: what two
    /// builds are compared by.
    pub fn stat_values(
        &mut self,
        main: Option<SkillAt>,
    ) -> Result<Vec<pricer_core::build_compare::Stat>> {
        let mut request = json!({ "op": "stat_values" });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        let values: pricer_core::build_compare::StatValues =
            serde_json::from_value(v).context("PoB's stats")?;
        Ok(values.stats)
    }

    /// PoB's breakdown of the sidebar stat `key` (its Calcs tab's, as
    /// hovering the stat shows it), for `actor` (`player`, `minion`).
    pub fn breakdown(
        &mut self,
        key: &str,
        actor: Option<&str>,
        main: Option<SkillAt>,
    ) -> Result<Breakdown> {
        let mut request = json!({ "op": "breakdown", "key": key, "actor": actor });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's breakdown answer")
    }

    /// PoB's Configuration tab for the build (plan included): the
    /// options that apply to it, and their values.
    pub fn config(&mut self, main: Option<SkillAt>) -> Result<ConfigInfo> {
        let mut request = json!({ "op": "config" });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's Configuration answer")
    }

    /// PoB's Skills tab for the build (plan included): its socket groups
    /// and gems, and every gem PoB knows.
    pub fn skills(&mut self, main: Option<SkillAt>) -> Result<SkillsInfo> {
        let mut request = json!({ "op": "skills" });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's Skills answer")
    }

    /// PoB's Items tab for the build (plan included): what each slot
    /// wears, and every item the build has.
    pub fn items(&mut self, main: Option<SkillAt>) -> Result<ItemsInfo> {
        let mut request = json!({ "op": "items" });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's Items answer")
    }

    /// PoB's Notes tab: the build's notes (plan included).
    pub fn notes(&mut self) -> Result<NotesInfo> {
        let v = self.ask(json!({ "op": "notes" }), COMPARE_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's notes")
    }

    /// PoB's build code for the build as the app has it (plan included),
    /// as its Import/Export tab's "Generate" makes it.
    pub fn build_code(&mut self) -> Result<String> {
        let v = self.ask(json!({ "op": "build_code" }), COMPARE_TIMEOUT)?;
        v["code"]
            .as_str()
            .map(str::to_owned)
            .context("PoB's build code")
    }

    /// The build as the app has it (plan included) as a PoE2 Build Planner
    /// file's object ([`pricer_core::planner`]), named `name` (default:
    /// the build's own name). Made by the driver from PoB's data (the
    /// game's ids for passives, gems and the ascendancy); nothing is
    /// written here: [`crate::planner::write`] does that.
    pub fn planner(&mut self, name: Option<&str>) -> Result<pricer_core::planner::Made> {
        let v = self.ask(json!({ "op": "planner", "name": name }), COMPARE_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's build for the in-game planner")
    }

    /// PoB's passive tree as it lays it out for the build: every node and
    /// link (the same for every build of the tree version, class and
    /// ascendancy), and what the build allocates.
    pub fn tree(&mut self) -> Result<TreeLayout> {
        let v = self.ask(json!({ "op": "tree" }), COMPARE_TIMEOUT)?;
        let mut layout: TreeLayout = serde_json::from_value(v).context("PoB's tree answer")?;
        // PoB's art folder is under the folder it runs in.
        layout.art_dir = layout.art_dir.map(|dir| plain(&self.pob_dir.join(dir)));
        Ok(layout)
    }

    /// What the build (plan included) allocates, and its numbers.
    pub fn tree_alloc(&mut self, main: Option<SkillAt>) -> Result<TreeAlloc> {
        let mut request = json!({ "op": "tree_alloc" });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's tree answer")
    }

    /// PoB's tooltip for passive `id` (its colour codes kept): its lines,
    /// then what allocating (or taking back) it would change.
    pub fn node_tooltip(&mut self, id: u32, main: Option<SkillAt>) -> Result<NodeTip> {
        let mut request = json!({ "op": "node_tooltip", "id": id });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's passive tooltip")
    }

    /// PoB's tooltip for the build's item `id` (its colour codes kept):
    /// the item, then what wearing it in `slot` (or where it's worn)
    /// would change.
    pub fn item_tooltip(
        &mut self,
        id: u32,
        slot: Option<&str>,
        main: Option<SkillAt>,
    ) -> Result<Vec<String>> {
        let mut request = json!({ "op": "item_tooltip", "id": id });
        if let Some(slot) = slot {
            request["slot"] = json!(slot);
        }
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        serde_json::from_value(v["lines"].clone()).context("PoB's item tooltip")
    }

    /// PoB's unique database (`kind` "unique") or base lists ("base"),
    /// found by `find` (a name, base or line; empty = all) and of `kind_of`
    /// type: at most 200 entries.
    pub fn item_db(&mut self, kind: &str, find: &str, kind_of: Option<&str>) -> Result<ItemDb> {
        let mut request = json!({ "op": "item_db", "kind": kind, "find": find, "limit": 200 });
        if let Some(t) = kind_of {
            request["type"] = json!(t);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's item database")
    }

    /// The mods PoB's "Add modifier..." offers for an item's text.
    pub fn item_mods(&mut self, item: &str) -> Result<ItemMods> {
        let v = self.ask(json!({ "op": "item_mods", "item": item }), COMPARE_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's mods for the item")
    }

    /// The item's text as PoB writes it again (its runes' lines made anew).
    pub fn item_text(&mut self, item: &str) -> Result<String> {
        let v = self.ask(json!({ "op": "item_text", "item": item }), COMPARE_TIMEOUT)?;
        serde_json::from_value(v["text"].clone()).context("the item's text")
    }

    /// What PoB lets go in the item's sockets, and how many it can have.
    /// `id`: the build's item being edited, if it is one, whose own
    /// sockets aren't counted among the limited socketables worn
    /// elsewhere (the caller counts them as it changes them).
    pub fn item_runes(&mut self, item: &str, id: Option<u32>) -> Result<ItemRunes> {
        let v = self.ask(
            json!({ "op": "item_runes", "item": item, "id": id }),
            COMPARE_TIMEOUT,
        )?;
        serde_json::from_value(v).context("PoB's runes for the item")
    }

    /// What the item can be anointed with (the game's recipes on PoB's
    /// tree), and what it's anointed with now.
    pub fn item_anoints(&mut self, item: &str) -> Result<ItemAnoints> {
        let v = self.ask(
            json!({ "op": "item_anoints", "item": item }),
            COMPARE_TIMEOUT,
        )?;
        serde_json::from_value(v).context("the anoints for the item")
    }

    /// The item's text anointed with a notable, as PoB's "Anoint..." makes
    /// it (its first enchant replaced); `None` takes the anoint off.
    pub fn item_anoint(&mut self, item: &str, notable: Option<&str>) -> Result<String> {
        let v = self.ask(
            json!({ "op": "item_anoint", "item": item, "notable": notable }),
            COMPARE_TIMEOUT,
        )?;
        serde_json::from_value(v["text"].clone()).context("the item's text")
    }

    /// The item's text with one of those mods added (by source and id), as
    /// PoB's "Add modifier..." makes it.
    pub fn item_add_mod(&mut self, item: &str, source: &str, id: &str) -> Result<String> {
        let v = self.ask(
            json!({ "op": "item_add_mod", "item": item, "source": source, "id": id }),
            COMPARE_TIMEOUT,
        )?;
        serde_json::from_value(v["text"].clone()).context("the item's text")
    }

    /// PoB's tooltip for an item not in the build, as its item database
    /// shows it: the item, then what wearing it would change.
    pub fn new_item_tooltip(
        &mut self,
        item: &NewItem,
        main: Option<SkillAt>,
    ) -> Result<Vec<String>> {
        let mut request = serde_json::to_value(item)?;
        request["op"] = json!("new_item_tooltip");
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        serde_json::from_value(v["lines"].clone()).context("PoB's item tooltip")
    }

    /// A Configuration option set, kept for good: saved to the build at
    /// once (its old text backed up), unless a plan is open, which it
    /// then joins (saved with it). The edit's answer, and the backup when
    /// saved.
    pub fn set_config(
        &mut self,
        change: &Change,
        main: Option<SkillAt>,
    ) -> Result<(Edited, Option<PathBuf>)> {
        if !matches!(
            change,
            Change::Config { .. } | Change::CustomMods { .. } | Change::Notes { .. }
        ) {
            bail!("not a Configuration option or the notes");
        }
        let planned = self.edits.unsaved;
        let mut edited = self.edit(change, main)?;
        if planned {
            return Ok((edited, None));
        }
        let backup = self.save(false)?;
        edited.edits = self.edits;
        Ok((edited, Some(backup)))
    }

    /// The build in a map with each of these sets of mods, for the skill
    /// `main` (plan included); the build stays as it is.
    pub fn map_effect(
        &mut self,
        runs: &[pricer_core::map_effect::Knobs],
        main: Option<SkillAt>,
    ) -> Result<pricer_core::map_effect::Answer> {
        let mut request = json!({ "op": "map_effect", "runs": runs });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's map answer")
    }

    /// PoB's Calcs tab for the skill `main` (plan included).
    pub fn calcs(&mut self, main: Option<SkillAt>) -> Result<CalcsInfo> {
        let mut request = json!({ "op": "calcs" });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's Calcs answer")
    }

    /// PoB's breakdown of the Calcs tab's cell `at` (as `calcs` names it).
    pub fn calc_breakdown(&mut self, at: [u32; 4], main: Option<SkillAt>) -> Result<Breakdown> {
        let mut request = json!({ "op": "calc_breakdown", "at": at });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's breakdown answer")
    }

    /// The skill gem planner's numbers: the skill `main`'s supports, what
    /// each adds, and every support gem that can support it, tried in
    /// each support's place and in a new socket. Nothing is kept.
    /// `group` (from 1), if given, is the group whose skill is tried
    /// (its own main skill), in place of `main`.
    /// When `rotation` has a step whose skill `info`'s group has, the most
    /// promising tries (`GemsInfo::rotation_shortlist`) and each current
    /// support turned off, worked out again over the whole rotation: their
    /// Skill rotation DPS joins the stats the list can be ranked by
    /// (`gems::ROTATION_DPS`). A place PoB can't work out is left without
    /// a number; nothing here fails the list.
    pub fn rotate_gems(
        &mut self,
        info: &mut GemsInfo,
        main: Option<SkillAt>,
        build: &CalcBuild,
        rotation: &pricer_core::rotation::Rotation,
    ) {
        use pricer_core::gems::{GemPlace, ROTATION_SHORTLIST};
        let Some(at) = info.group else {
            return;
        };
        let uses_group = rotation.steps.iter().any(|s| {
            build
                .skills
                .iter()
                .any(|k| k.name == s.skill && k.at.group == at)
        });
        if !uses_group {
            return;
        }
        let dps = |calc: &mut Calc, with: Option<&GemPlace>| {
            calc.work_rotation_with(build, rotation, main, with)
                .ok()
                .and_then(|w| w.result.map(|r| r.dps))
        };
        let Some(base) = dps(self, None) else {
            return;
        };
        let mut found = Vec::new();
        for (c, t) in info.rotation_shortlist(ROTATION_SHORTLIST) {
            let place = GemPlace {
                group: at,
                target: info.candidates[c].tries[t].target,
                gem: info.candidates[c].name.clone(),
            };
            if let Some(d) = dps(self, Some(&place)) {
                found.push((c, t, d));
            }
        }
        let mut without = Vec::new();
        let on: Vec<u32> = info
            .supports
            .iter()
            .filter(|s| s.enabled && s.without.is_some())
            .map(|s| s.index)
            .collect();
        for index in on {
            let place = GemPlace {
                group: at,
                target: index,
                gem: String::new(),
            };
            if let Some(d) = dps(self, Some(&place)) {
                without.push((index, d));
            }
        }
        info.add_rotation(base, &found, &without);
    }

    pub fn gems(&mut self, main: Option<SkillAt>, group: Option<u32>) -> Result<GemsInfo> {
        let mut request = json!({ "op": "gems" });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        if let Some(g) = group {
            request["group"] = json!(g);
        }
        let v = self.ask(request, GEMS_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's support gems answer")
    }

    /// The skill rotation's steps worked out by PoB, each under its own
    /// settings (see [`pricer_core::rotation`]), for the skill `main` to
    /// be the main one again after. Nothing is kept.
    pub fn rotation(
        &mut self,
        steps: &[pricer_core::rotation::StepAsk],
        main: Option<SkillAt>,
        with: Option<&pricer_core::gems::GemPlace>,
    ) -> Result<pricer_core::rotation::RotationAnswer> {
        let mut request = json!({ "op": "rotation", "steps": steps });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        if let Some(w) = with {
            request["with"] = json!(w);
        }
        let v = self.ask(request, GEMS_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's rotation answer")
    }

    /// `rotation` worked out on the loaded build (`build`, its skills),
    /// the skill `main` made the main one again after. A step naming a
    /// skill the build lacks is a problem in the answer, not an error.
    pub fn work_rotation(
        &mut self,
        build: &CalcBuild,
        rotation: &pricer_core::rotation::Rotation,
        main: Option<SkillAt>,
    ) -> Result<pricer_core::rotation::RotationWorked> {
        self.work_rotation_with(build, rotation, main, None)
    }

    /// `work_rotation` with a support gem put in a place for it (`with`),
    /// taken back after.
    pub fn work_rotation_with(
        &mut self,
        build: &CalcBuild,
        rotation: &pricer_core::rotation::Rotation,
        main: Option<SkillAt>,
        with: Option<&pricer_core::gems::GemPlace>,
    ) -> Result<pricer_core::rotation::RotationWorked> {
        self.settle_rotation(build, rotation, main, with)
            .map(|(worked, _)| worked)
    }

    /// `work_rotation_with`, and every step's settings PoB worked out
    /// for it (all the rounds' asks as one: the optimizer asks them of
    /// each change).
    fn settle_rotation(
        &mut self,
        build: &CalcBuild,
        rotation: &pricer_core::rotation::Rotation,
        main: Option<SkillAt>,
        with: Option<&pricer_core::gems::GemPlace>,
    ) -> Result<(
        pricer_core::rotation::RotationWorked,
        Vec<pricer_core::rotation::StepAsk>,
    )> {
        use pricer_core::rotation::{RotationWorked, StepAsk, learn, simulate_rotation};
        if rotation.steps.is_empty() {
            return Ok((RotationWorked::without(build.clone(), None), Vec::new()));
        }
        let mut asks = match rotation.asks(build) {
            Ok(a) => a,
            Err(e) => {
                return Ok((RotationWorked::without(build.clone(), Some(e)), Vec::new()));
            }
        };
        let first = asks.clone();
        // Played out, the rotation shows the conditions each step is used
        // under (what earlier steps left): PoB works those out in turn,
        // until none is missing (a few rounds at most).
        let played = rotation.played_with(build);
        let mut known = Vec::new();
        let mut unknown = Vec::new();
        let mut last;
        let mut round = 0;
        loop {
            let mut answer = self.rotation(&asks, main, with)?;
            learn(&mut known, &asks, std::mem::take(&mut answer.steps));
            for u in std::mem::take(&mut answer.unknown_settings) {
                if !unknown.contains(&u) {
                    unknown.push(u);
                }
            }
            last = answer;
            round += 1;
            let missing = match simulate_rotation(rotation, &played, &known) {
                Ok(r) => r.missing,
                Err(_) => Vec::new(),
            };
            // Six rounds, not the four it was until 2026-12-22: which hits
            // are Opening Blows depends on the damage of the hits before,
            // so better numbers can show one more setting to ask for.
            if missing.is_empty() || round >= 6 {
                break;
            }
            asks = rotation
                .more_asks(build, &missing)
                .map_err(anyhow::Error::msg)?;
        }
        // Taken before the comparison below: what the optimizer asks of
        // every change is what the rotation itself is played with.
        let settled = first
            .into_iter()
            .zip(&known)
            .map(|(ask, k)| StepAsk {
                variants: k.asked.clone(),
                ..ask
            })
            .collect();
        // The fight without its opener's traps, and with each kind of them
        // first (Rotation::beside_opener): what those are used under that the
        // rotation isn't is asked for here. As many rounds, for the same
        // reason.
        let beside = rotation.beside_opener(build);
        for _ in 0..6 {
            let mut missing: Vec<(usize, pricer_core::rotation::Settings)> = Vec::new();
            for (other, played) in &beside {
                if let Ok(r) = simulate_rotation(other, played, &known) {
                    for m in r.missing {
                        if !missing.contains(&m) {
                            missing.push(m);
                        }
                    }
                }
            }
            if missing.is_empty() {
                break;
            }
            let asks = rotation
                .more_asks(build, &missing)
                .map_err(anyhow::Error::msg)?;
            let mut answer = self.rotation(&asks, main, with)?;
            learn(&mut known, &asks, std::mem::take(&mut answer.steps));
            last = answer;
        }
        Ok((
            RotationWorked::from_known(rotation, &known, last, unknown),
            settled,
        ))
    }

    /// The goals and passive points the build has, for the optimizer,
    /// for the skill `main`.
    pub fn optimize_facts(
        &mut self,
        main: Option<SkillAt>,
    ) -> Result<pricer_core::optimize::OptimizeInfo> {
        let mut request = json!({ "op": "optimize", "dry": true });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's optimizer answer")
    }

    /// The build optimizer's search for the skill `main`, each best so far
    /// given to `progress` as it comes. It runs until nothing gains, its
    /// time is up, or [`stop_file`] is made. Nothing is kept in the build.
    ///
    /// A stop file already there when it starts is honoured, not cleared:
    /// it's a Stop pressed while the search was starting (the helper
    /// loading, the rotation being settled), and clearing it here lost
    /// that Stop, leaving a search with no time limit running for good
    /// (found by the harness on Ches's PC). The callers clear a stale one
    /// before they start: [`OptimizeRun::start`] before its thread, the
    /// CLI before it calls this.
    // Only the tests call it now: the window and the CLI pass the trade
    // site along (optimize_with).
    #[cfg(test)]
    pub fn optimize(
        &mut self,
        ask: &pricer_core::optimize::OptimizeRequest,
        main: Option<SkillAt>,
        progress: &mut dyn FnMut(pricer_core::optimize::OptimizeInfo),
    ) -> Result<pricer_core::optimize::OptimizeInfo> {
        self.optimize_with(ask, main, progress, None)
    }

    /// [`Calc::optimize`], with the trade site to buy rares from: `trade`
    /// sends a slot's weighted search (PoB's, as the helper made it) and
    /// fetches its listings. Without it, a search asking to buy rares is
    /// told the site can't be reached here, and buys none (a note says so).
    pub fn optimize_with(
        &mut self,
        ask: &pricer_core::optimize::OptimizeRequest,
        main: Option<SkillAt>,
        progress: &mut dyn FnMut(pricer_core::optimize::OptimizeInfo),
        trade: Option<&mut RareSearch<'_>>,
    ) -> Result<pricer_core::optimize::OptimizeInfo> {
        self.optimize_inner(ask, main, progress, trade, None)
    }

    /// The long search (driver.lua's `long_search`): the optimizer's
    /// search, then combinations of uniques around its answer for as long
    /// as `hook` answers true to each tick. Finds and ticks go to `hook`
    /// (a find's answer is ignored). Rares are crafted, or bought through
    /// `trade` when the set-up asks to buy them (Ches, 2026-12-20: an
    /// option, for builds within what things really cost). The answer at
    /// the end is the seed's (the greedy's).
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn optimize_long(
        &mut self,
        ask: &pricer_core::optimize::OptimizeRequest,
        main: Option<SkillAt>,
        long: &pricer_core::long_search::LongAsk,
        progress: &mut dyn FnMut(pricer_core::optimize::OptimizeInfo),
        hook: &mut LongHook<'_>,
        trade: Option<&mut RareSearch<'_>>,
    ) -> Result<pricer_core::optimize::OptimizeInfo> {
        self.optimize_inner(ask, main, progress, trade, Some((long, hook)))
    }

    /// [`Calc::optimize_long`] without the trade site (the tests').
    #[cfg(test)]
    pub fn optimize_long_test(
        &mut self,
        ask: &pricer_core::optimize::OptimizeRequest,
        main: Option<SkillAt>,
        long: &pricer_core::long_search::LongAsk,
        progress: &mut dyn FnMut(pricer_core::optimize::OptimizeInfo),
        hook: &mut LongHook<'_>,
    ) -> Result<pricer_core::optimize::OptimizeInfo> {
        self.optimize_long(ask, main, long, progress, hook, None)
    }

    fn optimize_inner(
        &mut self,
        ask: &pricer_core::optimize::OptimizeRequest,
        main: Option<SkillAt>,
        progress: &mut dyn FnMut(pricer_core::optimize::OptimizeInfo),
        mut trade: Option<&mut RareSearch<'_>>,
        mut long: Option<(&pricer_core::long_search::LongAsk, &mut LongHook<'_>)>,
    ) -> Result<pricer_core::optimize::OptimizeInfo> {
        // Every listing the helper was given, by the ref it knows it by:
        // the helper sees only an item's text; the move it picks says
        // which listing, and the listing itself (seller, price, its id
        // for "Open") is put back on the move here.
        let mut listings: Vec<pricer_core::optimize::Bought> = Vec::new();
        let mut request = serde_json::to_value(ask).context("the optimizer's request")?;
        request["op"] = json!("optimize");
        // Not a part of `ask`: a long search's file is named by its set-up,
        // and a socket added to a gem would start another search.
        if let Some((build, _)) = &self.loaded {
            request["gem_sockets"] = json!(crate::gem_sockets::of(&self.calc_dir, build));
        }
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        // The skill rotation's DPS as the goal: every setting its steps
        // are used under, worked out once here; the search sends PoB's
        // numbers for them with each change, and the rotation is played
        // out here.
        // Why settle the rotation here, once: the steps' settings come out
        // of a few rounds of asking PoB and playing out (each round shows
        // which conditions the steps are really used under). Doing those
        // rounds for every try of the search would multiply its time;
        // settled once on the build as it is, each try asks PoB only for
        // those settings and the rotation is played out here, where
        // rotation.rs (its only copy) lives.
        let mut rotating = None;
        // The helper gets the settled asks instead of the rotation itself.
        if let Some(map) = request.as_object_mut() {
            map.remove("rotation");
        }
        if ask.goal == pricer_core::optimize::ROTATION_GOAL {
            let rotation = ask
                .rotation
                .as_ref()
                .filter(|r| !r.steps.is_empty())
                .context("no skill rotation is kept for this build: make one in the Skill rotation window")?;
            let build = self.build.clone().context("no build loaded")?;
            let (worked, steps) = self.settle_rotation(&build, rotation, main, None)?;
            if let Some(problem) = worked.problem {
                bail!("the skill rotation: {problem}");
            }
            let played = rotation.played_with(&build);
            request["rotation_steps"] = json!(steps);
            rotating = Some((rotation.clone(), played, steps));
        }
        if let Some((ask, _)) = &long {
            let mut ask = (*ask).clone();
            // A ref in the seed is another helper's (kept before finds
            // named their listings): here it would name some other one.
            for m in ask.seed.iter_mut().flat_map(|s| &mut s.moves) {
                m.trade_ref = None;
            }
            request["long"] = json!(ask);
        }
        let line = request.to_string();
        self.send(line)?;
        loop {
            let v = self.answer(OPTIMIZE_STEP_TIMEOUT)?;
            // The search asking for a try's rotation DPS (see driver.lua's
            // rotation_dps): it waits on its stdin for the answer, so one
            // line must always go back, 0 when the numbers don't read.
            if v["rotation_numbers"].as_bool() == Some(true) {
                let dps = match &rotating {
                    Some((rotation, played, steps)) => {
                        // A try that can't be played out counts as no
                        // damage: the search just moves on.
                        rotation_dps(rotation, played, steps, &v["steps"]).unwrap_or(0.0)
                    }
                    None => 0.0,
                };
                let back = json!({ "dps": dps }).to_string();
                self.send(back)?;
                continue;
            }
            // The search asking for a slot's listings (see driver.lua's
            // listings_for): as with the rotation's numbers, one line
            // must always go back.
            if v["trade_search"].as_bool() == Some(true) {
                let answer = match trade.as_mut() {
                    Some(search) => {
                        // 0 (or none, from an older driver): any price.
                        let budget = v["budget"].as_f64().filter(|b| *b > 0.0);
                        rare_listings(&mut **search, &v["query"], budget, &mut listings)
                    }
                    None => json!({
                        "ok": false,
                        "error": "the trade site can't be searched from here",
                    }),
                };
                let back = answer.to_string();
                self.send(back)?;
                continue;
            }
            // The long search's tick: where a worker stands; it waits for
            // a line saying whether to go on (held back while paused).
            if v["long_tick"].as_bool() == Some(true) {
                let go = match long.as_mut() {
                    Some((_, hook)) => hook(LongEvent::Tick {
                        cursor: v["cursor"].clone(),
                        tried: v["tried"].as_u64().unwrap_or(0),
                    }),
                    None => false,
                };
                let back = if go {
                    json!({ "go": true })
                } else {
                    json!({ "stop": true })
                }
                .to_string();
                self.send(back)?;
                continue;
            }
            // An old find tried again: nothing goes back.
            if v["long_tried_again"].as_bool() == Some(true) {
                if let Some((_, hook)) = long.as_mut()
                    && let Ok(combo) = serde_json::from_value(v["combo"].clone())
                {
                    hook(LongEvent::TriedAgain(combo));
                }
                continue;
            }
            // A long search's find: nothing goes back.
            if v["long_find"].as_bool() == Some(true) {
                if let Some((_, hook)) = long.as_mut() {
                    match serde_json::from_value::<pricer_core::long_search::Find>(
                        v["find"].clone(),
                    ) {
                        Ok(mut find) => {
                            // Now, while this helper's refs mean
                            // something: finds were kept without their
                            // listings (no seller, price or link to buy
                            // from) until 2026-12-24.
                            name_listings(&mut find.moves, &listings);
                            hook(LongEvent::Find(Box::new(find)));
                        }
                        // The find's JSON goes in the log (cut short):
                        // without it, a find lost overnight can't be
                        // traced to the number that broke it.
                        Err(e) => {
                            let raw = v["find"].to_string();
                            let cut: String = raw.chars().take(4000).collect();
                            tracing::warn!(error = %e, find = %cut, "a long search's find didn't read");
                        }
                    }
                }
                continue;
            }
            let mut info: pricer_core::optimize::OptimizeInfo =
                serde_json::from_value(v.clone()).context("PoB's optimizer answer")?;
            name_listings(&mut info.moves, &listings);
            if v["progress"].as_bool() == Some(true) {
                progress(info);
            } else {
                let _ = std::fs::remove_file(stop_file(&self.calc_dir));
                // Skips belong to the search that just ended: one left
                // over would skip that phase from the next search's start.
                let _ = std::fs::remove_file(skip_file(&self.calc_dir));
                let _ = std::fs::remove_file(focus_file(&self.calc_dir));
                return Ok(info);
            }
        }
    }

    /// PoB's "Import Item": the build at `path` with `item` (PoB's text)
    /// added and worn in `slot`. The build's new text, for the caller to
    /// save; the build loaded is then PoB's in-memory copy.
    pub fn trade_equip(&mut self, path: &Path, slot: &str, item: &str) -> Result<String> {
        self.load(path)?;
        self.loaded = None;
        self.edits = Edits::default();
        let v = self.ask(
            json!({ "op": "trade_equip", "slot": slot, "item": item }),
            LOAD_TIMEOUT,
        )?;
        self.build = serde_json::from_value(v.clone()).ok();
        v["xml"]
            .as_str()
            .map(str::to_owned)
            .context("PoB wrote no build")
    }

    /// From now on, edits live only in PoB's memory: none is kept as a
    /// plan on disk (`plans/`), so nothing the overlay or a later run sees
    /// changes. For `compare`, which edits scratch copies of a build:
    /// without this, each edit would leave a plan keyed by the scratch
    /// file's path in the cache, never cleaned up.
    pub fn scratch(&mut self) {
        self.scratch = true;
    }

    /// The files loaded from now on are copies of `build`: what the app
    /// keeps about a build by its file (what the gems its import left out
    /// need) is looked up under that one.
    pub fn copy_of(&mut self, build: &Path) {
        self.copy_of = Some(build.to_owned());
    }

    /// Loads the build file afresh, dropping the edits held in memory (a
    /// plan kept on disk for it still comes back, as with [`Calc::load`]).
    /// `compare` starts each variant this way, from the same base.
    pub fn reload(&mut self, path: &Path) -> Result<&CalcBuild> {
        self.loaded = None;
        self.build = None;
        self.edits = Edits::default();
        self.load(path)
    }

    /// Forgets the build loaded and its plan, so that the next
    /// [`Calc::load`] reads both from their files again.
    pub(super) fn forget(&mut self) {
        self.loaded = None;
        self.build = None;
        self.edits = Edits::default();
        self.settled = None;
    }

    /// PoB's raw output numbers (`mainOutput`) by key for the skill `main`
    /// (`None`: the build's own main skill), with the build's facts; `all`
    /// adds every top-level number and flag. Keys PoB lacks are left out.
    pub fn output(
        &mut self,
        keys: &[String],
        all: bool,
        main: Option<SkillAt>,
    ) -> Result<(CalcBuild, std::collections::BTreeMap<String, Value>)> {
        let mut request = json!({ "op": "output", "keys": keys, "all": all });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let mut v = self.ask(request, COMPARE_TIMEOUT)?;
        let values = serde_json::from_value(v["values"].take()).unwrap_or_default();
        let build = serde_json::from_value(v).context("PoB's output answer")?;
        Ok((build, values))
    }

    /// The edits held in PoB's copy of the loaded build.
    pub fn edits(&self) -> Edits {
        self.edits
    }

    /// One change to the loaded build in PoB's memory, worked out for the
    /// skill `main` (`None`: the build's own main skill). Kept until
    /// [`Calc::save`], undone by [`Calc::undo`]; the file isn't touched.
    pub fn edit(&mut self, change: &Change, main: Option<SkillAt>) -> Result<Edited> {
        let mut request = json!({ "op": "edit", "change": change });
        self.edit_like(&mut request, main)
    }

    /// Takes back the last edit (or redo).
    pub fn undo(&mut self, main: Option<SkillAt>) -> Result<Edited> {
        self.edit_like(&mut json!({ "op": "undo" }), main)
    }

    /// Makes again the last edit undone.
    pub fn redo(&mut self, main: Option<SkillAt>) -> Result<Edited> {
        self.edit_like(&mut json!({ "op": "redo" }), main)
    }

    fn edit_like(&mut self, request: &mut Value, main: Option<SkillAt>) -> Result<Edited> {
        if self.loaded.is_none() || self.build.is_none() {
            bail!("no build loaded");
        }
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request.take(), COMPARE_TIMEOUT)?;
        let edited: Edited = serde_json::from_value(v).context("PoB's edit answer")?;
        self.edits = edited.edits;
        // The skills as the plan has them: a skill the plan added (or took
        // away) is found by name when a window picks it.
        if let Some(build) = self.build.as_mut() {
            build.skills = edited.build.skills.clone();
        }
        // Kept on disk at each step: the plan outlives the helper and the
        // app until it's saved or dropped.
        if self.edits.unsaved
            && let Some((path, _)) = self.loaded.clone()
            && let Err(e) = self.keep_plan(&path)
        {
            tracing::warn!(error = format!("{e:#}"), "keeping the plan");
        }
        Ok(edited)
    }

    /// Writes the loaded build, with its edits, to its file (the file as
    /// it was kept in the backups folder). Refused if the file changed
    /// since it was loaded (PoB saved it, an import), unless `anyway`.
    /// The backup's path.
    pub fn save(&mut self, anyway: bool) -> Result<PathBuf> {
        let (path, loaded_at) = self.loaded.clone().context("no build loaded")?;
        let modified = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .with_context(|| format!("reading {}", path.display()))?;
        if modified != loaded_at && !anyway {
            bail!(
                "{} was changed since it was loaded; save anyway to replace it",
                path.display()
            );
        }
        let before = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned());
        let v = self.ask(json!({ "op": "save", "name": name }), LOAD_TIMEOUT)?;
        let xml = v["xml"].as_str().context("PoB wrote no build")?;
        let backup = files::keep_backup(&self.calc_dir.join("backups"), &path, &before)?;
        files::write_replacing(&path, xml)?;
        let saved_at = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .with_context(|| format!("reading {}", path.display()))?;
        let plan = self.plan_file(&path);
        let _ = std::fs::remove_file(plan.with_extension("base"));
        let _ = std::fs::remove_file(plan);
        self.loaded = Some((path, saved_at));
        self.build = serde_json::from_value(v.clone()).ok().or(self.build.take());
        self.edits = serde_json::from_value(v["edits"].clone()).unwrap_or_default();
        Ok(backup)
    }

    pub(super) fn plan_file(&self, path: &Path) -> PathBuf {
        plan_file(&self.calc_dir, path)
    }

    /// Keeps the loaded build's plan (PoB's text of it as edited) for the
    /// next time `path` is loaded.
    fn keep_plan(&mut self, path: &Path) -> Result<()> {
        if self.scratch {
            return Ok(());
        }
        let v = self.ask(
            json!({ "op": "save", "name": "plan", "plan": true }),
            LOAD_TIMEOUT,
        )?;
        let xml = v["xml"].as_str().context("PoB wrote no build")?;
        let file = self.plan_file(path);
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        files::write_replacing(&file, xml)?;
        // The file the plan stands on, by its modified time when loaded.
        if let Some((_, at)) = &self.loaded {
            let since = at.duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
            files::write_replacing(
                &file.with_extension("base"),
                &format!("{} {}", since.as_secs(), since.subsec_nanos()),
            )?;
        }
        Ok(())
    }

    /// Drops the plan on the loaded build: the build as its file has it.
    pub fn drop_plan(&mut self) -> Result<&CalcBuild> {
        let (path, _) = self.loaded.clone().context("no build loaded")?;
        let plan = self.plan_file(&path);
        let _ = std::fs::remove_file(plan.with_extension("base"));
        let _ = std::fs::remove_file(plan);
        self.loaded = None;
        self.edits = Edits::default();
        self.load(&path)
    }

    /// Whether the helper still runs and can be used.
    pub fn alive(&mut self) -> bool {
        !self.stopped && matches!(self.child.try_wait(), Ok(None))
    }

    pub(super) fn stop(&mut self) {
        self.stopped = true;
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Calc {
    fn drop(&mut self) {
        self.stop();
    }
}
