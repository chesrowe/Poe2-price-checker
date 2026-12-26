//! Path of Building's files and what is put into its Lua: where a copy is,
//! the driver, the search parts beside it, and the app's patches.

use super::*;

/// The driver run with LuaJIT.
pub const DRIVER: &str = include_str!("driver.lua");

/// The long search's search over whole passive trees, the part that needs
/// no PoB: a module of its own (the driver's global `POE2_PRICER_TREES`),
/// so it's tested on small made-up trees without PoB, and adds nothing to
/// `ops.optimize`, which is near Lua's limit of 200 locals.
pub const TREE_SEARCH: &str = include_str!("tree_search.lua");

/// The long search's combinations of uniques (the driver's global
/// `POE2_PRICER_COMBOS`), a module of its own for the same reasons.
pub const COMBOS: &str = include_str!("combos.lua");

/// What the app counts of every notable, keystone, ascendancy passive and
/// unique (the driver's global `POE2_PRICER_COVERAGE`), for the running
/// list in `docs/coverage`; a module of its own for the same reasons.
pub const COVERAGE: &str = include_str!("coverage.lua");

/// The app's patches to PoB (`patches/*.lua`): mod lines and options PoB
/// doesn't have yet, each used only where PoB's own reading fails. Name,
/// what it is (for the Configuration window), source.
pub const PATCHES: &[(&str, &str)] = &[
    ("ambush", include_str!("patches/ambush.lua")),
    ("darkness", include_str!("patches/darkness.lua")),
    ("shade", include_str!("patches/shade.lua")),
    ("necrotic", include_str!("patches/necrotic.lua")),
    (
        "ailment_recently",
        include_str!("patches/ailment_recently.lua"),
    ),
    ("glory", include_str!("patches/glory.lua")),
    ("withered", include_str!("patches/withered.lua")),
    ("perfect_crime", include_str!("patches/perfect_crime.lua")),
    ("bat_storm", include_str!("patches/bat_storm.lua")),
    ("vipers", include_str!("patches/vipers.lua")),
    ("impale", include_str!("patches/impale.lua")),
    ("gas_traps", include_str!("patches/gas_traps.lua")),
    ("viper_dual", include_str!("patches/viper_dual.lua")),
    ("cooldown_uses", include_str!("patches/cooldown_uses.lua")),
    (
        "critical_weakness",
        include_str!("patches/critical_weakness.lua"),
    ),
    ("elusive_shade", include_str!("patches/elusive_shade.lua")),
    ("killstreak", include_str!("patches/killstreak.lua")),
    ("jagged_edge", include_str!("patches/jagged_edge.lua")),
    ("ghost_dance", include_str!("patches/ghost_dance.lua")),
    ("lucky_ailments", include_str!("patches/lucky_ailments.lua")),
    ("lucky_deflect", include_str!("patches/lucky_deflect.lua")),
    (
        "corrupted_blood",
        include_str!("patches/corrupted_blood.lua"),
    ),
    ("plague", include_str!("patches/plague.lua")),
    ("pure_brutality", include_str!("patches/pure_brutality.lua")),
    (
        "herald_of_plague",
        include_str!("patches/herald_of_plague.lua"),
    ),
    ("multitrap", include_str!("patches/multitrap.lua")),
    ("trap_order", include_str!("patches/trap_order.lua")),
    ("missing_life", include_str!("patches/missing_life.lua")),
    ("unknown_gems", include_str!("patches/unknown_gems.lua")),
    ("rage", include_str!("patches/rage.lua")),
];

/// The patches turned off (`pob_patches_off`), as the app has them now:
/// a helper started with others gives way to a new one.
static PATCHES_OFF: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// Sets the patches turned off (the config's `pob_patches_off`), for
/// helpers asked for from now on: one running with others restarts.
pub fn set_patches_off(names: &[String]) {
    *PATCHES_OFF.lock().unwrap() = normal_patches_off(&names.join(","));
}

pub(super) fn patches_off() -> String {
    PATCHES_OFF.lock().unwrap().clone()
}

/// Names sorted, without blanks or repeats: one spelling per set.
fn normal_patches_off(names: &str) -> String {
    let mut v: Vec<&str> = names
        .split(',')
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .collect();
    v.sort_unstable();
    v.dedup();
    v.join(",")
}

/// Names another PoB to run instead of the app's own copy, as the other
/// `POE2_PRICER_*` stand-ins do: for tests, the harness and agents on a
/// clone of PoB's source. Not a setting: nobody using the app has, or
/// should need, a Path of Building of their own (Ches, 2026-12-23).
pub const POB_DIR_VAR: &str = "POE2_PRICER_POB_DIR";

/// The PoB the helper runs: the app's own copy ([`crate::pob_copy`]).
/// `cache_dir` is the app's cache. An installed Path of Building is never
/// looked for: its version could differ from the one the app was checked
/// with, so the same build would show other numbers.
pub fn resolve(cache_dir: &Path) -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os(POB_DIR_VAR).filter(|d| !d.is_empty()) {
        return find(Path::new(&dir));
    }
    match crate::pob_copy::in_use(cache_dir) {
        Some((_, dir)) => Ok(dir),
        None => bail!("{}", crate::pob_copy::not_ready(cache_dir)),
    }
}

