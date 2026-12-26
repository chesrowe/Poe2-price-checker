//! The long search's stages and finds, against a clone of Path of Building.

use super::*;

/// The long search on a clone of PoB's source: it reports its seed
/// first, then finds better than nothing from its stages, ticks with a
/// cursor, stops when told, and leaves the build as it was. Given its
/// cursor back, it goes on from there (not from the start).
/// A long search asked to buy its rares asks the trade site for them
/// (Ches, 2026-12-20: buying as an option, since crafted ideal rares
/// carried every build). Until v0.1.145 the driver forced every long
/// search to craft, whatever the set-up said: his first "buying" run
/// made "Optimizer's Pick" rares and sent no search at all.
#[test]
#[ignore = "needs POE2_PRICER_POB_DIR (a clone of PathOfBuilding-PoE2) and the built helper"]
fn a_long_search_buying_rares_asks_the_trade_site() {
    use pricer_core::long_search::LongAsk;
    use pricer_core::optimize::{OptimizeRequest, RareSource};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    calc.load(&build).unwrap();
    // The fixture's character level (its <Build level="90">).
    let level = 90.0;
    // Rares alone, bought: the seed's rare phase is the first to ask.
    let ask = OptimizeRequest {
        gems: false,
        items: false,
        passives: false,
        anoints: false,
        jewels: false,
        socketables: false,
        flasks: false,
        rares: true,
        rares_from: RareSource::Trade,
        ..OptimizeRequest::default()
    };
    let long = LongAsk {
        worker: 0,
        workers: 1,
        tick_seconds: Some(1.0),
        ..LongAsk::default()
    };
    // Shared by the search and the hook below (the search must be Send).
    let asked = std::sync::atomic::AtomicUsize::new(0);
    // No site here: each search is "held back", as the limiter would.
    // Every search's level cap (Ches's run on v0.1.149 bought rares
    // needing level 52-76 for a level 50 character: PoB's search was
    // sent with no "Max Level").
    let caps = std::sync::Mutex::new(Vec::new());
    let mut search = |query: &Value, _: Option<f64>| {
        caps.lock().unwrap().push(
            query
                .pointer("/filters/req_filters/filters/lvl/max")
                .and_then(Value::as_f64),
        );
        asked.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Err(RareSearchError {
            message: "stand-in: held back".into(),
            again: true,
        })
    };
    let started = std::time::Instant::now();
    calc.optimize_long(
        &ask,
        None,
        &long,
        &mut |_| {},
        &mut |e| match e {
            // The seed is enough: its rare phase asks per slot. A tick
            // after the first search ends it sooner.
            LongEvent::Find(_) => false,
            LongEvent::TriedAgain(_) => true,
            LongEvent::Tick { .. } => {
                asked.load(std::sync::atomic::Ordering::Relaxed) == 0
                    && started.elapsed() < Duration::from_secs(900)
            }
        },
        Some(&mut search),
    )
    .unwrap();
    assert!(
        asked.load(std::sync::atomic::Ordering::Relaxed) > 0,
        "the long search crafted its rares instead of buying"
    );
    // Each search asks only for what the character can wear now.
    let caps = caps.into_inner().unwrap();
    assert!(
        caps.iter().all(|c| *c == Some(level)),
        "searches not capped at level {level}: {caps:?}"
    );
}

#[test]
#[ignore]
fn the_long_search_on_a_copy_of_pobs_source() {
    use pricer_core::long_search::LongAsk;
    use pricer_core::optimize::OptimizeRequest;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    let before = calc.load(&build).unwrap().clone();
    // Quick: passives and rares are what make a polish slow.
    let ask = OptimizeRequest {
        passives: false,
        rares: false,
        ..OptimizeRequest::default()
    };
    let long = LongAsk {
        worker: 0,
        workers: 1,
        tick_seconds: Some(1.0),
        ..LongAsk::default()
    };
    let mut finds = Vec::new();
    let mut cursors: Vec<Value> = Vec::new();
    let started = std::time::Instant::now();
    calc.optimize_long_test(&ask, None, &long, &mut |_| {}, &mut |e| match e {
        LongEvent::Find(f) => {
            println!("find: {} {} {:?}", f.stage, f.score, f.combo);
            finds.push(*f);
            true
        }
        LongEvent::TriedAgain(_) => true,
        LongEvent::Tick { cursor, tried } => {
            println!("tick: {tried} {cursor}");
            cursors.push(cursor);
            // Until it has polished something past the jewellery's
            // first batch, or a while has gone.
            finds.iter().filter(|f| f.stage != "seed").count() < 2
                && started.elapsed() < Duration::from_secs(600)
        }
    })
    .unwrap();
    assert_eq!(finds[0].stage, "seed", "{finds:?}");
    assert!(finds[0].combo.is_empty());
    assert!(
        finds.iter().any(|f| f.stage != "seed"),
        "nothing past the seed"
    );
    for f in &finds[1..] {
        assert!(!f.combo.is_empty());
        // Its plan puts the combination in.
        for (slot, unique) in &f.combo {
            assert!(
                f.moves.iter().any(|m| matches!(&m.change,
                    pricer_core::pob::Change::AddItem { slot: Some(s), .. } if s == slot)
                    && m.text.starts_with(unique.split(',').next().unwrap())),
                "{slot} {unique}: {:#?}",
                f.moves
            );
        }
    }
    let last = cursors.last().unwrap().clone();
    assert_ne!(last["doing"], "seed", "{last}");
    // Left as it was.
    assert_eq!(calc.optimize_facts(None).unwrap().build.dps, before.dps);
    // A find's plan, put in as edits, gives its numbers.
    let best = finds[1..]
        .iter()
        .max_by(|a, b| a.score.total_cmp(&b.score))
        .unwrap();
    let mut edited = None;
    for m in &best.moves {
        edited = Some(calc.edit(&m.change, None).unwrap());
    }
    let planned = edited.unwrap().build.dps.unwrap();
    let said = best.after.as_ref().unwrap().dps.unwrap();
    assert!((planned - said).abs() < 1e-6 * said, "{planned} vs {said}");
    drop(calc);
    // Resumed: the first tick after the seed is where it stopped. The
    // app resumes with the seed it kept (state.seed) put in, not
    // searched again: the greedy isn't deterministic across processes,
    // and a different seed would give a different pool of uniques
    // (pool_sig), which rightly restarts the exhaustive stages.
    // In a cache of its own: the edits above are kept as the build's
    // plan in the first one, and a build with the best find already
    // worn (its boots, say) is another build, with another pool.
    let cache2 = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, &cache2.path().join("pob-calc")).unwrap();
    calc.load(&build).unwrap();
    let resumed = LongAsk {
        resume: Some(last.clone()),
        seed: Some(pricer_core::long_search::LongSeed::of(&finds[0])),
        ..long
    };
    let mut first = None;
    calc.optimize_long_test(&ask, None, &resumed, &mut |_| {}, &mut |e| match e {
        LongEvent::Tick { cursor, .. } if cursor["doing"] != "seed" => {
            first = Some(cursor);
            false
        }
        _ => true,
    })
    .unwrap();
    let first = first.unwrap();
    println!("resumed at {first}");
    assert_eq!(first["stage"], last["stage"]);
    // Where it goes on from: the counter it stopped at, unless the
    // uniques' list changed since (the find put in makes another seed,
    // so another pool signature): then the exhaustive stages start
    // again from the jewelry by design (driver.lua, L.pool_sig), and
    // the first tick shows however far that got in a second. Until
    // 2026-12-19 this asserted the counter alone, which held only when
    // the restarted jewelry batch finished within the first tick (it
    // didn't on a slower run).
    assert!(
        first["counter"].as_u64() >= last["counter"].as_u64()
            || first["pool_sig"] != last["pool_sig"],
        "{first} vs {last}"
    );
}

