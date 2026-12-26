//! What the build-math audits found, on a copy of a real build
//! (`POE2_PRICER_AUDIT_BUILD`).

use super::*;

/// Both weapon sets searched together (Ches, 2026-12-19: set 1 for
/// mapping, set 2 for single target), on a clone of PoB's source: each
/// set is worked out and reported, the weapon set point rule holds
/// (each set at most its cap; a set 1 passive and a set 2 one share a
/// point), the changes put in as edits give set 1's numbers, and the
/// build is left as it was. Run by hand (`cargo build`, then
/// `--ignored`, with `POE2_PRICER_POB_DIR`).
/// A respec's rows each say what they're worth in the finished plan
/// (Ches, 2026-12-20: a Poison Duration path shown at +84% after
/// refunds was worth under 1% in the plan). On a build whose points
/// are all spent (the fixture has 113 spare, so it never swaps).
#[test]
#[ignore]
fn audit_a_respecs_rows_say_their_worth_in_the_plan() {
    use pricer_core::optimize::OptimizeRequest;
    let (mut calc, b, _cache) = audit_calc();
    let main = b.skill_named("Viper Strike");
    let ask = OptimizeRequest {
        goal: "PoisonDPS".into(),
        gems: false,
        items: false,
        rares: false,
        anoints: false,
        jewels: false,
        socketables: false,
        flasks: false,
        points: 0,
        respec: 6,
        ..OptimizeRequest::default()
    };
    let info = calc.optimize(&ask, main, &mut |_| {}).unwrap();
    for m in &info.moves {
        println!("{:<8} {:<50} {:>8} {:?}", m.kind, m.text, m.gain, m.net);
    }
    assert!(
        info.moves
            .iter()
            .any(|m| matches!(m.change, pricer_core::pob::Change::Dealloc { .. })),
        "the respec swapped nothing"
    );
    assert!(
        info.moves
            .iter()
            .filter(|m| matches!(
                m.change,
                pricer_core::pob::Change::Dealloc { .. } | pricer_core::pob::Change::Alloc { .. }
            ))
            .all(|m| m.net.is_some_and(f64::is_finite)),
        "{:#?}",
        info.moves
    );
}

/// Culmination II over a rotation of Viper Strike and Viper's Bite, on
/// a copy of a real build: worth nothing until the rotation counted
/// Combo, 4% more damage for each Viper Strike before the Bite now.
#[test]
#[ignore]
fn audit_culmination_counts_the_combo_the_rotation_builds() {
    use pricer_core::gems::GemPlace;
    use pricer_core::rotation::COMBO;
    let (mut calc, b, _keep) = audit_calc();
    let bite = b.skill_named("Viper's Bite").unwrap();
    let info = calc.gems(Some(bite), Some(bite.group)).unwrap();
    let rotation = audit_rotation(&["Viper Strike+x4", "Viper's Bite"]);
    let mut hits = |gem: &str| {
        let place = GemPlace {
            group: bite.group,
            target: info.new_socket.unwrap(),
            gem: gem.into(),
        };
        let w = calc
            .work_rotation_with(&b, &rotation, Some(bite), Some(&place))
            .unwrap();
        let a = &w.numbers[1];
        println!("{gem}: {:?}", w.result.map(|r| r.dps));
        a.asked
            .iter()
            .zip(&a.variants)
            .map(|(s, n)| {
                let mut rest = s.clone();
                let combo = rest.remove(COMBO).unwrap().as_i64().unwrap();
                (combo, rest, n.hit.unwrap())
            })
            .collect::<Vec<_>>()
    };
    let got = hits("Culmination II");
    // The same enemy with and without the Combo (one not Poisoned takes
    // another hit altogether).
    let mut asked_both_ways = 0;
    for (combo, rest, hit) in got.iter().filter(|(c, ..)| *c > 0) {
        assert_eq!(*combo, 4);
        for (_, _, none) in got.iter().filter(|(c, r, _)| *c == 0 && r == rest) {
            asked_both_ways += 1;
            // Not 1.16 exactly: armour takes less from a bigger hit.
            assert!((hit / none - 1.16).abs() < 0.02, "{hit} vs {none}");
        }
    }
    // The first round asks with none, the play-out then with 4; the
    // Poisons on the enemy may differ between the two.
    let most = |some: bool| {
        got.iter()
            .filter(|(c, ..)| (*c > 0) == some)
            .map(|(.., h)| *h)
            .fold(0.0, f64::max)
    };
    assert!(
        asked_both_ways > 0 || (most(true) / most(false) - 1.16).abs() < 0.02,
        "{got:?}"
    );
}

