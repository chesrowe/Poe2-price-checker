//! The numbers PoB gives the skill rotation, against a clone of Path of
//! Building.

use super::*;

/// A skill rotation with a step locked to weapon set 2, searched over
/// both weapon sets: each step is worked out in the set its skill is
/// used in, as the Skill rotation window works it out. The search
/// worked every step out in weapon set 1, so set 2's skill, which
/// set 1 doesn't have, came out as dealing nothing (or with set 1's
/// weapon), and the search started from a rotation that wasn't the
/// window's.
#[test]
#[ignore]
fn a_rotation_step_locked_to_weapon_set_2_is_worked_out_in_set_2() {
    use pricer_core::optimize::{OptimizeRequest, ROTATION_GOAL, WeaponSets};
    use pricer_core::rotation::{Rotation, Step};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = set_locked_fixture(cache.path());
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    let b = calc.load(&build).unwrap().clone();
    let set1 = b.skill_named("Fragmentation Rounds");
    let set2 = b.skill_named("High Velocity Rounds").unwrap();
    let rotation = Rotation {
        steps: vec![
            Step::new("Fragmentation Rounds"),
            Step::new("High Velocity Rounds"),
        ],
        ..Rotation::default()
    };
    let window = calc.work_rotation(&b, &rotation, set1).unwrap();
    let window_dps = window.result.as_ref().unwrap().dps;
    // Set 2's step does deal damage, in set 2.
    let hv_alone = Rotation {
        steps: vec![Step::new("High Velocity Rounds")],
        ..Rotation::default()
    };
    let hv = calc.work_rotation(&b, &hv_alone, set1).unwrap();
    assert!(hv.result.as_ref().unwrap().dps > 0.0, "{:?}", hv.problem);
    let ask = OptimizeRequest {
        goal: ROTATION_GOAL.into(),
        gems: false,
        items: false,
        rares: false,
        anoints: false,
        jewels: false,
        socketables: false,
        flasks: false,
        points: 0,
        respec: 0,
        rotation: Some(rotation.clone()),
        weapon_sets: Some(WeaponSets {
            skill: "High Velocity Rounds".into(),
            main: Some(set2),
            goal: "damage".into(),
            weight: 0.5,
        }),
        ..OptimizeRequest::default()
    };
    let info = calc.optimize(&ask, set1, &mut |_| {}).unwrap();
    let before = info.before.as_ref().unwrap().score;
    assert!(
        (before - window_dps).abs() <= 1e-3 * window_dps,
        "the search's rotation {before} vs the window's {window_dps}"
    );
    // Set 2's skill picked as set 1's: refused, saying which set the
    // skill is in and what to pick instead.
    let wrong = OptimizeRequest {
        goal: "damage".into(),
        rotation: None,
        ..ask.clone()
    };
    let e = calc.optimize(&wrong, Some(set2), &mut |_| {}).unwrap_err();
    assert!(
        format!("{e:#}").contains("High Velocity Rounds is used in weapon set 2 only"),
        "{e:#}"
    );
}

/// A step's own distance to the enemy is the Configuration's for that step
/// alone: at 7 metres it's what the whole build at 7 metres gives it, the
/// other step stays where the build has it, and the build's own setting is
/// back afterwards. Longshot on the skill makes the distance count.
#[test]
#[ignore]
fn a_rotation_step_has_its_own_distance() {
    use pricer_core::rotation::{ENEMY_DISTANCE, Rotation, Step};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let mut calc = Calc::start(&pob, cache.path()).unwrap();
    calc.load(&build).unwrap();
    let longshot = Change::AddGem {
        group: calc.gems(None, None).unwrap().group.unwrap(),
        name: "Longshot II".into(),
        replace: None,
    };
    let b = calc.edit(&longshot, None).unwrap().build;
    let rotation = |distance| Rotation {
        steps: vec![
            Step {
                distance,
                ..Step::new("Fragmentation Rounds")
            },
            Step::new("High Velocity Rounds"),
        ],
        ..Rotation::default()
    };
    // Each step's hit, as first asked.
    let hits = |calc: &mut Calc, b: &CalcBuild, distance| -> Vec<f64> {
        let w = calc.work_rotation(b, &rotation(distance), None).unwrap();
        assert!(w.unknown_settings.is_empty(), "{:?}", w.unknown_settings);
        w.numbers
            .iter()
            .map(|n| n.variants[0].hit.unwrap())
            .collect()
    };
    let near = hits(&mut calc, &b, None);
    let far = hits(&mut calc, &b, Some(7.0));
    let again = hits(&mut calc, &b, None);
    assert_eq!(near, again, "the build's own distance is put back");
    assert!(far[0] != near[0], "{far:?} {near:?}");
    assert_eq!(far[1], near[1], "the other step stays");
    let all = Change::Config {
        var: ENEMY_DISTANCE.into(),
        value: Some(json!(70)),
    };
    let b = calc.edit(&all, None).unwrap().build;
    let whole = hits(&mut calc, &b, None);
    assert!((whole[0] / far[0] - 1.0).abs() < 1e-9, "{whole:?} {far:?}");
    // And a step's own wins over the build's.
    let close = hits(&mut calc, &b, Some(2.0));
    assert!(
        (close[0] / near[0] - 1.0).abs() < 1e-9,
        "{close:?} {near:?}"
    );
}