/// The deeper passive search (Ches, 2026-12-23) on the fixture (it has
/// no passives yet). With 10 points: at least as good as the greedy's
/// answer it starts from, never past the points, and its tree, put in
/// as the plan does, gives the damage it said. On that tree, for EHP
/// with 4 swaps and no points: never past the swaps, and the passive
/// always wanted stays. Resumed from its last checkpoint, it has the
/// trees it had.
#[test]
#[ignore = "needs POE2_PRICER_POB_DIR (a clone of PathOfBuilding-PoE2) and the built helper"]
fn the_long_search_searches_whole_passive_trees() {
    use pricer_core::long_search::{Find, LongAsk, LongSeed};
    use pricer_core::optimize::OptimizeRequest;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let long = LongAsk {
        worker: 0,
        workers: 1,
        // Often: this build's seed takes under half a second after the
        // first trees, and a tick between them is wanted below (at
        // one a second there sometimes was none).
        tick_seconds: Some(0.05),
        ..LongAsk::default()
    };
    // Every find, and the last checkpoint, once a tree has been
    // searched around after the seed (or time's up).
    let after_seed = |c: &Value| {
        c["trees"]["sig"]
            .as_str()
            .is_some_and(|s| !s.starts_with("first/"))
    };
    let run = |calc: &mut Calc, ask: &OptimizeRequest, long: &LongAsk| {
        let mut finds: Vec<Find> = Vec::new();
        let mut last = Value::Null;
        // The checkpoint with the first trees done, the seed not.
        let mut first_over = None;
        let started = std::time::Instant::now();
        calc.optimize_long_test(ask, None, long, &mut |_| {}, &mut |e| match e {
            LongEvent::Find(f) => {
                println!("{} {} {:?}", f.stage, f.score, started.elapsed());
                finds.push(*f);
                true
            }
            LongEvent::TriedAgain(_) => true,
            LongEvent::Tick { cursor, .. } => {
                if !after_seed(&cursor) && cursor["trees"]["over"] == true {
                    first_over = Some(cursor.clone());
                }
                last = cursor;
                (finds.len() < 2 || !after_seed(&last) || last["trees"]["round"].as_u64() < Some(1))
                    && started.elapsed() < Duration::from_secs(300)
            }
        })
        .unwrap();
        (finds, last, first_over)
    };
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    let before = calc.load(&build).unwrap().clone();
    let ask = OptimizeRequest {
        gems: false,
        items: false,
        rares: false,
        anoints: false,
        jewels: false,
        socketables: false,
        flasks: false,
        points: 10,
        respec: 0,
        ..OptimizeRequest::default()
    };
    let (finds, last, first_over) = run(&mut calc, &ask, &long);
    // Trees come first, while the optimizer's own answer (the seed)
    // isn't in yet: with a skill rotation that can take most of an hour.
    assert_eq!(finds[0].stage, "trees");
    let seed = finds.iter().find(|f| f.stage == "seed").expect("a seed");
    let start = last["start_score"].as_f64().unwrap();
    assert!(finds[0].score > start, "{} vs {start}", finds[0].score);
    let best = finds
        .iter()
        .filter(|f| f.stage == "trees")
        .max_by(|a, b| a.score.total_cmp(&b.score))
        .unwrap();
    assert!(best.score > seed.score, "no better tree: {last}");
    // Each tree told before the seed beats the one before it.
    let told = |fs: &[Find]| -> Vec<f64> {
        fs.iter()
            .take_while(|f| f.stage == "trees")
            .map(|f| f.score)
            .collect()
    };
    assert!(told(&finds).is_sorted(), "{:?}", told(&finds));
    assert!(best.tree_alloc.len() <= 10, "{:?}", best.tree_alloc);
    // Each row says which passives it takes on the way (the window's
    // tooltips), as many as its words count.
    assert!(best.moves.iter().any(|m| m.on_the_way() > 0));
    for m in &best.moves {
        assert_eq!(m.way.len(), m.on_the_way(), "{m:?}");
    }
    // The rows end at the find's score, and name every passive taken.
    let last_row = best.moves.last().unwrap().score_after;
    assert!((last_row - best.score).abs() < 1e-6 * best.score.abs());
    // Left as it was; then the find put in: PoB has what it said.
    assert_eq!(calc.optimize_facts(None).unwrap().build.dps, before.dps);
    let mut put_in = None;
    for c in best.info().changes() {
        put_in = Some(calc.edit(&c, None).unwrap());
    }
    let planned = put_in.unwrap().build.dps.unwrap();
    let said = best.after.as_ref().unwrap().dps.unwrap();
    assert!((planned - said).abs() < 1e-6 * said, "{planned} vs {said}");

    // Swaps, on the tree just put in.
    let had = best.tree_alloc.clone();
    let always = had[0];
    let swaps = OptimizeRequest {
        goal: "defence".into(),
        points: 0,
        respec: 4,
        keep: 0.0,
        always: vec![always],
        ..ask.clone()
    };
    let layout = calc.tree().unwrap();
    let (swapped, ..) = run(&mut calc, &swaps, &long);
    // Finds kept from before a row said its way: the same are worked out
    // from the find's tree. (Not on the first finds: their branches start
    // at the class's own start, which the layout has no links to.)
    let mut same = 0;
    for f in &swapped {
        let mut older = f.moves.clone();
        older.iter_mut().for_each(|m| m.way.clear());
        let ways = pricer_core::pob_tree::ways(&layout.links, &layout.alloc, &f.tree_alloc, &older);
        for (m, mut way) in f.moves.iter().zip(ways) {
            way.sort_unstable();
            if m.on_the_way() > 0 {
                println!("{} {:?} {way:?}", m.text, m.way);
                same += usize::from(way == m.way);
                assert!(way.is_empty() || way == m.way, "{m:?} {way:?}");
            }
        }
    }
    assert!(same > 0, "no way worked out");
    assert!(told(&swapped).is_sorted(), "{:?}", told(&swapped));
    for f in &swapped {
        let refunded = had.iter().filter(|id| !f.tree_alloc.contains(id)).count();
        let rows = f
            .moves
            .iter()
            .filter(|m| matches!(m.change, pricer_core::pob::Change::Dealloc { .. }))
            .count();
        assert!(refunded <= 4, "{refunded} refunded");
        assert_eq!(rows, refunded, "{:#?}", f.moves);
        assert!(f.tree_alloc.len() <= had.len());
        assert!(f.tree_alloc.contains(&always));
    }
    // Each of them put in the build: PoB has the numbers it said.
    for f in &swapped {
        let changes = f.info().changes();
        let mut ehp = None;
        for c in &changes {
            ehp = calc.edit(c, None).unwrap().build.ehp;
        }
        // The tree search's own quick calculations once left out the
        // attribute passives on the way, and so did the optimizer's
        // answer (1,161.6 where PoB has 1,179.9).
        let (said, has) = (f.after.as_ref().unwrap().ehp.unwrap(), ehp.unwrap());
        assert!(
            (said - has).abs() < 1e-6 * has,
            "{}: {said} vs {has}",
            f.stage
        );
        for _ in &changes {
            calc.undo(None).unwrap();
        }
    }
    drop(calc);

    // Resumed (in a cache of its own: the first has the plan above).
    let cache2 = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, &cache2.path().join("pob-calc")).unwrap();
    calc.load(&build).unwrap();
    let again = LongAsk {
        resume: Some(last.clone()),
        seed: Some(LongSeed::of(seed)),
        ..long.clone()
    };
    // The seed is what it would be with no trees searched before it:
    // the build is put back, or it wouldn't measure what they gain.
    // Its search stops at the first tick after it.
    let seed_of = |calc: &mut Calc, ask: &OptimizeRequest, long: &LongAsk| {
        let mut stages = Vec::new();
        let mut found = None;
        calc.optimize_long_test(ask, None, long, &mut |_| {}, &mut |e| match e {
            LongEvent::Find(f) => {
                stages.push(f.stage.clone());
                if f.stage == "seed" {
                    found = Some(f.score);
                }
                true
            }
            LongEvent::TriedAgain(_) => true,
            LongEvent::Tick { .. } => found.is_none(),
        })
        .unwrap();
        (found.unwrap(), stages)
    };
    let plain = OptimizeRequest {
        deep_passives: false,
        ..ask.clone()
    };
    let (alone, _) = seed_of(&mut calc, &plain, &long);
    assert!((alone - seed.score).abs() < 1e-9 * alone.abs());
    // Stopped after the first trees but before the seed was in: they
    // aren't searched again, the seed comes straight away.
    let early = first_over.expect("a tick between the first trees and the seed's end");
    let resumed = LongAsk {
        resume: Some(early),
        ..long.clone()
    };
    let (_, stages) = seed_of(&mut calc, &ask, &resumed);
    assert_eq!(stages[0], "seed");

    let mut first = None;
    calc.optimize_long_test(&ask, None, &again, &mut |_| {}, &mut |e| match e {
        LongEvent::Tick { cursor, .. } if cursor["doing"] == "trees" => {
            first = Some(cursor);
            false
        }
        _ => true,
    })
    .unwrap();
    let first = first.expect("back at the trees");
    assert_eq!(first["trees"]["pool"], last["trees"]["pool"]);
    assert!(first["trees"]["round"].as_u64() >= Some(1), "{first}");
}