/// The gem planner's "Skill rotation DPS" ranking works out
/// only the 12 gems `damage_promise` shortlists. Every gem's every
/// place worked out over the same rotation: the best of them all must
/// be among those the window ranks.
#[test]
#[ignore]
fn audit_the_rotation_shortlist_keeps_the_best_gem() {
    use pricer_core::gems::{GemPlace, ROTATION_SHORTLIST};
    let (mut calc, b, _keep) = audit_calc();
    let skill = std::env::var("POE2_PRICER_AUDIT_SKILL").unwrap_or("Viper Strike".into());
    let main = b.skill_named(&skill);
    let at = main.unwrap();
    let mut info = calc.gems(main, Some(at.group)).unwrap();
    let rotation = audit_rotation(&["Shroud", "Viper Strike", "Viper Strike+x4", "Viper's Bite"]);
    let shortlist = info.rotation_shortlist(ROTATION_SHORTLIST);
    calc.rotate_gems(&mut info, main, &b, &rotation);
    let base = info.stat_base[pricer_core::gems::ROTATION_DPS];
    let mut all = Vec::new();
    // Every gem at the place the shortlist itself would try it (its
    // most promising), as the window's ranking would if it had no cut.
    for (rank, (ci, ti)) in info.rotation_shortlist(usize::MAX).into_iter().enumerate() {
        let c = &info.candidates[ci];
        if c.level_required
            .is_some_and(|l| l > info.level.unwrap_or(100))
        {
            continue;
        }
        let place = GemPlace {
            group: at.group,
            target: c.tries[ti].target,
            gem: c.name.clone(),
        };
        let w = calc
            .work_rotation_with(&b, &rotation, main, Some(&place))
            .unwrap();
        if let Some(r) = w.result {
            all.push((ci, ti, r.dps, rank));
        }
    }
    all.sort_by(|a, b| b.2.total_cmp(&a.2));
    println!("rotation DPS now {base:.1}");
    for (ci, ti, d, rank) in all.iter().take(15) {
        let c = &info.candidates[*ci];
        println!(
            "{:>7.1} ({:+.1}%) {} {} promise rank {} shortlisted={}",
            d,
            (d / base - 1.0) * 100.0,
            c.name,
            info.place_text(c.tries[*ti].target),
            rank + 1,
            shortlist.iter().any(|(x, _)| x == ci)
        );
    }
    let (best_c, _, best, _) = all[0];
    let listed: Vec<&str> = shortlist
        .iter()
        .map(|(c, _)| info.candidates[*c].name.as_str())
        .collect();
    println!("shortlist: {listed:?}");
    assert!(
        shortlist.iter().any(|(c, _)| *c == best_c),
        "the best gem over the rotation, {} ({best:.1} vs {base:.1} now), was never worked out: {listed:?}",
        info.candidates[best_c].name
    );
    // The ten best over the rotation are all worked out (Acute
    // Affliction, 9th, was left out with the shortlist at 12).
    let missed: Vec<&str> = all
        .iter()
        .take(10)
        .filter(|(c, ..)| !shortlist.iter().any(|(x, _)| x == c))
        .map(|(c, ..)| info.candidates[*c].name.as_str())
        .collect();
    assert!(
        missed.is_empty(),
        "among the ten best, never worked out: {missed:?}"
    );
}

