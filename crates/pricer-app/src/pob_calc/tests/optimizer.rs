//! The build optimizer's searches, against a clone of Path of Building.

use super::*;

#[test]
#[ignore]
fn the_optimizer_over_both_weapon_sets() {
    use pricer_core::optimize::{OptimizeRequest, WeaponSets};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let calc_dir = cache.path().join("pob-calc");
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let mut calc = Calc::start(&pob, &calc_dir).unwrap();
    let loaded = calc.load(&build).unwrap().clone();
    let set1 = loaded.skill_named("Fragmentation Rounds");
    let set2 = loaded.skill_named("High Velocity Rounds").unwrap();
    let before = calc.optimize_facts(set1).unwrap();
    let ask = OptimizeRequest {
        points: 6,
        respec: 4,
        rares: false,
        weapon_sets: Some(WeaponSets {
            skill: "High Velocity Rounds".into(),
            main: Some(set2),
            goal: "damage".into(),
            weight: 0.5,
        }),
        ..OptimizeRequest::default()
    };
    let info = calc.optimize(&ask, set1, &mut |_| {}).unwrap();
    for m in &info.moves {
        println!("{:<10} {:<60} {}", m.kind, m.text, m.gain);
    }
    for line in info.summary() {
        println!("{line}");
    }
    let (b, a) = (info.before.clone().unwrap(), info.after.clone().unwrap());
    let (b2, a2) = (b.set2.clone().unwrap(), a.set2.clone().unwrap());
    assert!(b2.dps.unwrap() > 0.0, "set 2 has damage: {b2:?}");
    let w = info.weapon_set2.clone().unwrap();
    assert_eq!(w.goal.as_deref(), Some("damage"));
    // Better overall: each set against its start, half each.
    let gain = 0.5 * a.score / b.score + 0.5 * a2.score / b2.score;
    assert!(gain > 1.0 + 1e-9, "{gain}");
    // Each move says what it did for each set.
    assert!(
        info.moves
            .iter()
            .filter(|m| m.kind != "skill")
            .all(|m| m.gain.starts_with("set 1 ")),
        "{:?}",
        info.moves
    );
    // The weapon set point rule.
    let sets = info.tree_weapon_sets.clone().unwrap();
    let n = |s: u8| sets.values().filter(|v| **v == s).count();
    println!("set 1 passives {}, set 2 passives {}", n(1), n(2));
    assert!(n(1) <= 24 && n(2) <= 24);
    // Left as it was.
    let again = calc.optimize_facts(set1).unwrap();
    assert_eq!(again.build.dps, before.build.dps);
    assert_eq!(again.spare_points, before.spare_points);
    // Put in as edits: set 1's numbers as the search had them, and the
    // set passives where it put them.
    let mut last = None;
    for change in info.changes() {
        last = Some(calc.edit(&change, set1).unwrap());
    }
    let planned = last.unwrap().build.dps.unwrap();
    let after = a.dps.unwrap();
    assert!(
        (planned - after).abs() < 1e-6 * after,
        "{planned} vs {after}"
    );
    let tree = calc.tree_alloc(None).unwrap();
    assert_eq!(tree.weapon_sets, sets);
    drop(calc);
    // Sets that want different passives (set 2 told by Evasion): each
    // set gets its own, a set 1 passive and a set 2 one sharing a
    // point, rather than shared passives half of which do nothing
    // for one set.
    let mut calc = Calc::start(&pob, &calc_dir).unwrap();
    calc.load(&build).unwrap();
    let start = calc.tree_alloc(None).unwrap().alloc.len();
    let ask = OptimizeRequest {
        gems: false,
        items: false,
        rares: false,
        anoints: false,
        jewels: false,
        socketables: false,
        flasks: false,
        points: 4,
        respec: 0,
        keep: 0.0,
        weapon_sets: Some(WeaponSets {
            skill: "High Velocity Rounds".into(),
            main: Some(set2),
            goal: "Evasion".into(),
            weight: 0.5,
        }),
        ..OptimizeRequest::default()
    };
    let info = calc.optimize(&ask, set1, &mut |_| {}).unwrap();
    for n in &info.notes {
        println!("{n}");
    }
    for m in &info.moves {
        println!("{:<10} {:<60} {}", m.kind, m.text, m.gain);
    }
    for line in info.summary() {
        println!("{line}");
    }
    let sets = info.tree_weapon_sets.clone().unwrap();
    let n = |s: u8| sets.values().filter(|v| **v == s).count();
    println!("set 1 passives {}, set 2 passives {}", n(1), n(2));
    assert!(n(1) > 0 && n(2) > 0, "{sets:?}");
    // No more points spent than it had: shared passives, plus the
    // bigger set's count.
    let shared = info.tree_alloc.len() - sets.len();
    let spent = shared + n(1).max(n(2));
    assert!(spent <= start + 4, "{spent} of {start} + 4");
    let moved = info.moves.iter().any(|m| {
        matches!(
            m.change,
            pricer_core::pob::Change::Alloc {
                weapon_set: Some(_),
                ..
            }
        )
    });
    assert!(moved, "{:?}", info.moves);
    let mut last = None;
    for change in info.changes() {
        last = Some(calc.edit(&change, set1).unwrap());
    }
    let planned = last.unwrap().build.dps.unwrap();
    let after = info.after.as_ref().unwrap().dps.unwrap();
    assert!(
        (planned - after).abs() < 1e-6 * after,
        "{planned} vs {after}"
    );
    assert_eq!(calc.tree_alloc(None).unwrap().weapon_sets, sets);
}

/// Empty support sockets are filled, on every skill of the rotation, up
/// to what each skill gem has; the edits make the numbers the search
/// said. With the sockets not known (a build never imported), nothing
/// is put in a skill that has no supports, as before.
#[test]
#[ignore = "needs POE2_PRICER_POB_DIR (a clone of PathOfBuilding-PoE2) and the built helper"]
fn the_optimizer_fills_empty_support_sockets_on_a_rotations_skills() {
    use pricer_core::account::GemSockets;
    use pricer_core::optimize::{OptimizeRequest, ROTATION_GOAL};
    use pricer_core::pob::Change;
    use pricer_core::rotation::{Rotation, Step};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let cache = tempfile::tempdir().unwrap();
    let build = cache.path().join("build.xml");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    std::fs::copy(fixture, &build).unwrap();
    let mut calc = Calc::start(&find(&dir).unwrap(), &cache.path().join("pob-calc")).unwrap();
    calc.load(&build).unwrap();
    let rotation = Rotation {
        steps: ["Fragmentation Rounds", "High Velocity Rounds"]
            .map(|s| Step::parse(s).unwrap())
            .to_vec(),
        ..Rotation::default()
    };
    let mut ask = OptimizeRequest {
        goal: ROTATION_GOAL.into(),
        rotation: Some(rotation.clone()),
        ..OptimizeRequest::default()
    };
    (ask.items, ask.rares, ask.jewels, ask.flasks) = (false, false, false, false);
    (ask.anoints, ask.socketables, ask.passives) = (false, false, false);
    let none = calc.optimize(&ask, None, &mut |_| {}).unwrap();
    assert!(none.moves.is_empty(), "{:#?}", none.moves);

    let sockets = [("Fragmentation Rounds", 2), ("High Velocity Rounds", 1)];
    let known = sockets.map(|(name, sockets)| GemSockets {
        name: name.into(),
        sockets,
        unknown_needs: Default::default(),
    });
    crate::gem_sockets::keep(cache.path(), &build, known.to_vec()).unwrap();
    let info = calc.optimize(&ask, None, &mut |_| {}).unwrap();
    for m in &info.moves {
        println!("{} on {:?}: {}", m.text, m.skill, m.gain);
        assert!(matches!(m.change, Change::AddGem { replace: None, .. }));
    }
    // Each skill's, and never more than its gem holds (the first gem
    // picked for Fragmentation Rounds leaves nothing a second adds).
    for (name, n) in sockets {
        let on = info
            .moves
            .iter()
            .filter(|m| m.skill.as_deref() == Some(name));
        assert!((1..=n as usize).contains(&on.count()), "{name}");
    }
    for change in info.changes() {
        calc.edit(&change, None).unwrap();
    }
    let now = calc.build.clone().unwrap();
    let worked = calc.work_rotation(&now, &rotation, None).unwrap();
    let (made, said) = (worked.result.unwrap().dps, info.headline().unwrap().1);
    assert!((made - said).abs() < 1e-3 * said, "{made} vs {said}");
}

/// PoB's own source (a clone of its repository, `POE2_PRICER_POB_DIR`)
/// run by the built-in LuaJIT, on any system: run by hand (`cargo
/// build`, then `--ignored`).
/// The optimizer on a clone of PoB's source: it finds changes, they
/// make the same numbers when put in as edits, and the build it ran
/// on is left as it was; a run asked to stop stops, keeping its best.
#[test]
#[ignore]
fn the_optimizer_on_a_copy_of_pobs_source() {
    use pricer_core::optimize::OptimizeRequest;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let calc_dir = cache.path().join("pob-calc");
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let mut calc = Calc::start(&pob, &calc_dir).unwrap();
    let before = calc.load(&build).unwrap().clone();
    let facts = calc.optimize_facts(None).unwrap();
    assert!(facts.goals.iter().any(|g| g.stat == "PoisonDPS"));
    let ask = OptimizeRequest {
        points: 3,
        ..OptimizeRequest::default()
    };
    let mut seen = 0;
    // Each phase asked for says it's starting, in the driver's order
    // (the window's progress line names it).
    let mut phases: Vec<String> = Vec::new();
    let info = calc
        .optimize(&ask, None, &mut |p| {
            seen += 1;
            if let Some(phase) = p.phase
                && phases.last() != Some(&phase)
            {
                phases.push(phase);
            }
        })
        .unwrap();
    println!("{:#?}", info.moves);
    assert!(!info.moves.is_empty() && seen > 0);
    assert_eq!(
        phases.first().map(String::as_str),
        Some("gems"),
        "{phases:?}"
    );
    assert!(phases.iter().any(|p| p == "passives"), "{phases:?}");
    assert!(info.round >= 1);
    let after = info.after.as_ref().unwrap().dps.unwrap();
    // Left as it was.
    assert_eq!(calc.optimize_facts(None).unwrap().build.dps, before.dps);
    let mut last = None;
    for change in info.changes() {
        last = Some(calc.edit(&change, None).unwrap());
    }
    let planned = last.unwrap().build.dps.unwrap();
    assert!(
        (planned - after).abs() < 1e-6 * after,
        "{planned} vs {after}"
    );
    drop(calc);
    // In the background, stopped at its first word.
    let (wake_tx, wake_rx) = channel();
    let run = OptimizeRun::start(
        calc_dir,
        build,
        String::new(),
        OptimizeRequest {
            points: 20,
            respec: 10,
            ..OptimizeRequest::default()
        },
        None,
        move || {
            let _ = wake_tx.send(());
        },
    );
    let mut stopped = false;
    let done = loop {
        wake_rx.recv_timeout(Duration::from_secs(600)).unwrap();
        match run.events.try_recv() {
            Ok(OptimizeEvent::Progress(_)) if !stopped => {
                run.stop();
                stopped = true;
            }
            Ok(OptimizeEvent::Done(r)) => break r.unwrap(),
            _ => {}
        }
    };
    assert!(stopped && done.stopped, "{:?}", done.notes);
    // Skip (Ches, 2026-12-19): the phase the window shows running is
    // cut short and the search goes on to the next, not stopped; the
    // skipped one isn't run again in later rounds (no progress line
    // names it after the skip was seen), and the answer lists it.
    let (wake_tx, wake_rx) = channel();
    let run = OptimizeRun::start(
        cache.path().join("pob-calc"),
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml"),
        String::new(),
        OptimizeRequest {
            points: 20,
            respec: 10,
            ..OptimizeRequest::default()
        },
        None,
        move || {
            let _ = wake_tx.send(());
        },
    );
    let mut skipped: Option<String> = None;
    let mut seen_after = Vec::new();
    loop {
        wake_rx.recv_timeout(Duration::from_secs(600)).unwrap();
        while let Ok(event) = run.events.try_recv() {
            match event {
                OptimizeEvent::Progress(p) => match (&skipped, p.phase) {
                    (None, Some(phase)) => {
                        run.skip(&phase);
                        skipped = Some(phase);
                    }
                    (Some(s), Some(phase)) if p.skipped.contains(s) => {
                        seen_after.push(phase);
                    }
                    _ => {}
                },
                OptimizeEvent::Done(r) => {
                    let done = r.unwrap();
                    let s = skipped.clone().expect("a phase was announced");
                    assert!(!done.stopped && !done.out_of_time, "{:?}", done.notes);
                    assert_eq!(done.skipped, vec![s.clone()]);
                    assert!(!seen_after.contains(&s), "{s} ran again: {seen_after:?}");
                    // The search went on past the skipped phase.
                    assert!(!seen_after.is_empty(), "nothing ran after the skip");
                    // The skip list is cleared with the search.
                    assert!(!skip_file(&cache.path().join("pob-calc")).exists());
                    return;
                }
            }
        }
    }
}

/// The window's own search told to keep to the passives (Ches,
/// 2026-12-24): what it was on is left for later, only passives are tried
/// until they gain nothing more, and then every kind again, gems among them.
#[test]
#[ignore = "needs POE2_PRICER_POB_DIR (a clone of PathOfBuilding-PoE2) and the built helper"]
fn a_quick_search_keeps_to_what_its_told_then_goes_on() {
    use pricer_core::optimize::OptimizeRequest;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let (wake_tx, wake_rx) = channel();
    let run = OptimizeRun::start(
        cache.path().join("pob-calc"),
        usable_fixture(cache.path()),
        String::new(),
        OptimizeRequest {
            points: 12,
            ..OptimizeRequest::default()
        },
        None,
        move || {
            let _ = wake_tx.send(());
        },
    );
    // What it was on, each time that changed: (focus, phase, over).
    let mut seen: Vec<(Option<String>, Option<String>, Option<String>)> = Vec::new();
    let mut gained = None;
    let done = 'run: loop {
        wake_rx.recv_timeout(Duration::from_secs(600)).unwrap();
        while let Ok(event) = run.events.try_recv() {
            match event {
                OptimizeEvent::Progress(p) => {
                    if seen.is_empty() {
                        run.focus(Some("passives"));
                    }
                    gained = p.focus_gain.or(gained);
                    let now = (p.focus, p.phase, p.focus_over);
                    if seen.last() != Some(&now) {
                        seen.push(now);
                    }
                }
                OptimizeEvent::Done(r) => break 'run r.unwrap(),
            }
        }
    };
    println!("{seen:#?}\n{gained:?}");
    assert!(!done.stopped && done.skipped.is_empty(), "{:?}", done.notes);
    let on = |f: &Option<String>| f.as_deref() == Some("passives");
    let from = seen.iter().position(|(f, ..)| on(f)).expect("the focus");
    let to = seen.iter().rposition(|(f, ..)| on(f)).unwrap();
    // (Moves of the kind it was on when pressed can still be told under
    // the focus; every phase begun under it is the passives'.)
    assert!(
        seen[from..=to]
            .iter()
            .skip_while(|(_, p, _)| p.as_deref() != Some("passives"))
            .all(|(f, p, _)| on(f) && p.as_deref() == Some("passives")),
        "{seen:?}"
    );
    assert!(gained.is_some_and(|g| g > 0.0), "{gained:?}");
    let after = &seen[to + 1..];
    assert!(on(&after[0].2), "it says the focus is over: {after:?}");
    assert!(after.iter().any(|(_, p, _)| p.as_deref() == Some("gems")));
    // Nothing left over for the next search.
    assert!(!focus_file(&cache.path().join("pob-calc")).exists());
}