/// The glory patch. Zerphi's Infamy needs 50 Glory and builds it only
/// from Life spent on skills. PoB has no Glory, so it scored the gem's
/// 50% more damage as if the skill could always be used: on Ches's
/// Viper Strike (a Mana cost) the gem list and the optimizer put it
/// first (2026-12-18). With the patch, a skill that spends no Life
/// never has the Glory: no damage. Glory from the other skills (the option) lets Zerphi's skill
/// be used that often. With the patch off, PoB's own number is back.
#[test]
#[ignore]
fn glory_limits_how_often_a_glory_skill_is_used() {
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let with_gem = |off: &[&str], gem: &str, other: Option<f64>| {
        set_patches_off(&off.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        let b = calc.load(&build).unwrap().clone();
        // The fixture's main skill, Fragmentation Rounds, costs Mana.
        let gems = calc.gems(None, None).unwrap();
        let c = gems
            .candidates
            .iter()
            .find(|c| c.name == gem)
            .unwrap_or_else(|| panic!("{gem} not tried"));
        let place = c.tries[0].target;
        let mut e = calc
            .edit(
                &Change::AddGem {
                    group: gems.group.unwrap(),
                    name: gem.into(),
                    replace: (Some(place) != gems.new_socket).then_some(place),
                },
                None,
            )
            .unwrap();
        if let Some(v) = other {
            e = calc
                .edit(
                    &Change::Config {
                        var: "gloryFromOtherSkills".into(),
                        value: Some(json!(v)),
                    },
                    None,
                )
                .unwrap();
        }
        (b.dps.unwrap(), e.build.dps.unwrap_or(0.0))
    };
    let (base, pob_zerphi) = with_gem(&["glory"], "Zerphi's Infamy", None);
    let (_, zerphi) = with_gem(&[], "Zerphi's Infamy", None);
    let (_, fed) = with_gem(&[], "Zerphi's Infamy", Some(25.0));
    set_patches_off(&[]);
    println!(
        "base {base:.1}; Zerphi's PoB {pob_zerphi:.1}, patched {zerphi:.4}, fed 25/s {fed:.1}"
    );
    assert!(pob_zerphi > 0.5 * base, "{pob_zerphi} vs {base}");
    assert!(zerphi < 0.001 * base, "Zerphi's on a Mana skill: {zerphi}");
    // 25 Glory a second, 50 a use: half a use a second, far below the
    // skill's own speed.
    assert!(fed > 0.0 && fed < pob_zerphi, "{fed} vs {pob_zerphi}");
    // The rotation: Zerphi's skill beside one that also costs Mana is
    // never used (nothing builds its Glory), and the rotation says so.
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, cache.path()).unwrap();
    calc.load(&build).unwrap();
    let gems = calc.gems(None, None).unwrap();
    let place = gems
        .candidates
        .iter()
        .find(|c| c.name == "Zerphi's Infamy")
        .unwrap()
        .tries[0]
        .target;
    let e = calc
        .edit(
            &Change::AddGem {
                group: gems.group.unwrap(),
                name: "Zerphi's Infamy".into(),
                replace: (Some(place) != gems.new_socket).then_some(place),
            },
            None,
        )
        .unwrap();
    use pricer_core::rotation::{Rotation, Step};
    let rot = Rotation {
        steps: vec![
            Step::new("Fragmentation Rounds"),
            Step::new("High Velocity Rounds"),
        ],
        ..Rotation::default()
    };
    let worked = calc.work_rotation(&e.build, &rot, None).unwrap();
    let r = worked.result.expect("a result");
    println!("{:?}", r.notes);
    assert!(
        r.notes
            .iter()
            .any(|n| n.starts_with("Fragmentation Rounds was left out")),
        "{:?}",
        r.notes
    );
}

/// Bursting Plague (the plague patch): Viper Strike with the support
/// tells the rotation its poisons build Plague (100%, up to 20% of
/// life), and the support's Plague Burst comes as damage for one
/// Plague, worked out at 20% of a normal monster's life or at the
/// Plague the step asks for; every answer has that life.
#[test]
#[ignore = "needs a PathOfBuilding-PoE2 clone in POE2_PRICER_POB_DIR"]
fn a_copy_of_pobs_source_gives_the_rotation_bursting_plague() {
    use pricer_core::rotation::{PLAGUE_BURST, PLAGUE_STORED, Settings, StepAsk};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let dagger = "Rarity: NORMAL\nGlass Shank\n--------\nItem Level: 80\n";
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, cache.path()).unwrap();
    calc.load(&build).unwrap();
    calc.edit(
        &Change::Equip {
            slot: "Weapon 1".into(),
            item: dagger.into(),
        },
        None,
    )
    .unwrap();
    calc.edit(
        &Change::AddGem {
            group: 0,
            name: "Viper Strike".into(),
            replace: None,
        },
        None,
    )
    .unwrap();
    let b = calc.config(None).unwrap().build;
    let strike = b.skill_named("Viper Strike").expect("Viper Strike");
    assert!(b.skill_named(PLAGUE_BURST).is_none());
    calc.edit(
        &Change::AddGem {
            group: strike.group,
            name: "Bursting Plague".into(),
            replace: None,
        },
        None,
    )
    .unwrap();
    let b = calc.config(None).unwrap().build;
    let burst = b
        .skill_named(PLAGUE_BURST)
        .unwrap_or_else(|| panic!("no Plague Burst in {:?}", b.skills));
    assert_eq!(burst.group, strike.group);
    let mut at_1000 = Settings::new();
    at_1000.insert(PLAGUE_STORED.into(), json!(1000));
    let answer = calc
        .rotation(
            &[
                StepAsk {
                    group: strike.group,
                    active: strike.active,
                    part: None,
                    variants: vec![Settings::new()],
                },
                StepAsk {
                    group: burst.group,
                    active: burst.active,
                    part: None,
                    variants: vec![Settings::new(), at_1000],
                },
            ],
            None,
            None,
        )
        .unwrap();
    let vs = &answer.steps[0].variants[0];
    let plague = vs.plague.as_ref().expect("Viper Strike's plague facts");
    assert!((plague.share - 1.0).abs() < 1e-9, "{plague:?}");
    assert!((plague.cap - 0.2).abs() < 1e-9, "{plague:?}");
    let life = vs.enemy_life.expect("the enemy's life");
    assert!(life > 10.0, "{life}");
    let pb = &answer.steps[1].variants;
    let per = pb[0].plague_burst.expect("Plague Burst's damage a Plague");
    let per_1000 = pb[1].plague_burst.expect("at 1000 Plague");
    // The build's physical modifiers, its crits and the enemy's armour
    // move it from 1, not by orders of magnitude.
    assert!(per > 0.2 && per < 20.0, "{per}");
    assert!(per_1000 > 0.2 && per_1000 < 20.0, "{per_1000}");
    // Its hit isn't the step's own: the rotation makes it of Plague.
    assert!(pb[0].hit.unwrap_or(0.0) == 0.0, "{:?}", pb[0].hit);
    eprintln!("life {life}, burst per Plague {per} (at 20%), {per_1000} (at 1000)");
    // The whole rotation, Viper Strike on a pack of 5 that dies: the
    // enemies are killed, some burst, and the burst has its row.
    use pricer_core::rotation::{Rotation, Step};
    let rotation = Rotation {
        steps: vec![Step::new("Viper Strike")],
        pack: 5,
        kills: true,
        // Low enough for the fixture's Viper Strike to kill.
        enemy_life: Some(2000.0),
        ..Rotation::default()
    };
    let worked = calc.work_rotation(&b, &rotation, None).unwrap();
    let r = worked
        .result
        .unwrap_or_else(|| panic!("{:?}", worked.problem));
    let k = r.kills.clone().expect("kills");
    eprintln!("{k:?}\n{:#?}", r.steps);
    assert!(k.killed_per_second > 0.0, "{k:?}");
    assert!(k.bursts_per_pack.unwrap_or(0.0) > 0.0, "{k:?}");
    assert!(
        r.steps
            .iter()
            .any(|s| s.name == PLAGUE_BURST && s.pack_dps > 0.0)
    );
}