/// The long search keeps the quest rewards picked in the campaign ("one
/// of two" passives). PoB empties a saved tree's picks when it is put
/// back a second time, and this search puts trees back all the time:
/// on Ches's build (2026-12-24) the build's own tree then came out
/// with less resistance and energy shield, was refused, and no whole
/// tree was searched; anything found counted without the rewards. Here
/// the build has +5% fire resistance (a tattoo) and 30% more charm
/// charges with a slot (a relic); each find put in the build must have
/// the EHP and DPS it said.
#[test]
#[ignore = "needs POE2_PRICER_POB_DIR (a clone of PathOfBuilding-PoE2) and the built helper"]
fn the_long_search_keeps_the_quests_picks() {
    use pricer_core::long_search::{Find, LongAsk};
    use pricer_core::optimize::OptimizeRequest;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let plain = std::fs::read_to_string(fixture).unwrap();
    let end = "</PathOfBuilding2>";
    assert!(plain.contains(end));
    let quests = r#"<Tree activeSpec="1"><Spec treeVersion="1_0" classId="9" ascendClassId="0" nodes="7855,22820"><Overrides><VariantOverride nodeId="7855" effectId="47471"/><VariantOverride nodeId="22820" effectId="59392"/></Overrides></Spec></Tree>"#;
    let builds = tempfile::tempdir().unwrap();
    let build = builds.path().join("Quests.xml");
    std::fs::write(&build, plain.replace(end, &format!("{quests}{end}"))).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    // The rewards are in, or the test would check nothing.
    let without = builds.path().join("Plain.xml");
    std::fs::write(&without, &plain).unwrap();
    let bare = calc.load(&without).unwrap().clone();
    let before = calc.load(&build).unwrap().clone();
    assert!(before.ehp > bare.ehp, "{:?} vs {:?}", before.ehp, bare.ehp);

    let ask = OptimizeRequest {
        gems: false,
        items: false,
        rares: false,
        anoints: false,
        jewels: false,
        socketables: false,
        flasks: false,
        points: 10,
        respec: 0,
        ..OptimizeRequest::default()
    };
    let long = LongAsk {
        worker: 0,
        workers: 1,
        tick_seconds: Some(1.0),
        ..LongAsk::default()
    };
    let mut finds: Vec<Find> = Vec::new();
    let started = std::time::Instant::now();
    calc.optimize_long_test(&ask, None, &long, &mut |_| {}, &mut |e| match e {
        LongEvent::Find(f) => {
            finds.push(*f);
            true
        }
        LongEvent::TriedAgain(_) => true,
        // The seed too: it is searched after the trees were put back.
        LongEvent::Tick { .. } => {
            !finds.iter().any(|f| f.stage == "seed") && started.elapsed() < Duration::from_secs(300)
        }
    })
    .unwrap();
    assert_eq!(finds[0].stage, "trees");
    assert!(finds.iter().any(|f| f.stage == "seed"));
    for f in &finds {
        let changes = f.info().changes();
        let mut put_in = None;
        for c in &changes {
            put_in = Some(calc.edit(c, None).unwrap().build);
        }
        let (said, has) = (f.after.as_ref().unwrap(), put_in.unwrap());
        for (what, a, b) in [("DPS", said.dps, has.dps), ("EHP", said.ehp, has.ehp)] {
            let (a, b) = (a.unwrap(), b.unwrap());
            assert!((a - b).abs() < 1e-6 * b, "{} {what}: {a} vs {b}", f.stage);
        }
        for _ in &changes {
            calc.undo(None).unwrap();
        }
    }
}