/// Rares: rares alone on the fixture's build. Each rare has at most
/// three prefixes and three suffixes, no two of a family (its lines
/// differ), asks for no more than the character's level, reads as
/// the game's copy, and the plan gives what the search said.
/// Ches (2026-12-19): hovering a gem's row in the optimizer's change
/// list shows PoB's own text for the gem, and an item's tooltip says
/// what PoB finds the item changes. The fixture's skill has no
/// supports, so one is put in first for the search to replace.
#[test]
#[ignore]
fn the_optimizers_moves_carry_pobs_tooltips() {
    use pricer_core::optimize::{Move, OptimizeRequest};
    use pricer_core::pob::Change;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    calc.load(&build).unwrap();
    calc.edit(
        &Change::AddGem {
            group: 1,
            name: "Brutality I".into(),
            replace: None,
        },
        None,
    )
    .unwrap();
    let ask = OptimizeRequest {
        points: 0,
        ..OptimizeRequest::default()
    };
    let info = calc.optimize(&ask, None, &mut |_| {}).unwrap();
    let gems: Vec<&Move> = info.moves.iter().filter(|m| m.kind == "gem").collect();
    assert!(!gems.is_empty(), "{:#?}", info.moves);
    for m in &gems {
        let Change::AddGem { name, .. } = &m.change else {
            panic!("{m:?}")
        };
        println!("{:#?}", m.tip);
        let first = m.tip.first().map(|l| pricer_core::sheet::plain(l));
        assert_eq!(first.as_deref(), Some(name.as_str()), "{:?}", m.tip);
        assert!(m.tip.len() > 3, "{:?}", m.tip);
    }
    let items: Vec<&Move> = info
        .moves
        .iter()
        .filter(|m| pricer_core::inventory::change_item(&m.change).is_some())
        .collect();
    assert!(!items.is_empty(), "{:#?}", info.moves);
    for m in &items {
        assert!(!m.lines.is_empty(), "{m:?}");
        // A unique's mods come with it (the change names it only).
        if matches!(
            &m.change,
            Change::AddItem {
                item: pricer_core::pob::NewItem::Unique { .. },
                ..
            }
        ) {
            let shown = pricer_core::inventory::move_item(m).unwrap();
            assert!(!shown.mods.is_empty(), "{m:?}");
        }
    }
    // Neither on a passive's move.
    for m in info.moves.iter().filter(|m| m.is_passive()) {
        assert!(m.lines.is_empty() && m.tip.is_empty(), "{m:?}");
    }
}

#[test]
#[ignore]
fn the_optimizer_makes_rares() {
    use pricer_core::optimize::OptimizeRequest;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    calc.load(&build).unwrap();
    let facts = calc.optimize_facts(None).unwrap();
    let level = facts.level.unwrap_or(100);
    let ask = OptimizeRequest {
        gems: false,
        items: false,
        rares: true,
        anoints: false,
        jewels: false,
        socketables: false,
        flasks: false,
        passives: false,
        // The crafted way (bought is the default; see the next test).
        rares_from: pricer_core::optimize::RareSource::Craft,
        ..OptimizeRequest::default()
    };
    let info = calc.optimize(&ask, None, &mut |_| {}).unwrap();
    let rares: Vec<_> = info.moves.iter().filter_map(|m| m.rare.as_ref()).collect();
    assert!(!rares.is_empty(), "{:#?}", info.moves);
    assert!(info.moves.iter().all(|m| m.kind == "rare"));
    for rare in &rares {
        println!("{}\n", rare.game_text());
        let count = |k: &str| rare.mods.iter().filter(|m| m.kind == k).count();
        assert!(count("prefix") <= 3 && count("suffix") <= 3, "{rare:?}");
        assert!(rare.level <= level, "{rare:?} for level {level}");
        let item = pricer_core::parse(&rare.game_text()).unwrap();
        assert_eq!(item.base_type.as_deref(), Some(rare.base.as_str()));
        assert!(item.unparsed_lines.is_empty(), "{:?}", item.unparsed_lines);
    }
    let after = info.after.as_ref().unwrap().dps.unwrap();
    let mut last = None;
    for change in info.changes() {
        last = Some(calc.edit(&change, None).unwrap());
    }
    let planned = last.unwrap().build.dps.unwrap();
    assert!(
        (planned - after).abs() < 1e-6 * after,
        "{planned} vs {after}"
    );
}

/// A bought item gets the worn one's runes and anoint copied onto it
/// (PoB's Trader's "Copy Current"), but in the game they'd have to be
/// bought again: their price counts with the listing's against the
/// slot's budget (Ches, 2026-12-19), and when the two together are
/// over it, the listing is tried as it comes, without the copies.
#[test]
#[ignore]
fn the_optimizer_counts_what_it_copies_onto_a_bought_item() {
    use pricer_core::optimize::OptimizeRequest;
    use pricer_core::pob::Change;
    use pricer_core::trade::FetchResult;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    calc.load(&build).unwrap();
    // A crossbow far better than the worn one (which has two Greater
    // Iron Runes), its two sockets empty, at 40 exalted.
    let bow: FetchResult = serde_json::from_value(json!({
        "id": "bow",
        "listing": {
            "account": { "name": "seller" },
            "price": { "amount": 40.0, "currency": "exalted", "type": "~price" },
        },
        "item": {
            "name": "Listing bow", "typeLine": "Elegant Crossbow",
            "baseType": "Elegant Crossbow", "rarity": "Rare", "ilvl": 80,
            "identified": true, "sockets": [{"group": 0}, {"group": 1}],
            "explicitMods": ["Adds 80 to 140 Physical Damage",
                             "300% increased Physical Damage"],
        },
    }))
    .unwrap();
    let ask = |budget: Option<f64>| OptimizeRequest {
        gems: false,
        items: false,
        rares: true,
        anoints: false,
        jewels: false,
        socketables: false,
        flasks: false,
        passives: false,
        prices: [("Greater Iron Rune".to_owned(), 5.0)].into(),
        slot_budgets: budget
            .map(|b| [("Weapon 1".to_owned(), b)].into())
            .unwrap_or_default(),
        ..OptimizeRequest::default()
    };
    let mut run = |ask: &OptimizeRequest| {
        let mut search = |_: &Value, _: Option<f64>| {
            Ok(RareListings {
                listings: vec![(bow.clone(), Some(40.0))],
                url: "https://example.invalid/search".into(),
            })
        };
        let info = calc
            .optimize_with(ask, None, &mut |_| {}, Some(&mut search))
            .unwrap();
        println!("{:#?}", info.moves);
        let m = info
            .moves
            .iter()
            .find(|m| m.kind == "rare")
            .cloned()
            .expect("the crossbow bought");
        let Change::AddItem {
            item: pricer_core::pob::NewItem::Text { item },
            ..
        } = &m.change
        else {
            panic!("{:?}", m.change)
        };
        (m.price, item.clone())
    };
    // No budget: the worn runes copied on, and their price counted.
    let (price, text) = run(&ask(None));
    assert!(text.contains("Rune: Greater Iron Rune"), "{text}");
    assert_eq!(price, Some(50.0));
    // 45 for the slot: 40 + 10 is over, so the crossbow as it comes.
    let (price, text) = run(&ask(Some(45.0)));
    assert!(!text.contains("Greater Iron Rune"), "{text}");
    assert_eq!(price, Some(40.0));
    // 60: room for both.
    let (price, text) = run(&ask(Some(60.0)));
    assert!(text.contains("Rune: Greater Iron Rune"), "{text}");
    assert_eq!(price, Some(50.0));
}

/// Bought rares (the default): every slot's search goes to the app
/// once a run, whatever the rounds; the best listing is bought, said
/// with its listing; one listing (found by both rings' searches) goes
/// in one slot only; and the plan gives what the search said. A search
/// failing for good stops the asking, with a note.
#[test]
#[ignore]
fn the_optimizer_buys_rares() {
    use pricer_core::optimize::OptimizeRequest;
    use pricer_core::trade::FetchResult;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    calc.load(&build).unwrap();
    let ask = OptimizeRequest {
        gems: false,
        items: false,
        rares: true,
        anoints: false,
        jewels: false,
        socketables: false,
        flasks: false,
        passives: false,
        // A slot's budget goes with its search; a slot left alone
        // isn't searched (the window's inventory, 2026-12-19).
        slot_budgets: [("Weapon 1".to_owned(), 1000.0)].into(),
        skip_slots: vec!["Ring 2".into()],
        ..OptimizeRequest::default()
    };
    // Every search finds the same: a crossbow far better than the one
    // worn, and a ring (either ring slot takes it).
    let listing = |id: &str, base: &str, price: f64, mods: &[&str]| -> FetchResult {
        serde_json::from_value(json!({
            "id": id,
            "listing": {
                "account": { "name": format!("seller-{id}") },
                "price": { "amount": price, "currency": "exalted", "type": "~price" },
            },
            "item": {
                "name": format!("Listing {id}"), "typeLine": base, "baseType": base,
                "rarity": "Rare", "ilvl": 80, "identified": true, "explicitMods": mods,
            },
        }))
        .unwrap()
    };
    let found = [
        listing(
            "bow",
            "Elegant Crossbow",
            40.0,
            &[
                "Adds 80 to 140 Physical Damage",
                "300% increased Physical Damage",
                // As the worn one has: a level more costs mana, and
                // since PoB 0.28 (1.0.1 made the fixture's skill
                // cheaper) the worn one only just keeps up, so the
                // mana guard would refuse this one.
                "+6 to Level of all Attack Skills",
            ],
        ),
        listing(
            "ring",
            "Breach Ring",
            5.0,
            &[
                "Adds 20 to 35 Physical Damage to Attacks",
                "+60 to all Attributes",
                "+60% to all Elemental Resistances",
                "+40% to Chaos Resistance",
            ],
        ),
    ];
    let mut queries = Vec::new();
    let mut budgets = Vec::new();
    let mut search = |q: &Value, budget: Option<f64>| {
        queries.push(q.clone());
        budgets.push(budget);
        Ok(RareListings {
            listings: found.iter().map(|f| (f.clone(), Some(1.0))).collect(),
            url: "https://example.invalid/search".into(),
        })
    };
    let info = calc
        .optimize_with(&ask, None, &mut |_| {}, Some(&mut search))
        .unwrap();
    println!("{:#?}\n{:?}", info.moves, info.notes);
    let bought: Vec<_> = info
        .moves
        .iter()
        .filter_map(|m| m.listing.as_ref())
        .collect();
    assert!(!bought.is_empty(), "{:#?} {:?}", info.moves, info.notes);
    assert!(
        info.moves
            .iter()
            .all(|m| m.kind == "rare" && m.listing.is_some())
    );
    assert!(bought.iter().any(|b| b.result.id == "bow"), "{bought:?}");
    // The ring listing, found by both rings' searches, bought once.
    assert!(bought.iter().filter(|b| b.result.id == "ring").count() <= 1);
    assert!(
        bought
            .iter()
            .all(|b| b.url == "https://example.invalid/search")
    );
    // One search a slot, however many rounds: no slot asked twice.
    let slots = 12;
    assert!(
        !queries.is_empty() && queries.len() <= slots,
        "{}",
        queries.len()
    );
    assert!(queries.iter().all(|q| q["stats"][0]["type"] == "weight"));
    // Weapon 1's search had its budget; the others none.
    assert_eq!(
        budgets.iter().filter(|b| **b == Some(1000.0)).count(),
        1,
        "{budgets:?}"
    );
    assert!(budgets.iter().all(|b| b.is_none() || *b == Some(1000.0)));
    assert!(
        info.moves.iter().all(|m| !matches!(&m.change,
            pricer_core::pob::Change::AddItem { slot: Some(s), .. } if s == "Ring 2")),
        "{:#?}",
        info.moves
    );
    let after = info.after.as_ref().unwrap().dps.unwrap();
    let mut last = None;
    for change in info.changes() {
        last = Some(calc.edit(&change, None).unwrap());
    }
    let planned = last.unwrap().build.dps.unwrap();
    assert!(
        (planned - after).abs() < 1e-6 * after,
        "{planned} vs {after}"
    );
    calc.undo(None).ok();
    // Not signed in (or any failure for good): asked once, then no more.
    calc.load(&build).unwrap();
    let mut asked = 0;
    let mut refused = |_: &Value, _: Option<f64>| {
        asked += 1;
        Err(RareSearchError {
            message: "not signed in".into(),
            again: false,
        })
    };
    let info = calc
        .optimize_with(&ask, None, &mut |_| {}, Some(&mut refused))
        .unwrap();
    assert_eq!(asked, 1);
    assert!(info.moves.is_empty());
    assert!(
        info.notes.iter().any(|n| n.contains("not signed in")),
        "{:?}",
        info.notes
    );
}