/// Darkness for the skill rotation (the darkness patch, Ches asked
/// 2026-12-20): the pool's facts come with each step's numbers (the
/// maximum with "+N to Maximum Darkness", Dark Fortune's regeneration,
/// Dark Torture's cost, Conceal's gain), and Dark Torture's "30% less effect of
/// Darkness" makes an Ambushing hit's 30 Darkness 42% more instead of
/// 60%: its rotation numbers fall by 1.42 / 1.6. "Darkness expended by
/// the hit" set to 0 leaves no Darkness more damage at all.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_tells_the_rotation_its_darkness() {
    use pricer_core::pob::CustomModGroup;
    use pricer_core::rotation::{Settings, StepAsk, StepNumbers};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let dagger = "Rarity: NORMAL\nGlass Shank\n--------\nItem Level: 80\n";
    // Viper Strike's numbers (with Dark Torture or not) under these
    // Darkness settings, Ambushing.
    let run = |torture: bool, expended: &[i64]| -> Vec<StepNumbers> {
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&build).unwrap();
        calc.edit(
            &Change::Equip {
                slot: "Weapon 1".into(),
                item: dagger.into(),
            },
            None,
        )
        .unwrap();
        calc.edit(
            &Change::CustomMods {
                groups: vec![CustomModGroup {
                    title: "Darkness".into(),
                    enabled: true,
                    text: "Regenerate 3 Darkness per second\n+5 to Maximum Darkness".into(),
                }],
            },
            None,
        )
        .unwrap();
        // Viper Strike in a group of its own (group 0: a new one),
        // Dark Torture put in that group.
        calc.edit(
            &Change::AddGem {
                group: 0,
                name: "Viper Strike".into(),
                replace: None,
            },
            None,
        )
        .unwrap();
        let b = calc.config(None).unwrap().build;
        let at = b.skill_named("Viper Strike").expect("Viper Strike");
        if torture {
            calc.edit(
                &Change::AddGem {
                    group: at.group,
                    name: "Dark Torture".into(),
                    replace: None,
                },
                None,
            )
            .unwrap();
        }
        let variants = expended
            .iter()
            .map(|d| {
                let mut s = Settings::new();
                s.insert("conditionAmbushing".into(), json!(true));
                s.insert("darknessExpended".into(), json!(d));
                s
            })
            .collect();
        let answer = calc
            .rotation(
                &[StepAsk {
                    group: at.group,
                    active: at.active,
                    part: None,
                    variants,
                }],
                None,
                None,
            )
            .unwrap();
        // Shroud with Conceal: 10 Darkness on entering Stealth.
        calc.edit(
            &Change::AddGem {
                group: 0,
                name: "Shroud".into(),
                replace: None,
            },
            None,
        )
        .unwrap();
        let b = calc.config(None).unwrap().build;
        let shroud = b.skill_named("Shroud").expect("Shroud");
        calc.edit(
            &Change::AddGem {
                group: shroud.group,
                name: "Conceal".into(),
                replace: None,
            },
            None,
        )
        .unwrap();
        let concealed = calc
            .rotation(
                &[StepAsk {
                    group: shroud.group,
                    active: shroud.active,
                    part: None,
                    variants: vec![Settings::new()],
                }],
                None,
                None,
            )
            .unwrap();
        let d = concealed.steps[0].variants[0].darkness.clone();
        assert_eq!(d.map(|d| d.on_stealth), Some(10.0), "Conceal");
        answer.steps[0].variants.clone()
    };
    let plain = run(false, &[0, 30]);
    let torture = run(true, &[0, 30]);
    let facts = plain[0]
        .darkness
        .clone()
        .expect("the darkness patch's facts");
    println!("{facts:?} / {:?}", torture[0].darkness);
    assert_eq!(facts.max, 35.0);
    assert_eq!(facts.regen, 3.0);
    assert_eq!(facts.cost, None);
    assert_eq!(
        torture[0].darkness.as_ref().and_then(|d| d.cost),
        Some(30.0)
    );
    let hit = |n: &StepNumbers| n.hit.unwrap_or(0.0);
    // No Darkness expended: the gem changes nothing.
    assert!(
        (hit(&torture[0]) / hit(&plain[0]) - 1.0).abs() < 1e-6,
        "{} vs {}",
        hit(&torture[0]),
        hit(&plain[0])
    );
    // 30 expended: 60% more plain, 42% with Dark Torture (before the
    // enemy's armour, which takes a little more off bigger hits).
    let more_plain = hit(&plain[1]) / hit(&plain[0]);
    let more_torture = hit(&torture[1]) / hit(&torture[0]);
    println!("30 Darkness: x{more_plain:.3} plain, x{more_torture:.3} with Dark Torture");
    assert!(more_plain > 1.45 && more_plain < 1.61, "{more_plain}");
    assert!(more_torture > 1.3 && more_torture < 1.43, "{more_torture}");
    assert!(more_torture < more_plain - 0.1);
}