/// The long search's smarter stages (Ches, 2026-12-20: "more
/// intelligent, not just brute forcing every combination"): every
/// unique alone, every pair (noting those worth more together), then
/// threes from the candidates only, far fewer than every three. The
/// stages come in that order, the threes number at most C(40, 3), and
/// a synergy kept is a pair worth more than its two singles.
#[test]
#[ignore]
fn the_long_search_goes_singles_pairs_then_candidates() {
    use pricer_core::long_search::LongAsk;
    use pricer_core::optimize::OptimizeRequest;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    calc.load(&build).unwrap();
    let ask = OptimizeRequest {
        passives: false,
        rares: false,
        ..OptimizeRequest::default()
    };
    let long = LongAsk {
        worker: 0,
        workers: 1,
        tick_seconds: Some(1.0),
        ..LongAsk::default()
    };
    let mut stages: Vec<String> = Vec::new();
    let mut last = Value::Null;
    let started = std::time::Instant::now();
    calc.optimize_long_test(&ask, None, &long, &mut |_| {}, &mut |e| match e {
        LongEvent::Find(_) => true,
        LongEvent::TriedAgain(_) => true,
        LongEvent::Tick { cursor, .. } => {
            let stage = cursor["doing"].as_str().unwrap_or("").to_owned();
            if stages.last() != Some(&stage) {
                println!("{:>6.1}s {stage} {cursor}", started.elapsed().as_secs_f64());
                stages.push(stage.clone());
            }
            last = cursor;
            !(stage == "quads" || stage == "explore")
                && started.elapsed() < Duration::from_secs(1500)
        }
    })
    .unwrap();
    let order = ["seed", "singles", "pairs", "triples"];
    let mut at = 0;
    for s in &stages {
        if let Some(i) = order.iter().position(|o| o == s) {
            assert!(i >= at, "{s} after {}: {stages:?}", order[at]);
            at = i;
        }
    }
    assert!(
        stages
            .iter()
            .any(|s| s == "triples" || s == "quads" || s == "explore"),
        "never got past the pairs: {stages:?}"
    );
    // The synergies: each a pair, worth more together (`extra` > 0).
    if let Some(list) = last["synergy"].as_array() {
        println!("synergies: {}", list.len());
        for e in list {
            assert!(e["extra"].as_f64().unwrap() > 0.0, "{e}");
            assert_ne!(e["a"], e["b"]);
        }
    }
}