/// The optimizer's "points unspent" for a character mid-campaign
/// counts only the books of quests it has reached. Ches (2026-12-18),
/// level 37 with 46 passives and none left in game, was offered
/// "all 14 you have unspent": every book of the campaign (24 points)
/// was counted, not the 10 of the quests up to area level 37.
#[test]
#[ignore]
fn unspent_points_count_only_the_books_reached() {
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    // The fixture, made a level 37 character with nothing allocated.
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let xml =
        std::fs::read_to_string(fixture)
            .unwrap()
            .replacen(r#"level="90""#, r#"level="37""#, 1);
    let build = cache.path().join("level37.xml");
    std::fs::write(&build, xml).unwrap();
    calc.load(&build).unwrap();
    let facts = calc.optimize_facts(None).unwrap();
    assert_eq!(facts.used_points, Some(0));
    // 36 from levels and the books of the quests reached. PoB 0.26
    // lists each quest's book (QuestRewards): five at area level 37 or
    // below (Crowbell 10, Una's Lute 12, Kabala 25, The Final Letter
    // 28, Mighty Silverfist 34), 10 points. PoB 0.27 dropped that list
    // (quest rewards became tree nodes) and keeps only its acts table
    // (Build.lua `acts`: 8 points by level 33, 12 by 46): 8. Either
    // way the books count: with neither (0.27 read as 0.26) it was 36.
    let books = facts.spare_points.unwrap() as i64 - 36;
    assert!(books == 10 || books == 8, "{books} points from books");

    // Weapon set passives: a point spent in one set buys a node in
    // each, so only the most-used set costs points (PoB's
    // EstimatePlayerProgress). A level 37 Assassin's tree (Ches's, as
    // it was on 2026-12-17) with four of its end passives moved into
    // the weapon sets, two in each: two points fewer spent.
    let xml = std::fs::read_to_string(&build).unwrap().replacen(
        "</PathOfBuilding2>",
        r#"<Tree activeSpec="1"><Spec treeVersion="1_0" classId="4" ascendClassId="1"
                nodes="535,3418,4346,5162,5655,7576,10364,11604,12237,12925,13724,16387,16705,17088,17367,20236,20677,22050,24647,24958,25226,25809,30634,33463,33866,34621,36479,36778,39964,40171,40462,41601,41877,42596,42857,44360,44683,45304,48198,49220,51741,53941,55982,56045,58915,61196,63064,64667,65437">
                <WeaponSet1 nodes="39964,45304"/><WeaponSet2 nodes="40171,53941"/>
            </Spec></Tree></PathOfBuilding2>"#,
        1,
    );
    std::fs::write(&build, xml).unwrap();
    calc.load(&build).unwrap();
    let facts = calc.optimize_facts(None).unwrap();
    let used = facts.used_points.unwrap();
    assert!((40..=48).contains(&used), "{used}");
    assert_eq!(
        facts.spare_points,
        Some((36 + books) as u32 - (used - 2)),
        "{used} allocated"
    );
}

/// Swaps: on a tree spent badly (passives far from the skill's
/// damage), passives only, no points to spend, refunds allowed: it
/// proposes refunds and passives instead, more than one swap, and the
/// plan gives what it said.
#[test]
#[ignore]
fn the_optimizer_swaps_passives() {
    use pricer_core::optimize::OptimizeRequest;
    use pricer_core::pob::Change;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    let build = usable_fixture(cache.path());
    calc.load(&build).unwrap();
    let only_passives = OptimizeRequest {
        gems: false,
        items: false,
        anoints: false,
        jewels: false,
        socketables: false,
        flasks: false,
        // Rares (PR 118, on by default) left out: this test is of the rest.
        rares: false,
        ..OptimizeRequest::default()
    };
    // A tree spent for defence first.
    let defence = calc
        .optimize(
            &OptimizeRequest {
                goal: "defence".into(),
                points: 20,
                respec: 0,
                ..only_passives.clone()
            },
            None,
            &mut |_| {},
        )
        .unwrap();
    for change in defence.changes() {
        calc.edit(&change, None).unwrap();
    }
    let before = calc.optimize_facts(None).unwrap().build.dps.unwrap();
    // Every allocated passive may go, as the window starts it.
    let used = calc.optimize_facts(None).unwrap().used_points.unwrap();
    assert!(used >= 15, "{used}");
    let ask = OptimizeRequest {
        points: 0,
        respec: used,
        ..only_passives.clone()
    };
    let info = calc.optimize(&ask, None, &mut |_| {}).unwrap();
    println!("{:#?} {:?}", info.moves, info.notes);
    // Which passives a row takes on the way, for its tooltip: as many as
    // its words say, those bought back left out of both.
    for m in defence.moves.iter().chain(&info.moves) {
        assert_eq!(m.way.len(), m.on_the_way(), "{m:?}");
    }
    let refunds = info.moves.iter().filter(|m| m.kind == "respec").count();
    let taken = info.moves.iter().filter(|m| m.kind == "passive").count();
    assert!(
        refunds >= 2 && taken >= 2,
        "{refunds} refunds, {taken} taken"
    );
    assert!(refunds as u32 <= used);
    let after = info.after.as_ref().unwrap().dps.unwrap();
    assert!(after > before, "{after} vs {before}");
    // The tree goes in at once, as the search ended it.
    assert!(
        matches!(info.changes().first(), Some(Change::SetTree { nodes, .. }) if *nodes == info.tree_alloc),
        "{:?}",
        info.changes()
    );
    let mut last = None;
    for change in info.changes() {
        last = Some(calc.edit(&change, None).unwrap());
    }
    let planned = last.unwrap().build.dps.unwrap();
    assert_eq!(calc.tree_alloc(None).unwrap().alloc, info.tree_alloc);
    // Put in the plan, every point is still spent: no passive left out.
    let facts = calc.optimize_facts(None).unwrap();
    assert_eq!(facts.used_points, Some(used), "{:?}", facts.spare_points);
    assert!(
        (planned - after).abs() < 1e-6 * after,
        "{planned} vs {after}"
    );
}

/// A passive swap's rows each show their own gain. The search refunds
/// passives first (the score drops), then buys; a passive bought
/// through refunded ones ("+6 on the way") took them back inside its
/// own row, gaining from the low point, while their refund rows were
/// hidden as undone. Ches (2026-12-18) saw "Allocate Ambush Damage"
/// at +13,580, +184% of start, for a passive worth +10%. Here a tree
/// spent for damage is swapped for damage: its refunds cost damage
/// and the paths go back through them.
#[test]
#[ignore]
fn a_passive_swaps_rows_add_up_to_what_it_gained() {
    use pricer_core::optimize::OptimizeRequest;
    use pricer_core::pob::Change;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    let build = usable_fixture(cache.path());
    calc.load(&build).unwrap();
    let only_passives = OptimizeRequest {
        gems: false,
        items: false,
        anoints: false,
        jewels: false,
        socketables: false,
        flasks: false,
        rares: false,
        ..OptimizeRequest::default()
    };
    let spent = calc
        .optimize(
            &OptimizeRequest {
                goal: "damage".into(),
                points: 20,
                respec: 0,
                ..only_passives.clone()
            },
            None,
            &mut |_| {},
        )
        .unwrap();
    for change in spent.changes() {
        calc.edit(&change, None).unwrap();
    }
    let used = calc.optimize_facts(None).unwrap().used_points.unwrap();
    let info = calc
        .optimize(
            &OptimizeRequest {
                goal: "damage".into(),
                points: 0,
                respec: used,
                ..only_passives.clone()
            },
            None,
            &mut |_| {},
        )
        .unwrap();
    let steps = info.step_gains();
    for (i, m) in info.moves.iter().enumerate() {
        println!(
            "{} {:>10.2} {} {}",
            if info.undone(i) { "hidden" } else { "shown " },
            steps[i],
            m.gain,
            m.text
        );
    }
    assert!(
        info.moves.iter().any(|m| m.kind == "respec"),
        "no swap made"
    );
    // No refund row for a passive the end tree has: it was bought back.
    for m in &info.moves {
        if let Change::Dealloc { node } = m.change {
            assert!(
                !info.tree_alloc.contains(&node),
                "{} is in the end tree",
                m.text
            );
        }
    }
    // The rows shown add up to the whole gain.
    let shown: f64 = (0..info.moves.len())
        .filter(|&i| !info.undone(i))
        .map(|i| steps[i])
        .sum();
    let whole = info.after.as_ref().unwrap().score - info.before.as_ref().unwrap().score;
    assert!(
        (shown - whole).abs() <= 1e-6 * whole.abs().max(1.0),
        "rows shown add up to {shown}, the search gained {whole}"
    );
    // A passive's row is what it adds to the tree as it stood, with
    // the refunds before it: no more than the whole swap's gain plus
    // what the refunds that stand cost (each refund row's loss).
    let lost: f64 = info
        .moves
        .iter()
        .zip(&steps)
        .filter(|(m, _)| m.kind == "respec")
        .map(|(_, s)| -s.min(0.0))
        .sum();
    for (m, s) in info.moves.iter().zip(&steps) {
        if m.kind == "passive" {
            assert!(*s <= whole + lost + 1e-6, "{} gains {s}", m.text);
        }
    }
}

/// The optimizer's anoints on PoB's own source: with recipes for every
/// notable, it anoints the amulet worn, and the edit it gives makes the
/// same numbers in the plan.
#[test]
#[ignore]
fn the_optimizer_anoints_the_amulet() {
    use pricer_core::optimize::OptimizeRequest;
    use pricer_core::pob::{Change, NewItem};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let calc_dir = cache.path().join("pob-calc");
    std::fs::create_dir_all(&calc_dir).unwrap();
    // A recipe for every node of PoB's tree (only notables are offered).
    let tree = std::fs::read_to_string(Path::new(&dir).join("src/TreeData/1_0/tree.lua")).unwrap();
    let recipes: serde_json::Map<String, Value> = tree
        .split("stringId=\"")
        .skip(1)
        .filter_map(|rest| rest.split_once('"').map(|(id, _)| id.to_owned()))
        .map(|id| (id, json!(["Ire", "Guilt", "Greed"])))
        .collect();
    assert!(recipes.len() > 1000, "{}", recipes.len());
    std::fs::write(
        crate::game_data::anoints_file(&calc_dir),
        serde_json::to_vec(&recipes).unwrap(),
    )
    .unwrap();
    let build = usable_fixture(cache.path());
    let mut calc = Calc::start(&pob, &calc_dir).unwrap();
    calc.load(&build).unwrap();
    let amulet = "Rarity: RARE\nDoom Charm\nCrimson Amulet\n--------\nItem Level: 80\n--------\n+50 to maximum Life\n";
    let worn = calc
        .edit(
            &Change::AddItem {
                item: NewItem::Text {
                    item: amulet.into(),
                },
                wear: true,
                slot: Some("Amulet".into()),
                active: false,
            },
            None,
        )
        .unwrap();
    let before = worn.build.dps.unwrap();
    let ask = OptimizeRequest {
        gems: false,
        items: false,
        passives: false,
        jewels: false,
        socketables: false,
        flasks: false,
        // Rares (PR 118, on by default) left out: this test is of the rest.
        rares: false,
        ..OptimizeRequest::default()
    };
    let info = calc.optimize(&ask, None, &mut |_| {}).unwrap();
    println!("{:#?} {:?}", info.moves, info.notes);
    assert_eq!(info.moves.len(), 1, "{:?}", info.moves);
    let m = &info.moves[0];
    assert_eq!(m.kind, "anoint");
    assert_eq!(m.kind_label(), "Anoint");
    assert!(
        m.text
            .starts_with("Anoint Doom Charm, Crimson Amulet with "),
        "{}",
        m.text
    );
    let Change::EditItem { item, .. } = &m.change else {
        panic!("{:?}", m.change)
    };
    assert!(item.contains("Allocates "), "{item}");
    let after = info.after.as_ref().unwrap().dps.unwrap();
    assert!(after > before, "{after} vs {before}");
    // The anoint's emotions count against the amulet's budget (Ches,
    // 2026-12-19), by poe.ninja's prices: three at 20 is over 50, three
    // at 10 isn't, and unpriced isn't tried. The names are the ones
    // poe.ninja has (checked in its Delirium answer, 2026-12-23): the
    // test had made-up "Distilled Ire"s, and so did the driver, so no
    // anoint was ever priced in the real app.
    let emotions = |each: f64| -> std::collections::BTreeMap<String, f64> {
        [
            "Diluted Liquid Ire",
            "Diluted Liquid Guilt",
            "Diluted Liquid Greed",
        ]
        .iter()
        // The Ancient ones are other items, no anoint's: were they
        // counted, 0.01 each would fit any budget.
        .flat_map(|n| [((*n).to_owned(), each), (format!("Ancient {n}"), 0.01)])
        .collect()
    };
    let budget = || [("Amulet".to_owned(), 50.0)].into();
    let dear = OptimizeRequest {
        currency: "exalted".into(),
        prices: emotions(20.0),
        slot_budgets: budget(),
        ..ask.clone()
    };
    let out = calc.optimize(&dear, None, &mut |_| {}).unwrap();
    assert!(out.moves.is_empty(), "{:#?}", out.moves);
    // Nothing was tried, and it says why, once: Ches (2026-12-23) got
    // 0 calculations and "Nothing it tried gains", as if no anoint
    // were worth having.
    assert_eq!(out.tried, 0);
    assert_eq!(
        out.notes,
        [
            "Anoints weren't tried on Amulet: the cheapest costs 60 exalted, over the slot's \
          budget (50 exalted)."
        ]
    );
    let cheap = OptimizeRequest {
        prices: emotions(10.0),
        slot_budgets: budget(),
        ..ask.clone()
    };
    let out = calc.optimize(&cheap, None, &mut |_| {}).unwrap();
    assert_eq!(out.moves.len(), 1, "{:#?}", out.moves);
    assert_eq!(out.moves[0].price, Some(30.0));
    let unpriced = OptimizeRequest {
        slot_budgets: budget(),
        ..ask.clone()
    };
    let out = calc.optimize(&unpriced, None, &mut |_| {}).unwrap();
    assert!(out.moves.is_empty(), "{:#?}", out.moves);
    assert_eq!(out.notes.len(), 1, "{:?}", out.notes);
    assert!(out.notes[0].contains("prices for them are missing"));
    let left_alone = OptimizeRequest {
        skip_slots: vec!["Amulet".into()],
        ..ask.clone()
    };
    let out = calc.optimize(&left_alone, None, &mut |_| {}).unwrap();
    assert_eq!(
        out.notes,
        ["Anoints weren't tried: the Amulet slot is set to be left alone."]
    );
    let planned = calc.edit(&m.change, None).unwrap().build.dps.unwrap();
    assert!(
        (planned - after).abs() < 1e-6 * after,
        "{planned} vs {after}"
    );
    // Anointed now: the same notable isn't tried again.
    let again = calc.optimize(&ask, None, &mut |_| {}).unwrap();
    assert!(
        again.moves.iter().all(|n| n.text != m.text),
        "{:?}",
        again.moves
    );
}

/// With uniques and anoints both searched, a unique amulet the search
/// puts in is anointed too (its own move carries the anoint), and
/// playing the moves in order gives the search's numbers.
#[test]
#[ignore]
fn the_optimizer_anoints_a_unique_it_put_in() {
    use pricer_core::optimize::OptimizeRequest;
    use pricer_core::pob::{Change, NewItem};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let calc_dir = cache.path().join("pob-calc");
    std::fs::create_dir_all(&calc_dir).unwrap();
    let tree = std::fs::read_to_string(Path::new(&dir).join("src/TreeData/1_0/tree.lua")).unwrap();
    let recipes: serde_json::Map<String, Value> = tree
        .split("stringId=\"")
        .skip(1)
        .filter_map(|rest| rest.split_once('"').map(|(id, _)| id.to_owned()))
        .map(|id| (id, json!(["Ire", "Guilt", "Greed"])))
        .collect();
    std::fs::write(
        crate::game_data::anoints_file(&calc_dir),
        serde_json::to_vec(&recipes).unwrap(),
    )
    .unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let mut calc = Calc::start(&pob, &calc_dir).unwrap();
    calc.load(&build).unwrap();
    // A plain amulet worn: a unique beats it, then the unique is anointed.
    let amulet = "Rarity: RARE\nDoom Charm\nCrimson Amulet\n--------\nItem Level: 80\n--------\n+5 to maximum Life\n";
    calc.edit(
        &Change::AddItem {
            item: NewItem::Text {
                item: amulet.into(),
            },
            wear: true,
            slot: Some("Amulet".into()),
            active: false,
        },
        None,
    )
    .unwrap();
    let ask = OptimizeRequest {
        gems: false,
        passives: false,
        jewels: false,
        socketables: false,
        flasks: false,
        // Rares (PR 118, on by default) left out: this test is of the rest.
        rares: false,
        ..OptimizeRequest::default()
    };
    let info = calc.optimize(&ask, None, &mut |_| {}).unwrap();
    println!("{:#?} {:?}", info.moves, info.notes);
    let amulet_move = info
        .moves
        .iter()
        .find(|m| matches!(&m.change, Change::AddItem { slot: Some(s), .. } if s == "Amulet"))
        .expect("a unique amulet put in");
    assert!(
        amulet_move.text.contains(", anointed with "),
        "{}",
        amulet_move.text
    );
    let Change::AddItem {
        item: NewItem::Text { item },
        ..
    } = &amulet_move.change
    else {
        panic!("{:?}", amulet_move.change)
    };
    assert!(item.contains("Allocates "), "{item}");
    assert!(
        info.moves.iter().all(|m| m.kind != "anoint"),
        "the anoint is the unique's own move: {:?}",
        info.moves
    );
    let after = info.after.as_ref().unwrap().dps.unwrap();
    let mut planned = 0.0;
    for m in &info.moves {
        planned = calc.edit(&m.change, None).unwrap().build.dps.unwrap();
    }
    assert!(
        (planned - after).abs() < 1e-6 * after,
        "{planned} vs {after}"
    );
}

/// A flask or charm put in counted as kept up (the optimizer's flask
/// moves tick its slot, as PoB's own tick does), then undone: the slot
/// is as it was. PoB's own undo keeps only the items and their sets,
/// not the slot's tick, so the item worn there before stayed counted as
/// kept up after the undo. Eighth audit, finding 4.
#[test]
#[ignore]
fn a_flask_counted_as_kept_up_is_undone_with_it() {
    use pricer_core::optimize::OptimizeRequest;
    use pricer_core::pob::{Change, NewItem};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    calc.load(&build).unwrap();
    // A belt with charm slots (the fixture has none), as in
    // the_optimizer_tries_jewels_and_socketables.
    calc.edit(
        &Change::AddItem {
            item: NewItem::Text {
                item: "Rarity: RARE\nTest Cord\nRawhide Belt\nImplicits: 2\n\
                       Has 3 Charm Slot\n30% increased Life Recovery from Flasks\n"
                    .into(),
            },
            wear: true,
            slot: Some("Belt".into()),
            active: false,
        },
        None,
    )
    .unwrap();
    // A flask or charm whose being kept up adds to this build's defence.
    let info = calc
        .optimize(
            &OptimizeRequest {
                gems: false,
                items: false,
                anoints: false,
                passives: false,
                jewels: false,
                socketables: false,
                rares: false,
                flasks: true,
                goal: "defence".into(),
                ..OptimizeRequest::default()
            },
            None,
            &mut |_| {},
        )
        .unwrap();
    let m = info.moves.first().expect("a flask or charm");
    let Change::AddItem {
        item, slot, active, ..
    } = &m.change
    else {
        panic!("{:?}", m.change)
    };
    assert!(*active, "{:?}", m.change);
    // The same item worn first, not ticked.
    let off = calc
        .edit(
            &Change::AddItem {
                item: item.clone(),
                wear: true,
                slot: slot.clone(),
                active: false,
            },
            None,
        )
        .unwrap()
        .build
        .ehp
        .unwrap();
    let on = calc.edit(&m.change, None).unwrap().build.ehp.unwrap();
    assert!(on > off, "kept up adds: {on} vs {off}");
    let undone = calc.undo(None).unwrap().build.ehp.unwrap();
    assert!(
        (undone - off).abs() <= 1e-6 * off,
        "after the undo the slot is as it was: {undone} vs {off} (kept up: {on})"
    );
    // And the redo ticks it again.
    let redone = calc.redo(None).unwrap().build.ehp.unwrap();
    assert!((redone - on).abs() <= 1e-6 * on, "{redone} vs {on}");
}

/// No second copy of a charm already worn (a friend of Ches's,
/// 2026-12-24: the optimizer asked for two For Utopia), on PoB's own
/// source. An imported charm's slot isn't ticked, so PoB counts it as
/// nothing, and a second copy, tried as kept up, read as the full gain of
/// the first. In the game the two never act together: one waits for the
/// other to end. Nor is a worn charm swapped for a worse one, which its
/// being counted as nothing made look better.
#[test]
#[ignore]
fn the_optimizer_buys_no_second_copy_of_a_worn_charm() {
    use pricer_core::optimize::OptimizeRequest;
    use pricer_core::pob::{Change, NewItem};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    // The fixture has no charm slots: a belt with three.
    let belt = Change::AddItem {
        item: NewItem::Text {
            item: "Rarity: RARE\nTest Cord\nRawhide Belt\nImplicits: 2\n\
                   Has 3 Charm Slot\n30% increased Life Recovery from Flasks\n"
                .into(),
        },
        wear: true,
        slot: Some("Belt".into()),
        active: false,
    };
    let ask = OptimizeRequest {
        gems: false,
        items: false,
        anoints: false,
        passives: false,
        jewels: false,
        socketables: false,
        rares: false,
        flasks: true,
        goal: "defence".into(),
        ..OptimizeRequest::default()
    };
    // The unique charms an answer puts on, with their slots.
    let charms = |info: &pricer_core::optimize::OptimizeInfo| -> Vec<(NewItem, String)> {
        info.moves
            .iter()
            .filter_map(|m| match &m.change {
                Change::AddItem {
                    item,
                    slot: Some(slot),
                    ..
                } if slot.starts_with("Charm") => Some((item.clone(), slot.clone())),
                _ => None,
            })
            .collect()
    };
    calc.load(&build).unwrap();
    calc.edit(&belt, None).unwrap();
    let first = charms(&calc.optimize(&ask, None, &mut |_| {}).unwrap());
    println!("nothing worn: {first:?}");
    let (best, best_slot) = first.first().expect("a charm that helps").clone();

    // The best one worn, its slot not ticked, as an import leaves it.
    calc.load(&build).unwrap();
    calc.edit(&belt, None).unwrap();
    calc.edit(
        &Change::AddItem {
            item: best.clone(),
            wear: true,
            slot: Some(best_slot.clone()),
            active: false,
        },
        None,
    )
    .unwrap();
    let again = charms(&calc.optimize(&ask, None, &mut |_| {}).unwrap());
    println!("{best:?} worn in {best_slot}: {again:?}");
    assert!(
        again.iter().all(|(item, _)| *item != best),
        "a second copy: {again:?}"
    );
    assert!(
        again.iter().all(|(_, slot)| *slot != best_slot),
        "the best charm swapped for a worse one: {again:?}"
    );
}

/// No second copy of a jewel past its "Limited to", on PoB's own source.
/// PoB counts only the first of them in its slots' order, so a better
/// roll in an earlier socket read as a gain while the copy already worn
/// went dead.
#[test]
#[ignore]
fn the_optimizer_buys_no_jewel_past_its_limit() {
    use pricer_core::optimize::OptimizeRequest;
    use pricer_core::pob::Change;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    let ask = OptimizeRequest {
        gems: false,
        items: false,
        anoints: false,
        passives: false,
        jewels: true,
        socketables: false,
        rares: false,
        flasks: false,
        goal: "defence".into(),
        // (Mana: see the_optimizer_tries_jewels_and_socketables.)
        keep_mana: false,
        // The only jewel with a price, so the only one tried.
        prices: [("The Adorned".to_string(), 1.0)].into_iter().collect(),
        slot_budgets: [("Jewels".to_string(), 1.0)].into_iter().collect(),
        ..OptimizeRequest::default()
    };
    // The Adorned (limited to 1) makes corrupted magic jewels stronger:
    // one of those, and the worst roll of The Adorned there is, so PoB's
    // own copy (the middle of the rolls) is an upgrade. The third socket
    // is empty. Both ways round: which copy PoB counts goes by the order.
    let magic = "Rarity: MAGIC\nTest Ruby\nRuby\nImplicits: 0\n\
                 40% increased Armour\n40% increased Evasion Rating\nCorrupted\n";
    let adorned = "Rarity: UNIQUE\nThe Adorned\nDiamond\nLimited to: 1\nImplicits: 0\n\
                   13% increased Effect of Jewel Socket Passive Skills \
                   containing Corrupted Magic Jewels\n";
    for (worn, empty) in [(61419, 61834), (61834, 61419)] {
        calc.load(&build).unwrap();
        for node in [60735, worn, empty] {
            // (One may lie on the way to another.)
            if calc.tree_alloc(None).unwrap().alloc.contains(&node) {
                continue;
            }
            calc.edit(
                &Change::Alloc {
                    node,
                    attribute: None,
                    weapon_set: None,
                },
                None,
            )
            .unwrap();
        }
        for (node, item) in [(60735, magic), (worn, adorned)] {
            calc.edit(
                &Change::Equip {
                    slot: format!("Jewel {node}"),
                    item: item.into(),
                },
                None,
            )
            .unwrap();
        }
        let info = calc.optimize(&ask, None, &mut |_| {}).unwrap();
        for m in &info.moves {
            println!("worn in {worn}: {} {}", m.text, m.gain);
        }
        let second = format!("The Adorned in the jewel socket {empty}");
        assert!(
            info.moves.iter().all(|m| m.text != second),
            "a second Adorned: {:?}",
            info.moves
        );
    }
}

/// The optimizer's jewels and socketables on PoB's own source: a unique
/// jewel in an allocated socket, runes in the gloves' empty sockets;
/// the edits it gives make the same numbers in the plan.
#[test]
#[ignore]
fn the_optimizer_tries_jewels_and_socketables() {
    use pricer_core::optimize::OptimizeRequest;
    use pricer_core::pob::Change;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    calc.load(&build).unwrap();
    let only = OptimizeRequest {
        gems: false,
        items: false,
        anoints: false,
        passives: false,
        jewels: false,
        socketables: false,
        flasks: false,
        // Rares (PR 118, on by default) left out: this test is of the rest.
        rares: false,
        // The fixture's worn gear only just keeps up its mana since PoB
        // 0.28 (1.0.1 made its skill cheaper), so with this on, every
        // jewel with attack speed would be refused.
        keep_mana: false,
        ..OptimizeRequest::default()
    };
    // No socket allocated: no jewel tried.
    let none = calc
        .optimize(
            &OptimizeRequest {
                jewels: true,
                ..only.clone()
            },
            None,
            &mut |_| {},
        )
        .unwrap();
    assert!(none.moves.is_empty(), "{:?}", none.moves);
    calc.edit(
        &Change::Alloc {
            node: 60735,
            attribute: None,
            weapon_set: None,
        },
        None,
    )
    .unwrap();
    // The one that helps this build is a Heart of the Well, suggested only
    // while somebody sells it: the trade site here has whatever is asked.
    let sold: pricer_core::trade::FetchResult = serde_json::from_value(json!({
        "id": "sold",
        "listing": {
            "account": { "name": "seller" },
            "price": { "amount": 5.0, "currency": "exalted", "type": "~price" },
        },
        "item": {
            "name": "Sold", "typeLine": "Diamond", "baseType": "Diamond",
            "rarity": "Unique", "ilvl": 80, "identified": true,
        },
    }))
    .unwrap();
    let mut search = |_: &Value, _: Option<f64>| {
        Ok(RareListings {
            listings: vec![(sold.clone(), Some(5.0))],
            url: "https://example.invalid/sold".into(),
        })
    };
    let info = calc
        .optimize_with(
            &OptimizeRequest {
                jewels: true,
                ..only.clone()
            },
            None,
            &mut |_| {},
            Some(&mut search),
        )
        .unwrap();
    println!("{:#?} {:?}", info.moves, info.notes);
    let m = info.moves.first().expect("a jewel");
    assert_eq!(m.kind, "jewel");
    assert!(m.text.ends_with(" in the jewel socket 60735"), "{}", m.text);
    assert!(
        matches!(&m.change, Change::AddItem { slot: Some(s), .. } if s == "Jewel 60735"),
        "{:?}",
        m.change
    );
    let mut last = None;
    for change in info.changes() {
        last = Some(calc.edit(&change, None).unwrap());
    }
    let after = info.after.as_ref().unwrap().dps.unwrap();
    let planned = last.unwrap().build.dps.unwrap();
    assert!(
        (planned - after).abs() < 1e-6 * after,
        "{planned} vs {after}"
    );

    // Unique flasks and charms, counted as kept up; the plan the same.
    // A belt with charm slots first (the fixture has none); none adds
    // to this build's damage, so its defence is asked.
    calc.edit(
        &Change::AddItem {
            item: pricer_core::pob::NewItem::Text {
                item: "Rarity: RARE\nTest Cord\nRawhide Belt\nImplicits: 2\n\
                       Has 3 Charm Slot\n30% increased Life Recovery from Flasks\n"
                    .into(),
            },
            wear: true,
            slot: Some("Belt".into()),
            active: false,
        },
        None,
    )
    .unwrap();
    let info = calc
        .optimize(
            &OptimizeRequest {
                flasks: true,
                goal: "defence".into(),
                ..only.clone()
            },
            None,
            &mut |_| {},
        )
        .unwrap();
    println!("{:#?} {:?}", info.moves, info.notes);
    let m = info.moves.first().expect("a flask or charm");
    assert_eq!(m.kind, "flask");
    assert!(m.text.ends_with("(counted as kept up)"), "{}", m.text);
    assert!(
        matches!(&m.change, Change::AddItem { active: true, slot: Some(s), .. }
            if s.starts_with("Flask") || s.starts_with("Charm")),
        "{:?}",
        m.change
    );
    let mut last = None;
    for change in info.changes() {
        last = Some(calc.edit(&change, None).unwrap());
    }
    let after = info.after.as_ref().unwrap().ehp.unwrap();
    let planned = last.unwrap().build.ehp.unwrap();
    assert!(
        (planned - after).abs() < 1e-6 * after,
        "{planned} vs {after}"
    );

    // The gloves with two empty sockets: runes put in.
    let items = calc.items(None).unwrap();
    let gloves = items.items.iter().find(|i| i.id == 11).unwrap();
    let empty = pricer_core::pob_items::set_sockets(&gloves.raw, &["None".into(), "None".into()]);
    let empty = calc.item_text(&empty).unwrap();
    calc.edit(
        &Change::EditItem {
            id: 11,
            item: empty,
            slot: None,
        },
        None,
    )
    .unwrap();
    let info = calc
        .optimize(
            &OptimizeRequest {
                socketables: true,
                ..only.clone()
            },
            None,
            &mut |_| {},
        )
        .unwrap();
    println!("{:#?} {:?}", info.moves, info.notes);
    assert!(!info.moves.is_empty());
    assert!(
        info.moves.iter().all(|m| m.kind == "socket"),
        "{:?}",
        info.moves
    );
    // The gloves' empty sockets filled (and others' runes changed too,
    // the fixture's crossbow's).
    assert!(
        info.moves.iter().any(|m| m
            .text
            .contains("in an empty socket of Grim Grasp, Cultist Gauntlets")
            && matches!(m.change, Change::EditItem { id: 11, .. })),
        "{:?}",
        info.moves
    );
    let mut last = None;
    for change in info.changes() {
        last = Some(calc.edit(&change, None).unwrap());
    }
    let after = info.after.as_ref().unwrap().dps.unwrap();
    let planned = last.unwrap().build.dps.unwrap();
    assert!(
        (planned - after).abs() < 1e-6 * after,
        "{planned} vs {after}"
    );
    let items = calc.items(None).unwrap();
    let gloves = items.items.iter().find(|i| i.id == 11).unwrap();
    assert!(
        pricer_core::pob_items::sockets(&gloves.raw)
            .iter()
            .any(|r| r != "None"),
        "{}",
        gloves.raw
    );
}

/// Radius jewels where they're worth most (Ches, 2026-12-19: "a big
/// deal for late game optimization"), on PoB's own source. A radius
/// jewel's worth is the passives around its socket, so the search
/// tries every socket the points can reach, not only the ones the tree
/// has, and moves the build's own radius jewels: here a spare one (in
/// the build's items, worn nowhere) with no socket allocated. Before,
/// the search tried jewels only in allocated sockets and never the
/// build's own, so this found nothing. The plan, replayed as edits,
/// gives the DPS the search says.
#[test]
#[ignore]
fn the_optimizer_puts_radius_jewels_in_sockets_it_reaches() {
    use pricer_core::optimize::OptimizeRequest;
    use pricer_core::pob::Change;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    calc.load(&build).unwrap();
    // A Time-Lost jewel whose radius gives the small passives around
    // it attack damage: worth something only where the tree has small
    // passives near a socket.
    let spark = Change::AddItem {
        item: pricer_core::pob::NewItem::Text {
            item: "Rarity: RARE\nTest Spark\nTime-Lost Emerald\nRadius: Large\n\
                       Small Passive Skills in Radius also grant 2% increased Attack Damage\n\
                       Notable Passive Skills in Radius also grant 15% increased Attack Damage\n"
                .into(),
        },
        wear: false,
        slot: None,
        active: false,
    };
    calc.edit(&spark, None).unwrap();
    let ask = OptimizeRequest {
        gems: false,
        items: false,
        anoints: false,
        socketables: false,
        flasks: false,
        rares: false,
        jewels: true,
        passives: true,
        points: 60,
        respec: 0,
        // (Mana: see the_optimizer_tries_jewels_and_socketables.)
        keep_mana: false,
        ..OptimizeRequest::default()
    };
    let info = calc.optimize(&ask, None, &mut |_| {}).unwrap();
    println!("{:#?} {:?}", info.moves, info.notes);
    let at = info
        .moves
        .iter()
        .position(|m| m.kind == "jewel" && m.text.contains("in a new jewel socket"))
        .expect("the jewel in a socket the search allocated");
    let m = &info.moves[at];
    assert!(
        m.text.starts_with("Test Spark (from the build's items)"),
        "{}",
        m.text
    );
    let Change::Wear { slot, .. } = &m.change else {
        panic!("{:?}", m.change)
    };
    // The socket's own row just before, an allocation of that node.
    let node: u32 = slot.trim_start_matches("Jewel ").parse().unwrap();
    let socket = &info.moves[at - 1];
    assert!(
        matches!(socket.change, Change::Alloc { node: n, .. } if n == node),
        "{:?}",
        socket.change
    );
    assert!(
        socket.text.ends_with("for the jewel below"),
        "{}",
        socket.text
    );
    // Shown, it names the jewel instead.
    let words = pricer_core::optimize::words(&info.moves, socket);
    assert!(words.ends_with(", for Test Spark (you have it)"), "{words}");
    assert!(info.tree_alloc.contains(&node), "{:?}", info.tree_alloc);
    let mut last = None;
    for change in info.changes() {
        last = Some(calc.edit(&change, None).unwrap());
    }
    let after = info.after.as_ref().unwrap().dps.unwrap();
    let planned = last.unwrap().build.dps.unwrap();
    assert!(
        (planned - after).abs() < 1e-6 * after,
        "{planned} vs {after}"
    );

    // Swapping passives with the jewel in: refunds and spending again,
    // sockets and jewels among what's bought (a batch kept is worked
    // out again row by row, one given up undone, jewels and all). The
    // plan still gives what the search says.
    let used = calc.optimize_facts(None).unwrap().used_points.unwrap();
    let info = calc
        .optimize(
            &OptimizeRequest {
                points: 0,
                respec: used.min(30),
                ..ask.clone()
            },
            None,
            &mut |_| {},
        )
        .unwrap();
    println!("{:#?} {:?}", info.moves, info.notes);
    let mut last = None;
    for change in info.changes() {
        last = Some(calc.edit(&change, None).unwrap());
    }
    if let Some(last) = last {
        let after = info.after.as_ref().unwrap().dps.unwrap();
        let planned = last.build.dps.unwrap();
        assert!(
            (planned - after).abs() < 1e-6 * after,
            "{planned} vs {after}"
        );
    }

    // A socket the tree has, empty: the spare jewel goes in it without
    // spending points (jewels asked, passives not), and moves on to a
    // better socket the tree has when one is allocated empty.
    calc.load(&build).unwrap();
    calc.edit(&spark, None).unwrap();
    calc.edit(
        &Change::Alloc {
            node: 60735,
            attribute: None,
            weapon_set: None,
        },
        None,
    )
    .unwrap();
    // PoB's uniques kept out (a budget, and no prices: none is tried),
    // so the socket is left for the build's own jewel.
    let only_jewels = OptimizeRequest {
        passives: false,
        points: 0,
        slot_budgets: [("Jewels".to_string(), 1.0)].into_iter().collect(),
        ..ask.clone()
    };
    let info = calc.optimize(&only_jewels, None, &mut |_| {}).unwrap();
    println!("{:#?} {:?}", info.moves, info.notes);
    let m = info
        .moves
        .iter()
        .find(|m| m.text.starts_with("Test Spark"))
        .expect("the spare jewel put in");
    assert_eq!(
        m.text,
        "Test Spark (from the build's items) in the jewel socket 60735"
    );
    for change in info.changes() {
        calc.edit(&change, None).unwrap();
    }
}

/// Socketables with a limit ("Limited to: 1": one per character, across
/// everything worn) kept to it by the optimizer, on PoB's own source.
/// Found by Ches (2026-12-19): before, the fixture's crossbow got
/// Farrul's Rune of the Hunt (limited to 1) in both its sockets. What
/// PoB's lists say of each one's limit, and how many the other worn
/// items hold, is checked too (the Items window's socket picker goes
/// by them).
#[test]
#[ignore]
fn the_optimizer_keeps_socketables_to_their_limits() {
    use pricer_core::optimize::OptimizeRequest;
    use pricer_core::pob::Change;
    use std::collections::BTreeMap;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    calc.load(&build).unwrap();
    // The gloves' two sockets emptied: more places for a limited one.
    let items = calc.items(None).unwrap();
    let gloves = items.items.iter().find(|i| i.id == 11).unwrap();
    let empty = pricer_core::pob_items::set_sockets(&gloves.raw, &["None".into(), "None".into()]);
    let empty = calc.item_text(&empty).unwrap();
    calc.edit(
        &Change::EditItem {
            id: 11,
            item: empty,
            slot: None,
        },
        None,
    )
    .unwrap();
    let only = OptimizeRequest {
        gems: false,
        items: false,
        anoints: false,
        passives: false,
        jewels: false,
        socketables: true,
        flasks: false,
        rares: false,
        ..OptimizeRequest::default()
    };
    let info = calc.optimize(&only, None, &mut |_| {}).unwrap();
    println!(
        "{:#?}",
        info.moves.iter().map(|m| &m.text).collect::<Vec<_>>()
    );
    assert!(!info.moves.is_empty(), "some socketable gains");
    for change in info.changes() {
        calc.edit(&change, None).unwrap();
    }
    // Every limited socketable worn, counted by what its limit counts.
    let items = calc.items(None).unwrap();
    let mut worn: BTreeMap<String, (u32, u32, Vec<String>)> = BTreeMap::new();
    let mut limited = 0;
    for slot in &items.slots {
        let Some(item) = &slot.item else { continue };
        if slot.slot.contains("Swap") {
            continue;
        }
        let full = items.items.iter().find(|i| i.id == item.id).unwrap();
        let runes = calc.item_runes(&full.raw, None).unwrap();
        for name in pricer_core::pob_items::sockets(&full.raw) {
            let Some(r) = runes.runes.iter().find(|r| r.name == name) else {
                continue;
            };
            if let (Some(key), Some(limit)) = (&r.limit_key, r.limit) {
                limited += 1;
                let e = worn.entry(key.clone()).or_insert((0, limit, Vec::new()));
                e.0 += 1;
                e.2.push(format!("{name} in {}", slot.slot));
            }
        }
    }
    println!("{worn:#?}");
    assert!(limited > 0, "the test needs a limited one placed");
    for (key, (n, limit, where_)) in &worn {
        assert!(
            n <= limit,
            "{key}: {n} worn, limited to {limit}: {where_:?}"
        );
    }

    // The Items window's list for the gloves: a limited one worn in
    // another item says so (`elsewhere`), the gloves' own not counted.
    let gloves = items.items.iter().find(|i| i.id == 11).unwrap();
    let runes = calc.item_runes(&gloves.raw, Some(11)).unwrap();
    for r in &runes.runes {
        let Some(key) = &r.limit_key else {
            assert_eq!(r.elsewhere, None, "{r:?}");
            continue;
        };
        let in_gloves = pricer_core::pob_items::sockets(&gloves.raw)
            .iter()
            .filter(|n| {
                runes
                    .runes
                    .iter()
                    .any(|o| &o.name == *n && o.limit_key.as_ref() == Some(key))
            })
            .count() as u32;
        let total = worn.get(key).map_or(0, |w| w.0);
        assert_eq!(r.elsewhere, Some(total - in_gloves), "{r:?}");
    }
}

/// A socket-bound rune ("cannot be removed, replaced or extracted by any
/// means" in the game: Astrid's Creativity and others) is never replaced,
/// not on an item worn and not on a listing that comes with one. The
/// optimizer tried every rune in every socket, whatever sat there (Ches
/// met the rule in the game on 2026-12-24, on a dagger with Astrid's
/// Creativity). The other socket still gets its rune, and what the Items
/// window is told says which ones are bound.
#[test]
#[ignore]
fn the_optimizer_leaves_socket_bound_runes_alone() {
    use pricer_core::optimize::OptimizeRequest;
    use pricer_core::pob::{Change, NewItem};
    use pricer_core::pob_items::{set_sockets, sockets};
    use pricer_core::trade::FetchResult;
    const BOUND: &str = "Astrid's Creativity";
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    calc.load(&build).unwrap();
    // What each move leaves in the crossbow's sockets.
    let crossbow = |moves: &[pricer_core::optimize::Move]| -> Vec<Vec<String>> {
        moves
            .iter()
            .filter_map(|m| match &m.change {
                Change::EditItem {
                    item,
                    slot: Some(slot),
                    ..
                }
                | Change::AddItem {
                    item: NewItem::Text { item },
                    slot: Some(slot),
                    ..
                } if slot == "Weapon 1" => Some(sockets(item)),
                _ => None,
            })
            .collect()
    };
    // A listing with the bound rune, its second socket empty: bought,
    // then socketed. PoB tells which rune it is by its line.
    let bow: FetchResult = serde_json::from_value(json!({
        "id": "bow",
        "listing": {
            "account": { "name": "seller" },
            "price": { "amount": 40.0, "currency": "exalted", "type": "~price" },
        },
        "item": {
            "name": "Listing bow", "typeLine": "Elegant Crossbow",
            "baseType": "Elegant Crossbow", "rarity": "Rare", "ilvl": 80,
            "identified": true, "sockets": [{"group": 0}, {"group": 1}],
            "runeMods": ["Can have 1 additional Crafted Modifier"],
            "explicitMods": ["Adds 80 to 140 Physical Damage",
                             "300% increased Physical Damage"],
        },
    }))
    .unwrap();
    let mut search = |_: &Value, _: Option<f64>| {
        Ok(RareListings {
            listings: vec![(bow.clone(), Some(40.0))],
            url: "https://example.invalid/search".into(),
        })
    };
    let ask = OptimizeRequest {
        gems: false,
        items: false,
        anoints: false,
        passives: false,
        jewels: false,
        socketables: true,
        flasks: false,
        rares: true,
        ..OptimizeRequest::default()
    };
    let info = calc
        .optimize_with(&ask, None, &mut |_| {}, Some(&mut search))
        .unwrap();
    let bought = crossbow(&info.moves);
    println!("bought: {bought:?}");

    // The worn crossbow with it in the first socket, the second empty.
    let items = calc.items(None).unwrap();
    let id = items
        .slots
        .iter()
        .find(|s| s.slot == "Weapon 1")
        .and_then(|s| s.item.as_ref())
        .unwrap()
        .id;
    let raw = &items.items.iter().find(|i| i.id == id).unwrap().raw;
    let with = calc
        .item_text(&set_sockets(raw, &[BOUND.into(), "None".into()]))
        .unwrap();
    assert_eq!(sockets(&with), [BOUND, "None"]);
    calc.edit(
        &Change::EditItem {
            id,
            item: with.clone(),
            slot: None,
        },
        None,
    )
    .unwrap();
    let info = calc
        .optimize(
            &OptimizeRequest {
                rares: false,
                ..ask.clone()
            },
            None,
            &mut |_| {},
        )
        .unwrap();
    let worn = crossbow(&info.moves);
    println!("worn: {worn:?}");

    for (what, now) in [("bought", &bought), ("worn", &worn)] {
        assert!(
            !now.is_empty(),
            "the {what} crossbow's other socket is used"
        );
        for runes in now {
            assert_eq!(runes[0], BOUND, "the {what} crossbow: {runes:?}");
        }
        assert_ne!(now.last().unwrap()[1], "None", "the {what} crossbow");
    }

    let runes = calc.item_runes(&with, Some(id)).unwrap().runes;
    let bound = |name: &str| runes.iter().find(|r| r.name == name).unwrap().bound;
    assert!(bound(BOUND));
    assert!(!bound("Greater Iron Rune"));
}

/// Jewels' "Limited to" reported with the tree's jewels, on PoB's own
/// source, so the tree window's socket picker can grey one out past
/// its limit (Ches, 2026-12-19): Timeless jewels share "Historic",
/// Grand Spectrum counts by name (3), a jewel without a limit has none.
#[test]
#[ignore]
fn the_trees_jewels_say_their_limits() {
    use pricer_core::pob::{Change, NewItem};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    calc.load(&build).unwrap();
    calc.edit(
        &Change::Alloc {
            node: 60735,
            attribute: None,
            weapon_set: None,
        },
        None,
    )
    .unwrap();
    for text in [
        "Rarity: UNIQUE\nHeroic Tragedy\nTimeless Jewel\nLimited to: 1 Historic\n\
         Radius: Very Large\nPassives in radius are Conquered by the Kalguur\nHistoric\n",
        "Rarity: UNIQUE\nGrand Spectrum\nRuby\nLimited to: 3\n\
         2% increased Maximum Life per socketed Grand Spectrum\n",
        "Rarity: RARE\nGlowing Eye\nRuby\n+10 to Strength\n",
    ] {
        calc.edit(
            &Change::AddItem {
                item: NewItem::Text { item: text.into() },
                wear: false,
                slot: None,
                active: false,
            },
            None,
        )
        .unwrap();
    }
    let tree = calc.tree_alloc(None).unwrap();
    let of = |name: &str| {
        let j = tree
            .jewels
            .iter()
            .find(|j| j.name.contains(name))
            .unwrap_or_else(|| panic!("{name} in {:?}", tree.jewels));
        (j.limit, j.limit_key.clone())
    };
    assert_eq!(of("Heroic Tragedy"), (Some(1), Some("Historic".into())));
    assert_eq!(
        of("Grand Spectrum"),
        (Some(3), Some("Grand Spectrum".into()))
    );
    assert_eq!(of("Glowing Eye"), (None, None));
}

/// The optimizer aiming at the skill rotation's DPS, on PoB's own
/// source: it starts from the rotation's own number (as the Skill
/// rotation window works it out), and its changes, made in the build,
/// give the rotation the DPS it says.
#[test]
#[ignore]
fn the_optimizer_aims_at_the_skill_rotation() {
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
    let base = calc.work_rotation(&b, &rotation, None).unwrap();
    let base_dps = base.result.as_ref().unwrap().dps;
    assert!(base_dps > 0.0);
    let ask = OptimizeRequest {
        goal: ROTATION_GOAL.into(),
        items: false,
        points: 2,
        rotation: Some(rotation.clone()),
        ..OptimizeRequest::default()
    };
    let info = calc.optimize(&ask, None, &mut |_| {}).unwrap();
    println!("{:#?} {:?}", info.moves, info.summary());
    let before = info.before.as_ref().unwrap().score;
    let after = info.after.as_ref().unwrap().score;
    assert!(
        (before - base_dps).abs() <= 1e-3 * base_dps,
        "{before} vs the window's {base_dps}"
    );
    assert!(
        !info.moves.is_empty() && after > before,
        "{after} vs {before}"
    );
    // No rotation: refused, plainly.
    let none = OptimizeRequest {
        rotation: None,
        ..ask.clone()
    };
    let e = calc.optimize(&none, None, &mut |_| {}).unwrap_err();
    assert!(format!("{e:#}").contains("rotation"), "{e:#}");
    // Stop pressed while the search was still starting (the rotation
    // being settled): kept, so the search stops at once. It was lost
    // when the search cleared the stop file as it began (on Ches's PC
    // the harness's quick Stop left a search running for good).
    std::fs::write(stop_file(&calc.calc_dir), "stop").unwrap();
    let quick = OptimizeRequest {
        seconds: 30,
        ..ask.clone()
    };
    let stopped = calc.optimize(&quick, None, &mut |_| {}).unwrap();
    assert!(stopped.stopped, "{:?}", stopped.notes);
    // Made in the build, the changes give the rotation what it said.
    let mut last = None;
    for change in info.changes() {
        last = Some(calc.edit(&change, None).unwrap());
    }
    let edited = last.unwrap().build;
    let worked = calc.work_rotation(&edited, &rotation, None).unwrap();
    let dps = worked.result.unwrap().dps;
    assert!((dps - after).abs() <= 1e-3 * after, "{dps} vs {after}");
}

/// The DPS to EHP slider (Ches, 2026-12-24): full DPS ends with the
/// most damage, full EHP with the most EHP, the middle between them on
/// both; the numbers shown are damage's and EHP's own, and the moves'
/// two sides end where the build does. Run as the tests below.
#[test]
#[ignore]
fn the_balance_trades_damage_for_ehp() {
    use pricer_core::optimize::{OptimizeInfo, OptimizeRequest};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    calc.load(&fixture).unwrap();
    // Uniques alone: quick, and they move both damage and EHP.
    let mut at = |share: f64| -> OptimizeInfo {
        let ask = OptimizeRequest {
            gems: false,
            passives: false,
            rares: false,
            anoints: false,
            jewels: false,
            socketables: false,
            flasks: false,
            keep: 0.0,
            // Free to drop: held, this bare build has so little to
            // spend that the steps stop early wherever the slider is,
            // and the trade doesn't show.
            keep_resists: false,
            balance: Some(share),
            ..OptimizeRequest::default()
        };
        calc.optimize(&ask, None, &mut |_| {}).unwrap()
    };
    let both = |o: &OptimizeInfo| {
        let n = o.after.as_ref().unwrap();
        (n.dps.unwrap(), n.ehp.unwrap())
    };
    let (dps, half, ehp) = (at(1.0), at(0.5), at(0.0));
    println!(
        "dps {:?} half {:?} ehp {:?}",
        both(&dps),
        both(&half),
        both(&ehp)
    );
    assert!(both(&dps).0 >= both(&half).0 * 0.999 && both(&half).0 >= both(&ehp).0 * 0.999);
    assert!(both(&dps).1 <= both(&half).1 * 1.001 && both(&half).1 <= both(&ehp).1 * 1.001);
    // A real trade, not three times the same answer.
    assert!(both(&dps).0 > both(&ehp).0 * 1.1 && both(&ehp).1 > both(&dps).1 * 1.1);
    // Every move says what it did to both sides, adding up.
    let before = half.before.as_ref().unwrap();
    let last = half.moves.last().unwrap().sides.unwrap();
    assert!((last.goal - both(&half).0 / before.dps.unwrap()).abs() < 1e-6);
    assert!((last.ehp - both(&half).1 / before.ehp.unwrap()).abs() < 1e-6);
    assert!(
        half.moves[0].gain.contains("EHP "),
        "{}",
        half.moves[0].gain
    );
}

/// "The optimizer should be able to look for HP regen" (Ches, 2026-12-25):
/// EHP alone finds none, as it is only how much a build takes from full.
/// Ticked, the same search ends with more life coming back, says so on
/// each change, and names regeneration as a goal for a build with none.
/// Run as the tests around it.
#[test]
#[ignore]
fn the_optimizer_looks_for_life_regen() {
    use pricer_core::optimize::{OptimizeInfo, OptimizeRequest};
    use pricer_core::pob::Change;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    calc.load(&fixture).unwrap();
    let ring = |calc: &mut Calc, line: &str| {
        let item = Change::AddItem {
            item: pricer_core::pob::NewItem::Text {
                item: format!("Rarity: RARE\nTest Loop\nIron Ring\nImplicits: 0\n{line}\n"),
            },
            wear: true,
            slot: Some("Ring 1".into()),
            active: false,
        };
        calc.edit(&item, None).unwrap();
    };
    // Where the build stands: what's regenerated and what the skill costs
    // (Blood Magic: in life), adding up.
    ring(&mut calc, "50 Life Regeneration per second");
    let one = calc.optimize_facts(None).unwrap().life_back.unwrap();
    assert!((one.regen - 50.0).abs() < 0.2, "{one:?}");
    ring(&mut calc, "Blood Magic");
    let facts = calc.optimize_facts(None).unwrap();
    let back = facts.life_back.unwrap();
    assert!(back.regen.abs() < 0.2 && back.cost > 0.0, "{back:?}");
    assert!((back.net - (back.leech - back.cost - back.drain)).abs() < 1e-6);
    // None of it, and yet it can be asked for by name.
    assert!(facts.goals.iter().any(|g| g.stat == "LifeRegen"));

    // Berserk with no Rage set: its drain counts all the same, at full
    // Rage, for the asking only; the build stays as it was set.
    // (A build with no way to gain Rage has none to assume.)
    ring(&mut calc, "Gain 5 Rage on Melee Hit");
    let dps = calc.optimize_facts(None).unwrap().build.dps;
    calc.edit(
        &Change::AddGem {
            group: 0,
            name: "Berserk".into(),
            replace: None,
        },
        None,
    )
    .unwrap();
    let raging = calc.optimize_facts(None).unwrap();
    println!("{:?} at {:?}", raging.life_back, raging.rage_assumed);
    assert!(raging.rage_assumed.unwrap() >= 30.0);
    assert!(raging.life_back.unwrap().drain > 1.0);
    let again = calc.optimize_facts(None).unwrap();
    assert_eq!(again.build.dps, dps, "put back");
    calc.undo(None).unwrap();
    assert!(calc.optimize_facts(None).unwrap().rage_assumed.is_none());

    ring(&mut calc, "+1 to Strength");
    let mut at = |recovery: Option<f64>| -> OptimizeInfo {
        // The same quick search as the_balance_trades_damage_for_ehp's.
        let ask = OptimizeRequest {
            gems: false,
            passives: false,
            rares: false,
            anoints: false,
            jewels: false,
            socketables: false,
            flasks: false,
            keep: 0.0,
            keep_resists: false,
            keep_stuns: false,
            balance: Some(0.5),
            recovery,
            ..OptimizeRequest::default()
        };
        calc.optimize(&ask, None, &mut |_| {}).unwrap()
    };
    let (without, with) = (at(None), at(Some(30.0)));
    println!("{:#?}\n{:#?}", without.summary(), with.summary());
    // Not asked for, it isn't mentioned.
    assert!(without.after.as_ref().unwrap().life_back.is_none());
    let (before, after) = (with.before.as_ref().unwrap(), with.after.as_ref().unwrap());
    let (b, a) = (before.life_back.unwrap(), after.life_back.unwrap());
    assert!(a > b + 10.0, "{b} to {a}");
    // The changes' own amounts add up to it, and say it.
    let steps: f64 = with
        .step_sides()
        .iter()
        .filter_map(|s| s.as_ref()?.life_back)
        .sum();
    assert!((steps - (a - b)).abs() < 1e-6, "{steps}");
    assert!(with.moves.iter().any(|m| m.gain.contains("life +")));
    // EHP is still EHP, whatever the score counted beside it.
    let last = with.moves.last().unwrap().sides.unwrap();
    assert!((last.ehp - after.ehp.unwrap() / before.ehp.unwrap()).abs() < 1e-6);
    // What it gave up for it is a real trade: less of the rest.
    let rest = |o: &OptimizeInfo| {
        let n = o.after.as_ref().unwrap();
        n.dps.unwrap() * n.ehp.unwrap()
    };
    assert!(rest(&with) <= rest(&without) * 1.001);

    // A bought rare's trade search asks for it too: PoB weighs the site's
    // regeneration mod only once it counts.
    let mut weighs_regen = |recovery: Option<f64>| -> bool {
        let ask = OptimizeRequest {
            gems: false,
            items: false,
            passives: false,
            anoints: false,
            jewels: false,
            socketables: false,
            flasks: false,
            balance: Some(0.5),
            recovery,
            ..OptimizeRequest::default()
        };
        let mut found = false;
        let mut search = |q: &Value, _: Option<f64>| {
            // "# Life Regeneration per second"
            found |= q["stats"][0]["filters"]
                .as_array()
                .is_some_and(|f| f.iter().any(|f| f["id"] == "explicit.stat_3325883026"));
            Ok(RareListings {
                listings: Vec::new(),
                url: String::new(),
            })
        };
        calc.optimize_with(&ask, None, &mut |_| {}, Some(&mut search))
            .unwrap();
        found
    };
    assert!(!weighs_regen(None));
    assert!(weighs_regen(Some(30.0)));
}

/// A weapon slot locked to kinds (Ches, 2026-12-19: main hand
/// daggers only, the off-hand free): the fixture's crossbow hand,
/// locked to bows, gets nothing but bows (crafted or unique), not even
/// its own crossbow's base; left as it is, it keeps to crossbows. Run
/// as the test below.
#[test]
#[ignore]
fn a_weapon_slot_locked_to_kinds() {
    use pricer_core::optimize::{OptimizeRequest, RareSource};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    // PoB's own lists: a base's name -> its type; uniques by file.
    let bases_of = |file: &str| -> Vec<String> {
        let text = std::fs::read_to_string(pob.join("Data/Bases").join(file)).unwrap();
        text.lines()
            .filter_map(|l| l.trim().strip_prefix("name = \""))
            .map(|n| n.trim_end_matches("\",").to_owned())
            .collect()
    };
    let bows = bases_of("bow.lua");
    let crossbows = bases_of("crossbow.lua");
    let bow_uniques = std::fs::read_to_string(pob.join("Data/Uniques/bow.lua")).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    calc.load(&fixture).unwrap();
    // Only Weapon 1 searched: every other slot left alone.
    let others: Vec<String> = [
        "Helmet",
        "Body Armour",
        "Gloves",
        "Boots",
        "Amulet",
        "Ring 1",
        "Ring 2",
        "Ring 3",
        "Belt",
        "Weapon 2",
        "Jewels",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    let weapon_moves = |ask: &OptimizeRequest, calc: &mut Calc| {
        let out = calc.optimize(ask, None, &mut |_| {}).unwrap();
        out.moves
            .into_iter()
            .filter(|m| {
                matches!(&m.change, pricer_core::pob::Change::AddItem { slot: Some(s), .. }
                    if s.starts_with("Weapon 1"))
            })
            .collect::<Vec<_>>()
    };
    let rares = OptimizeRequest {
        gems: false,
        passives: false,
        items: false,
        anoints: false,
        jewels: false,
        socketables: false,
        flasks: false,
        rares: true,
        rares_from: RareSource::Craft,
        skip_slots: others.clone(),
        ..OptimizeRequest::default()
    };
    let locked = OptimizeRequest {
        slot_kinds: [("Weapon 1".to_owned(), vec!["Bow".to_owned()])].into(),
        ..rares.clone()
    };
    // (Its skills need a crossbow, so a bow rarely gains: what's
    // checked is that nothing but a bow goes in.)
    let moves = weapon_moves(&locked, &mut calc);
    for m in &moves {
        let base = &m.rare.as_ref().expect("a crafted rare").base;
        assert!(bows.contains(base), "{base} isn't a bow");
    }
    let moves = weapon_moves(&rares, &mut calc);
    for m in &moves {
        let base = &m.rare.as_ref().expect("a crafted rare").base;
        assert!(crossbows.contains(base), "{base} isn't a crossbow");
    }
    // Uniques: bows only.
    let uniques = OptimizeRequest {
        rares: false,
        items: true,
        higher_level: true,
        ..locked.clone()
    };
    for m in weapon_moves(&uniques, &mut calc) {
        let name = m.text.split(" in ").next().unwrap();
        assert!(
            bow_uniques.contains(&format!("[[\n{name}\n")),
            "{name} isn't a unique bow"
        );
    }
}

/// Crafted rares a character can wear as it is (Ches's long search,
/// 2026-12-19, picked a dagger asking for level 50 at level 46, with
/// three runes in a one-handed weapon): on a level 30 character, every
/// item the search puts in asks for level 30 at most, runes included
/// (PoB raises an item's requirement to its runes' own), and has the
/// sockets the game gives its kind uncorrupted: 2 on a two-handed
/// weapon (the fixture's crossbow), 1 on gloves, not PoB's
/// socketLimit (3 or 4, its most with a corruption and more).
#[test]
#[ignore]
fn crafted_rares_keep_to_the_level_and_the_sockets() {
    use pricer_core::optimize::{OptimizeRequest, RareSource};
    use pricer_core::pob::{Change, NewItem};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    calc.load(&fixture).unwrap();
    calc.edit(&Change::Level { level: 30 }, None).unwrap();
    // Its own gloves (level 75) out, so a rare there surely gains.
    calc.edit(
        &Change::Unequip {
            slot: "Gloves".to_owned(),
        },
        None,
    )
    .unwrap();
    let others: Vec<String> = [
        "Helmet",
        "Body Armour",
        "Boots",
        "Amulet",
        "Ring 1",
        "Ring 2",
        "Ring 3",
        "Belt",
        "Weapon 2",
        "Jewels",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    let ask = OptimizeRequest {
        gems: false,
        passives: false,
        items: false,
        anoints: false,
        jewels: false,
        socketables: true,
        flasks: false,
        rares: true,
        rares_from: RareSource::Craft,
        skip_slots: others,
        ..OptimizeRequest::default()
    };
    let out = calc.optimize(&ask, None, &mut |_| {}).unwrap();
    let mut seen = 0;
    for m in &out.moves {
        // A rune put in the worn crossbow is an item added too (it's worn in
        // both weapon sets, so set 1 gets a copy of its own): the build's
        // item, which asks for level 78 as it is, not one the search made.
        if m.kind != "rare" {
            continue;
        }
        let Change::AddItem {
            item: NewItem::Text { item },
            slot: Some(slot),
            ..
        } = &m.change
        else {
            continue;
        };
        seen += 1;
        let level: u32 = item
            .lines()
            .find_map(|l| l.strip_prefix("LevelReq: "))
            .and_then(|n| n.trim().parse().ok())
            .unwrap_or(0);
        assert!(level <= 30, "{slot} asks for level {level}:\n{item}");
        let sockets = item
            .lines()
            .find_map(|l| l.strip_prefix("Sockets: "))
            .map_or(0, |s| s.split_whitespace().count());
        let most = if slot.starts_with("Weapon") { 2 } else { 1 };
        assert!(sockets <= most, "{slot} has {sockets} sockets:\n{item}");
    }
    assert!(seen > 0, "nothing crafted: {:#?}", out.moves);
}

/// The optimizer on PoB's own source, the slots picked on the window's
/// inventory (Ches, 2026-12-19): a slot left alone gets nothing; a
/// slot's budget holds its unique; the runes put in a slot count
/// against its budget too; a Bejewelled item (jewel sockets: no
/// augments) gets no runes.
#[test]
#[ignore]
fn the_optimizers_slots_and_their_budgets() {
    use pricer_core::optimize::OptimizeRequest;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    calc.load(&fixture).unwrap();
    let none = OptimizeRequest {
        gems: false,
        passives: false,
        items: false,
        anoints: false,
        jewels: false,
        socketables: false,
        flasks: false,
        rares: false,
        ..OptimizeRequest::default()
    };
    let slot_of = |m: &pricer_core::optimize::Move| match &m.change {
        pricer_core::pob::Change::AddItem { slot, .. } => slot.clone(),
        _ => None,
    };
    // Uniques: the first pick's slot left alone, then held to 10 there.
    let uniques = OptimizeRequest {
        items: true,
        ..none.clone()
    };
    let free = calc.optimize(&uniques, None, &mut |_| {}).unwrap();
    let first = free.moves.first().expect("a unique picked");
    let slot = slot_of(first).expect("worn in a slot");
    let name = first.text.split(" in ").next().unwrap().to_owned();
    let left = OptimizeRequest {
        skip_slots: vec![slot.clone()],
        ..uniques.clone()
    };
    let out = calc.optimize(&left, None, &mut |_| {}).unwrap();
    assert!(
        out.moves
            .iter()
            .all(|m| slot_of(m).as_deref() != Some(&slot)),
        "{:#?}",
        out.moves
    );
    let mut prices = std::collections::BTreeMap::new();
    prices.insert(name.clone(), 500.0);
    let held = OptimizeRequest {
        prices,
        slot_budgets: [(slot.clone(), 10.0)].into(),
        ..uniques.clone()
    };
    let out = calc.optimize(&held, None, &mut |_| {}).unwrap();
    assert!(
        out.moves
            .iter()
            .all(|m| slot_of(m).as_deref() != Some(&slot)),
        "{:#?}",
        out.moves
    );
    // The same unique elsewhere, without a budget, is still fine.
    assert!(
        out.moves
            .iter()
            .all(|m| !m.text.starts_with(&name) || slot_of(m).as_deref() != Some(&slot))
    );

    // Runes: the crossbow's (Weapon 1's); the gloves left alone, so
    // only the crossbow's count.
    let runes = OptimizeRequest {
        socketables: true,
        skip_slots: vec!["Gloves".into()],
        ..none.clone()
    };
    let free = calc.optimize(&runes, None, &mut |_| {}).unwrap();
    println!("{:#?}", free.moves);
    assert!(!free.moves.is_empty(), "the crossbow's sockets get runes");
    assert!(
        free.moves
            .iter()
            .all(|m| m.text.contains("Elegant Crossbow")),
        "{:#?}",
        free.moves
    );
    let rune_names: Vec<String> = free
        .moves
        .iter()
        .map(|m| m.text.split(" in ").next().unwrap().to_owned())
        .collect();
    let priced = |each: f64| -> std::collections::BTreeMap<String, f64> {
        rune_names.iter().map(|n| (n.clone(), each)).collect()
    };
    // Each dearer than the slot's budget: none.
    let dear = OptimizeRequest {
        prices: priced(100.0),
        slot_budgets: [("Weapon 1".to_owned(), 50.0)].into(),
        ..runes.clone()
    };
    let out = calc.optimize(&dear, None, &mut |_| {}).unwrap();
    assert!(out.moves.is_empty(), "{:#?}", out.moves);
    // 30 each, 50 for the slot: one fits, not two.
    let one = OptimizeRequest {
        prices: priced(30.0),
        slot_budgets: [("Weapon 1".to_owned(), 50.0)].into(),
        ..runes.clone()
    };
    let out = calc.optimize(&one, None, &mut |_| {}).unwrap();
    assert_eq!(out.moves.len(), 1, "{:#?}", out.moves);
    assert_eq!(out.moves[0].price, Some(30.0));
    // Without a price, under a budget: not tried.
    let unpriced = OptimizeRequest {
        slot_budgets: [("Weapon 1".to_owned(), 50.0)].into(),
        ..runes.clone()
    };
    let out = calc.optimize(&unpriced, None, &mut |_| {}).unwrap();
    assert!(out.moves.is_empty(), "{:#?}", out.moves);

    // A Bejewelled sword in its place: no runes at all, where a sword
    // that isn't (Montante, the same kind) gets some. The crossbow
    // skill does no damage with a sword, so the goal is defence.
    let text = std::fs::read_to_string(&fixture).unwrap();
    let sword = |base: &str, implicit: &str| {
        let out = text
            .replace("Elegant Crossbow", base)
            .replace("Rune: Greater Iron Rune\n", "")
            .replace(
                "LevelReq: 78\nImplicits: 3",
                &format!("LevelReq: 78\nImplicits: 4\n{implicit}"),
            );
        assert_ne!(out, text);
        out
    };
    let defence = OptimizeRequest {
        goal: "defence".into(),
        ..runes.clone()
    };
    let path = cache.path().join("sword.xml");
    std::fs::write(
        &path,
        sword("Montante", "15% increased Area of Effect for Attacks"),
    )
    .unwrap();
    calc.load(&path).unwrap();
    let out = calc.optimize(&defence, None, &mut |_| {}).unwrap();
    println!("{:#?}", out.moves);
    assert!(
        out.moves.iter().any(|m| m.text.contains("Montante")),
        "{:#?}",
        out.moves
    );
    // A file of its own: the same path would read as the build loaded.
    let path = cache.path().join("bejewelled.xml");
    std::fs::write(&path, sword("Twilight Longsword", "Bejewelled")).unwrap();
    calc.load(&path).unwrap();
    let out = calc.optimize(&defence, None, &mut |_| {}).unwrap();
    println!("TWILIGHT {:?}", out.notes);
    assert!(
        out.moves.iter().all(|m| !m.text.contains("Twilight")),
        "{:#?}",
        out.moves
    );
}

/// The optimizer on PoB's own source: a unique over the budget (or
/// with no price) isn't picked; a passive asked for is taken first,
/// and one allocated is never refunded.
#[test]
#[ignore]
fn the_optimizers_budget_and_passives_always_had() {
    use pricer_core::optimize::OptimizeRequest;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    calc.load(&build).unwrap();
    let facts = calc.optimize_facts(None).unwrap();
    assert!(facts.passives.len() > 100, "{}", facts.passives.len());
    let uniques_only = OptimizeRequest {
        gems: false,
        passives: false,
        anoints: false,
        jewels: false,
        socketables: false,
        flasks: false,
        // Rares (PR 118, on by default) left out: this test is of the rest.
        rares: false,
        ..OptimizeRequest::default()
    };
    let free = calc.optimize(&uniques_only, None, &mut |_| {}).unwrap();
    let picked: Vec<String> = free
        .moves
        .iter()
        .map(|m| m.text.split(" in ").next().unwrap().to_owned())
        .collect();
    assert!(!picked.is_empty());
    // The first pick too dear, the rest cheap: never the first.
    let mut prices = std::collections::BTreeMap::new();
    prices.insert(picked[0].clone(), 500.0);
    for name in &picked[1..] {
        prices.insert(name.clone(), 5.0);
    }
    let budgeted = OptimizeRequest {
        prices,
        budget: 10.0,
        ..uniques_only.clone()
    };
    let cheap = calc.optimize(&budgeted, None, &mut |_| {}).unwrap();
    println!("{:#?}", cheap.moves);
    assert!(cheap.moves.iter().all(|m| !m.text.starts_with(&picked[0])));
    assert!(cheap.moves.iter().all(|m| m.price == Some(5.0)));
    // A notable not had, and every allocated one kept.
    let want = facts
        .passives
        .iter()
        .find(|p| !p.alloc && p.kind == "Notable")
        .unwrap();
    let had: Vec<u32> = facts
        .passives
        .iter()
        .filter(|p| p.alloc)
        .map(|p| p.id)
        .collect();
    let mut always = had.clone();
    always.push(want.id);
    let ask = OptimizeRequest {
        gems: false,
        items: false,
        jewels: false,
        socketables: false,
        flasks: false,
        // Rares (PR 118, on by default) left out: this test is of the rest.
        rares: false,
        points: 60,
        respec: 5,
        always,
        ..OptimizeRequest::default()
    };
    let info = calc.optimize(&ask, None, &mut |_| {}).unwrap();
    println!("{:#?} {:?}", info.moves, info.notes);
    let first = &info.moves[0];
    assert!(first.wanted, "{first:?}");
    let alloc_want = pricer_core::pob::Change::Alloc {
        node: want.id,
        attribute: None,
        weapon_set: None,
    };
    assert_eq!(first.change, alloc_want);
    for m in &info.moves {
        if let pricer_core::pob::Change::Dealloc { node } = m.change {
            assert!(!had.contains(&node), "{} refunded", m.text);
        }
    }
}

/// The optimizer told the off-hand may be any kind buys from more than
/// the kind worn: its search was of the worn kind alone, so "Any kind"
/// found no focus and no buckler, and a slot locked to a focus with a
/// shield worn threw every listing away.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn the_optimizer_buys_the_kinds_a_weapon_slot_may_take() {
    use pricer_core::optimize::{ANY_KIND, OptimizeRequest, RareSource};
    let skip = [
        "Helmet",
        "Body Armour",
        "Gloves",
        "Boots",
        "Amulet",
        "Ring 1",
        "Ring 2",
        "Ring 3",
        "Belt",
        "Weapon 1",
        "Jewels",
    ];
    let asked_for = |kinds: &[&str]| -> Vec<String> {
        let (mut calc, _cache) = one_handed(Some(A_SHIELD));
        let ask = OptimizeRequest {
            goal: "TotalEHP".into(),
            gems: false,
            items: false,
            passives: false,
            anoints: false,
            jewels: false,
            socketables: false,
            flasks: false,
            rares: true,
            rares_from: RareSource::Trade,
            skip_slots: skip.iter().map(|s| (*s).to_owned()).collect(),
            slot_kinds: [(
                "Weapon 2".to_owned(),
                kinds.iter().map(|k| (*k).to_owned()).collect(),
            )]
            .into(),
            ..OptimizeRequest::default()
        };
        let mut seen = Vec::new();
        let mut search = |q: &Value, _: Option<f64>| {
            seen.push(category(q).to_owned());
            Ok(RareListings::default())
        };
        let info = calc
            .optimize_with(&ask, None, &mut |_| {}, Some(&mut search))
            .unwrap();
        eprintln!("{kinds:?}: {seen:?} {:?}", info.notes);
        seen
    };
    // The kind worn: one search, as ever.
    assert_eq!(asked_for(&[]), ["armour.shield"]);
    assert_eq!(asked_for(&["Focus"]), ["armour.focus"]);
    // PoB's Shield is two of the site's categories.
    assert_eq!(asked_for(&["Shield"]), ["armour.shield", "armour.buckler"]);
    let any = asked_for(&[ANY_KIND]);
    assert_eq!(any[0], "armour.shield", "the kind worn first");
    for wanted in ["armour.buckler", "armour.focus"] {
        assert!(any.iter().any(|c| c == wanted), "{any:?}");
    }
    // The trade site's limits: never every kind there is.
    assert!(any.len() <= 5, "{any:?}");
}

/// A unique whose copies differ says which copy PoB's numbers are of, and
/// is priced as that copy. Ches's friend was told to buy a "Pale
/// Sovereign's Demand" (2026-12-24): its affinities differ from copy to
/// copy, the search had worked out one pair of them and didn't say which,
/// and the price it knew was the cheapest copy's whatever its affinities,
/// where the one worked out cost 10 to 40 divines.
#[test]
#[ignore]
fn the_optimizer_says_and_prices_the_copy_of_a_unique_it_means() {
    use pricer_core::optimize::OptimizeRequest;
    use pricer_core::pob::Change;
    use pricer_core::trade::FetchResult;
    const NAME: &str = "Pale Sovereign's Demand";
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    calc.load(&build).unwrap();
    // Everything else is unpriced, so under a budget only this one is
    // tried: poe.ninja has it for 1, the copy meant is listed for more.
    let ask = |budget: f64, points: u32| OptimizeRequest {
        gems: false,
        items: false,
        rares: false,
        anoints: false,
        socketables: false,
        flasks: false,
        passives: points > 0,
        jewels: true,
        points,
        respec: 0,
        keep_mana: false,
        prices: [(NAME.to_owned(), 1.0)].into(),
        slot_budgets: [("Jewels".to_owned(), budget)].into(),
        ..OptimizeRequest::default()
    };
    let copy: FetchResult = serde_json::from_value(json!({
        "id": "copy",
        "listing": {
            "account": { "name": "seller" },
            "price": { "amount": 12.0, "currency": "divine", "type": "~price" },
        },
        "item": {
            "name": NAME, "typeLine": "Diamond", "baseType": "Diamond",
            "rarity": "Unique", "ilvl": 80, "identified": true,
        },
    }))
    .unwrap();
    let socket = |calc: &mut Calc, alloc: bool| {
        let change = if alloc {
            Change::Alloc {
                node: 60735,
                attribute: None,
                weapon_set: None,
            }
        } else {
            Change::Dealloc { node: 60735 }
        };
        calc.edit(&change, None).unwrap();
    };
    socket(&mut calc, true);
    // An affinity counts by the items worn with a mod of its kind: PoB's
    // copy has Agility's, so a ring with attack speed gives it a gain.
    calc.edit(
        &Change::AddItem {
            item: pricer_core::pob::NewItem::Text {
                item: "Rarity: RARE\nTest Loop\nIron Ring\nImplicits: 0\n\
                       {tags:attack,speed}5% increased Attack Speed\n"
                    .into(),
            },
            wear: true,
            slot: Some("Ring 2".into()),
            active: false,
        },
        None,
    )
    .unwrap();
    let run = |calc: &mut Calc, ask: &OptimizeRequest, sold: bool| {
        let mut asked: Vec<Value> = Vec::new();
        let mut search = |q: &Value, _: Option<f64>| {
            asked.push(q.clone());
            Ok(RareListings {
                listings: if sold {
                    vec![(copy.clone(), Some(12.0))]
                } else {
                    vec![]
                },
                url: "https://example.invalid/copy".into(),
            })
        };
        let info = calc
            .optimize_with(ask, None, &mut |_| {}, Some(&mut search))
            .unwrap();
        println!("{:#?}\n{:?}\n{asked:?}", info.moves, info.notes);
        (info, asked)
    };
    // Room for the copy: bought, its affinities named, its price the
    // listing's and the listing with it.
    let (info, asked) = run(&mut calc, &ask(20.0, 0), true);
    let m = info.moves.first().expect("the jewel");
    assert!(
        m.text.starts_with("Pale Sovereign's Demand (Lesser ")
            && m.text.contains(" Affinity, Moderate "),
        "{}",
        m.text
    );
    assert_eq!(m.price, Some(12.0));
    assert_eq!(
        m.listing.as_ref().map(|b| b.result.id.as_str()),
        Some("copy")
    );
    assert_eq!(info.uniques_cost(), (12.0, 0));
    // Looked up once, by its own affinities.
    assert_eq!(asked.len(), 1, "{asked:?}");
    let of = &asked[0]["copy_of"];
    assert_eq!(of["name"], NAME);
    assert_eq!(of["base"], "Diamond");
    let traits = of["traits"].as_array().unwrap();
    assert_eq!(traits.len(), 2, "{traits:?}");
    assert!(
        traits
            .iter()
            .all(|t| t.as_str().unwrap().starts_with("Grants ")),
        "{traits:?}"
    );
    // The cheapest copy is within the budget, the one meant isn't: left
    // out, as one nobody sells is (it may cost anything).
    for (budget, sold) in [(5.0, true), (20.0, false)] {
        let (info, asked) = run(&mut calc, &ask(budget, 0), sold);
        assert!(info.moves.is_empty(), "{:#?}", info.moves);
        assert_eq!(asked.len(), 1, "{asked:?}");
        assert!(
            info.notes.iter().any(|n| n.contains(NAME)),
            "{:?}",
            info.notes
        );
    }
    // The same in a socket the search buys with passive points (another
    // part of the search): the way there taken, the socket itself not.
    socket(&mut calc, false);
    // (For attack speed, which the ways past it have none of.)
    let reach = |budget: f64| OptimizeRequest {
        goal: "Speed".into(),
        ..ask(budget, 1)
    };
    let (info, _) = run(&mut calc, &reach(20.0), true);
    let m = info
        .moves
        .iter()
        .find(|m| m.kind == "jewel")
        .expect("the jewel");
    assert!(m.text.contains("in a new jewel socket"), "{}", m.text);
    assert_eq!(m.price, Some(12.0));
    // Its mods, for the row's tooltip.
    assert!(m.item_text.as_ref().is_some_and(|t| t.contains("Moderate")));
    // The socket's row names the copy too, as it's shown.
    let row = info
        .moves
        .iter()
        .find(|s| s.text.contains("for the jewel below"))
        .unwrap();
    let shown = pricer_core::optimize::words(&info.moves, row);
    assert!(shown.contains("(Lesser "), "{shown}");
    let (info, _) = run(&mut calc, &reach(5.0), true);
    assert!(
        info.moves.iter().all(|m| m.kind != "jewel"),
        "{:#?}",
        info.moves
    );
}

/// A friend of Ches's followed a plan that sold his armour, life and stun
/// threshold for damage, and was stunned out of every Cyclone (2026-12-24):
/// the search never looked at stuns, which EHP leaves out. The rule holds
/// them where they were; turned off, the trade is allowed again.
#[test]
#[ignore]
fn the_optimizer_keeps_stun_protection() {
    use pricer_core::optimize::{Numbers, OptimizeRequest};
    use pricer_core::pob::Change;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    calc.load(&build).unwrap();
    // An amulet that gives nothing but protection from stuns, so any
    // unique with damage on it beats it unless stuns count.
    let amulet = |calc: &mut Calc, line: &str| {
        let item = Change::AddItem {
            item: pricer_core::pob::NewItem::Text {
                item: format!("Rarity: RARE\nTest Choker\nStellar Amulet\nImplicits: 0\n{line}\n"),
            },
            wear: true,
            slot: Some("Amulet".into()),
            active: false,
        };
        calc.edit(&item, None).unwrap();
    };
    let ask = |keep_stuns| OptimizeRequest {
        // Only the uniques, and in the end only the amulet can lower it.
        gems: false,
        anoints: false,
        socketables: false,
        flasks: false,
        rares: false,
        jewels: false,
        passives: false,
        keep: 0.0,
        // The other rules off: only this one may refuse the trade.
        keep_resists: false,
        keep_speed: false,
        keep_mana: false,
        keep_stuns,
        ..OptimizeRequest::default()
    };
    let run = |calc: &mut Calc, keep| -> (Numbers, Numbers) {
        let info = calc.optimize(&ask(keep), None, &mut |_| {}).unwrap();
        println!("keep {keep}: {:#?}", info.summary());
        for m in &info.moves {
            println!("  {} {}", m.text, m.gain);
        }
        (info.before.unwrap(), info.after.unwrap())
    };
    amulet(&mut calc, "+5000 to Stun Threshold");
    let (before, after) = run(&mut calc, false);
    let of = |n: &Numbers| n.stun_threshold.expect("PoB's stun threshold");
    assert!(of(&after) < of(&before) / 2.0, "allowed: it's sold");
    let (before, after) = run(&mut calc, true);
    // Swapping it is fine for something that protects as well (it finds a
    // unique that can't be stunned at all).
    assert!(
        after.stun_immune || of(&after) > of(&before) / 2.0,
        "kept: {after:?}"
    );

    // Immune: a plan may not make it stunnable, however rarely.
    amulet(&mut calc, "Cannot be Stunned");
    let (before, after) = run(&mut calc, false);
    assert!(
        before.stun_immune && !after.stun_immune,
        "allowed: it's sold"
    );
    let (before, after) = run(&mut calc, true);
    assert!(before.stun_immune && after.stun_immune, "kept: it stays");
}

/// A Master at Arms gets a free Weapon Mastery for each weapon set. PoB
/// allocates them in their set, so its count of each set's passives has
/// them, though no point was spent; reckoned as points the sets share,
/// each made a point the character hasn't got (a friend of Ches's was told
/// of 3 unspent with none left, 2026-12-24).
#[test]
#[ignore]
fn free_weapon_masteries_are_no_points() {
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = cache.path().join("master.xml");
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    // Passive Points (a point more), Manifold Master, and with `sets` the
    // masteries of weapon sets 1 and 3; no passive outside the ascendancy.
    let mut spare = |sets: &str, masteries: &str| {
        std::fs::write(
            &build,
            format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<PathOfBuilding2>
<Build level="92" className="Duelist" ascendClassName="Master at Arms" targetVersion="0_1" characterLevelAutoMode="false" mainSocketGroup="1" viewMode="TREE"/>
<Tree activeSpec="1"><Spec treeVersion="1_0" classId="3" classInternalId="3" ascendClassId="1" ascendancyInternalId="Duelist1" secondaryAscendClassId="nil" masteryEffects="" nodes="50986,62386,34463,50042{masteries}">{sets}</Spec></Tree>
<Items activeItemSet="1"><ItemSet id="1"/></Items><Skills activeSkillSet="1"><SkillSet id="1"/></Skills>
</PathOfBuilding2>"#
            ),
        )
        .unwrap();
        calc.load(&build).unwrap();
        let facts = calc.optimize_facts(None).unwrap();
        facts.spare_points.unwrap()
    };
    let none = spare("", "");
    // 91 for level 92, 24 from the books, 1 from the ascendancy.
    assert_eq!(none, 116);
    let both = spare(
        r#"<WeaponSet1 nodes="13437"/><WeaponSet3 nodes="46444"/>"#,
        ",13437,46444",
    );
    assert_eq!(both, none);

    // And the build goes to the game's Build Planner, whose file has no
    // third set: the third's mastery is planned with a note, not refused
    // (the friend's build couldn't be sent at all).
    let made = calc.planner(None).unwrap();
    assert_eq!(made.build.problem(), None);
    let third: Vec<_> = made
        .build
        .passives
        .iter()
        .filter(|p| p.additional_text.as_deref() == Some("<b>{Weapon set 3}"))
        .collect();
    assert_eq!(third.len(), 1, "{:?}", made.build.passives);
}

/// The fixture with what its gems and crossbow need met, for a test of
/// something else. As it is, it's 53 Strength and 74 Dexterity short, which
/// the search makes up for before anything else, with the points the test
/// means to be spent on what it's about.
fn usable_fixture(dir: &Path) -> PathBuf {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let xml = std::fs::read_to_string(fixture).unwrap();
    // On a ring it wears.
    let line = "+29 to Strength\n";
    assert!(xml.contains(line));
    let build = dir.join("usable.xml");
    let more = format!("{line}+100 to all Attributes\n");
    std::fs::write(&build, xml.replacen(line, &more, 1)).unwrap();
    build
}

/// The attributes `build` has and those its gems and gear need, by PoB.
fn attributes(calc: &mut Calc) -> [(f64, f64); 3] {
    let names = ["Str", "ReqStr", "Dex", "ReqDex", "Int", "ReqInt"].map(str::to_owned);
    let (_, v) = calc.output(&names, false, None).unwrap();
    let of = |n: &str| v.get(n).and_then(Value::as_f64).unwrap_or(0.0);
    ["Str", "Dex", "Int"].map(|a| (of(a), of(&format!("Req{a}"))))
}

/// An amulet that gives `line` and nothing else, worn.
fn wear_amulet(calc: &mut Calc, line: &str) {
    calc.edit(
        &pricer_core::pob::Change::AddItem {
            item: pricer_core::pob::NewItem::Text {
                item: format!("Rarity: RARE\nTest Choker\nStellar Amulet\nImplicits: 0\n{line}\n"),
            },
            wear: true,
            slot: Some("Amulet".into()),
            active: false,
        },
        None,
    )
    .unwrap();
}

/// The fixture's Mercenary with a tree of 20 points, every attribute
/// passive on it giving Strength, and an amulet that leaves it 3 Dexterity
/// short of what it needs: Ches's own build on 2026-12-25 (107 of 110).
/// Says how many attribute passives the tree has.
fn three_dexterity_short(calc: &mut Calc) -> usize {
    use pricer_core::optimize::OptimizeRequest;
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    calc.load(&build).unwrap();
    let spent = calc
        .optimize(
            &OptimizeRequest {
                points: 20,
                respec: 0,
                ..only_the_tree()
            },
            None,
            &mut |_| {},
        )
        .unwrap();
    for change in spent.changes() {
        calc.edit(&change, None).unwrap();
    }
    let picked: Vec<u32> = calc.tree_alloc(None).unwrap().chosen.into_keys().collect();
    for node in &picked {
        calc.edit(
            &pricer_core::pob::Change::Alloc {
                node: *node,
                attribute: Some("Strength".into()),
                weapon_set: None,
            },
            None,
        )
        .unwrap();
    }
    wear_amulet(calc, "+0 to Dexterity");
    let (has, needs) = attributes(calc)[1];
    wear_amulet(
        calc,
        &format!(
            "{:+} to Dexterity\n+100 to Strength\n+100 to Intelligence",
            needs - has - 3.0
        ),
    );
    let (has, needs) = attributes(calc)[1];
    assert_eq!(needs - has, 3.0, "{has} of {needs}");
    picked.len()
}

/// A search of the passive tree alone.
fn only_the_tree() -> pricer_core::optimize::OptimizeRequest {
    pricer_core::optimize::OptimizeRequest {
        gems: false,
        items: false,
        anoints: false,
        jewels: false,
        socketables: false,
        flasks: false,
        rares: false,
        ..Default::default()
    }
}

/// Ches, 2026-12-25: "Maybe it could be made to keep all the requirements
/// for the gems and items it picks". His build was 3 Dexterity short, and
/// the search only kept a build from falling further short than it was, so
/// everything it found left one of his supports switched off. A build
/// that starts short is brought up to what it needs first, and stays there.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn the_optimizer_meets_requirements_the_build_falls_short_of() {
    use pricer_core::optimize::OptimizeRequest;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    let picks = three_dexterity_short(&mut calc);
    assert!(picks > 0);
    let tree = calc.tree_alloc(None).unwrap();
    let ask = OptimizeRequest {
        points: 0,
        respec: 4,
        ..only_the_tree()
    };
    let info = calc.optimize(&ask, None, &mut |_| {}).unwrap();
    let short = |n: &Option<pricer_core::optimize::Numbers>| n.as_ref().unwrap().short_text();
    assert_eq!(short(&info.before).as_deref(), Some("3 Dexterity"));
    assert_eq!(short(&info.after), None);
    // The build is as it was: its attribute passives give what they did.
    let now = calc.tree_alloc(None).unwrap();
    assert_eq!((now.alloc, now.chosen), (tree.alloc, tree.chosen));
    // In the plan, PoB says every requirement is met.
    for change in info.changes() {
        calc.edit(&change, None).unwrap();
    }
    for (has, needs) in attributes(&mut calc) {
        assert!(has >= needs, "{has} of {needs}");
    }

    // Nothing it may change can help: said, not passed over.
    three_dexterity_short(&mut calc);
    let nothing = OptimizeRequest { respec: 0, ..ask };
    let info = calc.optimize(&nothing, None, &mut |_| {}).unwrap();
    assert_eq!(short(&info.after).as_deref(), Some("3 Dexterity"));
    assert!(
        info.notes.iter().any(|n| n.contains("3 Dexterity short")),
        "{:?}",
        info.notes
    );
}