/// (Ches, 2026-12-20: "an option to have the increases and the power
/// highlighting from the rotation") Next passives ranked by the skill
/// rotation: the base is the rotation's DPS as `work_rotation` gives
/// it, and each notable within reach has its rotation DPS (small ones
/// only when asked); without the rotation, none.
#[test]
#[ignore]
fn a_copy_of_pobs_source_ranks_passives_by_the_skill_rotation() {
    use pricer_core::passives::{RankBy, ranked};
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
    let base = calc
        .work_rotation(&b, &rotation, None)
        .unwrap()
        .result
        .unwrap()
        .dps;
    let plain = calc.passives(3, None).unwrap();
    assert!(!plain.has_rotation());
    // Six points: the fixture's nearest notables.
    let info = calc
        .passives_with(6, None, Some((&rotation, SmallRotation::No)))
        .unwrap();
    assert!(info.nodes.iter().any(|n| n.kind == "Notable"));
    assert_eq!(info.rotation_problem, None);
    let got = info.rotation_base.unwrap();
    assert!((got - base).abs() <= 1e-6 * base, "{got} vs {base}");
    assert!(
        info.nodes
            .iter()
            .filter(|n| n.kind != "Normal")
            .all(|n| n.rotation_after.is_some())
    );
    assert!(
        info.nodes
            .iter()
            .filter(|n| n.kind == "Normal")
            .all(|n| n.rotation_after.is_none())
    );
    let list = ranked(&info, &RankBy::Rotation, false);
    assert!(!list.is_empty(), "no notable adds to the rotation");
    println!(
        "rotation {base:.1}; best {} {:+.2}% a point",
        list[0].name,
        info.rank(list[0], &RankBy::Rotation)
    );
    // Small passives too when asked.
    let small = calc
        .passives_with(1, None, Some((&rotation, SmallRotation::WithWay)))
        .unwrap();
    assert!(small.rotation_small);
    assert!(small.nodes.iter().all(|n| n.rotation_after.is_some()));
    // For the tree's glow: what every passive adds itself, without the
    // slower way to the small ones. A passive's own numbers are those
    // of the passive alone, so runs of small ones with the same words
    // (kept by them in the helper) come out the same.
    // Eight points: within six, every notable the fixture reaches that
    // is worth its way also adds something itself.
    let glow = calc
        .passives_with(8, None, Some((&rotation, SmallRotation::Own)))
        .unwrap();
    assert!(glow.rotation_small_own && !glow.rotation_small);
    let mut by_words = std::collections::HashMap::new();
    for n in &glow.nodes {
        let own = match n.points {
            1 => n.rotation_after,
            _ => n.own.as_ref().and_then(|o| o.rotation_after),
        };
        let own = own.unwrap_or_else(|| panic!("{} has no rotation of its own", n.name));
        let first = *by_words.entry((&n.kind, &n.stats)).or_insert(own);
        assert!((first - own).abs() <= 1e-6 * base, "{}", n.name);
        assert!(n.points == 1 || n.kind != "Normal" || n.rotation_after.is_none());
    }
    // Some far notable or keystone is only as good as its way: neither
    // lit nor listed.
    let lit = glow.own_gains(&RankBy::Rotation);
    assert!(!lit.is_empty());
    let listed = ranked(&glow, &RankBy::Rotation, false);
    let useless: Vec<_> = glow
        .nodes
        .iter()
        .filter(|n| n.kind != "Normal" && glow.rank(n, &RankBy::Rotation) > 0.0)
        .filter(|n| !lit.contains_key(&(n.id.unwrap() as u32)))
        .collect();
    assert!(!useless.is_empty(), "the fixture has no such passive");
    assert!(useless.iter().all(|n| listed.iter().all(|l| l.id != n.id)));
    println!("lit {}, left out {}", lit.len(), useless.len());
    // The helper is still in step after the passives' asks: another
    // ask answers.
    assert!(calc.passives(1, None).is_ok());
}

