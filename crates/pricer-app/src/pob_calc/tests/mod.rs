//! The tests of `pob_calc`. What needs no Path of Building is here, with what
//! the rest share; the others go by what they are about, a file each (they
//! were one 10,000-line module at the end of `mod.rs` until 2026-12-24).

mod audit;
mod audit_optimizer;
mod edit;
mod import;
mod long_search;
mod mechanics;
pub(crate) mod optimizer;
mod rotation;
mod trader;

use super::*;

/// The driver and every patch compile with the LuaJIT built into the
/// app. Only the ignored tests (PoB's source needed) ran the driver,
/// so a driver Lua refuses to load reached main unseen on 2026-12-19:
/// the long search (PR 147) and the radius jewels (PR 157), merged
/// one after the other, took `ops.optimize` past Lua's 200 locals a
/// function ("function at line ... has more than 200 local
/// variables"), and every PoB window and command stopped at "Path of
/// Building didn't start". Compiling isn't running: nothing of PoB's
/// is needed, so this runs everywhere.
#[test]
fn the_driver_and_its_patches_compile() {
    let lua = mlua::Lua::new();
    lua.load(DRIVER)
        .set_name("=poe2-pricer-driver")
        .into_function()
        .unwrap_or_else(|e| panic!("the driver doesn't compile: {e}"));
    lua.load(TREE_SEARCH)
        .set_name("=poe2-pricer-trees")
        .into_function()
        .unwrap_or_else(|e| panic!("the tree search doesn't compile: {e}"));
    lua.load(COVERAGE)
        .set_name("=poe2-pricer-coverage")
        .into_function()
        .unwrap_or_else(|e| panic!("the coverage list doesn't compile: {e}"));
    for (name, source) in PATCHES {
        lua.load(*source)
            .set_name(format!("={name}"))
            .into_function()
            .unwrap_or_else(|e| panic!("patch {name} doesn't compile: {e}"));
    }
}