/// Every step is named to the app as it begins, in the order steps.rs has
/// them (the window counts "Step 9 of 13" by it), to the exploring. Six
/// uniques within the budget, so all the combinations take seconds; every
/// unique there is takes the test above more than its 25.
#[test]
#[ignore = "needs POE2_PRICER_POB_DIR (a clone of PathOfBuilding-PoE2) and the built helper"]
fn a_long_search_names_each_step_it_takes() {
    use pricer_core::long_search::LongAsk;
    use pricer_core::optimize::OptimizeRequest;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    calc.load(&build).unwrap();
    let ask = OptimizeRequest {
        rares: false,
        gems: false,
        jewels: false,
        flasks: false,
        anoints: false,
        socketables: false,
        points: 1,
        respec: 0,
        budget: 5.0,
        prices: [
            "Mageblood",
            "Hinekora's Sight",
            "Atziri's Step",
            "Candlemaker",
            "Goldrim",
            "Blood Price",
        ]
        .into_iter()
        .map(|n| (n.to_owned(), 1.0))
        .collect(),
        ..OptimizeRequest::default()
    };
    let long = LongAsk {
        workers: 1,
        tick_seconds: Some(1.0),
        ..LongAsk::default()
    };
    let mut steps: Vec<String> = Vec::new();
    let started = std::time::Instant::now();
    calc.optimize_long_test(&ask, None, &long, &mut |_| {}, &mut |e| match e {
        LongEvent::Tick { cursor, .. } => {
            if let Some(step) = cursor["step"].as_str()
                && steps.last().is_none_or(|s| s != step)
            {
                println!("{:>6.1}s {step}", started.elapsed().as_secs_f64());
                steps.push(step.to_owned());
            }
            steps.last().is_none_or(|s| s != "explore")
                && started.elapsed() < Duration::from_secs(600)
        }
        _ => true,
    })
    .unwrap();
    let order = pricer_core::steps::long_steps(&ask);
    // A step over within the driver's half second can go by untold, and
    // the seed's own come round again: the rest are each there, in turn.
    let from = steps.iter().position(|s| s == "trees").expect("trees");
    let after = order.iter().position(|s| *s == "trees").unwrap();
    assert!(
        steps.iter().all(|s| order.contains(&s.as_str())),
        "{steps:?}"
    );
    let mut at = after;
    for s in &steps[from..] {
        let i = order.iter().position(|o| o == s).unwrap();
        assert!(i >= at, "{steps:?}");
        at = i;
    }
    assert_eq!(steps.last().map(String::as_str), Some("explore"));
}

/// The exploring goes on for days, a few items put in PoB's list by
/// each try: they're taken out again after it. They stayed until the
/// search ended, tens of thousands of them after a day, each bought
/// rare an item of its own.
#[test]
#[ignore]
fn the_long_search_holds_on_to_no_items_it_tried() {
    use pricer_core::long_search::LongAsk;
    use pricer_core::optimize::OptimizeRequest;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    calc.load(&build).unwrap();
    // Uniques alone, straight to the exploring: many tries a minute.
    let ask = OptimizeRequest {
        gems: false,
        passives: false,
        rares: false,
        anoints: false,
        jewels: false,
        socketables: false,
        flasks: false,
        ..OptimizeRequest::default()
    };
    let long = LongAsk {
        worker: 0,
        workers: 1,
        tick_seconds: Some(1.0),
        resume: Some(json!({ "stage": "explore" })),
        ..LongAsk::default()
    };
    let mut held: Vec<u64> = Vec::new();
    let mut steps = 0;
    calc.optimize_long_test(&ask, None, &long, &mut |_| {}, &mut |e| match e {
        LongEvent::Tick { cursor, .. } => {
            if cursor["doing"] == "explore" {
                held.push(cursor["held"]["items"].as_u64().unwrap());
                steps = cursor["anneal"]["step"].as_u64().unwrap_or(0);
            }
            steps < 40
        }
        _ => true,
    })
    .unwrap();
    println!("{steps} tries, items held at each tick: {held:?}");
    // A try under way holds its own: a slot's each, at most.
    let (first, last) = (held[0], *held.last().unwrap());
    assert!(last <= first + 20, "{first} items grew to {last}");
}