/// (Ches, 2026-12-22: "the hover tooltips should show me THAT DPS not
/// some other DPS") A passive's tooltip tells the rotation the tree is
/// ranked by, in the same numbers as the list; taking an allocated one
/// back is the reverse of taking it; and PoB's guess of "crit
/// recently" for the list doesn't leak into the rotation.
#[test]
#[ignore]
fn a_copy_of_pobs_source_tells_a_passives_change_to_the_rotation() {
    use pricer_core::rotation::{Rotation, Step};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    calc.load(&build).unwrap();
    let rotation = Rotation {
        name: "Clear".into(),
        steps: vec![
            Step::new("High Velocity Rounds"),
            Step::new("Fragmentation Rounds"),
        ],
        ..Rotation::default()
    };
    let near = |a: f64, b: f64| (a - b).abs() <= 1e-6 * b.abs();
    let info = calc
        .passives_with(6, None, Some((&rotation, SmallRotation::No)))
        .unwrap();
    let base = info.rotation_base.unwrap();
    let far = info
        .nodes
        .iter()
        .find(|n| n.points > 1 && info.rotation_pct(n).is_some_and(|p| p > 0.5))
        .expect("a passive that helps the rotation");
    let id = far.id.unwrap() as u32;
    let change = calc.node_rotation(id, None, &rotation).unwrap();
    assert_eq!(change.problem, None);
    assert_eq!(change.name, "Clear");
    assert!(!change.taking_back && change.points == far.points);
    assert!(near(change.base, base), "{} vs {base}", change.base);
    let own = far.own.as_ref().unwrap().rotation_after.unwrap();
    assert!(near(change.after.unwrap(), own));
    assert!(near(change.with_way.unwrap(), far.rotation_after.unwrap()));
    // A tooltip is quick once the rotation is settled.
    let started = std::time::Instant::now();
    calc.node_rotation(id, None, &rotation).unwrap();
    println!("a tooltip's rotation: {:?}", started.elapsed());
    // The plan changes the build: settled anew, not the old numbers.
    calc.edit(
        &Change::Alloc {
            node: id,
            attribute: None,
            weapon_set: None,
        },
        None,
    )
    .unwrap();
    let back = calc.node_rotation(id, None, &rotation).unwrap();
    assert!(back.taking_back);
    assert!(near(back.base, far.rotation_after.unwrap()));
    assert!(back.after.unwrap() <= back.base);
    // A step the build has no skill for: said, not a wrong number.
    let gone = Rotation {
        steps: vec![Step::new("Not A Skill")],
        ..Rotation::default()
    };
    let change = calc.node_rotation(id, None, &gone).unwrap();
    assert!(change.problem.is_some() && change.after.is_none());
    // On a build that crits often the list guesses "crit recently" for
    // PoB's own numbers; the rotation's base stays the rotation's.
    calc.edit(
        &Change::CustomMods {
            groups: vec![pricer_core::pob::CustomModGroup {
                title: "Crits".into(),
                enabled: true,
                text: "+60% to Critical Hit Chance\n50% increased Damage if you've dealt a \
                       Critical Hit Recently"
                    .into(),
            }],
        },
        None,
    )
    .unwrap();
    let alone = calc.node_rotation(id, None, &rotation).unwrap().base;
    let info = calc
        .passives_with(1, None, Some((&rotation, SmallRotation::No)))
        .unwrap();
    assert!(info.crit_recently.as_ref().unwrap().assumed);
    let base = info.rotation_base.unwrap();
    assert!(near(base, alone), "{base} vs {alone}");
}

/// Ches asked (2026-12-22) whether Opening Blows are modelled: First
/// Approach ("Opening Blows deal 60% increased Damage") scored 0. With
/// enemies that die, PoB is asked for each step's hit as an Opening
/// Blow too, and the line counts on those alone, in the rotation and
/// in the quicker path the passives and the optimizer go by. A build
/// with no such line gets the same numbers for both, unasked
/// (driver.lua's `opening`).
#[test]
#[ignore]
fn a_copy_of_pobs_source_counts_opening_blows_by_the_enemies_life() {
    use pricer_core::rotation::{OPENING_BLOW, Rotation, Step, StepAnswer};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let b = calc.load(&build).unwrap().clone();
    let dying = Rotation {
        steps: vec![Step::new("High Velocity Rounds")],
        pack: 3,
        kills: true,
        ..Rotation::default()
    };
    let forever = Rotation {
        kills: false,
        ..dying.clone()
    };
    // Each step's hits: (as an Opening Blow, the same settings not).
    let twins = |numbers: &[StepAnswer]| -> Vec<(f64, f64)> {
        let mut out = Vec::new();
        for a in numbers {
            for (s, n) in a.asked.iter().zip(&a.variants) {
                if s.get(OPENING_BLOW) != Some(&true.into()) {
                    continue;
                }
                let mut plain = s.clone();
                plain.insert(OPENING_BLOW.into(), false.into());
                if let Some(k) = a.asked.iter().position(|o| *o == plain) {
                    out.push((n.hit.unwrap(), a.variants[k].hit.unwrap()));
                }
            }
        }
        out
    };
    let pack_dps = |calc: &mut Calc, r: &Rotation| {
        let w = calc.work_rotation(&b, r, None).unwrap();
        (w.result.unwrap().pack_dps, twins(&w.numbers))
    };
    let (before, same) = pack_dps(&mut calc, &dying);
    assert!(!same.is_empty(), "no hit was asked for both ways");
    assert!(same.iter().all(|(o, p)| o == p && *o > 0.0), "{same:?}");
    let (boss_before, none) = pack_dps(&mut calc, &forever);
    assert!(none.is_empty(), "an enemy that never dies: {none:?}");
    calc.edit(
        &Change::CustomMods {
            groups: vec![pricer_core::pob::CustomModGroup {
                title: "First Approach".into(),
                enabled: true,
                text: "Opening Blows deal 300% increased Damage".into(),
            }],
        },
        None,
    )
    .unwrap();
    let (after, apart) = pack_dps(&mut calc, &dying);
    assert!(apart.iter().any(|(o, p)| o > p), "{apart:?}");
    assert!(after > before, "{after} vs {before}");
    // Only the Opening Blows gained: the other hits are as they were.
    assert_eq!(apart[0].1, same[0].1);
    let (boss_after, _) = pack_dps(&mut calc, &forever);
    assert_eq!(boss_after, boss_before);
    // The passives' path works the same rotation out alike.
    let info = calc
        .passives_with(1, None, Some((&dying, SmallRotation::No)))
        .unwrap();
    assert_eq!(info.rotation_problem, None);
    let got = info.rotation_base.unwrap();
    assert!((got - after).abs() <= 1e-6 * after, "{got} vs {after}");
}