/// The same for the long search's whole passive trees, which are put
/// together from the build's own tree and not from where the greedy
/// search stands (Ches's find of 2026-12-25, 34 passives moved).
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn whole_trees_meet_requirements_the_build_falls_short_of() {
    use pricer_core::long_search::LongAsk;
    use pricer_core::optimize::OptimizeRequest;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    three_dexterity_short(&mut calc);
    let ask = OptimizeRequest {
        points: 0,
        respec: 4,
        ..only_the_tree()
    };
    let long = LongAsk {
        workers: 1,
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
            finds.iter().filter(|f| f.stage == "trees").count() < 3
                && started.elapsed().as_secs() < 240
        }
    })
    .unwrap();
    assert!(finds.iter().any(|f| f.stage == "trees"), "no whole tree");
    for f in &finds {
        println!("{} {}", f.stage, f.score);
        assert_eq!(f.after.as_ref().unwrap().short_text(), None, "{f:#?}");
        let changes = f.info().changes();
        for c in &changes {
            calc.edit(c, None).unwrap();
        }
        for (has, needs) in attributes(&mut calc) {
            assert!(has >= needs, "{}: {has} of {needs}", f.stage);
        }
        for _ in &changes {
            calc.undo(None).unwrap();
        }
    }
}

/// With no passive to change, a support that needs what's missing makes
/// way for one that doesn't: the way back Ches was told of by hand (Mana
/// Leech, blue, for Culmination, green), at the least cost.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_support_makes_way_for_one_the_build_can_use() {
    use pricer_core::optimize::OptimizeRequest;
    use pricer_core::pob::Change;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    calc.load(&build).unwrap();
    for name in ["Rapid Attacks I", "Pierce I"] {
        calc.edit(
            &Change::AddGem {
                group: 1,
                name: name.into(),
                replace: None,
            },
            None,
        )
        .unwrap();
    }
    // Only the supports need anything (5 Dexterity each, both green), and
    // there's enough for one of them.
    let free = "Equipment and Skill Gems have 100% reduced Attribute Requirements";
    wear_amulet(&mut calc, free);
    let (has, needs) = attributes(&mut calc)[1];
    assert_eq!(needs, 10.0);
    wear_amulet(
        &mut calc,
        &format!(
            "{free}\n{:+} to Dexterity\n+100 to Strength\n+100 to Intelligence",
            7.0 - has
        ),
    );
    let ask = OptimizeRequest {
        gems: true,
        passives: false,
        ..only_the_tree()
    };
    let info = calc.optimize(&ask, None, &mut |_| {}).unwrap();
    println!("{:#?} {:?}", info.moves, info.notes);
    let short = |n: &Option<pricer_core::optimize::Numbers>| n.as_ref().unwrap().short_text();
    assert_eq!(short(&info.before).as_deref(), Some("3 Dexterity"));
    assert_eq!(short(&info.after), None);
    for change in info.changes() {
        calc.edit(&change, None).unwrap();
    }
    let (has, needs) = attributes(&mut calc)[1];
    assert!(has >= needs, "{has} of {needs}");
}