/// The rotation sets Ambushing (and Necrotic Poison, by Viper's Bite)
/// step by step itself; a step not Ambushing must not be worked out as
/// Ambushing because the build's Configuration has "Are you Ambushing?"
/// ticked (as an ambush build's sidebar would), nor every poison
/// Necrotic because "Are your Poisons Necrotic (Viper's Bite)?" is.
/// The same rotation must come to the same DPS either way.
#[test]
#[ignore]
fn audit_the_rotation_doesnt_take_the_builds_ambushing_or_necrotic_setting() {
    let (mut calc, b, _keep) = audit_calc();
    let main = b.skill_named("Viper Strike");
    let rotation = audit_rotation(&["Shroud", "Viper Strike", "Viper Strike+x4", "Viper's Bite"]);
    let dps = |calc: &mut Calc| {
        let w = calc.work_rotation(&b, &rotation, main).unwrap();
        let r = w.result.unwrap();
        for s in &r.steps {
            println!(
                "  {:<50} hit/use {:>8.1}  under {:?}",
                s.label, s.hit, s.conditions
            );
        }
        r.dps
    };
    let plain = dps(&mut calc);
    println!("as saved: {plain:.1}");
    let mut failures = Vec::new();
    for var in ["conditionAmbushing", "necroticFromVipersBite"] {
        calc.edit(
            &pricer_core::pob::Change::Config {
                var: var.into(),
                value: Some(true.into()),
            },
            main,
        )
        .unwrap();
        let with = dps(&mut calc);
        println!(
            "{var} ticked: {with:.1} ({:+.1}%)",
            (with / plain - 1.0) * 100.0
        );
        if (with - plain).abs() > 1e-6 * plain {
            failures.push(format!("{var}: {plain:.1} -> {with:.1}"));
        }
        calc.edit(
            &pricer_core::pob::Change::Config {
                var: var.into(),
                value: None,
            },
            main,
        )
        .unwrap();
    }
    assert!(
        failures.is_empty(),
        "the build's setting changed the rotation: {failures:?}"
    );
}

/// Viper's Bite's serpent inflicts Necrotic Poison: no stack limit.
/// PoB 0.27 handles that itself (its StacksMax is math.huge, so its
/// StackPotential, stacks / max, is 0), and the rotation threw the
/// serpent's poison away (Ches's long search, 2026-12-20: the serpent's
/// ailment DPS 1,117 -> 0.12 on 0.27). On any PoB, the serpent's step
/// must carry its poison. Run on PoB 0.27 or later, with Ches's build.
#[test]
#[ignore]
fn audit_the_rotation_keeps_necrotic_poison_with_no_limit() {
    let (mut calc, b, _keep) = audit_calc();
    let main = b.skill_named("Viper Strike");
    let rotation = audit_rotation(&["Shroud", "Viper Strike", "Pestilent Volley", "Viper's Bite"]);
    let w = calc.work_rotation(&b, &rotation, main).unwrap();
    let r = w.result.unwrap();
    for s in &r.steps {
        println!(
            "  {:<40} hit {:>8.1} ailment {:>8.1}",
            s.label, s.hit_dps, s.ailment_dps
        );
    }
    // The serpent's own row (the bite's own hit carries next to no
    // poison on any PoB, by design).
    let bite = r
        .steps
        .iter()
        .find(|s| s.label.contains("its serpent"))
        .expect("a step for Viper's Bite's serpent");
    assert!(
        bite.ailment_dps > bite.hit_dps,
        "the serpent's poison is lost: {} ailment vs {} hit",
        bite.ailment_dps,
        bite.hit_dps
    );
}

/// The optimizer's answer is a list of edits, and its "after" numbers
/// are what it says they make. Spending the build's spare points (the
/// window's default) on the passive tree only, the edits put in the
/// plan must come to the same damage and life the answer shows.
#[test]
#[ignore]
fn audit_the_optimizers_passives_make_what_it_says() {
    use pricer_core::optimize::OptimizeRequest;
    let (mut calc, b, _keep) = audit_calc();
    let main = b.skill_named("Viper Strike");
    let facts = calc.optimize_facts(main).unwrap();
    let goal = std::env::var("POE2_PRICER_AUDIT_GOAL").unwrap_or("damage".into());
    let ask = OptimizeRequest {
        goal,
        gems: false,
        items: false,
        points: facts.spare_points.unwrap_or(0),
        ..OptimizeRequest::default()
    };
    let info = calc.optimize(&ask, main, &mut |_| {}).unwrap();
    for m in &info.moves {
        println!("{} {} {}", m.kind, m.text, m.gain);
    }
    let after = info.after.clone().unwrap();
    let mut last = None;
    for change in info.changes() {
        last = Some(calc.edit(&change, main).unwrap());
    }
    let planned = last.expect("some move").build;
    println!(
        "answer: dps {:?} life {:?} | edits make: dps {:?} life {:?}",
        after.dps, after.life, planned.dps, planned.life
    );
    let same = |a: Option<f64>, b: Option<f64>| match (a, b) {
        (Some(a), Some(b)) => (a - b).abs() <= 1e-6 * a.abs().max(1.0),
        (a, b) => a == b,
    };
    assert!(
        same(after.dps, planned.dps) && same(after.life, planned.life),
        "the answer says dps {:?} life {:?}; its edits make dps {:?} life {:?}",
        after.dps,
        after.life,
        planned.dps,
        planned.life
    );
}