/// Escalating Toxins ("10% increased Poison Duration for each Poison
/// you have inflicted Recently, up to a maximum of 100%") was worth
/// nothing to a rotation: PoB's "# of Poisons applied Recently" stayed
/// at none (2026-12-23). Now PoB is told the rotation's own count, in
/// the rotation and in the quicker path the passives and the optimizer
/// go by. A build without such a line gets the same numbers whatever
/// the count (driver.lua's `heard`).
#[test]
#[ignore]
fn a_copy_of_pobs_source_counts_poisons_inflicted_recently() {
    use std::collections::BTreeMap;

    use pricer_core::rotation::{POISONS_RECENTLY, Rotation, Step, StepAnswer};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let b = calc.load(&build).unwrap().clone();
    let rotation = Rotation {
        steps: vec![Step::new("High Velocity Rounds")],
        ..Rotation::default()
    };
    let edit = |calc: &mut Calc, text: &str| {
        calc.edit(
            &Change::CustomMods {
                groups: vec![pricer_core::pob::CustomModGroup {
                    title: "Poison".into(),
                    enabled: true,
                    text: text.into(),
                }],
            },
            None,
        )
        .unwrap();
    };
    // The step's poison duration under each count PoB was asked for.
    let durations = |numbers: &[StepAnswer]| -> BTreeMap<i64, f64> {
        let a = &numbers[0];
        a.asked
            .iter()
            .zip(&a.variants)
            .filter_map(|(s, n)| {
                let p = n.ailments.iter().find(|a| a.kind == "Poison")?;
                Some((s.get(POISONS_RECENTLY)?.as_i64()?, p.duration))
            })
            .collect()
    };
    let worked = |calc: &mut Calc| {
        let w = calc.work_rotation(&b, &rotation, None).unwrap();
        let r = w.result.unwrap();
        assert!(r.missing.is_empty(), "{:?}", r.missing);
        (r.dps, durations(&w.numbers))
    };
    // Three Poisons a use, all counting: enough in 4 seconds.
    let poisons = "300% chance to Poison on Hit\nPoison you inflict is Necrotic";
    edit(&mut calc, poisons);
    let (before, same) = worked(&mut calc);
    assert!(same.len() > 1, "only asked for {same:?}");
    assert!(same.values().all(|d| *d == same[&0]), "{same:?}");
    edit(
        &mut calc,
        &format!(
            "{poisons}\n10% increased Poison Duration for each Poison you have \
             inflicted Recently, up to a maximum of 100%"
        ),
    );
    let (after, longer) = worked(&mut calc);
    for (count, d) in &longer {
        let want = longer[&0] * (1.0 + 0.1 * *count as f64);
        assert!((d - want).abs() <= 1e-6 * want, "{count}: {d} vs {want}");
    }
    assert!(after > before, "{after} vs {before}");
    // The passives' path works the same rotation out alike.
    let info = calc
        .passives_with(1, None, Some((&rotation, SmallRotation::No)))
        .unwrap();
    assert_eq!(info.rotation_problem, None);
    let got = info.rotation_base.unwrap();
    assert!((got - after).abs() <= 1e-6 * after, "{got} vs {after}");
}