/// A combination's try keeps its uniques when rares are bought around
/// it, and one listing is one item: never in two slots. The listing in
/// hand here came with the seed, as for every worker but the first and
/// for each start again. Until 2026-12-24 a listing better than the
/// unique being tried took its slot (the find said it held a unique it
/// didn't), and the seed's listings, unknown to the worker given them,
/// were bought a second time.
#[test]
#[ignore = "needs POE2_PRICER_POB_DIR (a clone of PathOfBuilding-PoE2) and the built helper"]
fn a_long_search_buys_rares_around_the_uniques_it_tries() {
    use pricer_core::long_search::{LongAsk, LongSeed};
    use pricer_core::optimize::{Move, OptimizeRequest, RareSource};
    use pricer_core::pob::{Change, NewItem};
    use pricer_core::trade::FetchResult;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    calc.load(&build).unwrap();
    // Two uniques that do nothing for damage, the only ones priced (a
    // budget leaves the rest out): few combinations, quickly tried.
    let ask = OptimizeRequest {
        gems: false,
        passives: false,
        anoints: false,
        jewels: false,
        socketables: false,
        flasks: false,
        rares: true,
        rares_from: RareSource::Trade,
        budget: 10.0,
        keep: 0.0,
        keep_resists: false,
        keep_speed: false,
        keep_mana: false,
        // The pair with the ring in hand is stunned 13% more easily than
        // the fixture (less life and resistance), so the stun rule rightly
        // refuses it. This test is about slots, not guards.
        keep_stuns: false,
        prices: [
            ("Doedre's Damning".to_owned(), 1.0),
            ("Candlemaker".to_owned(), 1.0),
        ]
        .into(),
        ..OptimizeRequest::default()
    };
    // A little better than what's worn, so a try stays within the 2% of
    // the best that has rares bought around it.
    let listing = |id: &str, base: &str| -> FetchResult {
        serde_json::from_value(json!({
            "id": id,
            "listing": {
                "account": { "name": format!("seller-{id}") },
                "price": { "amount": 5.0, "currency": "exalted", "type": "~price" },
            },
            "item": {
                "name": format!("Listing {id}"), "typeLine": base, "baseType": base,
                "rarity": "Rare", "ilvl": 80, "identified": true,
                "explicitMods": ["Adds 2 to 3 Physical Damage to Attacks"],
            },
        }))
        .unwrap()
    };
    let (ring, gloves) = (
        listing("ring", "Breach Ring"),
        listing("gloves", "Cultist Gauntlets"),
    );
    let on_sale = [ring.clone(), gloves];
    let mut search = |_: &Value, _: Option<f64>| {
        Ok(RareListings {
            listings: on_sale.iter().map(|f| (f.clone(), Some(5.0))).collect(),
            url: "https://example.invalid/search".into(),
        })
    };
    let bought = Move {
        listing: Some(Box::new(pricer_core::optimize::Bought {
            result: ring,
            url: "https://example.invalid/search".into(),
        })),
        ..serde_json::from_value(json!({
            "kind": "rare", "text": "Buy Listing ring for Ring 1", "gain": "", "score_after": 0.0,
            "price": 5.0,
            "change": { "kind": "add_item", "source": "text", "wear": true, "slot": "Ring 1",
                "item": "Rarity: RARE\nListing ring\nBreach Ring\nItem Level: 80\nImplicits: 0\n\
                         Adds 2 to 3 Physical Damage to Attacks" },
        }))
        .unwrap()
    };
    // The attributes the worn rings gave, so no try is refused for them.
    let belt: Move = serde_json::from_value(json!({
        "kind": "item", "text": "A belt", "gain": "", "score_after": 0.0,
        "change": { "kind": "add_item", "source": "text", "wear": true, "slot": "Belt",
            "item": "Rarity: RARE\nA belt\nLinen Belt\nItem Level: 80\nImplicits: 0\n+100 to all Attributes" },
    }))
    .unwrap();
    let long = LongAsk {
        workers: 1,
        tick_seconds: Some(1.0),
        seed: Some(LongSeed {
            changes: vec![belt.change.clone(), bought.change.clone()],
            moves: vec![belt, bought],
        }),
        ..LongAsk::default()
    };
    let mut finds = Vec::new();
    let started = std::time::Instant::now();
    calc.optimize_long(
        &ask,
        None,
        &long,
        &mut |_| {},
        &mut |e| match e {
            LongEvent::Find(f) => {
                finds.push(*f);
                true
            }
            LongEvent::TriedAgain(_) => true,
            LongEvent::Tick { cursor, .. } => {
                cursor["doing"] != "explore" && started.elapsed() < Duration::from_secs(100)
            }
        },
        Some(&mut search),
    )
    .unwrap();
    assert!(
        finds.iter().any(|f| f.stage == "pairs"),
        "{} finds",
        finds.len()
    );
    let mut around = 0;
    for f in &finds {
        // What each slot ends up with: its last move.
        let mut held: std::collections::BTreeMap<&str, &Move> = Default::default();
        for m in &f.moves {
            if let Change::AddItem { slot: Some(s), .. } = &m.change {
                held.insert(s, m);
            }
        }
        println!(
            "{} {} {:?} {:?}",
            f.stage,
            f.score,
            f.combo,
            held.iter().map(|(s, m)| (s, &m.text)).collect::<Vec<_>>()
        );
        for (slot, unique) in &f.combo {
            assert!(
                matches!(&held[slot.as_str()].change,
                    Change::AddItem { item: NewItem::Unique { name }, .. } if name == unique),
                "{slot} was to hold {unique}: {:#?}",
                held[slot.as_str()]
            );
        }
        // A bought rare says whose it is, to go and buy it.
        assert!(
            held.values()
                .all(|m| m.kind != "rare" || m.listing.is_some()),
            "{held:#?}"
        );
        let mut ids: Vec<&str> = held
            .values()
            .filter_map(|m| m.listing.as_ref())
            .map(|l| l.result.id.as_str())
            .collect();
        let all = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), all, "one listing worn twice: {held:#?}");
        // The seed's ring, moved over where a unique took its slot.
        if f.combo.contains_key("Ring 1") {
            around += usize::from(ids.contains(&"ring"));
        }
    }
    assert!(around > 0, "no listing bought around a unique");
}