/// The gem planner says how each gem changes the group's own
/// skill. Once another skill is "included in Full DPS" (PoB's Skills
/// tab), the planner tells Viper Strike's gems by the build's Full DPS,
/// which Viper Strike isn't part of: every gem reads +0% and its
/// supports add nothing. Some gem must still change Viper Strike's
/// damage, as it does with nothing in Full DPS.
#[test]
#[ignore]
fn audit_the_gem_planner_tells_the_skills_own_damage_with_full_dps_on_elsewhere() {
    let (mut calc, b, _keep) = audit_calc();
    let vs = b.skill_named("Viper Strike").unwrap();
    let bite = b.skill_named("Viper's Bite").unwrap();
    let moved = |i: &pricer_core::gems::GemsInfo| {
        let base = i.build.dps.unwrap_or(0.0);
        i.candidates
            .iter()
            .flat_map(|c| &c.tries)
            .filter(|t| {
                t.outcome
                    .dps_after
                    .is_some_and(|d| (d - base).abs() > 1e-6 * base)
            })
            .count()
    };
    let plain = calc.gems(Some(vs), Some(vs.group)).unwrap();
    println!(
        "as saved: {:?} {:?}, {} tries change it",
        plain.build.dps_stat,
        plain.build.dps,
        moved(&plain)
    );
    calc.edit(
        &pricer_core::pob::Change::Group {
            group: bite.group,
            enabled: None,
            full_dps: Some(true),
            label: None,
            weapon_sets: None,
        },
        Some(vs),
    )
    .unwrap();
    let full = calc.gems(Some(vs), Some(vs.group)).unwrap();
    println!(
        "Viper's Bite in Full DPS: {:?} {:?} for {:?}, {} tries change it",
        full.build.dps_stat,
        full.build.dps,
        full.build.skill,
        moved(&full)
    );
    assert!(
        moved(&full) > 0,
        "every gem reads +0% for Viper Strike once Viper's Bite is in Full DPS (told by {:?} = {:?})",
        full.build.dps_stat,
        full.build.dps
    );
}

/// Ches chose (2026-12-18) that an attack PoB shows by its average hit
/// (Viper Strike) is told by damage per second, so attack speed counts:
/// told per hit, Rapid Attacks II's place read -3.8% with it off
/// (1,179 -> 1,135) though the hit DPS falls 15%. Now the skill's
/// number is AttackDPS (hit DPS plus PoB's poison DPS) and turning
/// Rapid Attacks II off costs more than 5% of it.
#[test]
#[ignore]
fn an_attack_is_told_by_its_damage_per_second() {
    let (mut calc, b, _keep) = audit_calc();
    let vs = b.skill_named("Viper Strike").unwrap();
    let info = calc.gems(Some(vs), Some(vs.group)).unwrap();
    let base = info.build.dps.unwrap_or(0.0);
    let rapid = info
        .supports
        .iter()
        .find(|s| s.name == "Rapid Attacks II")
        .and_then(|s| s.without.as_ref())
        .and_then(|w| w.dps_after)
        .expect("Rapid Attacks II on Viper Strike, turned off");
    println!(
        "{:?} {base:.1}; Rapid Attacks II off: {rapid:.1} ({:+.1}%)",
        info.build.dps_stat,
        (rapid / base - 1.0) * 100.0
    );
    assert_eq!(info.build.dps_stat.as_deref(), Some("AttackDPS"));
    assert!(rapid < 0.95 * base, "{rapid} vs {base}");
}