/// Arakaali's Lust was worth nothing to a rotation: PoB's "# of Poisons
/// on enemy" stayed at none (Ches, 2026-12-24, told to drop it). Now
/// PoB is told the rotation's own count, and the gem suggestions work
/// the support out over the rotation though PoB's own numbers show no
/// gain from it.
#[test]
#[ignore]
fn a_copy_of_pobs_source_counts_poisons_on_the_enemy() {
    use pricer_core::gems::{GemPlace, ROTATION_SHORTLIST};
    use pricer_core::rotation::{POISONS_ON_ENEMY, Rotation, Step};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let b = calc.load(&build).unwrap().clone();
    let rotation = Rotation {
        steps: vec![Step::new("High Velocity Rounds")],
        ..Rotation::default()
    };
    calc.edit(
        &Change::CustomMods {
            groups: vec![pricer_core::pob::CustomModGroup {
                title: "Poison".into(),
                enabled: true,
                text: "300% chance to Poison on Hit\nTargets can be affected by +9 of your Poisons at the same time\n200% increased Poison Duration".into(),
            }],
        },
        None,
    )
    .unwrap();
    let main = b.skill_named("High Velocity Rounds");
    let mut info = calc.gems(main, None).unwrap();
    let lust = info
        .candidates
        .iter()
        .position(|c| c.name == "Arakaali's Lust")
        .expect("Arakaali's Lust supports any skill that hits");
    let place = GemPlace {
        group: info.group.unwrap(),
        target: info.new_socket.unwrap(),
        gem: "Arakaali's Lust".into(),
    };
    let mut hit_under = |with: Option<&GemPlace>| {
        let w = calc.work_rotation_with(&b, &rotation, main, with).unwrap();
        let a = &w.numbers[0];
        let hits: std::collections::BTreeMap<i64, f64> = a
            .asked
            .iter()
            .zip(&a.variants)
            .map(|(s, n)| (s[POISONS_ON_ENEMY].as_i64().unwrap(), n.hit.unwrap()))
            .collect();
        // What a use lands is its own, whatever is on the enemy: PoB
        // takes the same option for the Poisons the skill keeps up.
        let landed: Vec<f64> = a
            .variants
            .iter()
            .flat_map(|n| &n.ailments)
            .filter(|a| a.kind == "Poison")
            .map(|a| a.per_use)
            .collect();
        assert_eq!(landed.len(), a.variants.len());
        assert!(landed.iter().all(|p| *p == landed[0]), "{landed:?}");
        (w.result.unwrap().dps, hits)
    };
    let (before, plain) = hit_under(None);
    assert!(
        plain.len() > 1 && plain.values().all(|h| *h == plain[&0]),
        "{plain:?}"
    );
    let (after, more) = hit_under(Some(&place));
    println!("{before} -> {after}: {more:?}");
    for (count, hit) in &more {
        let want = more[&0] * (1.0 + 0.08 * (*count).min(5) as f64);
        // A little over: the enemy's armour takes less from a bigger hit.
        assert!(
            *hit >= 0.995 * want && *hit <= 1.08 * want,
            "{count}: {hit} vs {want}"
        );
    }
    assert!(after > 1.3 * before, "{after} vs {before}");
    // The passives' and the optimizer's quicker path counts them too.
    let passives = calc
        .passives_with(1, None, Some((&rotation, SmallRotation::No)))
        .unwrap();
    let got = passives.rotation_base.unwrap();
    assert!((got - before).abs() <= 1e-6 * before, "{got} vs {before}");
    assert!(
        info.rotation_shortlist(ROTATION_SHORTLIST)
            .iter()
            .any(|(c, _)| *c == lust)
    );
    calc.rotate_gems(&mut info, main, &b, &rotation);
    let best = info.candidates[lust]
        .tries
        .iter()
        .filter_map(|t| t.outcome.stats_after.get(pricer_core::gems::ROTATION_DPS))
        .fold(0.0, |a: f64, b| a.max(*b));
    assert!(best > 1.3 * before, "{best} vs {before}");
}

/// Gems whose whole worth is Impales or Plague, which PoB doesn't have
/// and only the rotation plays out, are worked out over it whatever
/// they promise: the Impale support, third best for a rotation (+26%),
/// came 75th by PoB's numbers and was never tried (2026-12-24).
/// Excision's extra Extraction reaches the rotation at all.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn gems_only_the_rotation_plays_out_are_always_worked_out() {
    use pricer_core::gems::GemPlace;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&find(&dir).unwrap(), cache.path()).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let b = calc.load(&build).unwrap().clone();
    let main = b.skill_named("High Velocity Rounds");
    let info = calc.gems(main, None).unwrap();
    // With no room for the promising ones, only these are left.
    let always: Vec<&str> = info
        .rotation_shortlist(0)
        .iter()
        .map(|(c, _)| info.candidates[*c].name.as_str())
        .collect();
    println!("always worked out: {always:?}");
    for gem in ["Impale", "Excision", "Arakaali's Lust"] {
        assert!(always.contains(&gem), "{gem}: {always:?}");
    }
    assert!(always.len() <= 15, "each takes PoB a second: {always:?}");
    let place = GemPlace {
        group: info.group.unwrap(),
        target: info.new_socket.unwrap(),
        gem: "Excision".into(),
    };
    let rotation = audit_rotation(&["High Velocity Rounds"]);
    let w = calc
        .work_rotation_with(&b, &rotation, main, Some(&place))
        .unwrap();
    assert_eq!(w.numbers[0].variants[0].extracts, Some(2.0));
}

/// (Ches, 2026-12-21) Next passives said "the rotation deals no
/// damage" for his "Mapping" rotation, which the Skill rotation window
/// works out fine: its enemies die, at PoB's normal monster's life (no
/// life given). The passives' quicker path (driver.lua
/// make_rotation_dps, the optimizer's too) never sent that life, so
/// the play-out failed, its DPS came back as 0, and the reason was
/// lost. Now each step's numbers carry PoB's life there too, and the
/// list's base is the Skill rotation window's DPS.
#[test]
#[ignore]
fn a_copy_of_pobs_source_ranks_passives_by_a_rotation_whose_enemies_die() {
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
        pack: 5,
        kills: true,
        ..Rotation::default()
    };
    assert!(rotation.life_given().is_none(), "PoB's life, not one given");
    let base = calc
        .work_rotation(&b, &rotation, None)
        .unwrap()
        .result
        .unwrap()
        .pack_dps;
    assert!(base > 0.0);
    let info = calc
        .passives_with(3, None, Some((&rotation, SmallRotation::No)))
        .unwrap();
    assert_eq!(info.rotation_problem, None);
    let got = info.rotation_base.unwrap();
    assert!((got - base).abs() <= 1e-6 * base, "{got} vs {base}");
    assert!(calc.passives(1, None).is_ok());
}