/// Weapon set 2's supports go back to the seed's after each try, as
/// set 1's do: a try's stayed on until 2026-12-24, so every find after
/// it was scored with supports its plan didn't have. Each find's plan,
/// put in as edits, gives the damage it said for both sets.
#[test]
#[ignore = "needs POE2_PRICER_POB_DIR (a clone of PathOfBuilding-PoE2) and the built helper"]
fn a_long_searchs_finds_hold_for_both_weapon_sets() {
    use pricer_core::long_search::{LongAsk, LongSeed};
    use pricer_core::optimize::{Move, OptimizeRequest, WeaponSets};
    use pricer_core::pob::Change;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    let loaded = calc.load(&build).unwrap().clone();
    let set1 = loaded.skill_named("Fragmentation Rounds");
    let set2 = loaded.skill_named("High Velocity Rounds").unwrap();
    // A support for set 2's skill, for the search to change.
    let support: Change = serde_json::from_value(json!({
        "kind": "add_gem", "group": 2, "name": "Knockback",
    }))
    .unwrap();
    calc.edit(&support, set1).unwrap();
    let ask = OptimizeRequest {
        passives: false,
        rares: false,
        anoints: false,
        jewels: false,
        socketables: false,
        flasks: false,
        budget: 10.0,
        keep: 0.0,
        keep_resists: false,
        keep_speed: false,
        keep_mana: false,
        // Both uniques cost the fixture resistance the ones worn give, so
        // it's stunned more easily: the stun rule rightly refuses them.
        // This test is about supports, not guards.
        keep_stuns: false,
        prices: [
            ("Andvarius".to_owned(), 1.0),
            ("Painter's Servant".to_owned(), 1.0),
        ]
        .into(),
        weapon_sets: Some(WeaponSets {
            skill: "High Velocity Rounds".into(),
            main: Some(set2),
            goal: "damage".into(),
            weight: 0.5,
        }),
        ..OptimizeRequest::default()
    };
    // A seed handed over whose supports aren't the best: the first try's
    // polish finds better ones for set 2.
    let seed: Move = serde_json::from_value(json!({
        "kind": "item", "text": "A sash", "gain": "", "score_after": 0.0,
        "change": { "kind": "add_item", "source": "text", "wear": true, "slot": "Belt",
            "item": "Rarity: RARE\nA belt\nLinen Belt\nItem Level: 80\nImplicits: 0\n+100 to all Attributes" },
    }))
    .unwrap();
    let long = LongAsk {
        workers: 1,
        tick_seconds: Some(1.0),
        seed: Some(LongSeed {
            changes: vec![seed.change.clone()],
            moves: vec![seed],
        }),
        ..LongAsk::default()
    };
    let mut finds = Vec::new();
    let started = std::time::Instant::now();
    calc.optimize_long_test(&ask, set1, &long, &mut |_| {}, &mut |e| match e {
        LongEvent::Find(f) => {
            finds.push(*f);
            finds.len() < 4
        }
        LongEvent::TriedAgain(_) => true,
        LongEvent::Tick { .. } => finds.len() < 4 && started.elapsed() < Duration::from_secs(100),
    })
    .unwrap();
    assert!(finds.len() >= 3, "{} finds", finds.len());
    for f in &finds[1..] {
        println!(
            "{} {} {:?}",
            f.score,
            f.stage,
            f.moves.iter().map(|m| &m.text).collect::<Vec<_>>()
        );
        for (skill, said) in [
            (set1, f.after.as_ref().unwrap().dps),
            (
                Some(set2),
                f.after.as_ref().unwrap().set2.as_ref().unwrap().dps,
            ),
        ] {
            calc.load(&build).unwrap();
            let mut last = None;
            for c in f.info().changes() {
                last = Some(calc.edit(&c, skill).unwrap());
            }
            let planned = last.unwrap().build.dps.unwrap();
            let said = said.unwrap();
            println!("{skill:?}: {planned} planned, {said} said");
            assert!(
                (planned - said).abs() < 1e-6 * said,
                "{planned} vs {said}: {:#?}",
                f.moves
            );
            for _ in f.info().changes() {
                calc.undo(None).unwrap();
            }
        }
    }
}

/// The long search aiming at the skill rotation's DPS (Ches asked to
/// search "poison DPS over my skill rotation"): its seed is the
/// rotation's number, a find beats it, and the optimizer window's own
/// Stop (optimize.stop) doesn't end it: only its tick's answer does.
#[test]
#[ignore]
fn the_long_search_aims_at_the_skill_rotation() {
    use pricer_core::long_search::LongAsk;
    use pricer_core::optimize::{OptimizeRequest, ROTATION_GOAL};
    use pricer_core::rotation::{Rotation, Step};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let b = calc.load(&build).unwrap().clone();
    let rotation = Rotation {
        steps: vec![
            Step::new("High Velocity Rounds"),
            Step::new("Fragmentation Rounds"),
        ],
        ..Rotation::default()
    };
    let base_dps = calc
        .work_rotation(&b, &rotation, None)
        .unwrap()
        .result
        .unwrap()
        .dps;
    let ask = OptimizeRequest {
        goal: ROTATION_GOAL.into(),
        passives: false,
        rares: false,
        gems: false,
        rotation: Some(rotation),
        ..OptimizeRequest::default()
    };
    let long = LongAsk {
        worker: 0,
        workers: 1,
        tick_seconds: Some(1.0),
        ..LongAsk::default()
    };
    // The window's Stop, pressed: a long search goes on regardless.
    std::fs::write(stop_file(&calc.calc_dir), "stop").unwrap();
    let mut finds = Vec::new();
    let started = std::time::Instant::now();
    let info = calc
        .optimize_long_test(&ask, None, &long, &mut |_| {}, &mut |e| match e {
            LongEvent::Find(f) => {
                println!("find: {} {} {:?}", f.stage, f.score, f.combo);
                finds.push(*f);
                true
            }
            LongEvent::TriedAgain(_) => true,
            LongEvent::Tick { .. } => {
                finds.iter().filter(|f| f.stage != "seed").count() < 1
                    && started.elapsed() < Duration::from_secs(900)
            }
        })
        .unwrap();
    assert!(info.stopped, "{:?}", info.notes);
    let seed = &finds[0];
    assert_eq!(seed.stage, "seed");
    // The seed is at least the rotation as it is (it can only gain).
    assert!(
        seed.score >= base_dps * (1.0 - 1e-3),
        "{} vs {base_dps}",
        seed.score
    );
    let found = finds.iter().find(|f| f.stage != "seed").expect("no find");
    assert!(found.score > 0.0 && !found.combo.is_empty(), "{found:?}");
}