/// Whatever is ticked, on any build: the edits an optimizer's answer puts
/// in the plan make the numbers the answer shows (audit, 2026-12-26). One
/// kind of change each, then all of them, on the build named by
/// POE2_PRICER_AUDIT_BUILD (POE2_PRICER_AUDIT_SKILL: another skill than
/// its main one; POE2_PRICER_AUDIT_KIND: one kind alone).
#[test]
#[ignore]
fn audit_every_kind_of_change_makes_what_it_says() {
    use pricer_core::optimize::OptimizeRequest;
    let (mut calc, b, _keep) = audit_calc();
    let build = std::path::PathBuf::from(std::env::var("POE2_PRICER_AUDIT_BUILD").unwrap());
    let main = std::env::var("POE2_PRICER_AUDIT_SKILL")
        .ok()
        .and_then(|s| b.skill_named(&s))
        .or(b.main);
    let seconds: u32 = std::env::var("POE2_PRICER_AUDIT_SECONDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(15);
    let none = OptimizeRequest {
        gems: false,
        items: false,
        rares: false,
        anoints: false,
        jewels: false,
        socketables: false,
        flasks: false,
        passives: false,
        balance: Some(0.5),
        seconds,
        ..OptimizeRequest::default()
    };
    let mut asks: Vec<(&str, OptimizeRequest)> = Vec::new();
    let mut add = |name: &'static str, set: &dyn Fn(&mut OptimizeRequest)| {
        let mut ask = none.clone();
        set(&mut ask);
        asks.push((name, ask));
    };
    add("gems", &|a| a.gems = true);
    add("uniques", &|a| a.items = true);
    add("crafted rares", &|a| {
        a.rares = true;
        a.rares_from = pricer_core::optimize::RareSource::Craft;
    });
    add("jewels", &|a| a.jewels = true);
    add("socketables", &|a| a.socketables = true);
    add("flasks", &|a| a.flasks = true);
    add("passives", &|a| {
        a.passives = true;
        a.points = 5;
        a.respec = 8;
    });
    add("life regen", &|a| {
        a.passives = true;
        a.points = 5;
        a.items = true;
        a.recovery = Some(10.0);
    });
    add("everything", &|a| {
        a.gems = true;
        a.items = true;
        a.jewels = true;
        a.socketables = true;
        a.flasks = true;
        a.passives = true;
        a.points = 5;
        a.respec = 8;
    });
    // One kind alone, to look into it.
    if let Ok(only) = std::env::var("POE2_PRICER_AUDIT_KIND") {
        asks.retain(|(name, _)| *name == only);
    }
    let near = |a: Option<f64>, b: Option<f64>| match (a, b) {
        (Some(a), Some(b)) => (a - b).abs() <= 1e-4 * a.abs().max(1.0),
        (a, b) => a == b,
    };
    // Edits kept in memory only: each kind starts from the build itself.
    calc.scratch();
    let mut wrong = Vec::new();
    for (name, ask) in asks {
        let info = match calc.optimize(&ask, main, &mut |_| {}) {
            Ok(info) => info,
            Err(e) => {
                wrong.push(format!("{name}: {e:#}"));
                continue;
            }
        };
        let after = info.after.clone().unwrap();
        println!(
            "== {name}: {} moves, score {:?} -> {}",
            info.moves.len(),
            info.before.as_ref().map(|b| b.score),
            after.score
        );
        let mut last = None;
        for m in &info.moves {
            println!("   {} | {}", m.text, m.gain);
        }
        // (Not one a move: the passives go in as one tree.)
        for change in info.changes() {
            match calc.edit(&change, main) {
                Ok(e) => last = Some(e.build),
                Err(e) => wrong.push(format!("{name}: {change:?}: {e:#}")),
            }
        }
        if let Some(p) = last {
            for (what, a, b) in [
                ("dps", after.dps, p.dps),
                ("life", after.life, p.life),
                ("es", after.energy_shield, p.energy_shield),
                ("ehp", after.ehp, p.ehp),
            ] {
                if !near(a, b) {
                    wrong.push(format!("{name}: {what} said {a:?}, the plan makes {b:?}"));
                }
            }
        }
        calc.reload(&build).unwrap();
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}