/// (Ches, 2026-12-19: "Will the passive tree window reflect this
/// change now?") Next passives ranks by PoB's own numbers, where "Have
/// you Crit Recently?" is a Configuration tick, off unless ticked: a
/// build critting on most uses was ranked as if it never crit, and
/// Moment of Truth ("if you haven't dealt a Critical Hit Recently")
/// came out on top. The list is now worked out with the condition on
/// when a crit in the last 4 seconds is more likely than not, as the
/// skill rotation decides it.
#[test]
#[ignore]
fn a_copy_of_pobs_source_ranks_passives_as_having_crit_recently() {
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, cache.path()).unwrap();
    calc.load(&build).unwrap();
    // The fixture's skill crits rarely (about 5% a use, under 3 uses
    // in 4 s): left as PoB has it.
    let rare = calc.passives(1, None).unwrap().crit_recently.unwrap();
    assert!(!rare.assumed && rare.chance < 0.1, "{rare:?}");
    // With +60% to Critical Hit Chance it crits on about half its
    // uses: the list is worked out as having crit recently.
    calc.edit(
        &Change::CustomMods {
            groups: vec![pricer_core::pob::CustomModGroup {
                title: "Crits".into(),
                enabled: true,
                text: "+60% to Critical Hit Chance".into(),
            }],
        },
        None,
    )
    .unwrap();
    let often = calc.passives(1, None).unwrap().crit_recently.unwrap();
    assert!(often.assumed && often.chance > 0.4, "{often:?}");
    // The build's own Configuration is left as it was.
    let info = calc.config(None).unwrap();
    assert!(
        !info
            .sections
            .iter()
            .flat_map(|s| &s.options)
            .any(|o| o.var == "conditionCritRecently" && o.value == Some(json!(true))),
        "the tick leaked into the build"
    );
}

/// The Character window's numbers come while Next passives are being
/// ranked by a skill rotation, not after: the ranking takes PoB
/// minutes, and Ches's Character window sat behind one job like it
/// (2026-12-24). By hand, against a clone of PoB's source.
#[test]
#[ignore]
fn a_copy_of_pobs_source_shows_the_character_while_passives_are_ranked() {
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = cache.path().join("b.xml");
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml"),
        &build,
    )
    .unwrap();
    let calc_dir = cache.path().join("pob-calc");
    let skill = {
        let mut calc = Calc::start(&pob, &calc_dir).unwrap();
        calc.load(&build).unwrap().skill.clone().unwrap()
    };
    let mut kept = pricer_core::rotation::Kept::default();
    kept.builds.insert(
        crate::rotation::build_key(&build),
        pricer_core::rotation::Rotation {
            steps: vec![pricer_core::rotation::Step::new(&skill)],
            ..Default::default()
        },
    );
    std::fs::write(
        crate::rotation::store(cache.path()),
        serde_json::to_string(&kept).unwrap(),
    )
    .unwrap();
    let job = |id: u64, ask| Job {
        id: TRADER | id,
        calc_dir: calc_dir.clone(),
        build: build.clone(),
        item: None,
        skill: String::new(),
        trader: Some(ask),
    };
    let service = Service::new(|| {});
    let wait = Duration::from_secs(600);
    // The app gets PoB started as it starts itself.
    service.ask(job(9, TraderAsk::Notes));
    let (id, warm) = service.trader_answers.recv_timeout(wait).unwrap();
    assert_eq!(id, TRADER | 9);
    warm.unwrap();
    service.ask(job(
        1,
        TraderAsk::Passives {
            depth: 10,
            rotation: true,
            rotation_name: None,
            small: SmallRotation::WithWay,
        },
    ));
    // It is under way when the window is opened.
    std::thread::sleep(Duration::from_secs(1));
    service.ask(job(2, TraderAsk::Sheet));
    let (id, sheet) = service.trader_answers.recv_timeout(wait).unwrap();
    assert_eq!(id, TRADER | 2, "the Character window waited");
    assert!(matches!(sheet, Ok(TraderAnswer::Sheet(_))), "{sheet:?}");
    let (id, ranked) = service.trader_answers.recv_timeout(wait).unwrap();
    assert_eq!(id, TRADER | 1);
    let level = |a: Result<TraderAnswer, String>| match a.unwrap() {
        TraderAnswer::Passives(p) => {
            assert!(p.rotation_problem.is_none(), "{:?}", p.rotation_problem);
            p.level
        }
        other => panic!("{other:?}"),
    };
    let before = level(ranked);
    // A plan's edit is in the numbers of what is asked after it, in
    // the ranking's PoB too.
    let edit = Change::Level { level: 50 };
    service.ask(job(3, TraderAsk::Edit(edit)));
    let passives = |rotation| TraderAsk::Passives {
        depth: 1,
        rotation,
        rotation_name: None,
        small: SmallRotation::No,
    };
    service.ask(job(4, passives(true)));
    let (id, edited) = service.trader_answers.recv_timeout(wait).unwrap();
    assert_eq!(id, TRADER | 3);
    edited.unwrap();
    let (id, ranked) = service.trader_answers.recv_timeout(wait).unwrap();
    assert_eq!(id, TRADER | 4);
    let after = level(ranked);
    assert_ne!(before, after, "the ranking has the plan before the edit");
    // And the plan dropped: the build as its file has it again.
    service.ask(job(5, TraderAsk::DropPlan));
    service.ask(job(6, passives(false)));
    let (id, _) = service.trader_answers.recv_timeout(wait).unwrap();
    assert_eq!(id, TRADER | 5);
    let (id, ranked) = service.trader_answers.recv_timeout(wait).unwrap();
    assert_eq!(id, TRADER | 6);
    assert_eq!(level(ranked), before);
    // One asked for while another is worked out takes its place: the
    // old one's answer comes at once, as given up.
    service.ask(job(
        7,
        TraderAsk::Passives {
            depth: 10,
            rotation: true,
            rotation_name: None,
            small: SmallRotation::WithWay,
        },
    ));
    std::thread::sleep(Duration::from_millis(300));
    service.ask(job(8, passives(false)));
    let (id, given_up) = service.trader_answers.recv_timeout(wait).unwrap();
    assert_eq!(id, TRADER | 7);
    assert!(given_up.is_err(), "the old ranking was finished");
    let (id, ranked) = service.trader_answers.recv_timeout(wait).unwrap();
    assert_eq!(id, TRADER | 8);
    assert_eq!(level(ranked), before);
}