/// The weapon in the other weapon set must still be usable: PoB counts what
/// the set in use needs, so a search of set 1 could sell the Dexterity set
/// 2's weapon is held with (Ches throws his traps from there).
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn the_other_weapon_sets_weapon_can_still_be_used() {
    use pricer_core::optimize::OptimizeRequest;
    use pricer_core::pob::{Change, NewItem};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let run = |calc: &mut Calc, bow: bool| {
        calc.reload(&build).unwrap();
        // What set 1 needs comes from a ring no search here may change.
        let mut worn = vec![(
            "Ring 1",
            "Rarity: RARE\nTest Loop\nIron Ring\nImplicits: 0\n+100 to Dexterity\n+100 to Strength\n",
        )];
        if bow {
            worn.push((
                "Weapon 1 Swap",
                "Rarity: RARE\nTest Song\nGemini Bow\nImplicits: 0\n",
            ));
        }
        for (slot, item) in worn {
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
        wear_amulet(calc, "+200 to Dexterity");
        let ask = OptimizeRequest {
            items: true,
            passives: false,
            keep: 0.0,
            keep_resists: false,
            keep_speed: false,
            keep_mana: false,
            keep_stuns: false,
            skip_slots: [
                "Helmet",
                "Body Armour",
                "Gloves",
                "Boots",
                "Belt",
                "Ring 1",
                "Ring 2",
                "Weapon 1",
                "Weapon 2",
            ]
            .map(str::to_owned)
            .to_vec(),
            ..only_the_tree()
        };
        let info = calc.optimize(&ask, None, &mut |_| {}).unwrap();
        for change in info.changes() {
            calc.edit(&change, None).unwrap();
        }
        println!(
            "{bow}: {:?}",
            info.moves.iter().map(|m| &m.text).collect::<Vec<_>>()
        );
        attributes(calc)[1]
    };
    let (has, needs) = run(&mut calc, false);
    assert!(
        has >= needs && has < 200.0,
        "sold when nothing needs it: {has}"
    );
    let (has, _) = run(&mut calc, true);
    assert!(has >= 200.0, "{has} left for the bow");
}

/// A unique is only tried as a copy the game can drop. PoB's own Heart of
/// the Well has a critical hit chance its table gives a weight of 0, and a
/// find of Ches's (2026-12-25) counted some 10% of damage from that jewel,
/// priced as any Heart. Now its mods are ones that roll and that the build
/// gains from, fewer when nobody sells them all together, and the plan
/// gets that copy, not PoB's.
#[test]
#[ignore]
fn the_optimizer_tries_only_copies_of_a_unique_that_can_exist() {
    use pricer_core::optimize::OptimizeRequest;
    use pricer_core::pob::Change;
    use pricer_core::trade::FetchResult;
    const NAME: &str = "Heart of the Well";
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    calc.load(&build).unwrap();
    calc.edit(
        &Change::Alloc {
            node: 60735,
            attribute: None,
            weapon_set: None,
        },
        None,
    )
    .unwrap();
    // Only the Heart is priced, so under a budget only it is tried.
    let ask = OptimizeRequest {
        gems: false,
        items: false,
        rares: false,
        anoints: false,
        socketables: false,
        flasks: false,
        passives: false,
        jewels: true,
        points: 0,
        respec: 0,
        keep_mana: false,
        prices: [(NAME.to_owned(), 1.0)].into(),
        slot_budgets: [("Jewels".to_owned(), 20.0)].into(),
        ..OptimizeRequest::default()
    };
    let copy: FetchResult = serde_json::from_value(json!({
        "id": "copy",
        "listing": {
            "account": { "name": "seller" },
            "price": { "amount": 12.0, "currency": "divine", "type": "~price" },
        },
        "item": {
            "name": NAME, "typeLine": "Diamond", "baseType": "Diamond",
            "rarity": "Unique", "ilvl": 80, "identified": true,
        },
    }))
    .unwrap();
    // Copies with `most` of the mods asked for at once are sold, no more.
    let run = |calc: &mut Calc, most: usize| {
        let mut asked: Vec<Vec<String>> = Vec::new();
        let mut search = |q: &Value, _: Option<f64>| {
            let traits: Vec<String> =
                serde_json::from_value(q["copy_of"]["traits"].clone()).unwrap();
            let sold = traits.len() <= most;
            asked.push(traits);
            Ok(RareListings {
                listings: if sold {
                    vec![(copy.clone(), Some(12.0))]
                } else {
                    vec![]
                },
                url: "https://example.invalid/copy".into(),
            })
        };
        let info = calc
            .optimize_with(&ask, None, &mut |_| {}, Some(&mut search))
            .unwrap();
        println!("{:#?}\n{:?}\n{asked:#?}", info.moves, info.notes);
        (info, asked)
    };
    let (info, asked) = run(&mut calc, 1);
    // Asked for with everything that helps, then without the weakest.
    assert!(asked.len() > 1, "{asked:?}");
    assert!(asked.iter().all(|t| t.len() <= 4), "{asked:?}");
    assert!(
        asked
            .windows(2)
            .all(|w| w[1].len() + 1 == w[0].len() && w[1].iter().all(|m| w[0].contains(m))),
        "{asked:?}"
    );
    // None of them a mod the game never rolls.
    for t in asked.iter().flatten() {
        assert!(
            !t.ends_with("% increased Critical Hit Chance")
                && !t.contains("chance to Poison")
                && !t.contains("chance to inflict Bleeding")
                && !t.contains("Critical Spell Damage")
                && !t.contains("Leech is Instant"),
            "{t}"
        );
    }
    let m = info.moves.first().expect("the jewel");
    let last = asked.last().unwrap();
    assert_eq!(
        m.text,
        format!("{NAME} ({}) in the jewel socket 60735", last[0])
    );
    assert_eq!(m.price, Some(12.0));
    assert!(m.listing.is_some());
    // The copies nobody sells aren't what's suggested, so aren't told of.
    assert!(
        !info.notes.iter().any(|n| n.contains("no copy")),
        "{:?}",
        info.notes
    );
    // In the plan, the build is what the search said, by that copy.
    let after = info.after.as_ref().unwrap().dps.unwrap();
    for change in info.changes() {
        calc.edit(&change, None).unwrap();
    }
    let (again, _) = run(&mut calc, 0);
    let now = again.before.unwrap().dps.unwrap();
    assert!((now / after - 1.0).abs() < 1e-6, "{now} vs {after}");
    calc.undo(None).unwrap();
    // Not sold with even one of them: not suggested.
    let (info, _) = run(&mut calc, 0);
    assert!(info.moves.is_empty(), "{:#?}", info.moves);
    assert!(
        info.notes.iter().any(|n| n.contains(NAME)),
        "{:?}",
        info.notes
    );
    // Nor with no trade site to ask: nobody knows of one for sale.
    let info = calc.optimize(&ask, None, &mut |_| {}).unwrap();
    assert!(info.moves.is_empty(), "{:#?}", info.moves);
}

/// A unique is worth in the plan what the search said, its quality with
/// it: PoB sets a new item's quality without working its figures out
/// again, so a unique whose text names none (Penance, a crossbow as the
/// fixture's) was tried at 0% and worn at 20%.
#[test]
#[ignore]
fn the_optimizer_tries_uniques_at_the_quality_they_are_worn_at() {
    use pricer_core::optimize::OptimizeRequest;
    use pricer_core::pob::{Change, NewItem};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    let build = usable_fixture(cache.path());
    calc.load(&build).unwrap();
    // The weakest crossbow worn, for a unique one to better.
    calc.edit(
        &Change::AddItem {
            item: NewItem::Text {
                item: "Rarity: NORMAL\nMakeshift Crossbow\nImplicits: 0\n".into(),
            },
            wear: true,
            slot: Some("Weapon 1".into()),
            active: false,
        },
        None,
    )
    .unwrap();
    let ask = OptimizeRequest {
        items: true,
        // Only the search is looked at here, not what it must keep.
        keep: 0.0,
        ..only_the_tree()
    };
    let ask = OptimizeRequest {
        passives: false,
        points: 0,
        skip_slots: [
            "Weapon 2",
            "Helmet",
            "Body Armour",
            "Gloves",
            "Boots",
            "Amulet",
            "Ring 1",
            "Ring 2",
            "Belt",
        ]
        .map(String::from)
        .into(),
        ..ask
    };
    let info = calc.optimize(&ask, None, &mut |_| {}).unwrap();
    println!("{:#?} {:?}", info.moves, info.notes);
    assert!(!info.moves.is_empty(), "no unique crossbow was picked");
    let said = info.after.as_ref().unwrap().dps.unwrap();
    let mut last = None;
    for change in info.changes() {
        last = Some(calc.edit(&change, None).unwrap());
    }
    let made = last.unwrap().build.dps.unwrap();
    assert!(
        (made - said).abs() < 1e-6 * said,
        "said {said}, made {made}"
    );
}

/// The fixture with Giant's Blood taken and a two-handed sword in one hand
/// beside `off_hand` (an item's text): the edits made, not saved. The
/// keystone's id.
pub(crate) fn hold_two_handers(calc: &mut Calc, off_hand: &str) -> u32 {
    use pricer_core::pob::{Change, NewItem};
    let tree = calc.tree().unwrap();
    let giants_blood = tree
        .nodes
        .iter()
        .find(|n| n.name == "Giant's Blood")
        .expect("the keystone")
        .id;
    calc.edit(
        &Change::Alloc {
            node: giants_blood,
            attribute: None,
            weapon_set: None,
        },
        None,
    )
    .unwrap();
    for (slot, item) in [("Weapon 1", TWO_HANDER), ("Weapon 2", off_hand)] {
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
    giants_blood
}

pub(crate) const TWO_HANDER: &str =
    "Rarity: RARE\nTest Edge\nCorroded Longsword\nImplicits: 0\n+200 to all Attributes\n";
/// Worse than nothing but for its life: what matters is that it's held.
const SHIELD: &str =
    "Rarity: RARE\nTest Ward\nSplintered Tower Shield\nImplicits: 0\n+100 to maximum Life\n";

/// A passive a worn off-hand needs (Giant's Blood under two two-handed
/// swords, or one and a shield) isn't refunded: PoB's calculator keeps the
/// off-hand when the passive is tried away, so the refund looked free, and
/// the plan then lost it, a second sword with two thirds of the damage.
#[test]
#[ignore]
fn the_optimizer_keeps_the_passive_an_off_hand_needs() {
    use pricer_core::pob::Change;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    for off_hand in [TWO_HANDER, SHIELD] {
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        let build = usable_fixture(cache.path());
        calc.load(&build).unwrap();
        let giants_blood = hold_two_handers(&mut calc, off_hand);
        // Everything taken for the keystone may go again: only the off-hand
        // keeps it (its own drawback, triple attribute needs, is in the way
        // of nothing here).
        let ask = pricer_core::optimize::OptimizeRequest {
            goal: "defence".into(),
            points: 0,
            respec: 5,
            keep: 0.0,
            ..only_the_tree()
        };
        let info = calc.optimize(&ask, None, &mut |_| {}).unwrap();
        println!("{:#?} {:?}", info.moves, info.notes);
        assert!(
            info.moves
                .iter()
                .all(|m| !matches!(m.change, Change::Dealloc { node, .. } if node == giants_blood)),
            "refunded what {off_hand:?} needs: {:#?}",
            info.moves
        );
        // Told to the app, which drops kept finds that gave it up.
        let facts = calc.optimize_facts(None).unwrap();
        assert_eq!(facts.held_passives, [giants_blood]);
    }
}