/// Whether the app is still to fetch the PoB it runs: an import by itself
/// waits for it instead of failing.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn not_fetched(cache_dir: &Path) -> bool {
    resolve(cache_dir).is_err()
}

/// The PoB at `dir`, checked: the folder it runs from (`Launch.lua` in
/// it). A clone of PoB's source (`src/Launch.lua`, `runtime/lua/`) is
/// taken too, as its `src` folder.
pub fn find(dir: impl AsRef<Path>) -> Result<PathBuf> {
    // Absolute: the helper starts in it, and PoB loads from it.
    let dir = std::path::absolute(dir.as_ref())
        .with_context(|| format!("the PoB at {}", dir.as_ref().display()))?;
    let dir = if !dir.join("Launch.lua").is_file() && dir.join("src").join("Launch.lua").is_file() {
        dir.join("src")
    } else {
        dir
    };
    if !dir.join("Launch.lua").is_file() {
        bail!(
            "no Path of Building (PoE2) at {} (Launch.lua)",
            dir.display()
        );
    }
    Ok(dir)
}

/// `poe2-pricer pob-calc`: runs [`DRIVER`] with the LuaJIT built into this
/// program, in PoB's folder `dir`, until standard input ends.
///
/// No DLL of PoB's is loaded: LuaJIT is ours (`mlua`, vendored), and the
/// two native helpers PoB's calculations use are stood in for by
/// [`native`] (zlib's Deflate and Inflate) and the driver (`lua-utf8`).
/// So it runs wherever this program does, and PoB's updater is never kept
/// from replacing a file this helper holds.
pub fn host(dir: &Path) -> Result<()> {
    std::env::set_current_dir(dir).with_context(|| format!("entering {}", dir.display()))?;
    // The safe libraries, and the debug library (the driver keeps only
    // traceback and getinfo of it, as PoB uses); never LuaJIT's FFI.
    let libs = mlua::StdLib::ALL_SAFE | mlua::StdLib::DEBUG;
    // SAFETY: `unsafe_new_with` is unsafe only because the debug library
    // can break Lua's memory safety; the driver removes all of it but
    // traceback and getinfo before any of PoB's code runs.
    let lua = unsafe { mlua::Lua::unsafe_new_with(libs, mlua::LuaOptions::new()) };
    native::install(&lua).map_err(|e| anyhow!("the native helpers: {e}"))?;
    install_patches(&lua).map_err(|e| anyhow!("the patches: {e}"))?;
    install_anoints(&lua).map_err(|e| anyhow!("the anoints: {e}"))?;
    install_search_parts(&lua).map_err(|e| anyhow!("the search's parts: {e}"))?;
    lua.load(DRIVER)
        .set_name("=poe2-pricer-driver")
        .exec()
        .map_err(|e| anyhow!("the driver stopped: {e}"))
}

/// The parts of the search that need no PoB ([`TREE_SEARCH`],
/// [`COMBOS`], [`COVERAGE`]), as the driver's globals.
fn install_search_parts(lua: &mlua::Lua) -> mlua::Result<()> {
    for (global, name, source) in [
        ("POE2_PRICER_TREES", "=poe2-pricer-trees", TREE_SEARCH),
        ("POE2_PRICER_COMBOS", "=poe2-pricer-combos", COMBOS),
        ("POE2_PRICER_COVERAGE", "=poe2-pricer-coverage", COVERAGE),
    ] {
        let module: mlua::Table = lua.load(source).set_name(name).eval()?;
        lua.globals().set(global, module)?;
    }
    Ok(())
}

/// The patches, and the names of those turned off (from the environment
/// the app started the helper with), as the driver's globals.
fn install_patches(lua: &mlua::Lua) -> mlua::Result<()> {
    let list = lua.create_table()?;
    for (i, (name, source)) in PATCHES.iter().enumerate() {
        let p = lua.create_table()?;
        p.set("name", *name)?;
        p.set("source", *source)?;
        list.set(i + 1, p)?;
    }
    lua.globals().set("POE2_PRICER_PATCHES", list)?;
    let off = std::env::var(PATCHES_OFF_VAR).unwrap_or_default();
    lua.globals().set("POE2_PRICER_PATCHES_OFF", off)
}

/// `POE2_PRICER_ANOINTS_JSON()`: the game's anoints as the app keeps them
/// (`{"ailments38": ["Paranoia", "Greed", "Isolation"], ...}`), read when
/// the driver first asks (the app may write them after the helper
/// started); `nil` while there are none.
fn install_anoints(lua: &mlua::Lua) -> mlua::Result<()> {
    let read = lua.create_function(|_, ()| {
        let Some(dir) = std::env::var_os("POE2_PRICER_CALC_DIR") else {
            return Ok(None);
        };
        let path = crate::game_data::anoints_file(Path::new(&dir));
        Ok(std::fs::read_to_string(path).ok())
    })?;
    lua.globals().set("POE2_PRICER_ANOINTS_JSON", read)
}

/// The helper's environment variable naming the patches turned off.
pub(super) const PATCHES_OFF_VAR: &str = "POE2_PRICER_PATCHES_OFF";