/// A made-up tree for [`TREE_SEARCH`], and what's asked of it. The
/// class starts at 1; the build has 2, 3 and 4 (a way out ending in 4,
/// worth little). Off 2: a bare way of seven (11 to 17) to a rich
/// passive, 18, past the optimizer's own reach. Off 1: 21, then 22;
/// neither worth anything alone, much together. 31, off 4, is a
/// keystone.
const SMALL_TREE: &str = r#"
        local M = ...
        local joined = {
            {1, 2}, {2, 3}, {3, 4}, {2, 11}, {11, 12}, {12, 13}, {13, 14}, {14, 15}, {15, 16},
            {16, 17}, {17, 18}, {1, 21}, {21, 22}, {4, 31},
        }
        local links = {}
        for _, j in ipairs(joined) do
            for i = 1, 2 do
                links[j[i]] = links[j[i]] or {}
                table.insert(links[j[i]], j[3 - i])
            end
        end
        local seed = 1
        function searcher(o)
            local g = {
                links = links, global = { [31] = true }, named = { [4] = true, [18] = true, [22] = true },
                flex = {}, roots = { 1 }, start = { [2] = 0, [3] = 0, [4] = 0 }, fixed = {}, free = {},
                points = 0, respec = 0, modes = { 0 }, cap = 24,
                rand = function()
                    seed = (seed * 48271) % 2147483647
                    return (seed - 1) / 2147483646
                end,
            }
            for k, v in pairs(o) do g[k] = v end
            return M.new(g)
        end
        function measured(o)
            local m = {
                base = { [2] = 0, [3] = 0, [4] = 0 },
                worth = { [0] = { [4] = 0.01, [18] = 0.5 }, {}, {} }, pairs = {}, moves = {}, slack = {},
            }
            for k, v in pairs(o) do m[k] = v end
            return m
        end
        function ids(tree)
            local l = {}
            for id, set in pairs(tree) do l[#l + 1] = set == 0 and tostring(id) or id .. "/" .. set end
            table.sort(l)
            return table.concat(l, " ")
        end
    "#;

fn small_tree(check: &str) {
    let lua = mlua::Lua::new();
    let module: mlua::Table = lua.load(TREE_SEARCH).eval().unwrap();
    lua.load(SMALL_TREE).call::<()>(module).unwrap();
    lua.load(check)
        .exec()
        .unwrap_or_else(|e| panic!("{check}\n{e}"));
}

/// The Trader's scores ask, after each listing, whether the skill
/// rotation could be worked out with it: one that couldn't used to put
/// every listing after it down as bad too (found in the audit of
/// 2026-12-24). The function is run alone, cut out of the driver, with
/// stand-ins for PoB: a real listing PoB chokes on is hard to come by.
#[test]
fn one_listing_the_rotation_fails_on_spoils_no_other() {
    let from = DRIVER.find("local function with_rotation_dps(").unwrap();
    let to = DRIVER
        .find("-- PoB's weighted search for a slot, as its")
        .unwrap();
    let check = r#"
            local broken = false
            make_rotation_dps = function()
                return function(override)
                    if broken or (override and override.bad) then error("it broke", 0) end
                    return 100
                end
            end
            local tab = {}
            function tab:GetMiscCalculator() return function() return {} end, {} end
            local req = { rotation_steps = { {} } }
            local calc, _, raise = rotation_calculator({ calcsTab = tab }, req)
            calc({ bad = true })
            assert(not pcall(raise), "the bad listing says why")
            assert(calc({}).RotationDPS == 100)
            local ok, err = pcall(raise)
            assert(ok, "the next listing is fine, but: " .. tostring(err))
            -- The build's own rotation failing: no listing can be scored.
            broken = true
            _, _, raise = rotation_calculator({ calcsTab = tab }, req)
            assert(not pcall(raise) and not pcall(raise))
        "#;
    let lua = mlua::Lua::new();
    lua.load(format!(
        "local ROTATION_STAT = 'RotationDPS'\nlocal make_rotation_dps\n{}\n{check}",
        &DRIVER[from..to]
    ))
    .exec()
    .unwrap();
}

/// Every pair of different uniques in the two ring slots is tried, once,
/// whichever way round (rings are alike), whatever order the options
/// come in. They come best first since 2026-12-20, and until 2026-12-24
/// a pair whose better ring was later in the alphabet was refused both
/// ways round: about half of all pairs never tried. One way round alone
/// in the list (each slot has its own budget, and what a slot wears
/// already isn't an option there) is tried as it is.
#[test]
fn the_long_search_tries_every_pair_of_rings_once() {
    let lua = mlua::Lua::new();
    let module: mlua::Table = lua.load(COMBOS).eval().unwrap();
    let check = r#"
            local M = ...
            local function pool_of(list)
                local pool = {}
                for i, o in ipairs(list) do
                    pool[i] = { slot = { name = o[1], jewelry = true }, u = { name = o[2] } }
                end
                return pool
            end
            local function tried(list, k, worn)
                local pool, idx, seen = pool_of(list), {}, {}
                for i = 1, k do idx[i] = i end
                repeat
                    if M.valid(pool, idx, worn or {}, false) then
                        local names = {}
                        for _, i in ipairs(idx) do names[#names + 1] = pool[i].u.name end
                        table.sort(names)
                        local key = table.concat(names, "+")
                        assert(not seen[key], "twice: " .. key)
                        seen[key] = true
                    end
                until not M.next_index(idx, #pool)
                local keys = {}
                for key in pairs(seen) do keys[#keys + 1] = key end
                table.sort(keys)
                assert(M.count(pool, k, worn or {}, false) == #keys)
                return table.concat(keys, " ")
            end
            local function is(got, want) assert(got == want, "tried '" .. got .. "', not '" .. want .. "'") end
            -- Best first: C, then A, then B.
            local best_first = {
                { "Ring 1", "C" }, { "Ring 2", "C" }, { "Ring 1", "A" },
                { "Ring 2", "A" }, { "Ring 1", "B" }, { "Ring 2", "B" },
            }
            is(tried(best_first, 2), "A+B A+C B+C")
            is(tried({
                { "Ring 1", "A" }, { "Ring 2", "A" }, { "Ring 1", "B" },
                { "Ring 2", "B" }, { "Ring 1", "C" }, { "Ring 2", "C" },
            }, 2), "A+B A+C B+C")
            -- With another slot's unique in it as well.
            local with_belt = { { "Belt", "X" } }
            for _, o in ipairs(best_first) do with_belt[#with_belt + 1] = o end
            is(tried(with_belt, 3), "A+B+X A+C+X B+C+X")
            -- B only fits Ring 1, A only Ring 2: that way round, then.
            is(tried({ { "Ring 1", "B" }, { "Ring 2", "A" } }, 2), "A+B")
            is(tried({ { "Ring 2", "A" }, { "Ring 1", "B" } }, 2), "A+B")
            -- Never the same unique in both, nor one worn elsewhere.
            is(tried({ { "Ring 1", "A" }, { "Ring 2", "A" } }, 2), "")
            is(tried({ { "Ring 1", "A" }, { "Belt", "X" } }, 2, { ["Ring 2"] = "A" }), "")
            -- A third ring slot: every three once.
            local three = {}
            for _, name in ipairs({ "C", "A", "B" }) do
                for n = 1, 3 do three[#three + 1] = { "Ring " .. n, name } end
            end
            is(tried(three, 3), "A+B+C")
        "#;
    lua.load(check)
        .call::<()>(module)
        .unwrap_or_else(|e| panic!("{e}"));
}

/// What the optimizer's own passive search can't do: give up what the
/// build has for something eight passives away.
#[test]
fn the_tree_search_gives_up_a_branch_for_one_further_off() {
    small_tree(
        r#"
            local s = searcher({ points = 6, respec = 2 })
            local list = s:propose(measured({}), { [2] = 0, [3] = 0, [4] = 0 }, 300, 5)
            assert(ids(list[1].tree) == "11 12 13 14 15 16 17 18 2", ids(list[1].tree))
            assert(s:valid(list[1].tree))
            -- One refund fewer doesn't reach it, and the search knows.
            local short = searcher({ points = 6, respec = 1 })
            for _, e in ipairs(short:propose(measured({}), { [2] = 0, [3] = 0, [4] = 0 }, 300, 5)) do
                assert(not e.tree[18] and short:valid(e.tree), ids(e.tree))
            end
        "#,
    );
}

/// Two passives worth nothing alone, much together, are found as a
/// pair; without the pair known they aren't taken.
#[test]
fn the_tree_search_takes_passives_that_pay_off_together() {
    small_tree(
        r#"
            local start = { [2] = 0, [3] = 0, [4] = 0 }
            local s = searcher({ points = 2 })
            local list = s:propose(measured({ pairs = { { a = 21, b = 22, extra = 0.3 } } }), start, 300, 5)
            assert(ids(list[1].tree) == "2 21 22 3 4", ids(list[1].tree))
            assert(math.abs(list[1].guess - 0.3) < 1e-9, list[1].guess)
            assert(ids(searcher({ points = 2 }):propose(measured({}), start, 300, 5)[1].tree) == "2 3 4")
        "#,
    );
}

/// The rules a tree must keep: a passive that must stay is never torn
/// out, nor the way to it; no more points or refunds than allowed; a
/// shared passive never hangs from a weapon set's; a keystone is never
/// one set's; the two sets' passives share points.
#[test]
fn the_tree_search_keeps_the_games_rules() {
    small_tree(
        r#"
            local s = searcher({ points = 6, respec = 3, fixed = { [4] = true } })
            assert(s:without({ [2] = 0, [3] = 0, [4] = 0 }, 3) == nil)
            for _, e in ipairs(s:propose(measured({}), { [2] = 0, [3] = 0, [4] = 0 }, 300, 5)) do
                assert(e.tree[4] and e.tree[3] and e.tree[2], ids(e.tree))
            end
            local function refused(o, tree)
                assert(not searcher(o):valid(tree), ids(tree))
            end
            local all = { points = 9, respec = 9, modes = { 0, 1, 2 } }
            refused(all, { [3] = 0, [4] = 0 })
            refused({ points = 0 }, { [2] = 0, [3] = 0, [4] = 0, [11] = 0 })
            refused({ points = 0 }, { [2] = 0, [3] = 0 })
            refused(all, { [2] = 0, [3] = 1, [4] = 0 })
            refused(all, { [2] = 0, [3] = 1, [4] = 2 })
            refused(all, { [2] = 0, [3] = 0, [4] = 0, [31] = 1 })
            refused({ points = 9, respec = 9, cap = 1 }, { [2] = 0, [3] = 1, [4] = 1 })
            local both = searcher(all)
            assert(both:valid({ [2] = 0, [3] = 1, [4] = 1, [11] = 2 }))
            assert(both:used({ [2] = 0, [3] = 1, [4] = 1, [11] = 2 }) == 3)
        "#,
    );
}

/// A tree that breaks a guard by the sums is guessed worse, not put
/// first; and what PoB says of the trees tried brings an overshooting
/// worth down.
#[test]
fn the_tree_search_heeds_the_guards_and_learns_from_misses() {
    small_tree(
        r#"
            local start = { [2] = 0, [3] = 0, [4] = 0 }
            local far = { [2] = 0, [3] = 0, [4] = 0 }
            for id = 11, 18 do far[id] = 0 end
            local s = searcher({ points = 8 })
            local m = measured({ slack = { 0 }, moves = { [18] = { -2 } } })
            assert(s:guess(m, far) < 0, s:guess(m, far))
            m = measured({ slack = { 3 }, moves = { [18] = { -2 } } })
            assert(math.abs(s:guess(m, far) - 0.5) < 1e-9)
            -- PoB made it 10%, not 50%.
            s:learn(m, { { tree = far, gain = 0.1, slack = { 1 } } })
            assert(math.abs(s:guess(m, far) - 0.1) < 0.05, s:guess(m, far))
            -- What new attribute passives gave is no credit to the rest:
            -- 18 still costs 0.2 when PoB has 0.8 with 1.0 of it theirs
            -- (counted in, the next trees came out short of dexterity).
            m = measured({ slack = { 0 }, moves = { [18] = { -0.2 } } })
            s:learn(m, { { tree = far, slack = { 0.8 }, given = { 1.0 } } })
            assert(math.abs(m.moves[18][1] + 0.2) < 1e-9, m.moves[18][1])
            s:learn(m, { { tree = far, slack = { 0.8 } } })
            assert(m.moves[18][1] > 0, m.moves[18][1])
        "#,
    );
}

/// The rows a tree is told in: what's refunded, then each step to a
/// passive worth naming with what's picked up on the way.
#[test]
fn a_searched_tree_is_told_in_steps() {
    small_tree(
        r#"
            local tree = { [2] = 0, [21] = 0, [22] = 0 }
            for id = 11, 18 do tree[id] = 0 end
            local refunds, rows = searcher({ points = 8, respec = 2 }):rows(tree)
            assert(table.concat(refunds, " ") == "3 4")
            assert(#rows == 2 and rows[1].id == 22 and #rows[1].ids == 2, #rows)
            assert(rows[2].id == 18 and #rows[2].ids == 8)
        "#,
    );
}

/// A plan kept from an earlier run holds the due import back, though
/// the helper hasn't loaded the build yet (nothing is open in it).
/// Before, only a plan open in the helper did: just after a restart
/// the due import went in under the plan. Seventh audit, finding 1.
#[test]
fn a_kept_plan_holds_the_due_import_back_before_the_build_is_loaded() {
    let cache = tempfile::tempdir().unwrap();
    let build = cache.path().join("Poison Shadow.xml");
    std::fs::write(&build, "<PathOfBuilding2/>").unwrap();
    assert!(!import_waits(false, cache.path(), Some(&build)));
    let plan = plan_file(cache.path(), &build);
    std::fs::create_dir_all(plan.parent().unwrap()).unwrap();
    std::fs::write(&plan, "<PathOfBuilding2/>").unwrap();
    assert!(import_waits(false, cache.path(), Some(&build)));
    assert!(import_waits(true, cache.path(), None));
    assert!(!import_waits(false, cache.path(), None));
}

#[test]
fn the_panels_and_the_crafts_newest_jobs_are_both_kept() {
    let job = |id| Job {
        id,
        calc_dir: PathBuf::new(),
        build: PathBuf::new(),
        item: Some(String::new()),
        trader: None,
        skill: String::new(),
    };
    let kept = newest_of_each(vec![job(1), job(CRAFT | 1), job(2), job(CRAFT | 2)]);
    let ids: Vec<u64> = kept.iter().map(|j| j.id).collect();
    assert_eq!(ids, [2, CRAFT | 2]);
    let kept = newest_of_each(vec![job(CRAFT | 3), job(4)]);
    let ids: Vec<u64> = kept.iter().map(|j| j.id).collect();
    assert_eq!(ids, [CRAFT | 3, 4]);
    // The Trader's are all kept: each is a slot's, or a step of one.
    let kept = newest_of_each(vec![job(TRADER | 1), job(5), job(TRADER | 2), job(6)]);
    let ids: Vec<u64> = kept.iter().map(|j| j.id).collect();
    assert_eq!(ids, [TRADER | 1, TRADER | 2, 6]);
    // But the passives worked out for a build changed since.
    let passives = |id: u64| Job {
        trader: Some(TraderAsk::Passives {
            depth: 5,
            rotation: false,
            rotation_name: None,
            small: SmallRotation::No,
        }),
        ..job(TRADER | id)
    };
    let kept = newest_of_each(vec![passives(1), job(TRADER | 2), passives(3)]);
    let ids: Vec<u64> = kept.iter().map(|j| j.id).collect();
    assert_eq!(ids, [TRADER | 2, TRADER | 3]);
}

/// A quick job goes ahead of the long ones waiting, and the edits keep
/// their order among the quick.
#[test]
fn quick_jobs_go_ahead_of_long_ones() {
    let job = |id: u64, ask| Job {
        id: TRADER | id,
        calc_dir: PathBuf::new(),
        build: PathBuf::new(),
        item: None,
        trader: Some(ask),
        skill: String::new(),
    };
    let mut waiting = vec![
        job(1, TraderAsk::Rotation(Default::default())),
        job(2, TraderAsk::Undo),
        job(
            3,
            TraderAsk::Passives {
                depth: 5,
                rotation: true,
                rotation_name: None,
                small: SmallRotation::No,
            },
        ),
        job(4, TraderAsk::Sheet),
    ];
    let mut order = Vec::new();
    while !waiting.is_empty() {
        order.push(next_job(&mut waiting).id & !TRADER);
    }
    assert_eq!(order, [2, 4, 1, 3]);
}

#[test]
fn paths_reach_lua_plainly() {
    assert_eq!(
        plain(Path::new(r"\\?\C:\Users\x\cache\pob-calc")),
        "C:/Users/x/cache/pob-calc"
    );
    assert_eq!(plain(Path::new(r"D:\a b\c.xml")), "D:/a b/c.xml");
    assert_eq!(
        plain(Path::new(r"\\?\UNC\server\share\cache")),
        "//server/share/cache"
    );
}

#[test]
fn a_bad_byte_doesn_t_stop_the_reading() {
    let pipe: &[u8] = b"{\"ok\":true}\r\nname \xff\xfe here\nlast";
    let lines: Vec<String> = lossy_lines(pipe).collect();
    assert_eq!(
        lines,
        ["{\"ok\":true}", "name \u{fffd}\u{fffd} here", "last"]
    );
}

#[test]
fn a_pob_named_needs_its_files() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path().to_str().unwrap();
    assert!(
        find(d)
            .unwrap_err()
            .to_string()
            .contains("no Path of Building")
    );
    std::fs::write(dir.path().join("Launch.lua"), "").unwrap();
    assert_eq!(find(d).unwrap(), dir.path());
}

/// A job of the cache folder `dir`, which has a copy of PoB of its own
/// ([`resolve`] finds it there).
fn job(id: u64, dir: &Path, item: bool) -> Job {
    crate::pob_copy::stand_in(dir, "0.1.0");
    Job {
        id,
        calc_dir: dir.join("calc"),
        build: dir.join("b.xml"),
        item: item.then(|| "Rarity: Rare".to_owned()),
        trader: None,
        skill: String::new(),
    }
}

#[test]
fn a_failed_start_is_remembered_not_tried_again_in_a_loop() {
    let dir = tempfile::tempdir().unwrap();
    let starts = std::cell::Cell::new(0);
    let start = |_: &Job| -> Result<Calc> {
        starts.set(starts.get() + 1);
        bail!("no Path of Building here")
    };
    let (mut calc, mut memo) = (None, Memo::default());
    let first = run(&mut calc, &mut memo, &job(1, dir.path(), true), &start);
    assert_eq!(first.unwrap_err(), "no Path of Building here");
    let again = run(&mut calc, &mut memo, &job(2, dir.path(), true), &start);
    assert_eq!(again.unwrap_err(), "no Path of Building here");
    assert_eq!(starts.get(), 1);
    // Another install folder is tried at once.
    let other = tempfile::tempdir().unwrap();
    let _ = run(&mut calc, &mut memo, &job(3, other.path(), true), &start);
    assert_eq!(starts.get(), 2);
    // And the same one again, once the wait is over.
    if let Some((_, at, _)) = memo.failed_start.as_mut() {
        *at = at.checked_sub(RETRY_AFTER).unwrap_or(*at);
    }
    let _ = run(&mut calc, &mut memo, &job(4, other.path(), true), &start);
    assert_eq!(starts.get(), 3);
}

/// A "helper" that is gone at once: every request to it fails and
/// leaves it dead, as a build that stops PoB would.
fn dead_helper(install: &Path) -> Calc {
    let mut command = if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.args(["/c", "exit 0"]);
        c
    } else {
        Command::new("true")
    };
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    let mut child = command.spawn().unwrap();
    let stdin = child.stdin.take().unwrap();
    let _ = child.wait();
    let (_, lines) = channel();
    Calc {
        child,
        stdin,
        lines,
        printed: Arc::default(),
        stopped: false,
        install: install.to_string_lossy().into_owned(),
        loaded: None,
        build: None,
        calc_dir: install.to_owned(),
        pob_dir: install.to_owned(),
        edits: Edits::default(),
        patches_off: String::new(),
        scratch: false,
        copy_of: None,
        settled: None,
        unwanted: None,
    }
}

#[test]
fn a_build_that_stops_pob_is_not_loaded_again_until_saved() {
    let dir = tempfile::tempdir().unwrap();
    let j = job(1, dir.path(), true);
    std::fs::write(&j.build, "<PathOfBuilding2/>").unwrap();
    let starts = std::cell::Cell::new(0);
    let start = |job: &Job| -> Result<Calc> {
        starts.set(starts.get() + 1);
        Ok(dead_helper(&resolve(job.cache_dir()).unwrap()))
    };
    let mut memo = Memo::default();
    let mut calc = None;
    // The helper started dies on the load.
    assert!(run(&mut calc, &mut memo, &j, &start).is_err());
    assert_eq!(starts.get(), 1);
    assert!(calc.is_none());
    // Unchanged: answered from memory, no new helper.
    assert!(run(&mut calc, &mut memo, &job(2, dir.path(), true), &start).is_err());
    assert_eq!(starts.get(), 1);
    // The file saved again, same install: tried again.
    let later = SystemTime::now() + Duration::from_secs(60);
    std::fs::File::options()
        .write(true)
        .open(&j.build)
        .unwrap()
        .set_modified(later)
        .unwrap();
    assert!(run(&mut calc, &mut memo, &job(3, dir.path(), true), &start).is_err());
    assert_eq!(starts.get(), 2);
    // Remembered again, unchanged since: not tried.
    assert!(run(&mut calc, &mut memo, &job(4, dir.path(), true), &start).is_err());
    assert_eq!(starts.get(), 2);
    // Another install: tried, without the file changing.
    let other = tempfile::tempdir().unwrap();
    let mut moved = job(5, other.path(), true);
    moved.build = j.build.clone();
    let _ = run(&mut calc, &mut memo, &moved, &start);
    assert_eq!(starts.get(), 3);
}

#[cfg(windows)]
#[test]
fn a_helper_is_bound_to_the_app() {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::IsProcessInJob;
    let mut child = Command::new("cmd")
        .args(["/c", "ping -n 5 127.0.0.1 >nul"])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .unwrap();
    bind_to_us(&child).unwrap();
    let mut inside = windows::core::BOOL(0);
    // SAFETY: the child's handle is valid while `child` lives.
    // In our job, not just any (a test runner may run in one).
    let job = our_job().unwrap();
    unsafe { IsProcessInJob(HANDLE(child.as_raw_handle()), Some(job), &mut inside) }.unwrap();
    let _ = child.kill();
    let _ = child.wait();
    assert!(inside.as_bool());
}

#[test]
fn the_service_answers_each_panel_and_wakes_it() {
    let (wake_tx, wake_rx) = channel();
    let service = Service::new(move || {
        let _ = wake_tx.send(());
    });
    let none = tempfile::tempdir().unwrap();
    let no_copy = |id, item| {
        let j = job(id, none.path(), item);
        std::fs::remove_dir_all(crate::pob_copy::copies_dir(none.path())).unwrap();
        j
    };
    service.ask(no_copy(7, true));
    let (id, answer) = service
        .answers
        .recv_timeout(Duration::from_secs(10))
        .unwrap();
    assert_eq!(id, 7);
    assert!(answer.unwrap_err().contains("hasn't finished setting up"));
    assert!(wake_rx.recv_timeout(Duration::from_secs(5)).is_ok());
    // A warm-up (no item) sends nothing back.
    service.ask(no_copy(9, false));
    assert!(
        service
            .answers
            .recv_timeout(Duration::from_millis(300))
            .is_err()
    );
}

/// A slot's listings go to the helper as PoB texts by ref (and the
/// site's id), each kept for the move that picks it; a failure says
/// whether only this slot went without.
#[test]
fn listings_go_to_the_helper_by_ref_and_are_kept_for_the_moves() {
    let result: pricer_core::trade::FetchResult = serde_json::from_value(json!({
        "id": "abc",
        "listing": { "account": { "name": "Seller" },
                     "price": { "amount": 3, "currency": "exalted" } },
        "item": { "name": "Gale Bite", "typeLine": "Engraved Knife", "rarity": "Rare",
                  "explicitMods": ["40% increased Physical Damage"] },
    }))
    .unwrap();
    let mut kept = vec![pricer_core::optimize::Bought {
        result: result.clone(),
        url: "earlier".into(),
    }];
    let mut search = |_: &Value, budget: Option<f64>| {
        // The slot's budget is handed on to the search.
        assert_eq!(budget, Some(12.0));
        Ok(RareListings {
            listings: vec![(result.clone(), Some(3.0)), (result.clone(), None)],
            url: "https://example.invalid/s".into(),
        })
    };
    let v = rare_listings(&mut search, &json!({}), Some(12.0), &mut kept);
    assert_eq!(v["ok"], true);
    let list = v["listings"].as_array().unwrap();
    // Refs follow the ones kept before (a run gives several slots').
    assert_eq!(list[0]["ref"], 1);
    assert_eq!(list[1]["ref"], 2);
    assert_eq!(list[0]["id"], "abc");
    assert_eq!(list[0]["price"], 3.0);
    assert!(list[1]["price"].is_null());
    assert_eq!(list[0]["title"], "Gale Bite, Engraved Knife");
    let text = list[0]["text"].as_str().unwrap();
    assert!(
        text.starts_with("Rarity: RARE\nGale Bite\nEngraved Knife"),
        "{text}"
    );
    assert!(text.contains("40% increased Physical Damage"), "{text}");
    assert_eq!(kept.len(), 3);
    assert_eq!(kept[2].url, "https://example.invalid/s");
    let mut held = |_: &Value, _: Option<f64>| {
        Err(RareSearchError {
            message: "rate limited, try again in 30s".into(),
            again: true,
        })
    };
    let v = rare_listings(&mut held, &json!({}), None, &mut kept);
    assert_eq!(v["ok"], false);
    assert_eq!(v["again"], true);
    assert_eq!(v["error"], "rate limited, try again in 30s");
    assert_eq!(kept.len(), 3);
}

/// The fixture build with High Velocity Rounds locked to weapon set 2
/// (its group's "I" box off in PoB's Skills tab, `set1="false"`), as a
/// Duelist keeps Cyclone on set 2 only (Ches, 2026-12-21: the
/// optimizer "would say that it was being used on set 1"). Set 2's
/// main hand holds a Normal crossbow of set 1's base, so set 2's
/// weapon has room to get better and set 1's (the rare) doesn't count
/// for set 2 at all. Written to `dir`, its path answered.
fn set_locked_fixture(dir: &Path) -> std::path::PathBuf {
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let xml = std::fs::read_to_string(build).unwrap();
    // The second group (High Velocity Rounds) only: set1 off.
    let hv = xml.find("nameSpec=\"High Velocity Rounds\"").unwrap();
    let group = xml[..hv].rfind("<Skill ").unwrap();
    let mut xml = format!(
        "{}{}",
        &xml[..group],
        xml[group..].replacen("set1=\"true\"", "set1=\"false\"", 1)
    );
    // A Normal crossbow for set 2 (item 40), in place of the rare
    // both sets shared.
    xml = xml.replacen(
        "<Slot itemPbURL=\"\" name=\"Weapon 1 Swap\" itemId=\"13\"/>",
        "<Slot itemPbURL=\"\" name=\"Weapon 1 Swap\" itemId=\"40\"/>",
        1,
    );
    let items_end = xml.find("\t\t<ItemSet ").unwrap();
    xml.insert_str(
        items_end,
        "\t\t<Item id=\"40\">\n\t\t\tRarity: NORMAL\nElegant Crossbow\nItem Level: 81\n\t\t</Item>\n",
    );
    assert!(xml.contains("set1=\"false\""));
    let path = dir.join("set-locked.xml");
    std::fs::write(&path, xml).unwrap();
    path
}

/// PoB's options the Configuration window leaves out (driver.lua's
/// POE1_ONLY), as the test above checks them.
const POE1_ONLY_OPTIONS: [&str; 5] = [
    "buffChaoticMight",
    "buffAdrenaline",
    "conditionEnemyUnnerved",
    "conditionEnemyCoveredInAsh",
    "conditionEnemyCoveredInFrost",
];

/// The fixture with a claw in its main hand and `off_hand` (an item's
/// text; none: empty) beside it: a build that can hold a shield, a
/// buckler, a focus or a sceptre, which the fixture's crossbow can't.
fn one_handed(off_hand: Option<&str>) -> (Calc, tempfile::TempDir) {
    use pricer_core::pob::{Change, NewItem};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    calc.load(&fixture).unwrap();
    let knife = "Rarity: RARE\nGale Bite\nGlass Shank\nImplicits: 0\n40% increased Attack Speed";
    // In both weapon sets: the fixture's skills need its crossbow, and
    // the search follows them to whichever set still holds one.
    for (slot, item) in [
        ("Weapon 1", Some(knife)),
        ("Weapon 2", off_hand),
        ("Weapon 1 Swap", Some(knife)),
        ("Weapon 2 Swap", off_hand),
    ] {
        let Some(item) = item else { continue };
        calc.edit(
            &Change::AddItem {
                item: NewItem::Text { item: item.into() },
                wear: true,
                slot: Some(slot.into()),
                active: false,
            },
            None,
        )
        .unwrap();
    }
    (calc, cache)
}

const A_SHIELD: &str = "Rarity: RARE\nDoom Ward\nSplintered Tower Shield\nImplicits: 0\n+60 to maximum Life\n+20% to Fire Resistance";

const A_BUCKLER: &str =
    "Rarity: RARE\nGale Guard\nLeather Buckler\nImplicits: 0\n+60 to maximum Life";

/// The trade site's category a weighted search looks in.
fn category(query: &Value) -> &str {
    query
        .pointer("/filters/type_filters/filters/category/option")
        .and_then(Value::as_str)
        .unwrap_or("none")
}

// ---- Audit (wrong-answer math): proofs run by hand against a clone of
// PoB and the user's build: POE2_PRICER_POB_DIR=<clone>
// POE2_PRICER_AUDIT_BUILD=<copy of the build> cargo test -p pricer-app
// --bin poe2-pricer audit_ -- --ignored --nocapture

fn audit_calc() -> (Calc, CalcBuild, tempfile::TempDir) {
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let build = std::env::var("POE2_PRICER_AUDIT_BUILD")
        .expect("POE2_PRICER_AUDIT_BUILD: a copy of the build");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, &cache.path().join("calc")).unwrap();
    let b = calc.load(Path::new(&build)).unwrap().clone();
    (calc, b, cache)
}

fn audit_rotation(steps: &[&str]) -> pricer_core::rotation::Rotation {
    pricer_core::rotation::Rotation {
        steps: steps
            .iter()
            .map(|s| pricer_core::rotation::Step::parse(s).unwrap())
            .collect(),
        ..Default::default()
    }
}