/// A seed found once and put in by another worker (LongAsk::seed) is
/// the same answer, at a fraction of the calculations. Run as the
/// tests below.
#[test]
#[ignore]
fn a_long_search_seed_is_put_in_not_searched_again() {
    use pricer_core::long_search::{LongAsk, LongSeed};
    use pricer_core::optimize::OptimizeRequest;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    // Gems, uniques and passives (a few points and one swap: the
    // fixture has 113 to spend, and everything on takes the greedy
    // most of an hour in a debug build): the seed's tree goes in as
    // one edit.
    let ask = OptimizeRequest {
        rares: false,
        jewels: false,
        anoints: false,
        socketables: false,
        flasks: false,
        points: 4,
        respec: 1,
        ..OptimizeRequest::default()
    };
    let seed_of = |long: LongAsk| {
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        calc.load(&fixture).unwrap();
        let mut seed = None;
        // A find's answer isn't read: the next tick's stops it.
        calc.optimize_long_test(&ask, None, &long, &mut |_| {}, &mut |e| match e {
            LongEvent::Find(f) if f.stage == "seed" => {
                seed = Some(*f);
                true
            }
            LongEvent::Find(_) => true,
            LongEvent::TriedAgain(_) => true,
            LongEvent::Tick { .. } => seed.is_none(),
        })
        .unwrap();
        seed.expect("a seed")
    };
    let quick = LongAsk {
        worker: 0,
        workers: 1,
        tick_seconds: Some(1.0),
        ..LongAsk::default()
    };
    let searched = seed_of(quick.clone());
    let given = LongSeed::of(&searched);
    let put_in = seed_of(LongAsk {
        seed: Some(given),
        ..quick
    });
    println!(
        "searched: {} in {} calculations; put in: {} in {}",
        searched.score, searched.tried, put_in.score, put_in.tried
    );
    let off = (put_in.score - searched.score).abs() / searched.score.abs().max(1.0);
    assert!(off < 0.01, "{} vs {}", put_in.score, searched.score);
    assert!(
        put_in.tried * 10 < searched.tried.max(10),
        "{} calculations",
        put_in.tried
    );
    assert_eq!(put_in.moves.len(), searched.moves.len());
}

/// The whole passive trees keep what a worn off-hand needs, as the
/// optimizer's own refunds do. A friend of Ches's was told by the long
/// search's best tree to refund Giant's Blood (2026-12-26).
#[test]
#[ignore = "needs POE2_PRICER_POB_DIR (a clone of PathOfBuilding-PoE2) and the built helper"]
fn the_long_searchs_trees_keep_the_passive_an_off_hand_needs() {
    use super::optimizer::{TWO_HANDER, hold_two_handers};
    use pricer_core::long_search::LongAsk;
    use pricer_core::optimize::OptimizeRequest;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    calc.load(&build).unwrap();
    let giants_blood = hold_two_handers(&mut calc, TWO_HANDER);
    // Few points, many refunds: the keystone, worth nothing by PoB's
    // calculator, and the way to it are the first to go (they do, in the
    // first tree, without the rule).
    let ask = OptimizeRequest {
        gems: false,
        items: false,
        rares: false,
        anoints: false,
        jewels: false,
        socketables: false,
        flasks: false,
        points: 4,
        respec: 12,
        ..OptimizeRequest::default()
    };
    let long = LongAsk {
        worker: 0,
        workers: 1,
        tick_seconds: Some(0.5),
        ..LongAsk::default()
    };
    let mut finds = Vec::new();
    let started = std::time::Instant::now();
    calc.optimize_long_test(&ask, None, &long, &mut |_| {}, &mut |e| match e {
        LongEvent::Find(f) => {
            finds.push(*f);
            true
        }
        LongEvent::TriedAgain(_) => true,
        LongEvent::Tick { .. } => {
            finds.iter().filter(|f| f.stage == "trees").count() < 2
                && started.elapsed() < Duration::from_secs(60)
        }
    })
    .unwrap();
    for f in &finds {
        let text: Vec<&str> = f.moves.iter().map(|m| m.text.as_str()).collect();
        println!("{} {} {text:?}", f.stage, f.score);
    }
    assert!(finds.iter().any(|f| f.stage == "trees"), "no tree found");
    assert!(
        finds.iter().all(|f| f.tree_alloc.contains(&giants_blood)),
        "a tree gave up Giant's Blood"
    );
}
