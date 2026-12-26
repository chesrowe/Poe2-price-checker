//! The rotation's tests.

use std::collections::BTreeMap;

use super::*;
use crate::pob::{CalcBuild, SkillAt};

fn numbers(use_time: f64, hit: f64, ailments: Vec<AilmentNumbers>) -> StepNumbers {
    StepNumbers {
        withered: None,
        storm: None,
        name: None,
        use_time: Some(use_time),
        cooldown: None,
        trap_limit: None,
        trap_rearm: None,
        hit: Some(hit),
        mana_cost: None,
        ailments,
        reinflict: None,
        one_regular_poison: false,
        melee: false,
        own_combo: false,
        projectile: false,
        glory: None,
        empowers: None,
        serpent_threshold: None,
        impales: None,
        attack_hit: false,
        extracts: None,
        keeps_stealth: false,
        stored_uses: None,
        weapon_set: None,
        swap_time: None,
        trap: false,
        crit_chance: None,
        darkness: None,
        rage: None,
        plague: None,
        plague_burst: None,
        enemy_life: None,
        radius: None,
        poison_spread_on_kill: None,
        poison_spread_targets: None,
        duration: None,
    }
}

/// A step's numbers with Glory: what it needs (0: not a Glory skill),
/// the share of Life spent it turns into Glory, the share of an
/// enemy's Power per attack hit, and what one use does.
fn glory(
    use_time: f64,
    hit: f64,
    required: f64,
    life_share: f64,
    attack_hit_share: f64,
    life_spent: f64,
) -> StepNumbers {
    let mut share = BTreeMap::new();
    if life_share > 0.0 {
        share.insert("life".to_string(), life_share);
    }
    let mut power_share = BTreeMap::new();
    if attack_hit_share > 0.0 {
        power_share.insert("attack_hit".to_string(), attack_hit_share);
    }
    StepNumbers {
        glory: Some(GloryFacts {
            required: (required > 0.0).then_some(required),
            spent: (required > 0.0).then_some(required),
            share,
            power_share,
            hits: vec!["hit".into(), "attack_hit".into()],
            life_spent,
            enemy_power: 20.0,
            ..GloryFacts::default()
        }),
        ..numbers(use_time, hit, Vec::new())
    }
}

/// Zerphi's Infamy on a skill (50 Glory, 5% of Life spent) beside a
/// skill that costs Mana: nothing builds its Glory, so it's never used
/// (Ches's Viper Strike, 2026-12-18), and the rotation says why.
#[test]
fn a_glory_skill_nothing_feeds_is_left_out() {
    let steps = [step("Mana skill"), step("Zerphi skill")];
    let n = [
        one(glory(1.0, 100.0, 0.0, 0.0, 0.0, 0.0)),
        one(glory(1.0, 1000.0, 50.0, 0.05, 0.0, 0.0)),
    ];
    let r = sim(&steps, &n, None).unwrap();
    assert!(close(r.dps, 100.0), "{}", r.dps);
    assert!(
        r.notes
            .iter()
            .any(|n| n.contains("Zerphi skill was left out")),
        "{:?}",
        r.notes
    );
}

/// A step spending 200 Life a use feeds 10 Glory to the 50 the Glory
/// skill needs: it's used once every 5 cycles.
#[test]
fn life_spent_by_another_step_builds_glory() {
    let steps = [step("Blood skill"), step("Zerphi skill")];
    let n = [
        one(glory(1.0, 100.0, 0.0, 0.0, 0.0, 200.0)),
        one(glory(1.0, 1000.0, 50.0, 0.05, 0.0, 0.0)),
    ];
    let r = sim(&steps, &n, None).unwrap();
    let per = |name: &str| {
        r.steps
            .iter()
            .find(|s| s.label.starts_with(name))
            .map(|s| s.uses_per_cycle)
            .unwrap_or(0.0)
    };
    let ratio = per("Zerphi skill") / per("Blood skill");
    assert!((ratio - 0.2).abs() < 0.02, "{ratio}");
}

/// Meginord's Pride (30 Glory, half the enemy's Power per attack hit)
/// builds from every attack hit, its own skill's too: against a boss
/// (Power 20) another attack's hit and its own give 10 each. A use
/// leaves 10 (30 spent, its own hit back), the next cycle's attack
/// makes 20 (left out), the one after 30: used every other cycle.
/// Each enemy feeds it at most once every half
/// second: an attack taking 0.1 s gives far less than one taking 1 s.
#[test]
fn attack_hits_build_glory_by_the_enemys_power_at_most_twice_a_second() {
    let steps = [step("Attack"), step("Meginord skill")];
    let n = [
        one(glory(1.0, 100.0, 0.0, 0.0, 0.0, 0.0)),
        one(glory(1.0, 1000.0, 30.0, 0.0, 0.5, 0.0)),
    ];
    let r = sim(&steps, &n, None).unwrap();
    let uses = r
        .steps
        .iter()
        .find(|s| s.label.starts_with("Meginord skill"))
        .unwrap()
        .uses_per_cycle;
    assert!((uses - 0.5).abs() < 0.05, "{uses}");
    // The fast attack: three in 0.3 s give 10, not 30.
    let steps = [
        Step {
            times: 3,
            ..step("Attack")
        },
        step("Meginord skill"),
    ];
    let n = [
        one(glory(0.1, 100.0, 0.0, 0.0, 0.0, 0.0)),
        one(glory(1.0, 1000.0, 30.0, 0.0, 0.5, 0.0)),
    ];
    let fast = sim(&steps, &n, None).unwrap();
    let uses = fast
        .steps
        .iter()
        .find(|s| s.label.starts_with("Meginord skill"))
        .unwrap()
        .uses_per_cycle;
    assert!(uses < 0.9, "{uses}");
}

/// The half second is each enemy's own: one that takes a dead one's place
/// at the front of the pack still gives its Glory (audit 2026-12-26: the
/// rule went by the place). Each hit kills here, five a second: every one
/// of them is a new enemy.
#[test]
fn a_fresh_enemy_gives_glory_whatever_the_dead_one_gave() {
    let steps = [
        Step {
            times: 3,
            ..step("Attack")
        },
        step("Meginord skill"),
    ];
    let answers = [
        one(glory(0.2, 100.0, 0.0, 0.0, 0.0, 0.0)),
        one(glory(0.2, 100.0, 30.0, 0.0, 0.5, 0.0)),
    ];
    let r = simulate_all(
        &steps,
        &answers,
        2,
        None,
        None,
        Layout::from_pack(1),
        &[],
        Some(50.0),
    )
    .unwrap();
    let uses = r
        .steps
        .iter()
        .find(|s| s.label.starts_with("Meginord skill"))
        .map_or(0.0, |s| s.uses_per_cycle);
    // Three kills of 10 Glory make the 30 it needs, every cycle.
    assert!(uses > 0.95, "{uses}");
}

/// Hammer of the Gods builds Glory from heavy stuns, which the
/// rotation can't count: it's played as PoB has it (always ready),
/// not left out, and the rotation says so.
#[test]
fn a_glory_skill_whose_sources_cant_be_counted_is_always_ready() {
    let steps = [step("Attack"), step("Hammer")];
    let mut hammer = glory(1.0, 1000.0, 20.0, 0.0, 0.0, 0.0);
    if let Some(g) = hammer.glory.as_mut() {
        g.not_modelled = vec!["heavy_stun".into()];
    }
    let n = [one(glory(1.0, 100.0, 0.0, 0.0, 0.0, 0.0)), one(hammer)];
    let r = sim(&steps, &n, None).unwrap();
    assert!(close(r.dps, 550.0), "{}", r.dps);
    assert!(
        r.notes.iter().any(|n| n.contains("heavy stun")),
        "{:?}",
        r.notes
    );
}

fn poison(per_use: f64, each_dps: f64, duration: f64, limit: Option<f64>) -> AilmentNumbers {
    AilmentNumbers {
        kind: "Poison".into(),
        per_use,
        each_dps,
        per_damage: None,
        withered: None,
        single_dps: None,
        stacks: None,
        duration,
        limit,
        necrotic: None,
        gas: None,
        cloud: None,
    }
}

fn sim(
    steps: &[Step],
    numbers: &[StepAnswer],
    filler: Option<usize>,
) -> Result<RotationResult, String> {
    simulate(steps, numbers, steps.len(), filler, 1)
}

fn one(n: StepNumbers) -> StepAnswer {
    StepAnswer {
        variants: vec![n],
        asked: Vec::new(),
    }
}

fn step(skill: &str) -> Step {
    Step {
        skill: skill.into(),
        poisoned: Poisoned::No,
        ..Step::default()
    }
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6 * b.abs().max(1.0)
}

#[test]
fn one_target_steps_leave_the_pack_alone() {
    let steps = [step("A")];
    let n = [one(numbers(1.0, 100.0, vec![poison(1.0, 50.0, 2.0, None)]))];
    let single = simulate(&steps, &n, 1, None, 1).unwrap();
    let pack = simulate(&steps, &n, 1, None, 5).unwrap();
    assert!(close(pack.dps, single.dps));
    assert!(close(pack.pack_dps, single.dps));
    assert_eq!(pack.pack, 5);
    assert!(close(single.pack_dps, single.dps));
}

#[test]
fn a_step_reaching_the_pack_deals_its_damage_to_each() {
    let steps = [Step {
        targets: 0,
        ..step("A")
    }];
    let n = [one(numbers(1.0, 100.0, vec![poison(1.0, 50.0, 2.0, None)]))];
    let r = simulate(&steps, &n, 1, None, 4).unwrap();
    // 100 hit + 2 stacks of 50 (no limit) a second, on each of 4.
    assert!(close(r.dps, 200.0), "{}", r.dps);
    assert!(close(r.pack_dps, 800.0), "{}", r.pack_dps);
    let three = simulate(
        &[Step {
            targets: 3,
            ..step("A")
        }],
        &n,
        1,
        None,
        4,
    )
    .unwrap();
    assert!(close(three.pack_dps, 600.0), "{}", three.pack_dps);
}

#[test]
fn a_spread_puts_the_strongest_poison_on_the_others_as_necrotic() {
    // A poisons the main target (1 s, 10 s poison of 30/s); B spreads it.
    let steps = [
        step("A"),
        Step {
            spread: Some(0),
            ..step("B")
        },
    ];
    let n = [
        one(numbers(1.0, 0.0, vec![poison(1.0, 30.0, 10.0, Some(1.0))])),
        one(numbers(1.0, 0.0, vec![])),
    ];
    let r = simulate(&steps, &n, 2, None, 3).unwrap();
    // Main target: one poison held at the limit (30/s). The other two:
    // one Necrotic copy from the gas at a time, 30/s each.
    assert!(close(r.dps, 30.0), "{}", r.dps);
    assert!(close(r.pack_dps, 90.0), "{}", r.pack_dps);
    // Counted to the step that spread it.
    assert!(close(r.steps[1].pack_dps, 60.0), "{}", r.steps[1].pack_dps);
    let two = simulate(
        &[
            steps[0].clone(),
            Step {
                spread: Some(1),
                ..step("B")
            },
        ],
        &n,
        2,
        None,
        3,
    )
    .unwrap();
    assert!(close(two.pack_dps, 60.0), "{}", two.pack_dps);
    // A Necrotic poison doesn't spread: after a step turns it, nothing.
    let turned = simulate(
        &[
            steps[0].clone(),
            Step {
                necrotic: true,
                ..step("C")
            },
            steps[1].clone(),
        ],
        &[n[0].clone(), one(numbers(1.0, 0.0, vec![])), n[1].clone()],
        3,
        None,
        3,
    )
    .unwrap();
    assert!(
        close(turned.steps[2].pack_dps, 0.0),
        "{}",
        turned.steps[2].pack_dps
    );
}

/// A weak poison from another skill on the main target doesn't make
/// the strongest poison a gas cloud spreads any stronger (found on
/// Ches's build, 2026-12-20: with Atsak's Sight, Cloud of Vipers' rare
/// Ambushing poison of 373/s counted as a second roll of Viper
/// Strike's 11,445/s, and Pestilent Volley's spread rose 1.55x). PoB's
/// top-shifted roll is for one skill's own applications overlapping: a
/// poison that never beats the strongest doesn't move its roll.
#[test]
fn a_weak_poison_from_another_skill_doesnt_roll_the_spread_up() {
    // A: a poison of 50/s on average, 100/s as the strongest of 3
    // overlapping (PoB's number), limit 1, 10 s; used once a cycle.
    let mut strong = poison(1.0, 100.0, 10.0, Some(1.0));
    strong.single_dps = Some(50.0);
    strong.stacks = Some(3.0);
    let mut weak = poison(1.0, 1.0, 10.0, Some(1.0));
    weak.single_dps = Some(1.0);
    weak.stacks = Some(1.0);
    let spread = Step {
        spread: Some(0),
        ..step("B")
    };
    let run = |with_weak: bool| {
        let second = if with_weak {
            one(numbers(1.0, 0.0, vec![weak.clone()]))
        } else {
            one(numbers(1.0, 0.0, vec![]))
        };
        simulate(
            &[step("A"), step("W"), spread.clone()],
            &[
                one(numbers(1.0, 0.0, vec![strong.clone()])),
                second,
                one(numbers(1.0, 0.0, vec![])),
            ],
            3,
            None,
            3,
        )
        .unwrap()
    };
    let (alone, with_weak) = (run(false), run(true));
    assert!(
        close(with_weak.steps[2].pack_dps, alone.steps[2].pack_dps),
        "spread {} -> {}",
        alone.steps[2].pack_dps,
        with_weak.steps[2].pack_dps
    );
    // Nor A's own poison on the main target.
    assert!(
        close(with_weak.steps[0].ailment_dps, alone.steps[0].ailment_dps),
        "A {} -> {}",
        alone.steps[0].ailment_dps,
        with_weak.steps[0].ailment_dps
    );
}

#[test]
fn pack_settings_read_from_the_command_line() {
    let s = Step::parse("Pestilent Volley+targets=all+spread=2").unwrap();
    assert_eq!((s.targets, s.spread), (0, Some(2)));
    assert_eq!(
        s.label(),
        "Pestilent Volley (reaches the whole pack, spreads poison to 2 enemies)"
    );
    assert_eq!(Step::parse("Pestilent Volley").unwrap().spread, Some(0));
    assert_eq!(
        Step::parse("Pestilent Volley+spread=none").unwrap().spread,
        None
    );
    assert!(Step::parse("A+targets=many").is_err());
    let r = Rotation::default();
    assert_eq!(r.pack(), 1);
}

/// A step's own distance is PoB's "Distance to enemy" on every one of its
/// calculations, and a step without one says nothing about it: PoB then
/// takes the build's Configuration, as before steps had one.
#[test]
fn a_step_is_worked_out_at_its_own_distance() {
    let knives = Step::parse("Ethereal Knives+part2+x2+distance=7").unwrap();
    assert_eq!(knives.distance, Some(7.0));
    assert_eq!(knives.label(), "Ethereal Knives (part 2, from 7 m) x2");
    assert_eq!(knives.summary(1), "From 7 m away");
    for asked in knives.variants() {
        assert_eq!(asked[ENEMY_DISTANCE], serde_json::json!(70));
    }
    for asked in Step::new("Viper Strike").variants() {
        assert!(!asked.contains_key(ENEMY_DISTANCE));
    }
    assert_eq!(Step::parse("A+distance=2.5m").unwrap().distance, Some(2.5));
    for bad in ["0", "-1", "21", "inf", "nan", "far", ""] {
        assert!(Step::parse(&format!("A+distance={bad}")).is_err(), "{bad}");
    }
}

/// What a step sets off, and a step used as the filler, are worked out from
/// where that step is used.
#[test]
fn what_a_step_sets_off_is_at_its_distance() {
    let build = calc_build(&[
        ("Ethereal Knives", 1, 1),
        ("Viper Strike", 2, 1),
        ("Virulent Burst", 2, 2),
        ("Viper's Bite", 3, 1),
    ]);
    let steps = |far: &str, near: &str| Rotation {
        steps: vec![
            Step::parse(&format!("Ethereal Knives{far}")).unwrap(),
            Step::parse(&format!("Viper Strike{near}")).unwrap(),
            Step::parse(&format!("Viper's Bite{near}")).unwrap(),
        ],
        ..Rotation::default()
    };
    let r = steps("+distance=7", "+distance=1.5");
    let played = r.played_with(&build);
    assert_eq!(played.steps[0].distance, Some(7.0));
    // The Bite again as the filler, Virulent Burst and the serpent.
    let rest: Vec<_> = played.steps[1..].iter().map(|s| s.distance).collect();
    assert_eq!(rest, vec![Some(1.5); 5], "{:?}", played.steps);
    // Only the knives given one: the rest stays the build's.
    let played = steps("+distance=7", "").played_with(&build);
    assert_eq!(played.steps.len(), 6);
    assert!(played.steps[1..].iter().all(|s| s.distance.is_none()));
}

#[test]
fn rotations_kept_before_the_pack_spread_as_their_skill_does() {
    let old =
        r#"{"builds":{"b":{"steps":[{"skill":"Pestilent Volley"},{"skill":"Viper Strike"}]}}}"#;
    let kept = Kept::read(old).unwrap();
    let steps = &kept.builds["b"].steps;
    assert_eq!((steps[0].spread, steps[1].spread), (Some(0), None));
    // Kept since: none stays none.
    let mut r = kept.builds["b"].clone();
    r.steps[0].spread = None;
    let text = serde_json::to_string(&Kept {
        builds: [("b".to_owned(), r)].into(),
        ..Kept::default()
    })
    .unwrap();
    assert_eq!(Kept::read(&text).unwrap().builds["b"].steps[0].spread, None);
}

#[test]
fn a_build_keeps_several_named_rotations_one_picked() {
    let mut kept = Kept::default();
    let key = "b";
    // A rotation kept before names: shown as the first.
    kept.set_picked(
        key,
        &Rotation {
            steps: vec![Step::new("Viper Strike")],
            ..Rotation::default()
        },
    );
    assert_eq!(kept.names(key), vec!["Rotation"]);
    assert_eq!(kept.add(key), "Rotation 2");
    assert_eq!(kept.names(key), vec!["Rotation 2", "Rotation"]);
    assert!(kept.builds[key].steps.is_empty());
    // Renamed and given steps.
    let mut boss = kept.builds[key].clone();
    boss.name = "Bossing".into();
    boss.steps = vec![Step::new("Shroud")];
    kept.set_picked(key, &boss);
    assert!(kept.pick(key, "Rotation"));
    assert_eq!(kept.names(key), vec!["Rotation", "Bossing"]);
    assert_eq!(kept.builds[key].steps[0].skill, "Viper Strike");
    assert!(!kept.pick(key, "Nothing"));
    // Kept and read back.
    let again = Kept::read(&serde_json::to_string(&kept).unwrap()).unwrap();
    assert_eq!(again, kept);
    // Removing the picked one picks the next.
    kept.remove_picked(key);
    assert_eq!(kept.names(key), vec!["Bossing"]);
    assert!(kept.others.is_empty());
    kept.remove_picked(key);
    assert!(kept.builds.is_empty());
    // An empty, unnamed rotation alone isn't kept.
    kept.set_picked(key, &Rotation::default());
    assert!(kept.builds.is_empty());
}

#[test]
fn one_hit_skill_alone_is_hit_over_time() {
    let r = sim(&[step("A")], &[one(numbers(0.5, 100.0, vec![]))], None).unwrap();
    assert!(close(r.dps, 200.0), "{}", r.dps);
    assert!(close(r.cycle_seconds, 0.5));
    assert!(close(r.first_cycle_dps, 200.0));
}

#[test]
fn cooldown_makes_the_cycle_wait() {
    let mut a = numbers(0.5, 100.0, vec![]);
    a.cooldown = Some(2.0);
    let r = sim(
        &[step("A"), step("B")],
        &[one(a.clone()), one(numbers(0.5, 10.0, vec![]))],
        None,
    )
    .unwrap();
    assert!(close(r.cycle_seconds, 2.0), "{}", r.cycle_seconds);
    assert!(close(r.waiting, 1.0), "{}", r.waiting);
    assert!(close(r.dps, 55.0), "{}", r.dps);
    assert!(r.notes.iter().any(|n| n.contains("waits")));
}

#[test]
fn a_filler_fills_the_cooldown() {
    // A (2 s cooldown) then B; B is used again while A cools down.
    let mut a = numbers(0.5, 100.0, vec![]);
    a.cooldown = Some(2.0);
    let b = numbers(0.5, 10.0, vec![]);
    let r = sim(&[step("A"), step("B")], &[one(a), one(b)], Some(1)).unwrap();
    assert!(close(r.cycle_seconds, 2.0), "{}", r.cycle_seconds);
    assert!(close(r.waiting, 0.0), "{}", r.waiting);
    assert!(
        close(r.steps[1].uses_per_cycle, 3.0),
        "{}",
        r.steps[1].uses_per_cycle
    );
    assert!(close(r.dps, (100.0 + 30.0) / 2.0), "{}", r.dps);
    // The rotation's own filler: the last step, unless told to wait.
    let mut rot = Rotation {
        steps: vec![step("A"), step("B")],
        ..Rotation::default()
    };
    assert_eq!(rot.filler_step().unwrap().skill, "B");
    rot.steps[0].ambush = true;
    rot.steps[0].effects = default_effects("Shroud");
    rot.filler = Some("A".into());
    let f = rot.filler_step().unwrap();
    assert!(f.skill == "A" && !f.ambush && f.effects.is_empty());
    let (played, at) = rot.played();
    assert_eq!((played.len(), at), (3, Some(2)));
    rot.wait = true;
    assert_eq!(rot.filler_step(), None);
    assert_eq!(rot.played().1, None);
}

/// Audit (2026-12-18): a cooldown an exact multiple of the filler's
/// use time (6 s, 0.6 s uses) left the step "not ready" by a float's
/// rounding after ten fills, so an eleventh went in: a 6.375 s cycle.
#[test]
fn a_cooldown_a_multiple_of_the_fillers_time_takes_no_extra_use() {
    let mut a = numbers(0.6, 100.0, vec![]);
    a.cooldown = Some(6.0);
    let b = numbers(0.6, 10.0, vec![]);
    let r = sim(&[step("A"), step("B")], &[one(a), one(b)], Some(1)).unwrap();
    assert!(close(r.cycle_seconds, 6.0), "{}", r.cycle_seconds);
    assert!(close(r.waiting, 0.0), "{}", r.waiting);
}

/// A filler whose numbers under the settings it's used with take no
/// time (PoB had no use time for that variant) fills nothing: the
/// cooldown is waited out. Before, the filler was used over and over
/// at the same instant, and the rotation never ended (the PoB helper's
/// thread hung). Seventh audit, finding 2.
#[test]
fn a_filler_that_takes_no_time_under_its_settings_doesnt_hang() {
    let mut a = numbers(0.5, 100.0, vec![poison(1.0, 10.0, 10.0, None)]);
    a.cooldown = Some(2.0);
    // B: half a second with the enemy not Poisoned, no use time when
    // Poisoned (which A sees to).
    let mut b = step("B");
    b.poisoned = Poisoned::Auto;
    let mut timeless = numbers(0.5, 1.0, vec![]);
    timeless.use_time = None;
    let answer = StepAnswer {
        variants: vec![numbers(0.5, 1.0, vec![]), timeless],
        asked: b.variants(),
    };
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(sim(&[step("A"), b], &[one(a), answer], Some(1)));
    });
    let r = rx
        .recv_timeout(std::time::Duration::from_secs(20))
        .expect("the rotation ends")
        .unwrap();
    assert!(close(r.cycle_seconds, 2.0), "{}", r.cycle_seconds);
}

#[test]
fn a_filler_after_the_cycle_has_its_own_row() {
    let mut a = numbers(0.5, 100.0, vec![]);
    a.cooldown = Some(2.0);
    let steps = [step("A"), step("B"), step("B")];
    let answers = [
        one(a),
        one(numbers(0.5, 10.0, vec![])),
        one(numbers(0.5, 4.0, vec![])),
    ];
    let r = simulate(&steps, &answers, 2, Some(2), 1).unwrap();
    assert_eq!(r.steps.len(), 3);
    assert!(r.steps[2].label.ends_with("while a cooldown runs"));
    assert!(
        close(r.steps[2].uses_per_cycle, 2.0),
        "{}",
        r.steps[2].uses_per_cycle
    );
    assert!(close(r.dps, (100.0 + 10.0 + 8.0) / 2.0), "{}", r.dps);
}

#[test]
fn poison_limit_keeps_the_strongest() {
    // A strong poison (100/s, 4 s), then a weak one (10/s) used for
    // the rest of the 4 s cycle: with a limit of 1 only the strong one
    // counts while it lasts.
    let strong = numbers(1.0, 0.0, vec![poison(1.0, 100.0, 4.0, Some(1.0))]);
    let weak = numbers(1.0, 0.0, vec![poison(1.0, 10.0, 4.0, Some(1.0))]);
    let mut w = step("W");
    w.times = 3;
    let r = sim(&[step("S"), w], &[one(strong), one(weak)], None).unwrap();
    assert!(close(r.cycle_seconds, 4.0));
    // The strong poison covers the whole cycle.
    assert!(close(r.dps, 100.0), "{}", r.dps);
    assert!(close(r.steps[0].ailment_dps, 100.0));
    assert!(
        close(r.steps[1].ailment_dps, 0.0),
        "{}",
        r.steps[1].ailment_dps
    );
}

#[test]
fn necrotic_poisons_have_no_limit() {
    let mut p = poison(1.0, 10.0, 4.0, None);
    p.necrotic = Some(true);
    let r = sim(&[step("A")], &[one(numbers(1.0, 0.0, vec![p]))], None).unwrap();
    // 4 stacks of 10/s once built up.
    assert!(close(r.dps, 40.0), "{}", r.dps);
    assert!(close(r.ailment_dps["Necrotic Poison"], 40.0));
    assert!(r.first_cycle_dps < r.dps);
}

#[test]
fn turning_necrotic_lifts_the_limit_and_refreshes() {
    // A poisons (limit 1, 2 s); B, 1 s later, turns it Necrotic and
    // refreshes it: each cycle of 2 s adds a poison that lasts 1 + 2 s.
    let a = numbers(1.0, 0.0, vec![poison(1.0, 10.0, 2.0, Some(1.0))]);
    let b = numbers(1.0, 0.0, vec![]);
    let mut bite = step("Viper's Bite");
    bite.necrotic = true;
    let r = sim(&[step("A"), bite], &[one(a.clone()), one(b.clone())], None).unwrap();
    // 3 s of 10/s per 2 s cycle.
    assert!(close(r.dps, 15.0), "{}", r.dps);
    assert!(r.ailment_dps.contains_key("Necrotic Poison"));
    // Without the turn: 2 s of 10/s per 2 s.
    let r = sim(&[step("A"), step("B")], &[one(a), one(b)], None).unwrap();
    assert!(close(r.dps, 10.0), "{}", r.dps);
}

#[test]
fn expired_poison_comes_back_as_necrotic() {
    let mut a = numbers(10.0, 0.0, vec![poison(1.0, 10.0, 2.0, Some(1.0))]);
    a.reinflict = Some(Reinflict {
        chance: 0.5,
        seconds: 4.0,
    });
    let r = sim(&[step("A")], &[one(a)], None).unwrap();
    // Per 10 s: 2 s at 10/s, then half a poison for 4 s at 10/s.
    assert!(close(r.dps, (20.0 + 20.0) / 10.0), "{}", r.dps);
}

#[test]
fn one_regular_poison_blocks_a_second() {
    let mut a = numbers(1.0, 0.0, vec![poison(1.0, 10.0, 3.0, Some(1.0))]);
    a.one_regular_poison = true;
    // Used every second, but a new poison lands only once the last is
    // gone: still 10/s, and the uses that land are every third.
    let r = sim(&[step("A")], &[one(a)], None).unwrap();
    assert!(close(r.dps, 10.0), "{}", r.dps);
}

/// The Next passives window asks for a rotation by name, without
/// changing which one the Skill rotation window has picked: a name the
/// build doesn't have (renamed, removed) falls back to the picked one.
#[test]
fn a_rotation_is_found_by_name_without_picking_it() {
    let mut kept = Kept::default();
    let key = "b";
    let mut boss = Rotation {
        name: "Bossing".into(),
        steps: vec![Step::new("Shroud")],
        ..Rotation::default()
    };
    kept.set_picked(key, &boss);
    kept.add(key);
    boss.name = "Mapping".into();
    boss.steps = vec![Step::new("Viper Strike")];
    kept.set_picked(key, &boss);
    assert_eq!(kept.names(key), vec!["Mapping", "Bossing"]);
    let shown = |name| kept.named(key, name).map(Rotation::shown_name);
    assert_eq!(shown(Some("Bossing")).as_deref(), Some("Bossing"));
    assert_eq!(shown(Some("Mapping")).as_deref(), Some("Mapping"));
    // None, blank or a name gone: the picked one.
    assert_eq!(shown(None).as_deref(), Some("Mapping"));
    assert_eq!(shown(Some("  ")).as_deref(), Some("Mapping"));
    assert_eq!(shown(Some("Gone")).as_deref(), Some("Mapping"));
    // Nothing was picked by asking.
    assert_eq!(kept.names(key), vec!["Mapping", "Bossing"]);
    assert!(kept.named("other build", Some("Bossing")).is_none());
    // Offered as something to work out: all with steps, the picked first.
    // A new one has none yet, so it isn't.
    kept.add(key);
    let offered = kept.with_steps(key);
    let offered: Vec<String> = offered.iter().map(Rotation::shown_name).collect();
    assert_eq!(offered, vec!["Bossing", "Mapping"]);
}

#[test]
fn auto_poisoned_picks_the_poisoned_numbers() {
    let a = numbers(1.0, 0.0, vec![poison(1.0, 10.0, 5.0, Some(1.0))]);
    let mut s = step("B");
    s.poisoned = Poisoned::Auto;
    let b = StepAnswer {
        variants: vec![numbers(1.0, 10.0, vec![]), numbers(1.0, 50.0, vec![])],
        asked: s.variants(),
    };
    let r = sim(&[step("A"), s], &[one(a), b], None).unwrap();
    assert!(close(r.steps[1].hit, 50.0));
    assert!(close(r.steps[1].poisoned_share, 1.0));
    assert!(close(r.hit_dps, 25.0), "{}", r.hit_dps);
}

#[test]
fn triggered_steps_take_no_time() {
    let mut t = step("T");
    t.free = true;
    let r = sim(
        &[step("A"), t],
        &[
            one(numbers(1.0, 10.0, vec![])),
            one(numbers(1.0, 5.0, vec![])),
        ],
        None,
    )
    .unwrap();
    assert!(close(r.cycle_seconds, 1.0));
    assert!(close(r.dps, 15.0));
}

#[test]
fn new_steps_follow_the_skill() {
    let shroud = Step::new("Shroud");
    assert!(!shroud.ambush);
    assert_eq!(shroud.effects, default_effects("Shroud"));
    assert_eq!(shroud.label(), "Shroud");
    assert_eq!(Step::new("Bloodstalker").effects, default_effects("Shroud"));
    let strike = Step::new("Viper Strike");
    assert!(!strike.ambush && strike.effects.is_empty());
    let bite = Step::new("Viper's Bite");
    assert!(bite.necrotic && !bite.ambush);
    let v = strike.variants();
    assert_eq!(v.len(), 2);
    assert_eq!(v[1][ENEMY_POISONED], serde_json::Value::Bool(true));
    // Off, said outright: not left to the build's own Configuration.
    assert_eq!(v[0][AMBUSHING], serde_json::Value::Bool(false));
}

/// Numbers for a step under each settings, by which conditions are on.
fn by_conditions(base: f64, more: &[(&str, f64)], step: &Step, actives: &[&[&str]]) -> StepAnswer {
    let mut a = StepAnswer::default();
    for act in actives {
        for poisoned in [false, true] {
            let settings = step.settings_with(act, poisoned);
            let hit = base
                + more
                    .iter()
                    .filter(|(c, _)| act.contains(c))
                    .map(|(_, m)| m)
                    .sum::<f64>();
            a.asked.push(settings);
            a.variants.push(numbers(1.0, hit, vec![]));
        }
    }
    a
}

#[test]
fn conditions_follow_from_step_to_step() {
    // Shroud (stealth until the next attack, Stealth broken for 4 s
    // after it), then A twice, then B: A's first use Ambushes, its
    // second doesn't; B sees Stealth broken recently and the enemy
    // Hindered A left for 1.5 s.
    let shroud = Step {
        poisoned: Poisoned::No,
        ..Step::new("Shroud")
    };
    let mut a = step("A");
    a.times = 2;
    a.effects = vec![Effect {
        setting: "conditionEnemyHindered".into(),
        lasts: Lasts::Seconds(1.5),
    }];
    let b = step("B");
    let all: &[&[&str]] = &[
        &[],
        &[IN_STEALTH, AMBUSHING],
        &[STEALTH_BROKEN, "conditionEnemyHindered"],
        &[STEALTH_BROKEN],
    ];
    let answers = [
        by_conditions(0.0, &[], &shroud, all),
        by_conditions(
            10.0,
            &[
                (AMBUSHING, 100.0),
                (STEALTH_BROKEN, 1.0),
                ("conditionEnemyHindered", 1000.0),
            ],
            &a,
            all,
        ),
        by_conditions(
            5.0,
            &[(STEALTH_BROKEN, 50.0), ("conditionEnemyHindered", 500.0)],
            &b,
            all,
        ),
    ];
    let r = sim(&[shroud, a, b], &answers, None).unwrap();
    assert!(r.missing.is_empty(), "{:?}", r.missing);
    // Shroud at 0; A Ambushes at 1 (110); A at 2 sees Stealth broken
    // and the Hindered its first use left (1,011); B at 3: Stealth
    // broken, Hindered from A's second use until 3.5 (555). 4 s a cycle.
    assert!(close(r.cycle_seconds, 4.0));
    assert!(
        close(r.steps[1].hit_dps, (110.0 + 1011.0) / 4.0),
        "{}",
        r.steps[1].hit_dps
    );
    assert!(
        close(r.steps[2].hit_dps, 555.0 / 4.0),
        "{}",
        r.steps[2].hit_dps
    );
    assert!(
        r.steps[2]
            .conditions
            .contains(&"Stealth broken recently".to_owned())
    );
    // Settings PoB hasn't worked out are asked for.
    let answers = [
        by_conditions(0.0, &[], &Step::new("Shroud"), &[&[]]),
        by_conditions(10.0, &[], &step("A"), &[&[]]),
    ];
    let r = sim(
        &[
            Step {
                poisoned: Poisoned::No,
                ..Step::new("Shroud")
            },
            step("A"),
        ],
        &answers,
        None,
    )
    .unwrap();
    assert!(
        r.missing
            .iter()
            .any(|(i, s)| *i == 1 && s.get(AMBUSHING) == Some(&true.into())),
        "{:?}",
        r.missing
    );
}

#[test]
fn steps_read_from_the_command_line() {
    let strike = Step::parse("Viper Strike + x2 + not-poisoned + ambush").unwrap();
    assert!(strike.ambush);
    assert_eq!(strike.times, 2);
    assert_eq!(strike.poisoned, Poisoned::No);
    let bite = Step::parse("Viper's Bite+no-necrotic+part2+triggered").unwrap();
    assert!(!bite.necrotic && bite.free);
    assert_eq!(bite.part, Some(2));
    assert!(Step::parse("Viper Strike+fast").is_err());
    assert!(Step::parse("+x2").is_err());
    assert!(Step::parse("A+x0").is_err());
    let volley = Step::parse("Pestilent Volley+then=enemy Hindered (slowed)/3").unwrap();
    assert_eq!(
        volley.effects,
        vec![Effect {
            setting: "conditionEnemyHindered".into(),
            lasts: Lasts::Seconds(3.0)
        }]
    );
    let shroud = Step::parse("Shroud+no-effects+then=conditionOpeningBlow/next").unwrap();
    assert_eq!(shroud.effects.len(), 1);
    assert_eq!(shroud.effects[0].lasts, Lasts::NextAttack);
    assert!(Step::parse("A+then=x/soon").is_err());
    // Audit (2026-12-18): "inf" and "NaN" read as numbers, and a step
    // lasting forever was kept as `null`, which made the whole kept
    // file unreadable (every build's rotations lost on the next save).
    for bad in ["inf", "NaN", "-3", "afterinf", "after-1"] {
        assert!(Step::parse(&format!("A+then=x/{bad}")).is_err(), "{bad}");
    }
    assert!(Step::parse("A+then=x/0").is_ok());
}

#[test]
fn alone_sets_each_skill_beside() {
    let steps = [step("A"), step("B")];
    let answers = [
        one(numbers(0.5, 10.0, vec![])),
        one(numbers(1.0, 30.0, vec![])),
    ];
    let a = alone(&steps, &answers, Layout::from_pack(1), None);
    assert_eq!(a.len(), 2);
    assert!(close(a[0].1, 20.0) && close(a[1].1, 30.0));
}

fn melee(use_time: f64, hit: f64, ailments: Vec<AilmentNumbers>) -> StepNumbers {
    StepNumbers {
        melee: true,
        ..numbers(use_time, hit, ailments)
    }
}

fn triggered(skill: &str) -> Step {
    Step {
        free: true,
        ..step(skill)
    }
}

// Enemies that die (Rotation::kills) and Bursting Plague's Plague
// Burst (Ches asked 2026-12-20: what the support does for a pack).

/// Step A reaching `targets` (0: the whole pack) with a hit, and a
/// poison on each enemy it reaches; Bursting Plague on it or not.
fn plague_step(targets: u32, hit: f64, poison_dps: f64, plague: bool) -> (Step, StepAnswer) {
    let mut n = numbers(1.0, hit, vec![]);
    if poison_dps > 0.0 {
        n.ailments.push(poison(1.0, poison_dps, 10.0, None));
    }
    if plague {
        n.plague = Some(PlagueFacts {
            share: 1.0,
            cap: 0.2,
        });
    }
    (
        Step {
            targets,
            ..step("A")
        },
        one(n),
    )
}

/// Plague Burst's step: `per` damage for each Plague, PoB's 0.1 s
/// cooldown.
fn burst_step(per: f64) -> (Step, StepAnswer, Triggered) {
    let mut n = numbers(0.0, 0.0, vec![]);
    n.hit = None;
    n.cooldown = Some(0.1);
    n.plague_burst = Some(per);
    (
        Step {
            free: true,
            targets: 0,
            ..step(PLAGUE_BURST)
        },
        one(n),
        Triggered {
            step: 1,
            by: vec!["A".into()],
            kind: TriggerKind::OnDeath,
        },
    )
}

fn kills_of(
    steps: &[Step],
    answers: &[StepAnswer],
    pack: u32,
    triggered: &[Triggered],
    life: f64,
) -> RotationResult {
    simulate_all(
        steps,
        answers,
        1,
        None,
        None,
        Layout::from_pack(pack),
        triggered,
        Some(life),
    )
    .unwrap()
}

#[test]
fn enemies_that_die_are_followed_by_a_fresh_pack() {
    // 100 a second on each of 2 enemies of 250 life: both die on the
    // third hit, a pack every 3 s, and the next pack is hit on.
    let (a, n) = plague_step(0, 100.0, 0.0, false);
    let r = kills_of(&[a], &[n], 2, &[], 250.0);
    let k = r.kills.expect("kills");
    assert!(close(k.pack_seconds.unwrap(), 3.0), "{:?}", k);
    assert!(close(k.killed_per_second, 2.0 / 3.0), "{:?}", k);
    assert_eq!(k.bursts_per_pack, Some(0.0));
    // The DPS is still every hit's: the fresh packs take them.
    assert!(close(r.pack_dps, 200.0), "{}", r.pack_dps);
    // Enemies that never die: no kills.
    let (a, n) = plague_step(0, 100.0, 0.0, false);
    assert!(simulate(&[a], &[n], 1, None, 2).unwrap().kills.is_none());
}

#[test]
fn a_poison_kills_part_way_and_the_dead_take_no_more() {
    // One enemy of 150 life: 100 hit then a 100/s poison. The hit and
    // half a second of poison kill it; the next enemy is hit at 1 s.
    let (a, n) = plague_step(1, 100.0, 100.0, false);
    let r = kills_of(&[a], &[n], 1, &[], 150.0);
    let k = r.kills.unwrap();
    assert!(close(k.pack_seconds.unwrap(), 1.0), "{:?}", k);
    // Half a second of poison a use, not the second a use it lasts.
    let poison = r.ailment_dps.values().sum::<f64>();
    assert!(close(poison, 50.0), "{}", poison);
}

#[test]
fn plague_burst_hits_the_rest_of_the_pack_when_a_plagued_enemy_dies() {
    // A hits the main target only (100) and poisons it (100/s): it
    // builds Plague, at most 20% of 1000 life. Each death bursts for
    // its Plague on the rest, which then die sooner.
    let (a, n) = plague_step(1, 100.0, 100.0, true);
    let (b, bn, t) = burst_step(1.0);
    let with = kills_of(
        &[a.clone(), b.clone()],
        &[n.clone(), bn.clone()],
        3,
        std::slice::from_ref(&t),
        1000.0,
    );
    let k = with.kills.clone().unwrap();
    assert!(k.bursts_per_pack.unwrap() > 0.9, "{:?}", k);
    let burst = with
        .steps
        .iter()
        .find(|s| s.name == PLAGUE_BURST)
        .expect("burst row");
    assert!(burst.label.contains("dies"), "{}", burst.label);
    // Every burst is of a full 200 Plague, on each enemy left.
    assert!(burst.pack_dps > 0.0);
    // Without the support on A: no Plague, no burst, slower.
    let (a0, n0) = plague_step(1, 100.0, 100.0, false);
    let without = kills_of(&[a0, b], &[n0, bn], 3, &[], 1000.0);
    let k0 = without.kills.unwrap();
    assert_eq!(k0.bursts_per_pack, Some(0.0));
    assert!(
        k.pack_seconds.unwrap() < k0.pack_seconds.unwrap(),
        "{:?} vs {:?}",
        k,
        k0
    );
}

#[test]
fn plague_is_capped_at_its_share_of_life() {
    // A huge poison: Plague stops at 20% of 1000. Two enemies, the
    // main one poisoned, so each burst hits the one other for 200.
    let (a, n) = plague_step(1, 0.0, 10_000.0, true);
    let (b, bn, t) = burst_step(1.0);
    let r = kills_of(&[a, b], &[n, bn], 2, &[t], 1000.0);
    let burst = r.steps.iter().find(|s| s.name == PLAGUE_BURST).unwrap();
    let k = r.kills.unwrap();
    // Each pack: the first death bursts on the other for a full 200
    // (not the 10,000 a second the poison deals); the second's has no
    // one left to hit.
    // (Counted over a window that starts and ends mid-pack: near.)
    let near = |a: f64, b: f64| (a - b).abs() <= 0.02 * b;
    assert!(near(k.bursts_per_pack.unwrap(), 2.0), "{:?}", k);
    let packs_per_second = k.killed_per_second / 2.0;
    assert!(
        near(burst.pack_dps, packs_per_second * 200.0),
        "{} vs {}",
        burst.pack_dps,
        packs_per_second * 200.0
    );
}

#[test]
fn an_enemy_killed_without_plague_doesnt_burst() {
    // The support is on A, but A only hits: no poison, no Plague.
    let (a, n) = plague_step(0, 600.0, 0.0, true);
    let (b, bn, t) = burst_step(1.0);
    let r = kills_of(&[a, b], &[n, bn], 3, &[t], 1000.0);
    assert_eq!(r.kills.unwrap().bursts_per_pack, Some(0.0));
}

#[test]
fn plague_burst_without_kills_says_how_to_count_it() {
    let (a, n) = plague_step(1, 100.0, 100.0, true);
    let (b, bn, t) = burst_step(1.0);
    let r = simulate_with(&[a, b], &[n, bn], 1, None, 3, &[t]).unwrap();
    assert!(r.kills.is_none());
    assert!(
        r.notes.iter().any(|n| n.contains("Enemies die")),
        "{:?}",
        r.notes
    );
}

#[test]
fn bursting_plague_in_a_group_triggers_plague_burst_on_death() {
    let build = calc_build(&[("Viper Strike", 1, 1), (PLAGUE_BURST, 1, 2)]);
    let mut rotation = Rotation {
        steps: vec![step("Viper Strike")],
        pack: 5,
        ..Rotation::default()
    };
    let played = rotation.played_with(&build);
    let t = played
        .triggered
        .iter()
        .find(|t| t.kind == TriggerKind::OnDeath)
        .expect("burst");
    assert_eq!(played.steps[t.step].skill, PLAGUE_BURST);
    assert_eq!(t.by, vec!["Viper Strike".to_owned()]);
    assert_eq!(played.steps[t.step].targets, 0);
    // PoB works it out at its own normal monster's life...
    assert!(!played.steps[t.step].settings.contains_key(PLAGUE_STORED));
    // ...or at the rotation's, when the enemies die at one it gives.
    rotation.kills = true;
    rotation.enemy_life = Some(5000.0);
    let played = rotation.played_with(&build);
    let t = played
        .triggered
        .iter()
        .find(|t| t.kind == TriggerKind::OnDeath)
        .unwrap();
    assert_eq!(
        played.steps[t.step].settings[PLAGUE_STORED],
        serde_json::json!(1000.0)
    );
    // Enemies that die are map monsters, not a boss, on every step.
    for s in &played.steps {
        assert_eq!(
            s.settings[ENEMY_IS_BOSS],
            serde_json::json!("None"),
            "{}",
            s.skill
        );
    }
    rotation.kills = false;
    let played = rotation.played_with(&build);
    assert!(
        played
            .steps
            .iter()
            .all(|s| !s.settings.contains_key(ENEMY_IS_BOSS))
    );
}

#[test]
fn a_rotations_enemy_is_set_on_every_step() {
    // Ches (2026-12-22): passives against rare and unique enemies (Honed
    // Blade) counted for nothing with his mapping rotation.
    let build = CalcBuild::default();
    let mut rotation = Rotation {
        steps: vec![step("A"), step("B")],
        kills: true,
        ..Rotation::default()
    };
    // A step that says for itself keeps its own.
    rotation.steps[1]
        .settings
        .insert(ENEMY_IS_BOSS.into(), "Uber".into());
    for (enemy, boss, special) in [
        (Enemy::Normal, "None", false),
        (Enemy::Rare, "None", true),
        (Enemy::Boss, "Boss", true),
        (Enemy::Pinnacle, "Pinnacle", true),
    ] {
        rotation.enemy = Some(enemy);
        let played = rotation.played_with(&build);
        assert_eq!(played.steps[0].settings[ENEMY_IS_BOSS], boss);
        assert_eq!(played.steps[1].settings[ENEMY_IS_BOSS], "Uber");
        // The filler's too: every step is worked out against it.
        assert_eq!(played.steps.len(), 3);
        for s in &played.steps {
            assert_eq!(s.settings[ENEMY_IS_RARE], special, "{enemy:?}");
            assert_eq!(s.settings[RARES_NEARBY], u32::from(special));
        }
        // Kept by the word the command line takes.
        let word = serde_json::to_value(enemy).unwrap();
        assert_eq!(Enemy::parse(word.as_str().unwrap()), Some(enemy));
    }
    // None picked: nothing is said of it (the build's Configuration), and
    // the kept file doesn't change.
    rotation.enemy = None;
    rotation.kills = false;
    let played = rotation.played_with(&build);
    assert!(!played.steps[0].settings.contains_key(ENEMY_IS_RARE));
    assert!(
        !serde_json::to_string(&rotation)
            .unwrap()
            .contains("enemy\"")
    );
}

#[test]
fn a_rotation_whose_enemies_die_takes_pobs_life_unless_given() {
    let rotation = Rotation {
        steps: vec![step("A")],
        kills: true,
        ..Rotation::default()
    };
    let played = rotation.played_with(&CalcBuild::default());
    let mut n = numbers(1.0, 100.0, vec![]);
    n.enemy_life = Some(300.0);
    let all = vec![one(n.clone()); played.steps.len()];
    let r = simulate_rotation(&rotation, &played, &all).unwrap();
    assert!(close(r.kills.unwrap().life, 300.0));
    let given = Rotation {
        enemy_life: Some(200.0),
        ..rotation.clone()
    };
    let r = simulate_rotation(&given, &played, &all).unwrap();
    let k = r.kills.unwrap();
    assert!(close(k.life, 200.0));
    // Averaged from half that life to one and a half times it.
    assert_eq!(k.lives, Some((100.0, 300.0)));
    let k = at_one_life(&given, &played, &all).kills.unwrap();
    assert!(close(k.pack_seconds.unwrap(), 2.0), "{:?}", k);
    // No life anywhere: said, not guessed.
    let none = vec![one(numbers(1.0, 1.0, vec![])); played.steps.len()];
    assert!(simulate_rotation(&rotation, &played, &none).is_err());
    // Kept rotations from before read as enemies that never die.
    let old: Rotation = serde_json::from_str(r#"{"steps":[]}"#).unwrap();
    assert!(!old.kills && old.enemy_life.is_none());
}

fn calc_build(skills: &[(&str, u32, u32)]) -> CalcBuild {
    CalcBuild {
        skills: skills
            .iter()
            .map(|(name, group, active)| crate::pob::CalcSkill {
                name: (*name).into(),
                at: SkillAt {
                    group: *group,
                    active: *active,
                },
            })
            .collect(),
        ..CalcBuild::default()
    }
}

#[test]
fn an_ambush_empowers_the_next_melee_attacks_to_trigger_virulent_burst() {
    // Shroud, an Ambushing Viper Strike, Viper's Bite twice: the three
    // melee attacks after the ambush (Bite, Bite, the next cycle's
    // Viper Strike) each trigger Virulent Burst.
    let steps = [
        Step::new("Shroud"),
        step("Viper Strike"),
        step("Viper's Bite"),
        step("Viper's Bite"),
        triggered("Virulent Burst"),
    ];
    let answers = [
        one(numbers(1.0, 0.0, vec![])),
        one(melee(1.0, 10.0, vec![])),
        one(melee(1.0, 10.0, vec![])),
        one(melee(1.0, 10.0, vec![])),
        one(numbers(0.5, 6.0, vec![])),
    ];
    let by = vec!["Viper Strike".to_owned()];
    let trig = [Triggered {
        step: 4,
        by,
        kind: TriggerKind::AfterAmbush { attacks: 3 },
    }];
    let r = simulate_with(&steps, &answers, 4, None, 1, &trig).unwrap();
    let burst = r.steps.iter().find(|s| s.name == "Virulent Burst").unwrap();
    assert!(close(burst.uses_per_cycle, 3.0), "{}", burst.uses_per_cycle);
    assert!(burst.label.contains("triggered"), "{}", burst.label);
    // The count is the gem's, not written into the label.
    assert!(!burst.label.contains('3'), "{}", burst.label);
    // 4 s a cycle: 30 from the three attacks, 18 from the bursts.
    assert!(close(r.dps, 48.0 / 4.0), "{}", r.dps);
    // Without an ambush, nothing is empowered.
    let r = simulate_with(
        &steps[1..],
        &answers[1..],
        3,
        None,
        1,
        &[Triggered {
            step: 3,
            by: vec!["Viper Strike".into()],
            kind: TriggerKind::AfterAmbush { attacks: 3 },
        }],
    )
    .unwrap();
    assert!(r.steps.iter().all(|s| s.name != "Virulent Burst"));
}

#[test]
fn a_hit_triggers_a_skill_whenever_its_cooldown_is_up() {
    // Viper's Bite every second; Impaling Blade (5 s cooldown) on its hits.
    let mut blade = numbers(0.6, 50.0, vec![]);
    blade.cooldown = Some(5.0);
    let steps = [step("Viper's Bite"), triggered("Impaling Blade")];
    let answers = [one(melee(1.0, 10.0, vec![])), one(blade)];
    let trig = [Triggered {
        step: 1,
        by: vec!["Viper's Bite".into()],
        kind: TriggerKind::OnHit,
    }];
    let r = simulate_with(&steps, &answers, 1, None, 1, &trig).unwrap();
    assert!(close(r.dps, 10.0 + 50.0 / 5.0), "{}", r.dps);
}

#[test]
fn a_cloud_on_a_poisoned_target_lets_its_vipers_bite_while_it_lasts() {
    // A poisons (10 s), then the Volley makes a cloud of 8 s; its
    // vipers bite every 0.5 s for 4 each: 64 a 2 s cycle.
    let steps = [
        step("A"),
        Step {
            poisoned: Poisoned::Auto,
            ..step("Pestilent Volley")
        },
        triggered("Cloud of Vipers (Attack)"),
    ];
    let answers = [
        one(numbers(1.0, 0.0, vec![poison(1.0, 10.0, 10.0, Some(1.0))])),
        one(numbers(1.0, 0.0, vec![])),
        one(numbers(0.5, 4.0, vec![])),
    ];
    let trig = [Triggered {
        step: 2,
        by: vec!["Pestilent Volley".into()],
        kind: TriggerKind::InCloud { seconds: 8.0 },
    }];
    let r = simulate_with(&steps, &answers, 2, None, 1, &trig).unwrap();
    let vipers = r
        .steps
        .iter()
        .find(|s| s.name.starts_with("Cloud"))
        .unwrap();
    assert!(close(vipers.hit_dps, 64.0 / 2.0), "{}", vipers.hit_dps);
    // No poison, no cloud.
    let r = simulate_with(
        &steps[1..],
        &answers[1..],
        1,
        None,
        1,
        &[Triggered {
            step: 1,
            by: vec!["Pestilent Volley".into()],
            kind: TriggerKind::InCloud { seconds: 8.0 },
        }],
    )
    .unwrap();
    assert!(r.steps.iter().all(|s| !s.name.starts_with("Cloud")));
}

#[test]
fn the_skills_a_rotation_triggers_come_from_the_build() {
    let build = calc_build(&[
        ("Viper's Bite", 2, 1),
        ("Impaling Blade", 2, 2),
        ("Pestilent Volley", 3, 1),
        ("Cloud of Vipers (Attack)", 3, 2),
        ("Viper Strike", 5, 1),
        ("Virulent Burst", 5, 2),
        ("Shroud", 6, 1),
    ]);
    let rot = Rotation {
        steps: vec![
            Step::new("Shroud"),
            Step::new("Viper Strike"),
            Step::new("Viper's Bite"),
        ],
        ..Rotation::default()
    };
    let p = rot.played_with(&build);
    // The filler (Viper's Bite), then what the steps trigger; the
    // Volley isn't in the rotation, so its vipers aren't either.
    let names: Vec<&str> = p.steps.iter().map(|s| s.skill.as_str()).collect();
    assert_eq!(
        names,
        [
            "Shroud",
            "Viper Strike",
            "Viper's Bite",
            "Viper's Bite",
            "Impaling Blade",
            "Virulent Burst",
            "Viper's Bite"
        ]
    );
    assert!(p.steps[4].free && p.steps[5].free && p.steps[6].free);
    // The last: Viper's Bite's serpent (its own part).
    assert_eq!(p.steps[6].part, Some(2));
    // Virulent Burst explodes in an area: the whole pack; Impaling
    // Blade's single strike one enemy.
    assert_eq!((p.steps[4].targets, p.steps[5].targets), (1, 0));
    assert_eq!(p.triggered.len(), 3);
    assert_eq!(p.triggered[0].by, ["Viper's Bite"]);
    assert_eq!(p.triggered[1].kind, TriggerKind::AfterAmbush { attacks: 3 });
    // A triggered skill the user made a step of isn't added again.
    let mut own = rot.clone();
    own.steps.push(Step {
        free: true,
        ..Step::new("Virulent Burst")
    });
    assert_eq!(
        own.played_with(&build).triggered.len(),
        2,
        "Impaling Blade and the serpent"
    );
    // Turned off: none.
    let off = Rotation {
        no_triggers: true,
        ..rot
    };
    assert!(off.played_with(&build).triggered.is_empty());
    // The helper is asked about each.
    assert_eq!(off.asks(&build).unwrap().len(), 4);
}

#[test]
fn hits_after_an_ailment_count_as_inflicted_in_the_past_8_seconds() {
    // A poisons (1 s, 3 s poison); B then hits under the condition.
    let steps = [step("A"), step("B")];
    let answers = [
        one(numbers(1.0, 0.0, vec![poison(1.0, 10.0, 3.0, Some(1.0))])),
        one(numbers(1.0, 5.0, vec![])),
    ];
    let r = sim(&steps, &answers, None).unwrap();
    assert!(
        r.steps[1].conditions.iter().any(|c| c.contains("past 8")),
        "{:?}",
        r.steps[1].conditions
    );
    assert!(
        r.missing
            .iter()
            .any(|(at, s)| *at == 1 && s.get(AILMENT_RECENTLY) == Some(&true.into()))
    );
}

/// (build-math audit) A skill that poisons on 40% of its hits, twice a second,
/// lands about 6 poisons every 8 seconds, so its hits are always
/// "after a Damaging Ailment inflicted in the past 8 seconds" (the
/// Shadow's Weak Points). The play-out used to count an ailment as landed only
/// when one use's average is half a poison or more, so the condition
/// never came on, and PoB never worked the skill out under it.
#[test]
fn poisons_on_a_chance_under_half_still_count_as_inflicted_lately() {
    let steps = [step("A")];
    let answers = [one(numbers(
        0.5,
        10.0,
        vec![poison(0.4, 10.0, 2.0, Some(1.0))],
    ))];
    let r = sim(&steps, &answers, None).unwrap();
    assert!(
        r.steps[0].conditions.iter().any(|c| c.contains("past 8")),
        "never under the condition: {:?}; missing {:?}",
        r.steps[0].conditions,
        r.missing
    );
}

/// (Ches, 2026-12-19: "Why is it telling me Moment of Truth will give
/// me 11k dps?") PoB has no play-out of "Have you Crit Recently?": it
/// is a Configuration tick, off by default, so "40% increased Critical
/// Damage Bonus if you haven't dealt a Critical Hit Recently" (Moment
/// of Truth) counted on every hit of a skill that crits most uses,
/// and the optimizer offered it as +21% rotation DPS. The rotation
/// plays it out instead, as it does an ailment inflicted lately: a
/// skill critting on half its uses, twice a second, has almost surely
/// crit in the last 4 seconds, so its uses are worked out with the
/// condition on.
#[test]
fn hits_after_likely_crits_count_as_crit_recently() {
    let steps = [step("A")];
    let crit = "conditionCritRecently";
    let mut answer = by_conditions(100.0, &[(crit, -90.0)], &steps[0], &[&[], &[crit]]);
    for n in &mut answer.variants {
        n.use_time = Some(0.5);
        n.crit_chance = Some(0.5);
    }
    let r = sim(&steps, &[answer], None).unwrap();
    assert!(
        r.steps[0].conditions.contains(&"crit recently".to_owned()),
        "never under the condition: {:?}; missing {:?}",
        r.steps[0].conditions,
        r.missing
    );
    // The steady state is the crit-recently numbers (10 a hit, twice a
    // second), the first use's 100 aside.
    assert!(r.steps[0].hit_dps < 25.0, "{}", r.steps[0].hit_dps);
}

/// The other side: a step that can't crit is worked out with "crit
/// recently" off, said outright, even when the build's Configuration
/// has it ticked (as with Ambushing: the build's tick can't leak into
/// a step the rotation plays out itself).
#[test]
fn steps_that_cant_crit_never_count_as_crit_recently() {
    let a = step("A");
    let v = a.variants();
    assert_eq!(
        v[0].get("conditionCritRecently"),
        Some(&serde_json::Value::Bool(false)),
        "{:?}",
        v[0]
    );
}

/// A rare crit (5% a use, one use a second: about 19% to have crit in
/// any 4 seconds) leaves "haven't crit recently" mostly true: off.
#[test]
fn rare_crits_dont_count_as_crit_recently() {
    let steps = [step("A")];
    let crit = "conditionCritRecently";
    let mut answer = by_conditions(100.0, &[(crit, -90.0)], &steps[0], &[&[], &[crit]]);
    for n in &mut answer.variants {
        n.crit_chance = Some(0.05);
    }
    let r = sim(&steps, &[answer], None).unwrap();
    assert!(
        !r.steps[0].conditions.contains(&"crit recently".to_owned()),
        "{:?}",
        r.steps[0].conditions
    );
    assert!(close(r.steps[0].hit_dps, 100.0), "{}", r.steps[0].hit_dps);
}

#[test]
fn hits_after_a_projectile_attack_count_as_hit_with_one_recently() {
    // A, a projectile attack, hits; B then hits under the condition
    // (Pursuit on Viper's Bite after Pestilent Volley). C after B
    // without A: no projectile hit counted from a melee one.
    let mut a = numbers(1.0, 5.0, vec![]);
    a.projectile = true;
    let steps = [step("A"), step("B")];
    let answers = [one(a), one(numbers(1.0, 5.0, vec![]))];
    let r = sim(&steps, &answers, None).unwrap();
    assert!(
        r.missing
            .iter()
            .any(|(at, s)| *at == 1 && s.get(HIT_PROJECTILE_RECENTLY) == Some(&true.into())),
        "{:?}",
        r.missing
    );
    let plain = [
        one(numbers(1.0, 5.0, vec![])),
        one(numbers(1.0, 5.0, vec![])),
    ];
    let r = sim(&steps, &plain, None).unwrap();
    assert!(
        r.missing
            .iter()
            .all(|(_, s)| s.get(HIT_PROJECTILE_RECENTLY) != Some(&true.into()))
    );
}

// The skill rotation audit (Ches asked, 2026-12-18): each test below
// failed before its fix.

/// PoB's poison DPS for a skill used over and over is the strongest of
/// the poisons overlapping then (its roll shifted towards the top),
/// which is right for the one the limit counts while the skill is used
/// that often. A poison that always counts (turned Necrotic, or
/// re-inflicted) is one application at the average roll, and a skill
/// used less often overlaps fewer: each counted the top-shifted number
/// (Ches's Viper Strike: about 1.5x for every Necrotic poison).
#[test]
fn poisons_that_all_count_deal_one_applications_damage() {
    // PoB: 3 overlapping (used every 0.5 s, 1.5 s each), the strongest
    // of them 150 a second; one on its own 100.
    let mut p = poison(1.0, 150.0, 1.5, Some(1.0));
    p.single_dps = Some(100.0);
    p.stacks = Some(3.0);
    let every = |t: f64| one(numbers(t, 0.0, vec![p.clone()]));
    // Used as PoB assumes, the limit counting the strongest: PoB's own.
    let r = sim(&[step("A")], &[every(0.5)], None).unwrap();
    assert!(close(r.dps, 150.0), "{}", r.dps);
    // Each turned Necrotic as it lands: all three count, each one
    // application (not 3 x 150).
    let turned = Step {
        necrotic: true,
        ..step("A")
    };
    let r = sim(&[turned], &[every(0.5)], None).unwrap();
    assert!(close(r.dps, 300.0), "{}", r.dps);
    // Used every 1.5 s: never more than one on, so no stronger than one.
    let r = sim(&[step("A")], &[every(1.5)], None).unwrap();
    assert!(close(r.dps, 100.0), "{}", r.dps);
}

/// A 10% poison chance leaves a tenth of a poison on average: the enemy
/// is not "Poisoned" for every use after the first, as it was (any
/// trace counted). More likely than not, as for an ailment inflicted
/// lately.
#[test]
fn a_rarely_poisoned_enemy_isnt_counted_as_poisoned() {
    let mut s = step("A");
    s.poisoned = Poisoned::Auto;
    let p = vec![poison(0.1, 10.0, 2.0, Some(1.0))];
    let answer = StepAnswer {
        variants: vec![numbers(1.0, 10.0, p.clone()), numbers(1.0, 1000.0, p)],
        asked: s.variants(),
    };
    let r = sim(&[s], &[answer], None).unwrap();
    assert!(
        r.steps[0].poisoned_share < 0.01,
        "{}",
        r.steps[0].poisoned_share
    );
    assert!(close(r.hit_dps, 10.0), "{}", r.hit_dps);
}

/// Cloud of Vipers' vipers bite once every use time while the cloud
/// lasts, not all at once when the Volley lands: with a poison limit
/// of 1, eight bites at once counted one poison for its 1 s, where
/// eight a second apart keep one on the whole 8 s.
#[test]
fn a_clouds_vipers_bite_over_its_whole_duration() {
    let steps = [
        Step {
            poisoned: Poisoned::Auto,
            ..step("Pestilent Volley")
        },
        triggered("Cloud of Vipers (Attack)"),
    ];
    // The Volley keeps the enemy Poisoned (a weak poison of 100 s).
    let answers = [
        one(numbers(
            8.0,
            0.0,
            vec![poison(1.0, 0.001, 100.0, Some(1.0))],
        )),
        one(numbers(1.0, 0.0, vec![poison(1.0, 100.0, 1.0, Some(1.0))])),
    ];
    let trig = [Triggered {
        step: 1,
        by: vec!["Pestilent Volley".into()],
        kind: TriggerKind::InCloud { seconds: 8.0 },
    }];
    let r = simulate_with(&steps, &answers, 1, None, 1, &trig).unwrap();
    let vipers = r
        .steps
        .iter()
        .find(|s| s.name.starts_with("Cloud"))
        .unwrap();
    assert!(
        close(vipers.uses_per_cycle, 8.0),
        "{}",
        vipers.uses_per_cycle
    );
    assert!(vipers.ailment_dps > 99.0, "{}", vipers.ailment_dps);
}

/// Pestilent Volley used while a cooldown runs still leaves its gas:
/// the filler kept the step's skill but dropped its spread.
#[test]
fn a_pestilent_volley_filler_spreads_its_gas_too() {
    let rot = Rotation {
        steps: vec![Step::new("Viper Strike"), Step::new("Pestilent Volley")],
        filler: Some("Pestilent Volley".into()),
        ..Rotation::default()
    };
    assert_eq!(rot.filler_step().unwrap().spread, Some(0));
}

/// A filler with a cooldown of its own is used again once that is up,
/// rather than the rest of the other step's cooldown waited out.
#[test]
fn a_filler_with_a_cooldown_is_used_again_when_ready() {
    let a = StepNumbers {
        cooldown: Some(5.0),
        ..numbers(1.0, 0.0, vec![])
    };
    let b = StepNumbers {
        cooldown: Some(1.0),
        ..numbers(0.5, 10.0, vec![])
    };
    let r = simulate(&[step("A"), step("B")], &[one(a), one(b)], 1, Some(1), 1).unwrap();
    assert!(close(r.cycle_seconds, 5.0), "{}", r.cycle_seconds);
    let filler = r.steps.iter().find(|s| s.label.starts_with("B")).unwrap();
    // B at 1, 2, 3 and 4 s (not only at 1 s, then a wait to 5).
    assert!(
        close(filler.uses_per_cycle, 4.0),
        "{}",
        filler.uses_per_cycle
    );
}

/// A use under settings PoB hasn't worked out yet takes the numbers of
/// the settings closest to them, not the step's first (the Ambushing
/// Viper Strike counted as a plain one): the optimizer works every try
/// out under the settings asked once, so this is its answer too.
#[test]
fn settings_not_worked_out_take_the_closest_numbers() {
    let mut shroud = Step::new("Shroud");
    shroud.effects.push(Effect {
        setting: "conditionEnemyBlinded".into(),
        lasts: Lasts::NextAttack,
    });
    let mut strike = step("Viper Strike");
    strike.poisoned = Poisoned::Auto;
    let strike_answer = StepAnswer {
        variants: vec![
            numbers(1.0, 10.0, vec![]),
            numbers(1.0, 20.0, vec![]),
            numbers(1.0, 100.0, vec![]),
        ],
        asked: vec![
            strike.settings_with(&[], false),
            strike.settings_with(&[AILMENT_RECENTLY], true),
            strike.settings_with(&[AMBUSHING, IN_STEALTH], false),
        ],
    };
    let r = sim(
        &[shroud, strike],
        &[one(numbers(1.0, 0.0, vec![])), strike_answer],
        None,
    )
    .unwrap();
    // Ambushing, in Stealth, the enemy Blinded: not worked out, the
    // Ambushing numbers are closest.
    assert!(!r.missing.is_empty());
    assert!(close(r.steps[1].hit, 100.0), "{}", r.steps[1].hit);
}

/// Settings PoB never worked out (its rounds ran out) say so in the
/// window too, not only on the command line.
#[test]
fn a_rotation_with_settings_not_worked_out_notes_it() {
    let build = calc_build(&[("A", 1, 1)]);
    let rot = Rotation {
        steps: vec![step("A")],
        ..Rotation::default()
    };
    let answer = StepAnswer {
        variants: vec![numbers(1.0, 10.0, vec![])],
        asked: vec![Settings::new()],
    };
    let worked = RotationWorked::from_known(
        &rot,
        &[answer.clone(), answer],
        RotationAnswer {
            build,
            steps: Vec::new(),
            unknown_settings: Vec::new(),
            skill_parts: Vec::new(),
        },
        Vec::new(),
    );
    let r = worked.result.unwrap();
    assert!(!r.missing.is_empty());
    assert!(
        r.notes.iter().any(|n| n.contains("worked out")),
        "{:?}",
        r.notes
    );
}

/// Ches plays Viper's Bite only on a Poisoned enemy, Viper Strike when
/// it isn't (2026-12-19): while a cooldown runs, the filler for an
/// unpoisoned enemy takes over whenever the poison has run out.
#[test]
fn the_filler_for_an_unpoisoned_enemy_poisons_it_again() {
    let a = StepNumbers {
        cooldown: Some(5.0),
        ..numbers(1.0, 0.0, vec![poison(1.0, 10.0, 1.5, Some(1.0))])
    };
    let bite = Step {
        necrotic: true,
        ..step("Viper's Bite")
    };
    let steps = [step("A"), bite, step("Viper Strike")];
    let answers = [
        one(a),
        one(numbers(1.0, 5.0, vec![])),
        one(numbers(1.0, 7.0, vec![poison(1.0, 10.0, 1.5, Some(1.0))])),
    ];
    let rows = |r: &RotationResult| {
        let uses = |start: &str| {
            r.steps
                .iter()
                .filter(|s| s.label.starts_with(start))
                .map(|s| s.uses_per_cycle)
                .sum::<f64>()
        };
        (uses("Viper's Bite"), uses("Viper Strike"))
    };
    // Bite alone: bites at 1, 2, 3 and 4 s, the poison gone from 2.5 s.
    let r = simulate_fillers(&steps, &answers, 1, Some(1), None, 1, &[]).unwrap();
    assert_eq!(rows(&r), (4.0, 0.0));
    // A poisons to 1.5 s; Bite at 1 s turns it and refreshes it to
    // 2.5 s; Bite at 2 s; at 3 s it has run out: Viper Strike; Bite at 4 s.
    let r = simulate_fillers(&steps, &answers, 1, Some(1), Some(2), 1, &[]).unwrap();
    assert_eq!(rows(&r), (3.0, 1.0));
    let strike = r
        .steps
        .iter()
        .find(|s| s.label.starts_with("Viper Strike"))
        .unwrap();
    assert!(strike.label.contains("isn't Poisoned"), "{}", strike.label);
}

/// The rotation keeps the second filler, and plays it after the first.
#[test]
fn a_rotation_names_its_filler_for_an_unpoisoned_enemy() {
    let build = calc_build(&[
        ("Shroud", 1, 1),
        ("Viper Strike", 2, 1),
        ("Viper's Bite", 3, 1),
    ]);
    let mut rot = Rotation {
        steps: vec![
            Step::new("Shroud"),
            Step::new("Viper Strike"),
            Step::new("Viper's Bite"),
        ],
        filler_unpoisoned: Some("Viper Strike".into()),
        ..Rotation::default()
    };
    let p = rot.played_with(&build);
    assert_eq!(p.filler, Some(3));
    assert_eq!(p.filler_unpoisoned, Some(4));
    assert_eq!(p.steps[3].skill, "Viper's Bite");
    assert_eq!(p.steps[4].skill, "Viper Strike");
    assert!(!p.steps[4].ambush);
    let text = serde_json::to_string(&rot).unwrap();
    assert!(text.contains("filler_unpoisoned"));
    assert_eq!(serde_json::from_str::<Rotation>(&text).unwrap(), rot);
    // The same skill as the filler, or waiting: no second filler.
    rot.filler_unpoisoned = Some("Viper's Bite".into());
    assert_eq!(rot.played_with(&build).filler_unpoisoned, None);
    rot.filler_unpoisoned = Some("Viper Strike".into());
    rot.wait = true;
    assert_eq!(rot.played_with(&build).filler_unpoisoned, None);
}

/// Viper Strike's gem says how many melee attacks an Ambush Empowers:
/// 3 at gem levels 1 to 9, 4 from 10, 5 from 20 (PoB's skill data,
/// `viper_strike_on_first_hit_from_stealth_empower_the_next_X_...`).
/// Ches saw a 4 over the skill in game (2026-12-19) while the
/// rotation always counted 3: the count PoB reads from the gem wins.
#[test]
fn an_ambush_empowers_as_many_attacks_as_the_gem_says() {
    let steps = [
        Step::new("Shroud"),
        step("Viper Strike"),
        Step {
            times: 4,
            ..step("Viper's Bite")
        },
        triggered("Virulent Burst"),
    ];
    let strike = StepNumbers {
        empowers: Some(4.0),
        ..melee(1.0, 10.0, vec![])
    };
    let answers = [
        one(numbers(1.0, 0.0, vec![])),
        one(strike),
        one(melee(1.0, 10.0, vec![])),
        one(numbers(0.5, 6.0, vec![])),
    ];
    let trig = [Triggered {
        step: 3,
        by: vec!["Viper Strike".into()],
        kind: TriggerKind::AfterAmbush {
            attacks: EMPOWERED_ATTACKS,
        },
    }];
    let r = simulate_with(&steps, &answers, 3, None, 1, &trig).unwrap();
    let burst = r.steps.iter().find(|s| s.name == "Virulent Burst").unwrap();
    assert!(close(burst.uses_per_cycle, 4.0), "{}", burst.uses_per_cycle);
}

/// The numbers of Viper's Bite's serpent: a hit of 5 and one Necrotic
/// Poison of 6 a second for 2 s per hit.
fn serpent_numbers() -> StepNumbers {
    StepNumbers {
        name: Some("Viper's Bite".into()),
        ..numbers(
            1.0,
            5.0,
            vec![AilmentNumbers {
                necrotic: Some(true),
                limit: None,
                ..poison(1.0, 6.0, 2.0, None)
            }],
        )
    }
}

/// A poisons (10 a second for 4 s, one at a time), then Viper's Bite
/// turns it Necrotic: 40 damage to come, past the 20 the serpent asks
/// for, so the serpent comes and hits twice ("deals damage when it
/// emerges and again when its jaws slam shut"), each hit leaving a
/// Necrotic Poison. PoB has the serpent as Viper's Bite's second part
/// but nothing uses it: until now the rotation left it out, so a Bite
/// rotation lost to Viper Strike alone, the other way round from what
/// Ches finds in game (2026-12-19).
#[test]
fn a_bite_that_turns_enough_poison_lures_the_serpent() {
    let bite = StepNumbers {
        serpent_threshold: Some(20.0),
        ..melee(1.0, 0.0, vec![])
    };
    let steps = [
        step("A"),
        Step {
            necrotic: true,
            ..step("Viper's Bite")
        },
        Step {
            part: Some(2),
            targets: 0,
            ..triggered("Viper's Bite")
        },
    ];
    let answers = [
        one(numbers(1.0, 0.0, vec![poison(1.0, 10.0, 4.0, Some(1.0))])),
        one(bite.clone()),
        one(serpent_numbers()),
    ];
    let trig = [Triggered {
        step: 2,
        by: vec!["Viper's Bite".into()],
        kind: TriggerKind::Serpent {
            hits: SERPENT_HITS,
            threshold: true,
        },
    }];
    let r = simulate_with(&steps, &answers, 2, None, 1, &trig).unwrap();
    let serpent = r
        .steps
        .iter()
        .find(|s| s.label.contains("serpent"))
        .expect("the serpent is played");
    // Two hits of 5 and two poisons of 6 x 2 s each, every 2 s cycle.
    assert!(
        close(serpent.uses_per_cycle, 2.0),
        "{}",
        serpent.uses_per_cycle
    );
    assert!(close(serpent.hit_dps, 10.0 / 2.0), "{}", serpent.hit_dps);
    assert!(
        close(serpent.ailment_dps, 24.0 / 2.0),
        "{}",
        serpent.ailment_dps
    );
    // Its area: on a pack of 3, both hits land on all three.
    let pack = simulate_with(&steps, &answers, 2, None, 3, &trig).unwrap();
    let s = pack
        .steps
        .iter()
        .find(|s| s.label.contains("serpent"))
        .unwrap();
    assert!(
        close(s.pack_dps, 3.0 * (10.0 + 24.0) / 2.0),
        "{}",
        s.pack_dps
    );
    // Too little poison on the target: no serpent. (What counts is all the
    // poison still to come once the Bite has turned it: the 40 it turns
    // and the 20 left of the one it turned a cycle before, 60, short of
    // 100.)
    let mut weak = answers.clone();
    weak[1] = one(StepNumbers {
        serpent_threshold: Some(100.0),
        ..bite
    });
    let r = simulate_with(&steps, &weak, 2, None, 1, &trig).unwrap();
    assert!(r.steps.iter().all(|s| !s.label.contains("serpent")));
    // Without the threshold (a rotation's default: Ches, 2026-12-20, his
    // serpent comes on every Bite in game), the same weak Bite lures it.
    let mut any = trig.clone();
    any[0].kind = TriggerKind::Serpent {
        hits: SERPENT_HITS,
        threshold: false,
    };
    let r = simulate_with(&steps, &weak, 2, None, 1, &any).unwrap();
    let serpent = r
        .steps
        .iter()
        .find(|s| s.label.contains("serpent"))
        .expect("the serpent comes without the threshold");
    assert!(
        close(serpent.uses_per_cycle, 2.0),
        "{}",
        serpent.uses_per_cycle
    );
}

/// A rotation kept before the option (and a new one) leaves the
/// threshold out; one that sets it keeps it.
#[test]
fn the_serpents_threshold_is_off_unless_asked() {
    let old: Rotation = serde_json::from_str(r#"{"steps":[]}"#).unwrap();
    assert!(!old.serpent_threshold);
    let on: Rotation = serde_json::from_str(r#"{"steps":[],"serpent_threshold":true}"#).unwrap();
    assert!(on.serpent_threshold);
}

/// An Empowered Viper's Bite: its Virulent Burst lands with the
/// Bite's hit, and the Bite turns every regular poison on the target,
/// the burst's too. Until 2026-12-19 the burst came after the turn:
/// its weak regular poison stayed, Lethal Venom's one-regular-poison
/// rule refused the next Viper Strike's strong one, and the Bite after
/// turned only the burst's, too little for the serpent. So only 2 of
/// the 4 Bites in Ches's Shroud cycle lured it, where in game (Ches,
/// 2026-12-19) every Bite after a Viper Strike does.
#[test]
fn an_empowered_bite_turns_its_own_bursts_poison_too() {
    let steps = [
        Step::new("Shroud"),
        Step {
            ambush: true,
            ..step("Viper Strike")
        },
        Step {
            necrotic: true,
            ..step("Viper's Bite")
        },
        step("Viper Strike"),
        Step {
            necrotic: true,
            ..step("Viper's Bite")
        },
        step("Viper Strike"),
        Step {
            necrotic: true,
            ..step("Viper's Bite")
        },
        triggered("Virulent Burst"),
        Step {
            part: Some(2),
            targets: 0,
            ..triggered("Viper's Bite")
        },
    ];
    // Viper Strike: 300 a second for 2 s (600 to come); the burst's:
    // 100 a second (200); the serpent asks for 400.
    let strike = StepNumbers {
        empowers: Some(4.0),
        one_regular_poison: true,
        ..melee(0.8, 0.0, vec![poison(1.0, 300.0, 2.0, Some(1.0))])
    };
    let bite = StepNumbers {
        serpent_threshold: Some(400.0),
        one_regular_poison: true,
        ..melee(0.8, 0.0, vec![])
    };
    let burst = StepNumbers {
        one_regular_poison: true,
        ..numbers(0.5, 0.0, vec![poison(1.0, 100.0, 2.0, Some(1.0))])
    };
    let shroud = StepNumbers {
        cooldown: Some(4.0),
        ..numbers(0.5, 0.0, vec![])
    };
    let answers = [
        one(shroud),
        one(strike.clone()),
        one(bite.clone()),
        one(strike.clone()),
        one(bite.clone()),
        one(strike),
        one(bite),
        one(burst),
        one(serpent_numbers()),
    ];
    let trig = [
        Triggered {
            step: 7,
            by: vec!["Viper Strike".into()],
            kind: TriggerKind::AfterAmbush {
                attacks: EMPOWERED_ATTACKS,
            },
        },
        Triggered {
            step: 8,
            by: vec!["Viper's Bite".into()],
            kind: TriggerKind::Serpent {
                hits: SERPENT_HITS,
                threshold: true,
            },
        },
    ];
    let r = simulate_with(&steps, &answers, 7, None, 1, &trig).unwrap();
    let serpent = r
        .steps
        .iter()
        .find(|s| s.label.contains("serpent"))
        .expect("the serpent is played");
    // Every one of the 3 Bites lures it: 2 hits each.
    assert!(
        close(serpent.uses_per_cycle, 6.0),
        "{}",
        serpent.uses_per_cycle
    );
    // Each Viper Strike after the first Bite lands its poison.
    assert!(r.steps[3].ailment_dps > 0.0, "{}", r.steps[3].ailment_dps);
    assert!(r.steps[5].ailment_dps > 0.0, "{}", r.steps[5].ailment_dps);
}

/// A skill with stored uses (Shrapnel Trap: 4 against a 3 s
/// cooldown) is used that many times in a row, and they come back one
/// at a time: four thrown at once are all back 4 cooldowns later.
#[test]
fn stored_uses_go_in_a_row_and_come_back_one_at_a_time() {
    let trap = StepNumbers {
        cooldown: Some(3.0),
        stored_uses: Some(4.0),
        ..numbers(0.5, 10.0, vec![])
    };
    let steps = [
        Step {
            times: 4,
            ..step("Trap")
        },
        step("B"),
    ];
    let answers = [one(trap.clone()), one(numbers(5.0, 0.0, vec![]))];
    // Four throws (2 s), B (5 s), then the uses come back at 3, 6, 9
    // and 12 s after the first throw: a cycle every 12 s.
    let r = simulate(&steps, &answers, 2, None, 1).unwrap();
    assert!(close(r.cycle_seconds, 12.0), "{}", r.cycle_seconds);
    assert!(close(r.steps[0].uses_per_cycle, 4.0));
    // With one use: a throw every 3 s, then B: 9.5 + 5 s.
    let one_use = [
        one(StepNumbers {
            stored_uses: None,
            ..trap
        }),
        answers[1].clone(),
    ];
    let r = simulate(&steps, &one_use, 2, None, 1).unwrap();
    assert!(close(r.cycle_seconds, 14.5), "{}", r.cycle_seconds);
}

/// Steps in two weapon sets: each change of set swaps weapons first,
/// which takes PoB's weapon swap time, and the result says so.
#[test]
fn a_step_in_the_other_weapon_set_swaps_weapons_first() {
    let set = |s: f64| StepNumbers {
        weapon_set: Some(s),
        swap_time: Some(0.25),
        ..numbers(1.0, 10.0, vec![])
    };
    let steps = [step("A"), step("B")];
    let r = simulate(&steps, &[one(set(1.0)), one(set(2.0))], 2, None, 1).unwrap();
    // Two uses of 1 s and two swaps of 0.25 s a cycle.
    assert!(close(r.cycle_seconds, 2.5), "{}", r.cycle_seconds);
    assert!(
        r.notes.iter().any(|n| n.contains("Swapping weapons")),
        "{:?}",
        r.notes
    );
    // Both in one set: no swap.
    let r = simulate(&steps, &[one(set(1.0)), one(set(1.0))], 2, None, 1).unwrap();
    assert!(close(r.cycle_seconds, 2.0), "{}", r.cycle_seconds);
    assert!(!r.notes.iter().any(|n| n.contains("Swapping weapons")));
}

/// A trap thrown in Stealth goes off only once Stealth ends ("Traps
/// cannot be triggered while you are in Stealth"), and throwing it
/// doesn't end Stealth: Shroud, the trap, then Viper Strike ambushes,
/// and the trap's poison comes after Viper Strike's. With Lethal
/// Venom (one regular poison), the trap's weaker poison is the one
/// refused, where landing first it would refuse Viper Strike's.
#[test]
fn a_trap_thrown_in_stealth_goes_off_when_stealth_ends() {
    let steps = [
        Step::new("Shroud"),
        step("Trap"),
        Step {
            ambush: true,
            ..step("Viper Strike")
        },
    ];
    let trap = StepNumbers {
        trap: true,
        keeps_stealth: true,
        one_regular_poison: true,
        ..numbers(0.5, 5.0, vec![poison(1.0, 10.0, 2.0, Some(1.0))])
    };
    let strike = StepNumbers {
        one_regular_poison: true,
        ..melee(1.0, 20.0, vec![poison(1.0, 100.0, 2.0, Some(1.0))])
    };
    let answers = [
        one(numbers(0.5, 0.0, vec![])),
        one(trap.clone()),
        one(strike),
    ];
    let r = simulate(&steps, &answers, 3, None, 1).unwrap();
    // Viper Strike ambushed: the trap kept Stealth.
    assert!(
        r.steps[2].conditions.contains(&"Ambushing".to_owned()),
        "{:?}",
        r.steps[2].conditions
    );
    // Its poison landed; the trap's, after it, was refused.
    assert!(r.steps[2].ailment_dps > 50.0, "{}", r.steps[2].ailment_dps);
    assert!(r.steps[1].ailment_dps < 1e-9, "{}", r.steps[1].ailment_dps);
    // The trap's hit still counts.
    assert!(r.steps[1].hit_dps > 0.0);
    // Not a trap: it lands as thrown, and its poison refuses Viper
    // Strike's.
    let mut plain = answers.clone();
    plain[1] = one(StepNumbers {
        trap: false,
        ..trap
    });
    let r = simulate(&steps, &plain, 3, None, 1).unwrap();
    assert!(r.steps[1].ailment_dps > 0.0, "{}", r.steps[1].ailment_dps);
    assert!(r.steps[2].ailment_dps < 1e-9, "{}", r.steps[2].ailment_dps);
}

/// A trap's gas cloud (Poison Trap) keeps one Necrotic Poison on the
/// enemy while the cloud lasts, the last one then running out: "a
/// target has one Necrotic Poison from gas clouds at a time", so a
/// second cloud replaces it rather than adding one.
#[test]
fn a_gas_clouds_poison_is_one_at_a_time_and_lasts_the_cloud() {
    let gas = AilmentNumbers {
        necrotic: Some(true),
        limit: None,
        gas: Some(true),
        cloud: Some(8.0),
        ..poison(1.0, 10.0, 2.0, None)
    };
    let trap = numbers(1.0, 0.0, vec![gas]);
    // Thrown every 20 s: 10 a second for 8 + 2 s, then nothing.
    let r = simulate(
        &[step("Trap"), step("Wait")],
        &[one(trap.clone()), one(numbers(19.0, 0.0, vec![]))],
        2,
        None,
        1,
    )
    .unwrap();
    assert!(close(r.dps, 10.0 * 10.0 / 20.0), "{}", r.dps);
    // Thrown every second: still one at a time, 10 a second.
    let r = simulate(&[step("Trap")], &[one(trap.clone())], 1, None, 1).unwrap();
    assert!(close(r.dps, 10.0), "{}", r.dps);
    // A trap goes off in an area: the cloud reaches the whole pack.
    let thrown = StepNumbers { trap: true, ..trap };
    let r = simulate(&[step("Trap")], &[one(thrown)], 1, None, 3).unwrap();
    assert!(close(r.pack_dps, 30.0), "{}", r.pack_dps);
}

/// A rotation with Viper's Bite plays its serpent: the Bite worked out
/// as its Strike part, the serpent as its Serpent part, used by itself
/// and reaching what the rotation says (the whole pack unless told).
#[test]
fn a_rotation_with_vipers_bite_has_its_serpent() {
    let build = calc_build(&[("Viper Strike", 1, 1), ("Viper's Bite", 2, 1)]);
    let rot = Rotation {
        steps: vec![Step::new("Viper Strike"), Step::new("Viper's Bite")],
        ..Rotation::default()
    };
    let p = rot.played_with(&build);
    let serpent = p
        .triggered
        .iter()
        .find(|t| matches!(t.kind, TriggerKind::Serpent { .. }))
        .expect("the serpent is played");
    let s = &p.steps[serpent.step];
    assert_eq!(
        (s.skill.as_str(), s.part, s.free),
        ("Viper's Bite", Some(2), true)
    );
    assert_eq!(s.targets, 0);
    assert_eq!(serpent.by, ["Viper's Bite"]);
    let asks = rot.asks(&build).unwrap();
    assert_eq!(asks[1].part, Some(1), "the Bite itself is its Strike");
    assert_eq!(asks[serpent.step].part, Some(2));
    // Told to reach 2 enemies; told to leave triggers out: none.
    let two = Rotation {
        serpent_targets: 2,
        ..rot.clone()
    };
    let p = two.played_with(&build);
    let t = p
        .triggered
        .iter()
        .find(|t| matches!(t.kind, TriggerKind::Serpent { .. }))
        .unwrap();
    assert_eq!(p.steps[t.step].targets, 2);
    let off = Rotation {
        no_triggers: true,
        ..rot
    };
    assert!(off.played_with(&build).triggered.is_empty());
}

/// Ethereal Knives' Impales: an attack step that leaves 3 Impales of
/// 30 each per use, then a step whose attack hit Extracts one (Viper's
/// Bite): 30 a Bite, counted to the knives. PoB-PoE2 0.26 has no
/// Impale at all (Ches's 6 Impale nodes counted 0, 2026-12-17).
#[test]
fn an_attack_hit_extracts_one_impale_a_hit() {
    let knives = StepNumbers {
        impales: Some(ImpaleNumbers {
            per_use: 3.0,
            magnitude: 30.0,
            spectral: false,
            limit: None,
            ..ImpaleNumbers::default()
        }),
        ..numbers(1.0, 0.0, vec![])
    };
    let bite = StepNumbers {
        attack_hit: true,
        ..numbers(1.0, 10.0, vec![])
    };
    let steps = [step("Ethereal Knives"), step("Viper's Bite")];
    let r = sim(&steps, &[one(knives.clone()), one(bite.clone())], None).unwrap();
    let k = r
        .steps
        .iter()
        .find(|s| s.label.starts_with("Ethereal"))
        .unwrap();
    // One Bite a 2 s cycle extracts one Impale of 30.
    assert!(close(k.hit_dps, 30.0 / 2.0), "{}", k.hit_dps);
    // Three Bites a cycle extract three, never more than were left.
    let steps = [
        step("Ethereal Knives"),
        Step {
            times: 5,
            ..step("Viper's Bite")
        },
    ];
    let r = sim(&steps, &[one(knives.clone()), one(bite)], None).unwrap();
    let k = r
        .steps
        .iter()
        .find(|s| s.label.starts_with("Ethereal"))
        .unwrap();
    assert!(close(k.hit_dps, 90.0 / 6.0), "{}", k.hit_dps);
    // A hit that can Impale can't Extract: knives alone deal nothing.
    let r = sim(&[step("Ethereal Knives")], &[one(knives)], None).unwrap();
    assert!(close(r.dps, 0.0), "{}", r.dps);
}

/// At most 20 Impales on an enemy; each Extraction takes the strongest.
#[test]
fn impales_stop_at_twenty_and_the_strongest_goes_first() {
    let mut t = Target::default();
    t.impale(
        &ImpaleNumbers {
            per_use: 15.0,
            magnitude: 10.0,
            spectral: false,
            limit: None,
            ..ImpaleNumbers::default()
        },
        0.0,
        0,
    );
    t.impale(
        &ImpaleNumbers {
            per_use: 15.0,
            magnitude: 50.0,
            spectral: false,
            limit: None,
            ..ImpaleNumbers::default()
        },
        0.0,
        1,
    );
    assert!(close(t.impales.iter().map(|i| i.weight).sum::<f64>(), 20.0));
    let got = t.extract(1.0);
    assert_eq!(got.len(), 1);
    assert!(close(got[0].magnitude, 50.0) && got[0].source == 1);
}

/// "You can apply +N Maximum Impales on targets" raises the limit;
/// "N% Surpassing chance to extract an additional Impale" makes each
/// attack hit Extract 1 + N/100 on average (the impale patch's lines,
/// found unread by the PoB gap scan, 2026-12-19).
#[test]
fn impale_lines_raise_the_limit_and_extract_more() {
    let mut t = Target::default();
    t.impale(
        &ImpaleNumbers {
            per_use: 30.0,
            magnitude: 10.0,
            spectral: false,
            limit: Some(25.0),
            ..ImpaleNumbers::default()
        },
        0.0,
        0,
    );
    assert!(close(t.impales.iter().map(|i| i.weight).sum::<f64>(), 25.0));
    let knives = StepNumbers {
        impales: Some(ImpaleNumbers {
            per_use: 3.0,
            magnitude: 30.0,
            spectral: false,
            limit: None,
            ..ImpaleNumbers::default()
        }),
        ..numbers(1.0, 0.0, vec![])
    };
    let bite = StepNumbers {
        attack_hit: true,
        extracts: Some(1.5),
        ..numbers(1.0, 10.0, vec![])
    };
    let steps = [step("Ethereal Knives"), step("Viper's Bite")];
    let r = sim(&steps, &[one(knives), one(bite)], None).unwrap();
    let k = r
        .steps
        .iter()
        .find(|s| s.label.starts_with("Ethereal"))
        .unwrap();
    // One Bite a 2 s cycle extracts 1.5 Impales of 30 (was 1).
    assert!(close(k.hit_dps, 45.0 / 2.0), "{}", k.hit_dps);
}

/// An Extracted Impale's damage is part of the hit that Extracts it, so
/// that hit's Poison grows with it (Ches, from play, 2026-12-24: a full
/// stack of Impales, then Viper Strike, destroys a boss).
#[test]
fn an_extracted_impale_feeds_the_poison_of_the_hit() {
    let knives = StepNumbers {
        impales: Some(ImpaleNumbers {
            per_use: 1.0,
            magnitude: 100.0,
            spectral: false,
            limit: None,
            ..ImpaleNumbers::default()
        }),
        ..numbers(1.0, 0.0, vec![])
    };
    let strike = StepNumbers {
        attack_hit: true,
        ..numbers(
            1.0,
            0.0,
            vec![AilmentNumbers {
                per_damage: Some(0.5),
                ..poison(1.0, 10.0, 2.0, Some(1.0))
            }],
        )
    };
    let steps = [step("Ethereal Knives"), step("Viper Strike")];
    let r = sim(&steps, &[one(knives), one(strike)], None).unwrap();
    // The poison lasts the 2 s cycle: 10 of its own + 0.5 x the Impale's
    // 100. The Impale's own 100 is dealt once a cycle beside it.
    let s = r
        .steps
        .iter()
        .find(|s| s.label.starts_with("Viper"))
        .unwrap();
    assert!(close(r.dps, 60.0 + 100.0 / 2.0), "{}", r.dps);
    assert!(close(s.ailment_dps, 60.0), "{}", s.ailment_dps);
}

/// Necrosectomy ("15% increased Impale Magnitude per Necrotic Poison on
/// target, up to a maximum of 45%") counted for nothing (Ches,
/// 2026-12-26). An Impale is stronger by the Necrotic Poisons on the enemy
/// as it is inflicted, up to the line's maximum; a regular Poison doesn't
/// count, and neither does one that turns Necrotic later.
#[test]
fn impales_grow_with_the_necrotic_poisons_already_on_the_enemy() {
    let knives = ImpaleNumbers {
        per_use: 1.0,
        magnitude: 100.0,
        necrotic: Some(PerCount {
            each: 15.0,
            most: 45.0,
        }),
        ..ImpaleNumbers::default()
    };
    let strike = numbers(1.0, 0.0, vec![poison(1.0, 10.0, 60.0, None)]);
    let magnitude = |poisons: u32, turned: bool| {
        let mut t = Target::default();
        for _ in 0..poisons {
            t.inflict(&strike, 0.0, 0, 0.0);
        }
        if turned {
            t.turn_necrotic(0.0);
        }
        t.impale(&knives, 0.0, 0);
        // Turned after the Impale: it keeps what it was inflicted with.
        t.turn_necrotic(0.0);
        t.extract(1.0)[0].magnitude
    };
    assert!(close(magnitude(0, true), 100.0));
    assert!(close(magnitude(2, false), 100.0), "regular Poisons");
    assert!(close(magnitude(2, true), 130.0));
    assert!(close(magnitude(3, true), 145.0));
    assert!(close(magnitude(8, true), 145.0), "the maximum");
}

/// Weak Points' "16% increased Damage if your Hits have Extracted Impale in
/// the past 8 seconds" counted for nothing (Ches, 2026-12-26): a use within
/// 8 s after a hit that Extracted one is worked out under it, the hit
/// itself (which had Extracted none yet) and a later one aren't.
#[test]
fn hits_after_an_extraction_count_as_extracted_in_the_past_8_seconds() {
    let knives = StepNumbers {
        impales: Some(ImpaleNumbers {
            per_use: 1.0,
            magnitude: 100.0,
            ..ImpaleNumbers::default()
        }),
        ..numbers(1.0, 0.0, vec![])
    };
    let strike = |time: f64| StepNumbers {
        attack_hit: true,
        ..numbers(time, 10.0, vec![])
    };
    // What the play-out asked for, for step `at`: whether the condition
    // was ever on.
    let ever = |steps: &[Step], answers: &[StepAnswer], at: usize| {
        let r = sim(steps, answers, None).unwrap();
        r.missing
            .iter()
            .any(|(i, s)| *i == at && s.get(IMPALE_EXTRACTED) == Some(&true.into()))
    };
    let steps = [step("Ethereal Knives"), step("Viper Strike"), step("Bite")];
    // Knives (1 s), a strike that Extracts, 1 s, then a Bite: under it. The
    // next cycle's strike comes 3 s after the last one Extracted.
    let quick = [one(knives.clone()), one(strike(1.0)), one(strike(1.0))];
    assert!(ever(&steps, &quick, 2));
    assert!(ever(&steps, &quick, 1));
    // Nothing Impales: nothing is Extracted.
    let none = [
        one(numbers(1.0, 0.0, vec![])),
        one(strike(1.0)),
        one(strike(1.0)),
    ];
    assert!(!ever(&steps, &none, 2));
    // A 9 s use after the strike: the Bite, and the next strike 11 s on,
    // are too late.
    let slow = [one(knives), one(strike(9.0)), one(strike(1.0))];
    assert!(!ever(&steps, &slow, 2));
    assert!(!ever(&steps, &slow, 1));
}

/// Each Impale Extracted from an enemy already Poisoned leaves a Festering
/// Wound: 2% more from every Poison on it, for 8 s, at most 20.
#[test]
fn festering_wounds_make_poison_deal_more() {
    let mut t = Target::default();
    let n = numbers(1.0, 0.0, vec![poison(1.0, 100.0, 60.0, None)]);
    t.inflict(&n, 0.0, 0, 0.0);
    assert!(close(t.rates()[0], 100.0));
    t.wound(3.0, 0.0);
    assert!(close(t.rates()[0], 106.0));
    t.wound(30.0, 1.0);
    assert!(close(t.rates()[0], 140.0), "{:?}", t.wounds);
    // The first is gone at 8 s (it made room), the rest at 9 s.
    t.expire(8.5);
    assert!(close(t.rates()[0], 140.0));
    t.expire(9.0);
    assert!(close(t.rates()[0], 100.0));

    // Played out: the Extraction wounds only once the enemy is Poisoned
    // before the hit.
    let mut t = Target::default();
    t.wound(5.0, 0.0);
    t.inflict(&n, 0.0, 0, 0.0);
    t.by_step = vec![0.0];
    // 8 s at 110, then 2 s at 100: the wounds' end cuts the time in two.
    t.pass(0.0, 10.0);
    assert!(close(t.by_step[0], 8.0 * 110.0 + 2.0 * 100.0));
}

/// Spectral Impales explode for 60% on the enemy and the pack; any
/// Impale Extracted from a Poisoned enemy erupts for 20% on them all.
#[test]
fn spectral_impales_explode_and_poisoned_ones_erupt_on_the_pack() {
    let knives = StepNumbers {
        impales: Some(ImpaleNumbers {
            per_use: 1.0,
            magnitude: 100.0,
            spectral: true,
            limit: None,
            ..ImpaleNumbers::default()
        }),
        ..numbers(1.0, 0.0, vec![])
    };
    let bite = StepNumbers {
        attack_hit: true,
        ..numbers(1.0, 0.0, vec![])
    };
    let steps = [step("Ethereal Knives"), step("Viper's Bite")];
    let answers = [one(knives), one(bite)];
    // One target: 100 + 60 a 2 s cycle.
    let r = sim(&steps, &answers, None).unwrap();
    assert!(close(r.dps, 160.0 / 2.0), "{}", r.dps);
    // A pack of 3, the Bite on the main target: the explosion's 60 on
    // each of the three.
    let r = simulate(&steps, &answers, 2, None, 3).unwrap();
    assert!(
        close(r.pack_dps, (100.0 + 3.0 * 60.0) / 2.0),
        "{}",
        r.pack_dps
    );
    // Poisoned: the eruption adds 20 on each.
    let poisoner = StepNumbers {
        impales: Some(ImpaleNumbers {
            per_use: 1.0,
            magnitude: 100.0,
            spectral: false,
            limit: None,
            ..ImpaleNumbers::default()
        }),
        ..numbers(1.0, 0.0, vec![poison(1.0, 0.0001, 10.0, Some(1.0))])
    };
    let answers = [one(poisoner), answers[1].clone()];
    let r = simulate(&steps, &answers, 2, None, 3).unwrap();
    assert!(
        close(r.pack_dps, (100.0 + 3.0 * 20.0) / 2.0 + 0.0001),
        "{}",
        r.pack_dps
    );
}

/// Ethereal Knives "Using this Skill from Stealth does not break
/// Stealth" (PoB's skill type DoesNotBreakStealth): Shroud, the
/// knives, then Viper Strike still Ambushes from Stealth. Until
/// 2026-12-19 any attack ended what Shroud left "until the next
/// attack", so the strike after the knives counted Stealth as broken
/// (found on Ches's PC: its poison 3,987 -> 3,492).
#[test]
fn an_attack_that_keeps_stealth_leaves_the_next_one_ambushing() {
    let knives = StepNumbers {
        keeps_stealth: true,
        ..numbers(1.0, 0.0, vec![])
    };
    let steps = [
        Step {
            poisoned: Poisoned::No,
            ..Step::new("Shroud")
        },
        step("Ethereal Knives"),
        step("Viper Strike"),
    ];
    let answers = [
        one(numbers(1.0, 0.0, vec![])),
        one(knives),
        one(numbers(1.0, 10.0, vec![])),
    ];
    let r = sim(&steps, &answers, None).unwrap();
    let strike = r
        .steps
        .iter()
        .find(|s| s.label.starts_with("Viper Strike"))
        .unwrap();
    assert!(
        strike.conditions.contains(&"in Stealth".to_owned())
            && strike.conditions.contains(&"Ambushing".to_owned()),
        "{:?}",
        strike.conditions
    );
}

// Darkness (Ches asked 2026-12-20: Dark Torture and Conceal). An
// Ambushing attack expends all the Darkness you have; you only have
// what something gave you (Conceal on entering Stealth, Dark
// Fortune's or Grim Bargain's regeneration), so the rotation keeps
// the pool and tells PoB how much each ambush expended.

/// Darkness facts as the darkness patch reports them.
fn dark(max: f64, regen: f64, on_stealth: f64, cost: Option<f64>) -> DarknessFacts {
    DarknessFacts {
        max,
        regen,
        regen_crit: 0.0,
        on_stealth,
        cost,
    }
}

/// A step's answer under each of `list`'s settings: the hit for it.
fn answer_for(list: Vec<(Settings, StepNumbers)>) -> StepAnswer {
    let mut a = StepAnswer::default();
    for (s, n) in list {
        a.asked.push(s);
        a.variants.push(n);
    }
    a
}

/// `step`'s settings with these on, and the Darkness expended.
fn with_darkness(step: &Step, active: &[&str], expended: Option<i64>) -> Settings {
    let mut s = step.settings_with(active, false);
    if let Some(d) = expended {
        s.insert(DARKNESS_EXPENDED.into(), d.into());
    }
    s
}

/// Shroud leaving Stealth and Ambushing for the next attack (nothing
/// after it, to keep the settings few), gaining `conceal` Darkness.
fn dark_shroud(conceal: f64) -> (Step, StepAnswer) {
    let shroud = Step {
        effects: vec![
            Effect {
                setting: IN_STEALTH.into(),
                lasts: Lasts::NextAttack,
            },
            Effect {
                setting: AMBUSHING.into(),
                lasts: Lasts::NextAttack,
            },
        ],
        ..step("Shroud")
    };
    let mut n = numbers(1.0, 0.0, vec![]);
    n.darkness = Some(dark(30.0, 0.0, conceal, None));
    let a = answer_for(vec![(shroud.settings_with(&[], false), n)]);
    (shroud, a)
}

/// An attack: 10 a hit, 100 Ambushing with no Darkness, and 2 more
/// per Darkness expended (as PoB's 2% more would, on a 100 hit).
fn dark_attack(name: &str, facts: DarknessFacts, expended: &[i64]) -> (Step, StepAnswer) {
    let a = step(name);
    let mut n = melee(1.0, 10.0, vec![]);
    n.darkness = Some(facts);
    let mut list = vec![(with_darkness(&a, &[], None), n.clone())];
    for &d in expended {
        let mut amb = n.clone();
        amb.hit = Some(100.0 + 2.0 * d as f64);
        list.push((with_darkness(&a, &[AMBUSHING], Some(d)), amb.clone()));
        list.push((with_darkness(&a, &[IN_STEALTH, AMBUSHING], Some(d)), amb));
    }
    (a, answer_for(list))
}

#[test]
fn an_ambush_expends_only_the_darkness_you_have() {
    // No Conceal, nothing that regenerates it: the ambush expends
    // none (PoB on its own would give it all 30: 60% more).
    let (shroud, sa) = dark_shroud(0.0);
    let (a, aa) = dark_attack("A", dark(30.0, 0.0, 0.0, None), &[0, 10, 30]);
    let r = sim(
        &[shroud.clone(), a.clone()],
        &[sa.clone(), aa.clone()],
        None,
    )
    .unwrap();
    assert!(r.missing.iter().all(|(i, _)| *i != 1), "{:?}", r.missing);
    assert!(
        close(r.steps[1].hit_dps, 100.0 / 2.0),
        "{}",
        r.steps[1].hit_dps
    );
    // Conceal: 10 Darkness each time Shroud puts you in Stealth, all
    // of it expended by the ambush right after.
    let (shroud, sa) = dark_shroud(10.0);
    let r = sim(&[shroud, a], &[sa, aa], None).unwrap();
    assert!(
        close(r.steps[1].hit_dps, 120.0 / 2.0),
        "{}",
        r.steps[1].hit_dps
    );
}

#[test]
fn dark_torture_spends_darkness_to_ambush() {
    // 15 Darkness a second, a 1 s melee attack with Dark Torture (30
    // Darkness): every other use has the 30 and Ambushes, expending
    // it. (The measured span needn't hold a whole number of pairs:
    // between one more plain use and one more ambush.)
    let (a, aa) = dark_attack("A", dark(30.0, 15.0, 0.0, Some(30.0)), &[30]);
    let r = sim(&[a], &[aa], None).unwrap();
    assert!(r.missing.is_empty(), "{:?}", r.missing);
    assert!(r.dps > 80.0 && r.dps < 90.0, "{}", r.dps);
    // Shown with the step: half its uses Ambush, each expending 30.
    assert!(
        r.steps[0]
            .conditions
            .iter()
            .any(|c| c.starts_with("Ambushing on 4") || c.starts_with("Ambushing on 5"))
            && r.steps[0]
                .conditions
                .contains(&"30 Darkness expended an ambush".to_owned()),
        "{:?}",
        r.steps[0].conditions
    );
    // Without the cost's worth of Darkness, never.
    let (a, aa) = dark_attack("A", dark(30.0, 0.0, 0.0, Some(30.0)), &[30]);
    let r = sim(&[a], &[aa], None).unwrap();
    assert!(close(r.dps, 10.0), "{}", r.dps);
}

#[test]
fn dark_torture_needs_its_whole_cost() {
    // Conceal's 10 a Shroud, but the Shroud's own ambush expends it
    // all: Dark Torture never has 30, and the strikes after it don't
    // Ambush.
    let (shroud, sa) = dark_shroud(10.0);
    let (mut a, aa) = dark_attack("A", dark(30.0, 0.0, 0.0, Some(30.0)), &[10, 30]);
    a.times = 3;
    let r = sim(&[shroud, a], &[sa, aa], None).unwrap();
    assert!(
        close(r.steps[1].hit_dps, (120.0 + 10.0 + 10.0) / 4.0),
        "{}",
        r.steps[1].hit_dps
    );
}

// The pack layout: enemies standing on a grid in metres, each step
// reaching those within its area (Ches asked 2026-12-20).

/// A step with an area of `radius` metres (none: no area), hitting for
/// 100 and poisoning for 50/s over 2 s, no limit.
fn area_step(radius: Option<f64>) -> (Step, StepAnswer) {
    let mut n = numbers(1.0, 100.0, vec![poison(1.0, 50.0, 2.0, None)]);
    n.radius = radius;
    (step("A"), one(n))
}

fn on(layout: Layout, s: &(Step, StepAnswer)) -> RotationResult {
    simulate_on(
        std::slice::from_ref(&s.0),
        std::slice::from_ref(&s.1),
        1,
        None,
        layout,
    )
    .unwrap()
}

#[test]
fn on_a_layout_a_step_reaches_the_enemies_within_its_radius() {
    // A line, 1.5 m apart: 1.6 m round the first reaches it and the
    // next; 3.1 m, three.
    let line = Layout::of(Preset::Line);
    // Each enemy reached: 100 hit + 2 stacks of 50/s = 200 a second.
    assert!(close(on(line, &area_step(Some(1.6))).pack_dps, 400.0));
    assert!(close(on(line, &area_step(Some(3.1))).pack_dps, 600.0));
    // The main target's own number doesn't change.
    assert!(close(on(line, &area_step(Some(3.1))).dps, 200.0));
}

#[test]
fn more_area_reaches_more_of_a_loose_pack() {
    // The point of the grid: increased area of effect is worth something.
    let pack = Layout::of(Preset::LoosePack);
    let small = on(pack, &area_step(Some(1.5))).pack_dps;
    let big = on(
        pack,
        &area_step(Some(pack_layout::radius_with_area(1.5, 1.0))),
    )
    .pack_dps;
    assert!(big > small, "{big} vs {small}");
    // A tight clump is all within even a small area.
    let clump = on(Layout::of(Preset::TightClump), &area_step(Some(1.5)));
    assert!(close(clump.pack_dps, 6.0 * 200.0), "{}", clump.pack_dps);
}

#[test]
fn on_a_layout_a_step_without_an_area_hits_only_its_target() {
    let r = on(Layout::of(Preset::LoosePack), &area_step(None));
    assert!(close(r.pack_dps, 200.0), "{}", r.pack_dps);
}

#[test]
fn a_stacked_pack_reaches_by_count_as_before_the_grid() {
    // A radius from PoB changes nothing on a pack on one spot: the step
    // reaches its target only (targets 1), as every rotation kept before
    // the grid did.
    let r = on(Layout::from_pack(4), &area_step(Some(10.0)));
    assert!(close(r.pack_dps, 200.0), "{}", r.pack_dps);
}

#[test]
fn the_gas_spreads_only_to_the_enemies_inside_the_cloud() {
    // A poisons the main target; B spreads it with a cloud of 1.6 m.
    let mut b = numbers(1.0, 0.0, vec![]);
    b.radius = Some(1.6);
    let steps = [
        step("A"),
        Step {
            spread: Some(0),
            ..step("B")
        },
    ];
    let n = [
        one(numbers(1.0, 0.0, vec![poison(1.0, 30.0, 10.0, Some(1.0))])),
        one(b),
    ];
    let line = simulate_on(&steps, &n, 2, None, Layout::of(Preset::Line)).unwrap();
    // The main target's 30/s and one neighbour's Necrotic copy.
    assert!(close(line.pack_dps, 60.0), "{}", line.pack_dps);
    let stacked = simulate(&steps, &n, 2, None, 6).unwrap();
    assert!(close(stacked.pack_dps, 180.0), "{}", stacked.pack_dps);
}

#[test]
fn the_nearest_enemy_left_is_the_next_main_target() {
    // A line: the main target (2 m off) dies on the first hit, the next
    // one (3.5 m) is hit next, then the next: one enemy a second, and
    // the main target's DPS is every hit.
    let (a, n) = area_step(None);
    let r = simulate_all(
        &[a],
        &[n],
        1,
        None,
        None,
        Layout::of(Preset::Line),
        &[],
        Some(100.0),
    )
    .unwrap();
    let k = r.kills.unwrap();
    assert!(close(k.killed_per_second, 1.0), "{:?}", k);
    assert!(close(k.pack_seconds.unwrap(), 6.0), "{:?}", k);
}

#[test]
fn plague_burst_reaches_the_enemies_around_the_one_that_died() {
    // Boss + adds: A hits the boss only (no area) and poisons it, with
    // Bursting Plague; the boss's burst (1.8 m, up to twice the area at
    // full Plague: 2.55 m) reaches the adds 2.5 m round it only at full
    // Plague. Here its Plague is full (a huge poison), so all four.
    let (mut a, n) = plague_step(1, 0.0, 10_000.0, true);
    a.targets = 1;
    let (b, mut bn, t) = burst_step(1.0);
    bn.variants[0].radius = Some(1.8);
    let r = simulate_all(
        &[a.clone(), b.clone()],
        &[n.clone(), bn.clone()],
        1,
        None,
        None,
        Layout::of(Preset::BossAndAdds),
        std::slice::from_ref(&t),
        Some(1000.0),
    )
    .unwrap();
    let burst = r.steps.iter().find(|s| s.name == PLAGUE_BURST).unwrap();
    assert!(burst.pack_dps > 0.0, "{burst:?}");
    // A burst too small to reach them: 1 m with no growth.
    bn.variants[0].radius = Some(0.5);
    let none = simulate_all(
        &[a, b],
        &[n, bn],
        1,
        None,
        None,
        Layout::of(Preset::BossAndAdds),
        &[t],
        Some(1000.0),
    )
    .unwrap();
    let burst = none.steps.iter().find(|s| s.name == PLAGUE_BURST);
    assert!(burst.is_none_or(|b| close(b.pack_dps, 0.0)), "{burst:?}");
}

#[test]
fn a_rotation_kept_before_the_grid_stands_its_pack_on_one_spot() {
    let kept = Kept::read(r#"{"builds":{"b":{"steps":[{"skill":"A"}],"pack":5}}}"#).unwrap();
    let r = &kept.builds["b"];
    assert_eq!(r.layout, None);
    assert_eq!(r.layout(), Layout::from_pack(5));
    assert_eq!(r.pack(), 5);
    let with = Rotation {
        layout: Some(Layout::of(Preset::LoosePack)),
        ..r.clone()
    };
    assert_eq!(with.pack(), 8);
    let text = serde_json::to_string(&with).unwrap();
    let back: Rotation = serde_json::from_str(&text).unwrap();
    assert_eq!(back.layout(), Layout::of(Preset::LoosePack));
}

#[test]
fn herald_of_plague_spreads_a_dying_enemys_poison_to_those_near_it() {
    // A line 1.5 m apart; A stabs the main target only (no hit) and
    // poisons it for 100/s over 10 s, unlimited. With the Herald (1.6 m)
    // each death passes its poisons to the next in line, which then dies
    // sooner.
    let run = |herald: Option<f64>| {
        let mut n = numbers(1.0, 0.0, vec![poison(1.0, 100.0, 10.0, None)]);
        n.poison_spread_on_kill = herald;
        simulate_all(
            &[step("A")],
            &[one(n)],
            1,
            None,
            None,
            Layout::of(Preset::Line),
            &[],
            Some(1500.0),
        )
        .unwrap()
        .kills
        .unwrap()
    };
    let with = run(Some(1.6));
    let without = run(None);
    assert!(
        with.killed_per_second > without.killed_per_second * 1.2,
        "{with:?} vs {without:?}"
    );
    // Too short a reach for a 1.5 m gap: as without.
    let short = run(Some(1.0));
    assert!(close(short.killed_per_second, without.killed_per_second));
}

#[test]
fn herald_of_plague_spreads_each_poison_to_so_many_enemies() {
    // Patch 1.0.1: "Spread to 3 enemies". A pack of six on one spot, A
    // stabs one: with no number (PoB before 0.28) all five others get its
    // poison as it dies; with 3 fewer do, so the pack lasts longer; with
    // more than there are, all of them again.
    let run = |most: Option<f64>| {
        let mut n = numbers(1.0, 0.0, vec![poison(1.0, 100.0, 10.0, None)]);
        n.poison_spread_on_kill = Some(1.8);
        n.poison_spread_targets = most;
        simulate_all(
            &[step("A")],
            &[one(n)],
            1,
            None,
            None,
            Layout::from_pack(6),
            &[],
            Some(1500.0),
        )
        .unwrap()
        .kills
        .unwrap()
        .killed_per_second
    };
    let (all, three, nine) = (run(None), run(Some(3.0)), run(Some(9.0)));
    assert!(three < all * 0.95, "{three} vs {all}");
    assert!(close(nine, all), "{nine} vs {all}");
}

#[test]
fn whispers_of_the_damned_shares_the_poison_on_one_linked_enemy() {
    // A line of six: W links all six (10 m round you; a 6 s link, 6 s
    // cooldown); A poisons only the main target. Each other one loses
    // 25% x (1 - 10% x 6 linked, at most 50% less) = 12.5% of the poison
    // the main target takes: 62.5% in all.
    let mut w = numbers(0.5, 0.0, vec![]);
    w.hit = None;
    w.cooldown = Some(6.0);
    w.duration = Some(6.0);
    w.radius = Some(10.0);
    let a = numbers(1.0, 0.0, vec![poison(1.0, 100.0, 10.0, None)]);
    let steps = [step("Whispers of the Damned"), step("A")];
    let r = simulate_on(
        &steps,
        &[one(w.clone()), one(a.clone())],
        2,
        Some(1),
        Layout::of(Preset::Line),
    )
    .unwrap();
    let main_poison: f64 = r.ailment_dps.values().sum();
    let shared = r.steps[0].pack_dps;
    assert!(
        (shared - 0.625 * main_poison).abs() < 0.05 * main_poison,
        "{shared} vs {main_poison}"
    );
    // A shorter reach (4 m round you): the first two of the line only
    // (2 and 3.5 m off), each losing 25% x 80% of the other's.
    w.radius = Some(4.0);
    let r = simulate_on(
        &steps,
        &[one(w), one(a)],
        2,
        Some(1),
        Layout::of(Preset::Line),
    )
    .unwrap();
    let main_poison: f64 = r.ailment_dps.values().sum();
    let shared = r.steps[0].pack_dps;
    assert!(
        (shared - 0.2 * main_poison).abs() < 0.05 * main_poison,
        "{shared} vs {main_poison}"
    );
}

/// A warcry with Raging Cry (4 Rage per 5 Power, 10 m round you), and an
/// attack of `use_time` seconds dealing 100, 1% more for each of the Rage
/// amounts PoB has been asked for.
fn raging_cry(use_time: f64, cooldown: f64, facts: RageFacts) -> ([Step; 2], [StepAnswer; 2]) {
    let mut cry = numbers(0.5, 0.0, vec![]);
    cry.hit = None;
    cry.cooldown = Some(cooldown);
    cry.radius = Some(10.0);
    cry.rage = Some(facts.clone());
    let steps = [step("Cry"), step("A")];
    let mut attack = StepAnswer::default();
    for rage in 0..=30 {
        for settings in steps[1].variants() {
            let mut settings = settings;
            let mut n = numbers(use_time, 100.0 + f64::from(rage), vec![]);
            n.rage = Some(RageFacts {
                per_5_power: 0.0,
                ..facts.clone()
            });
            if rage > 0 {
                settings.insert(RAGE.into(), rage.into());
                // As the driver reads back what the rotation told it.
                n.rage.as_mut().unwrap().typed = true;
            }
            attack.asked.push(settings);
            attack.variants.push(n);
        }
    }
    (steps, [one(cry), attack])
}

fn rage_facts(enemy_power: f64, power_times: f64) -> RageFacts {
    RageFacts {
        max: 30.0,
        loss: 5.0,
        delay: 4.0,
        typed: false,
        per_5_power: 4.0,
        enemy_power,
        power_times,
        power_set: None,
    }
}

#[test]
fn a_warcrys_rage_adds_to_the_attacks_after_it() {
    // One boss (20 Power), Echoing Cry halving it: 8 Rage from each cry,
    // every 5 s; the attacks between are all within its 4 s and the one
    // second it takes to lose the first 4 or so.
    let hits = |facts: RageFacts, cooldown: f64| {
        let (steps, n) = raging_cry(0.5, cooldown, facts);
        let r = simulate_on(&steps, &n, 2, Some(1), Layout::of(Preset::BossAlone)).unwrap();
        let a = &r.steps[1];
        (r.dps, a.conditions.join(", "))
    };
    // A cry every 3 s never lets it run out: it only grows, to the most
    // there is.
    let (dps, notes) = hits(rage_facts(20.0, 0.5), 3.0);
    assert!(notes.contains("29 Rage on average"), "{notes}");
    let (none, notes) = hits(rage_facts(1.0, 1.0), 3.0);
    assert!(
        !notes.contains("Rage"),
        "one normal monster is no 5 Power: {notes}"
    );
    assert!((dps / none - 1.30).abs() < 0.02, "{dps} vs {none}");
    // A cry every 20 s: 16 Rage for 4 s, then gone in 3.2 s more.
    let (none, _) = hits(rage_facts(1.0, 1.0), 20.0);
    let (rare, _) = hits(rage_facts(20.0, 1.0), 20.0);
    let expected = 1.0 + 0.16 * (4.0 + 1.6) / 20.0;
    assert!(
        (rare / none - expected).abs() < 0.015,
        "{rare} vs {none}, {expected}"
    );
}

#[test]
fn rage_typed_in_the_configuration_stands() {
    let mut facts = rage_facts(20.0, 1.0);
    facts.typed = true;
    let (steps, n) = raging_cry(0.5, 3.0, facts);
    let r = simulate_on(&steps, &n, 2, Some(1), Layout::of(Preset::BossAlone)).unwrap();
    let told = r.missing.iter().any(|(_, s)| s.contains_key(RAGE));
    assert!(!told, "{:?}", r.missing);
    assert!(!r.steps[1].conditions.join(",").contains("Rage"));
}

/// Viper's Bite's serpent on a line of enemies `gap` metres apart, each
/// of its hits killing the enemy it bites (100 life, a hit of 1,000):
/// enemies killed a second.
fn serpent_kills_on_a_line(gap: f64) -> RotationResult {
    let mut serpent = serpent_numbers();
    serpent.hit = Some(1000.0);
    serpent.radius = Some(1.8);
    let steps = [
        step("A"),
        Step {
            necrotic: true,
            ..step("Viper's Bite")
        },
        Step {
            part: Some(2),
            targets: 0,
            ..triggered("Viper's Bite")
        },
    ];
    let answers = [
        one(numbers(1.0, 0.0, vec![poison(1.0, 10.0, 4.0, Some(1.0))])),
        one(melee(1.0, 0.0, vec![])),
        one(serpent),
    ];
    let trig = [Triggered {
        step: 2,
        by: vec!["Viper's Bite".into()],
        kind: TriggerKind::Serpent {
            hits: SERPENT_HITS,
            threshold: false,
        },
    }];
    let line = Layout {
        // The line preset stands 1.5 m apart at spacing 1.
        spacing: gap / 1.5,
        ..Layout::of(Preset::Line)
    };
    simulate_all(&steps, &answers, 2, None, None, line, &trig, Some(100.0)).unwrap()
}

/// "Serpent gains 5% more Area of Effect for each enemy it has killed in
/// this area, up to 50%" (the gem's Serpent tooltip, Ches 2026-12-21).
/// Enemies 2.0 m apart are out of its 1.8 m bite at first, inside it
/// from its 5th kill (1.8 m x sqrt(1.25) = 2.01 m): from then on each
/// bite kills two, so it kills faster than on a line 2.3 m apart, which
/// even its 50% more (2.2 m) never reaches. Before the growth both lines
/// died one enemy a bite, at the same rate.
#[test]
fn the_serpents_bite_grows_with_the_enemies_it_kills() {
    let near = serpent_kills_on_a_line(2.0);
    let far = serpent_kills_on_a_line(2.3);
    let (kn, kf) = (
        near.kills.clone().unwrap().killed_per_second,
        far.kills.clone().unwrap().killed_per_second,
    );
    assert!(kn > kf * 1.2, "near {kn} vs far {kf}");
    // Out of reach whatever it grows to: one enemy a bite, 2 bites every
    // 2 s cycle.
    assert!(close(kf, 1.0), "{kf}");
    assert!(
        near.notes.iter().any(|n| n.contains("50% more area")),
        "{:?}",
        near.notes
    );
}

/// A Viper's Bite right after another, on a target still heavily
/// Poisoned: the first turned every regular poison Necrotic, so the
/// second turns nothing, yet in game (Ches, 2026-12-21) it lures the
/// serpent while the target is still heavily Poisoned. Until then only
/// the poison a Bite turned counted, and the second Bite of a pair never
/// brought it.
#[test]
fn a_second_bite_in_a_row_lures_the_serpent_while_the_target_is_heavily_poisoned() {
    let bite = StepNumbers {
        serpent_threshold: Some(20.0),
        ..melee(1.0, 0.0, vec![])
    };
    let steps = [
        step("A"),
        Step {
            necrotic: true,
            ..step("Viper's Bite")
        },
        Step {
            necrotic: true,
            ..step("Viper's Bite")
        },
        Step {
            part: Some(2),
            targets: 0,
            ..triggered("Viper's Bite")
        },
    ];
    // A's poison: 10 a second for 8 s, so plenty is left at the second Bite.
    let answers = [
        one(numbers(1.0, 0.0, vec![poison(1.0, 10.0, 8.0, Some(1.0))])),
        one(bite.clone()),
        one(bite),
        one(serpent_numbers()),
    ];
    let trig = [Triggered {
        step: 3,
        by: vec!["Viper's Bite".into()],
        kind: TriggerKind::Serpent {
            hits: SERPENT_HITS,
            threshold: true,
        },
    }];
    let r = simulate_with(&steps, &answers, 3, None, 1, &trig).unwrap();
    let serpent = r
        .steps
        .iter()
        .find(|s| s.label.contains("serpent"))
        .expect("the serpent is played");
    // Both Bites lure it: 2 hits each, every 3 s cycle.
    assert!(
        close(serpent.uses_per_cycle, 4.0),
        "{}",
        serpent.uses_per_cycle
    );
}

/// A Viper's Bite whose own hit kills the poisoned enemy it stabs still
/// lures the serpent (the stab is what lures it), which bites the rest
/// of the pack. Found measuring Ches's build (2026-12-21): with the
/// serpent's lure read after the deaths, a loose pack of fast-dying
/// enemies lost nearly every serpent.
#[test]
fn a_bite_that_kills_its_target_still_lures_the_serpent() {
    let mut serpent = serpent_numbers();
    serpent.radius = Some(10.0);
    let steps = [
        step("A"),
        Step {
            necrotic: true,
            ..step("Viper's Bite")
        },
        Step {
            part: Some(2),
            targets: 0,
            ..triggered("Viper's Bite")
        },
    ];
    // A poisons (no hit); the Bite's hit (1,000) kills an enemy of 1,000,
    // whom nothing else comes near killing.
    let answers = [
        one(numbers(1.0, 0.0, vec![poison(1.0, 10.0, 4.0, Some(1.0))])),
        one(melee(1.0, 1000.0, vec![])),
        one(serpent),
    ];
    let trig = [Triggered {
        step: 2,
        by: vec!["Viper's Bite".into()],
        kind: TriggerKind::Serpent {
            hits: SERPENT_HITS,
            threshold: false,
        },
    }];
    let r = simulate_all(
        &steps,
        &answers,
        2,
        None,
        None,
        Layout::of(Preset::LoosePack),
        &trig,
        Some(1000.0),
    )
    .unwrap();
    let serpent = r
        .steps
        .iter()
        .find(|s| s.label.contains("serpent"))
        .expect("the serpent comes though the Bite killed its target");
    assert!(
        close(serpent.uses_per_cycle, 2.0),
        "{}",
        serpent.uses_per_cycle
    );
}

/// One step hitting the main target alone for 100 a second (no area, no
/// ailment), on Boss + adds, the enemies dying at 100 life each (one hit)
/// and the boss `tough` times that.
fn boss_with_adds(tough: Option<f64>) -> (Rotation, Played, Vec<StepAnswer>) {
    let rotation = Rotation {
        steps: vec![Step {
            targets: 1,
            ..step("A")
        }],
        layout: Some(Layout::of(Preset::BossAndAdds)),
        kills: true,
        enemy_life: Some(100.0),
        tough,
        ..Rotation::default()
    };
    let played = rotation.played_with(&CalcBuild::default());
    let all = vec![one(numbers(1.0, 100.0, vec![])); played.steps.len()];
    (rotation, played, all)
}

/// `rotation` at its enemies' own life alone, not the range of them
/// [`simulate_rotation`] averages over: for what a kill takes, counted in
/// whole uses.
fn at_one_life(rotation: &Rotation, played: &Played, known: &[StepAnswer]) -> RotationResult {
    simulate_enemies(
        &played.steps,
        known,
        rotation.steps.len(),
        played.filler,
        played.filler_unpoisoned,
        rotation.layout(),
        &played.triggered,
        rotation.life_given(),
        rotation.tough_given(),
        rotation.enemy,
        Length::Settled(90.0),
        &[],
    )
    .unwrap()
}

#[test]
fn a_tough_enemy_has_its_multiple_of_the_others_life() {
    // All alike: the boss and its four adds die one a hit, a pack of 5
    // every 5 s, and no tough one is timed.
    let (rotation, played, all) = boss_with_adds(None);
    let k = at_one_life(&rotation, &played, &all).kills.unwrap();
    assert!(close(k.pack_seconds.unwrap(), 5.0), "{k:?}");
    assert_eq!((k.tough_life, k.tough_seconds), (None, None));
    // The boss 5 times as tough: 5 hits for it, then 4 for the adds, a
    // pack every 9 s; the boss (struck first, nearest) dies 5 s in.
    let (rotation, played, all) = boss_with_adds(Some(5.0));
    let k = at_one_life(&rotation, &played, &all).kills.unwrap();
    assert!(close(k.pack_seconds.unwrap(), 9.0), "{k:?}");
    assert_eq!(k.tough_life, Some(500.0));
    assert!(close(k.tough_seconds.unwrap(), 5.0), "{k:?}");
}

#[test]
fn a_tough_enemy_counts_only_when_enemies_die() {
    // Without deaths life changes nothing: the same outcome either way,
    // and the tough setting isn't "given".
    let (mut rotation, played, all) = boss_with_adds(Some(5.0));
    rotation.kills = false;
    assert_eq!(rotation.tough_given(), None);
    let with = simulate_rotation(&rotation, &played, &all).unwrap();
    rotation.tough = None;
    let without = simulate_rotation(&rotation, &played, &all).unwrap();
    assert_eq!(with, without);
    // 1 times the life is no tougher.
    rotation.kills = true;
    rotation.tough = Some(1.0);
    assert_eq!(rotation.tough_given(), None);
}

#[test]
fn a_tough_enemy_reads_back_and_old_rotations_have_none() {
    let (rotation, _, _) = boss_with_adds(Some(8.0));
    let text = serde_json::to_string(&rotation).unwrap();
    let back: Rotation = serde_json::from_str(&text).unwrap();
    assert_eq!(back.tough, Some(8.0));
    let old: Rotation = serde_json::from_str(r#"{"steps":[],"kills":true}"#).unwrap();
    assert_eq!(old.tough, None);
}

#[test]
fn a_pack_is_set_beside_the_same_rotation_on_one_target() {
    // A step reaching the whole pack: on a pack of 5 it deals 5 times
    // what it deals one enemy alone.
    let rotation = Rotation {
        steps: vec![Step {
            targets: 0,
            ..step("A")
        }],
        layout: Some(Layout::of(Preset::BossAndAdds)),
        ..Rotation::default()
    };
    let played = rotation.played_with(&CalcBuild::default());
    let all = vec![one(numbers(1.0, 100.0, vec![])); played.steps.len()];
    let answer = RotationAnswer {
        build: CalcBuild::default(),
        steps: Vec::new(),
        unknown_settings: Vec::new(),
        skill_parts: Vec::new(),
    };
    let worked = RotationWorked::from_known(&rotation, &all, answer.clone(), Vec::new());
    let r = worked.result.unwrap();
    assert!(close(r.pack_dps, 500.0), "{}", r.pack_dps);
    let one = r.one_target.unwrap();
    assert!(close(one.dps, 100.0), "{one:?}");
    assert_eq!((one.life, one.seconds), (None, None));
    // With deaths and a tough boss: alone, the boss (500 life, played from
    // 250 to 750: 3 to 8 hits, 5.5 on average) takes the time it takes in
    // the pack too, since the step hits all.
    let tough = Rotation {
        kills: true,
        enemy_life: Some(100.0),
        tough: Some(5.0),
        ..rotation.clone()
    };
    let played = tough.played_with(&CalcBuild::default());
    let all = vec![one_answer(); played.steps.len()];
    let r = RotationWorked::from_known(&tough, &all, answer.clone(), Vec::new())
        .result
        .unwrap();
    let one = r.one_target.unwrap();
    assert_eq!(one.life, Some(500.0));
    let hits: f64 = (0..41).map(|k| (2.5 + 5.0 * k as f64 / 40.0).ceil()).sum();
    assert!((one.seconds.unwrap() - hits / 41.0).abs() < 0.05, "{one:?}");
    let in_pack = r.kills.unwrap().pack_seconds.unwrap();
    assert!(close(one.seconds.unwrap(), in_pack), "{one:?} {in_pack}");
    // One target already: nothing to set beside it.
    let single = Rotation {
        layout: Some(Layout::of(Preset::BossAlone)),
        ..rotation
    };
    let r = RotationWorked::from_known(&single, &all, answer, Vec::new())
        .result
        .unwrap();
    assert_eq!(r.one_target, None);
}

fn one_answer() -> StepAnswer {
    one(numbers(1.0, 100.0, vec![]))
}

#[test]
fn a_boss_needing_minutes_is_played_until_it_dies() {
    // The boss 300 times as tough: 300 hits, 300 s, far past the usual
    // 90 s play-out. It must still be seen dying, and the pack (boss then
    // 4 adds, 304 s) counted whole, not from its adds' deaths alone.
    let (rotation, played, all) = boss_with_adds(Some(300.0));
    let k = at_one_life(&rotation, &played, &all).kills.unwrap();
    assert!(close(k.tough_seconds.unwrap(), 300.0), "{k:?}");
    assert!(close(k.pack_seconds.unwrap(), 304.0), "{k:?}");
}

#[test]
fn a_boss_that_never_dies_clears_no_pack() {
    // 100,000 times as tough: half an hour isn't enough. The adds never
    // die either (the boss is struck first), and no pack is reported.
    let (rotation, played, all) = boss_with_adds(Some(100_000.0));
    let k = simulate_rotation(&rotation, &played, &all)
        .unwrap()
        .kills
        .unwrap();
    assert_eq!((k.tough_seconds, k.pack_seconds), (None, None), "{k:?}");
}

/// A step's folded card in the Skill rotation window says what's set: a
/// plain step says nothing, Shroud names the Stealth it leaves, and reach
/// and spread show only with a pack counted by number.
#[test]
fn a_steps_summary_names_what_is_set() {
    assert_eq!(Step::new("Viper Strike").summary(1), "");
    assert_eq!(
        Step::new("Shroud").summary(1),
        "Leaves in Stealth until the next attack, Ambushing until the next attack, \
         Stealth broken recently for 4 s after the next attack"
    );
    let mut vs = Step::new("Viper Strike");
    vs.ambush = true;
    vs.poisoned = Poisoned::Yes;
    vs.targets = 0;
    assert_eq!(
        vs.summary(5),
        "Always Ambushing · enemy always Poisoned · reaches the whole pack"
    );
    // On a layout (pack 1 here) each step's area decides its reach.
    assert_eq!(vs.summary(1), "Always Ambushing · enemy always Poisoned");
    let mut pv = Step::new("Pestilent Volley");
    pv.spread = Some(0);
    assert_eq!(pv.summary(10), "Spreads poison to the rest of the pack");
    let mut bite = Step::new("Viper's Bite");
    bite.necrotic = true;
    assert_eq!(bite.summary(1), "Turns poison Necrotic");
}

// Shroud's cooldown resets on a kill out of Stealth (Ches asked
// 2026-12-21). The gem (1.0, poe2db): "Killing an enemy resets this
// Skill's Cooldown if it has no uses available and you are not in
// Stealth"; 1.0.0C fixed Shroud's own damage resetting it.

/// Shroud (1 s, 10 s cooldown, hitting for `shroud_hit`), then step A
/// (1 s, hitting for `a_hit`, keeping Stealth or not): no filler, so a
/// cycle lasts until Shroud is back, one enemy of 50 life at a time.
fn shroud_cycle(shroud_hit: f64, a_hit: f64, a_keeps_stealth: bool) -> RotationResult {
    let shroud = Step {
        poisoned: Poisoned::No,
        ..Step::new("Shroud")
    };
    let mut sn = numbers(1.0, shroud_hit, vec![]);
    sn.cooldown = Some(10.0);
    let a = step("A");
    let mut an = numbers(1.0, a_hit, vec![]);
    an.keeps_stealth = a_keeps_stealth;
    simulate_all(
        &[shroud, a],
        &[one(sn), one(an)],
        2,
        None,
        None,
        Layout::from_pack(1),
        &[],
        Some(50.0),
    )
    .unwrap()
}

#[test]
fn a_kill_out_of_stealth_resets_shroud() {
    // Shroud at 0, A's attack at 1 ends Stealth and kills: Shroud is
    // back at once, so a cycle is the two uses, 2 s, not 10.
    let r = shroud_cycle(0.0, 100.0, false);
    assert!(
        close(r.cycle_seconds, 2.0),
        "{} {:?}",
        r.cycle_seconds,
        r.notes
    );
    assert!(
        r.notes.iter().any(|n| n.contains("reset Shroud")),
        "{:?}",
        r.notes
    );
}

#[test]
fn shroud_isnt_reset_by_its_own_kill_or_one_in_stealth() {
    // Shroud's own hit kills (1.0.0C: it can't reset itself).
    let own = shroud_cycle(100.0, 0.0, false);
    assert!(close(own.cycle_seconds, 10.0), "{}", own.cycle_seconds);
    // A kill by a use that keeps Stealth (a trap): still in Stealth.
    let hidden = shroud_cycle(0.0, 100.0, true);
    assert!(
        close(hidden.cycle_seconds, 10.0),
        "{}",
        hidden.cycle_seconds
    );
}

/// A step's answer with its hit as an Opening Blow and as any other.
fn opening_answer(step: &Step, plain: f64, opening: f64) -> StepAnswer {
    let mut asked = Vec::new();
    let mut variants = Vec::new();
    for (on, hit) in [(false, plain), (true, opening)] {
        let mut s = step.settings_with(&[], false);
        s.insert(OPENING_BLOW.into(), on.into());
        asked.push(s);
        variants.push(numbers(1.0, hit, vec![]));
    }
    StepAnswer { variants, asked }
}

/// `step` over and over on a stacked pack of enemies with `life` each.
fn opening_fight(
    step: &Step,
    hits: (f64, f64),
    pack: u32,
    life: Option<f64>,
    tough: Option<f64>,
    enemy: Option<Enemy>,
) -> RotationResult {
    simulate_enemies(
        std::slice::from_ref(step),
        &[opening_answer(step, hits.0, hits.1)],
        1,
        None,
        None,
        Layout::from_pack(pack),
        &[],
        life,
        tough,
        enemy,
        Length::Settled(90.0),
        &[],
    )
    .unwrap()
}

#[test]
fn a_hit_is_an_opening_blow_while_the_enemy_has_most_of_its_life() {
    // 1,000 life, 200 a hit as an Opening Blow, 100 otherwise. A normal
    // enemy (65%): the hits at 1,000 and 800 open, then six of 100 kill:
    // 2 of 8, 25%. A rare (90%) and a unique (95%): only the first of 9,
    // 11%. (A few points more over the play-out, which ends with an enemy
    // just begun.)
    let a = step("A");
    for (enemy, least) in [
        (None, 25),
        (Some(Enemy::Normal), 25),
        (Some(Enemy::Rare), 11),
        (Some(Enemy::Boss), 11),
        (Some(Enemy::Pinnacle), 11),
    ] {
        let r = opening_fight(&a, (100.0, 200.0), 1, Some(1000.0), None, enemy);
        let told = &r.steps[0].conditions;
        let share: u32 = told
            .iter()
            .find_map(|c| c.strip_prefix("Opening Blow on ")?.split_once('%'))
            .and_then(|(p, _)| p.parse().ok())
            .unwrap_or_else(|| panic!("{enemy:?}: {told:?}"));
        assert!((least..least + 4).contains(&share), "{enemy:?}: {told:?}");
        assert!(r.missing.is_empty(), "{:?}", r.missing);
    }
}

#[test]
fn the_life_left_is_looked_at_before_the_hit_and_the_line_itself_counts() {
    // 350 of 1,000 taken leaves 65% exactly: "65% or higher" still opens.
    let a = step("A");
    let r = opening_fight(&a, (300.0, 350.0), 1, Some(1000.0), None, None);
    // 350, 350, 300: three hits.
    assert!(close(r.kills.unwrap().pack_seconds.unwrap(), 3.0));
}

#[test]
fn each_enemy_of_a_pack_has_its_own_opening_blow() {
    // B hits the main target alone, then A the whole pack: the main
    // target is down to half, the other two are whole.
    let b = step("B");
    let a = Step {
        targets: 0,
        ..step("A")
    };
    let r = simulate_enemies(
        &[b.clone(), a.clone()],
        &[
            opening_answer(&b, 500.0, 500.0),
            opening_answer(&a, 10.0, 1000.0),
        ],
        2,
        None,
        None,
        Layout::from_pack(3),
        &[],
        Some(1000.0),
        None,
        None,
        Length::Settled(90.0),
        &[],
    )
    .unwrap();
    // First cycle: 500, then 10 to the main target and 1,000 to each of
    // the others, which die of it. The main target's next B kills it.
    assert!(r.missing.is_empty(), "{:?}", r.missing);
    assert_eq!(r.steps[1].name, "A");
    assert!(
        r.steps[1]
            .conditions
            .iter()
            .any(|c| c.starts_with("Opening Blow on")),
        "{:?}",
        r.steps[1].conditions
    );
    // B, A, B, then the fresh pack takes A (all three whole: dead), and
    // over again: six dead every 4 s.
    let k = r.kills.unwrap();
    assert!((k.pack_seconds.unwrap() - 2.0).abs() < 0.05, "{k:?}");
}

#[test]
fn the_other_enemies_opening_blow_is_asked_for() {
    // PoB hasn't worked the Opening Blow out yet: it's missing, for the
    // main target and for the ones beside it.
    let b = step("B");
    let a = Step {
        targets: 0,
        ..step("A")
    };
    let only_plain = |s: &Step, hit| StepAnswer {
        asked: vec![s.settings_with(&[], false)],
        variants: vec![numbers(1.0, hit, vec![])],
    };
    let r = simulate_enemies(
        &[b.clone(), a.clone()],
        &[only_plain(&b, 400.0), only_plain(&a, 10.0)],
        2,
        None,
        None,
        Layout::from_pack(2),
        &[],
        Some(1000.0),
        None,
        None,
        Length::Settled(90.0),
        &[],
    )
    .unwrap();
    for i in [0, 1] {
        assert!(
            r.missing
                .iter()
                .any(|(at, s)| *at == i && s.get(OPENING_BLOW) == Some(&true.into())),
            "step {i}: {:?}",
            r.missing
        );
    }
}

#[test]
fn an_enemy_that_never_dies_takes_no_opening_blow() {
    let a = step("A");
    let r = opening_fight(&a, (100.0, 200.0), 2, None, None, Some(Enemy::Boss));
    assert!(close(r.dps, 100.0), "{}", r.dps);
    assert!(!r.steps[0].conditions.iter().any(|c| c.contains("Opening")));
    // Ticked by hand, it holds whatever the life.
    let mut by_hand = step("A");
    by_hand.settings.insert(OPENING_BLOW.into(), true.into());
    let r = opening_fight(&by_hand, (100.0, 200.0), 2, None, None, None);
    assert!(close(r.dps, 200.0), "{}", r.dps);
    assert!(r.steps[0].conditions.contains(&"Opening Blow".to_owned()));
}

#[test]
fn a_tough_enemy_opens_as_a_rare_or_the_boss_it_is() {
    let t = Thresholds::new(None, Preset::TightClump);
    assert_eq!((t.each, t.tough), (0.65, 0.90));
    let t = Thresholds::new(None, Preset::BossAndAdds);
    assert_eq!((t.each, t.tough), (0.65, 0.95));
    let t = Thresholds::new(Some(Enemy::Pinnacle), Preset::TightClump);
    assert_eq!((t.each, t.tough), (0.95, 0.95));
    // 10 times the others' 100 life: hits of 60 open at 1,000 and 940
    // (90%), not at 880; the one beside it dies of its first two hits.
    let a = Step {
        targets: 0,
        ..step("A")
    };
    let r = opening_fight(&a, (40.0, 60.0), 2, Some(100.0), Some(10.0), None);
    // 60 + 60, then 880 / 40 = 22 more: 24 uses, one each second (were
    // only its first hit one, 25).
    assert!(
        close(r.kills.as_ref().unwrap().tough_seconds.unwrap(), 24.0),
        "{:?}",
        r.kills
    );
}

#[test]
fn an_opening_blow_ticked_in_the_configuration_doesnt_leak_in() {
    for s in step("A").variants() {
        assert_eq!(s.get(OPENING_BLOW), Some(&false.into()));
    }
}

/// One hit a second for `hit` on enemies of 1,000 life, dying.
fn hits_of(hit: f64) -> RotationResult {
    let rotation = Rotation {
        steps: vec![step("A")],
        kills: true,
        enemy_life: Some(1000.0),
        ..Rotation::default()
    };
    let played = rotation.played_with(&CalcBuild::default());
    let all = vec![one(numbers(1.0, hit, vec![])); played.steps.len()];
    simulate_rotation(&rotation, &played, &all).unwrap()
}

#[test]
fn a_little_more_damage_kills_a_little_faster_not_a_whole_use() {
    // 3 hits of 333 leave 1 life: a fourth is needed. 334 kills in 3. At
    // that one life, 0.3% more damage is a third more kills; over the
    // range of lives it is worth next to nothing (this is the +45% First
    // Approach read on Ches's Mapping rotation, 2026-12-22).
    let before = hits_of(333.0).kills.unwrap();
    let after = hits_of(334.0).kills.unwrap();
    let gain = before.pack_seconds.unwrap() / after.pack_seconds.unwrap() - 1.0;
    assert!((0.0..0.03).contains(&gain), "{gain}");
    // And 20% more damage is worth something like 20%, never the nothing
    // one life can say (400 and 480 both take 3 hits at 1,000).
    let gain = hits_of(400.0).kills.unwrap().pack_seconds.unwrap()
        / hits_of(480.0).kills.unwrap().pack_seconds.unwrap()
        - 1.0;
    assert!((0.08..0.25).contains(&gain), "{gain}");
}

#[test]
fn the_same_rotation_averages_to_the_same_number_exactly() {
    // The lives are played on several threads; a passive that changes
    // nothing must read as exactly nothing.
    assert_eq!(hits_of(333.0), hits_of(333.0));
}

#[test]
fn the_steps_averaged_over_lives_still_add_up_to_the_whole() {
    // B poisons, A hits: the two steps' shares, and the hits and
    // ailments, each come to the averaged DPS.
    let rotation = Rotation {
        steps: vec![step("B"), step("A")],
        kills: true,
        enemy_life: Some(1000.0),
        pack: 3,
        ..Rotation::default()
    };
    let played = rotation.played_with(&CalcBuild::default());
    let all: Vec<StepAnswer> = played
        .steps
        .iter()
        .map(|s| match s.skill.as_str() {
            "B" => one(numbers(0.7, 50.0, vec![poison(1.0, 90.0, 2.0, None)])),
            _ => one(numbers(1.0, 170.0, vec![])),
        })
        .collect();
    let r = simulate_rotation(&rotation, &played, &all).unwrap();
    let steps: f64 = r.steps.iter().map(|s| s.pack_dps).sum();
    assert!(close(steps, r.pack_dps), "{steps} {}", r.pack_dps);
    let parts = r.hit_dps + r.ailment_dps.values().sum::<f64>();
    assert!(close(parts, r.dps), "{parts} {}", r.dps);
    assert!(r.ailment_dps["Poison"] > 0.0);
    // Each step is used once a cycle, whatever the life.
    for s in &r.steps[..2] {
        assert!(close(s.uses_per_cycle, 1.0), "{s:?}");
    }
}

#[test]
fn settings_met_at_any_of_the_lives_are_asked_for() {
    // 400 life, hits of 100: after one hit 75% is left, an Opening Blow
    // still (65%). At 200 life half is left, and it isn't one. Both
    // settings are met over the range, so both are missing.
    let a = step("A");
    let rotation = Rotation {
        steps: vec![a.clone()],
        kills: true,
        enemy_life: Some(400.0),
        ..Rotation::default()
    };
    let played = rotation.played_with(&CalcBuild::default());
    let known = StepAnswer {
        asked: vec![Settings::new()],
        variants: vec![numbers(1.0, 100.0, vec![])],
    };
    let r = simulate_rotation(&rotation, &played, &vec![known; played.steps.len()]).unwrap();
    for on in [true, false] {
        assert!(
            r.missing
                .iter()
                .any(|(_, s)| s.get(OPENING_BLOW) == Some(&on.into())),
            "{on}: {:?}",
            r.missing
        );
    }
}

#[test]
fn enemies_that_never_die_are_played_once() {
    // A boss that outlasts the longest play has no kill time to average,
    // and one that can't die has no life at all.
    let (rotation, played, all) = boss_with_adds(Some(100_000.0));
    let r = simulate_rotation(&rotation, &played, &all).unwrap();
    assert_eq!(r.kills.unwrap().lives, None);
    let (mut rotation, played, all) = boss_with_adds(None);
    rotation.kills = false;
    let r = simulate_rotation(&rotation, &played, &all).unwrap();
    assert!(close(r.dps, 100.0) && r.kills.is_none());
}

/// `step`'s answer under each count of Poisons inflicted recently the
/// rotation can tell PoB, its poison lasting 10% longer for each
/// (Escalating Toxins).
fn escalating(step: &Step, base: &StepNumbers) -> StepAnswer {
    let mut answer = StepAnswer::default();
    for poisoned in [false, true] {
        for recent in [false, true] {
            for count in [0, 2, 4, 6, 8, 10] {
                let on: &[&str] = if recent { &[AILMENT_RECENTLY] } else { &[] };
                let mut s = step.settings_with(on, poisoned);
                s.insert(POISONS_RECENTLY.into(), count.into());
                let mut n = base.clone();
                for a in &mut n.ailments {
                    a.duration *= 1.0 + 0.1 * f64::from(count);
                }
                answer.asked.push(s);
                answer.variants.push(n);
            }
        }
    }
    answer
}

/// The counts of recent Poisons a step was used under, by the settings
/// PoB hadn't worked out.
fn counts_missing(r: &RotationResult, step: usize) -> Vec<i64> {
    let mut got: Vec<i64> = r
        .missing
        .iter()
        .filter(|(at, _)| *at == step)
        .filter_map(|(_, s)| s.get(POISONS_RECENTLY).and_then(|v| v.as_i64()))
        .collect();
    got.sort_unstable();
    got.dedup();
    got
}

/// Escalating Toxins ("10% increased Poison Duration for each Poison you
/// have inflicted Recently, up to a maximum of 100%") was worth nothing to
/// a rotation: PoB was never told of any (2026-12-23). Four Necrotic
/// Poisons a second are 16 in 4 seconds: the maximum, so each lasts twice
/// as long, and with no limit on them that is twice the damage.
#[test]
fn poisons_inflicted_recently_lengthen_the_next_ones() {
    let steps = [step("A")];
    let mut p = poison(2.0, 10.0, 4.0, Some(1.0));
    p.necrotic = Some(true);
    p.limit = None;
    let base = numbers(0.5, 0.0, vec![p]);
    let without = sim(&steps, &[one(base.clone())], None).unwrap();
    let with = sim(&steps, &[escalating(&steps[0], &base)], None).unwrap();
    assert!(with.missing.is_empty(), "{:?}", with.missing);
    assert!(
        close(with.dps, 2.0 * without.dps),
        "{} {}",
        with.dps,
        without.dps
    );
}

/// Only the last 4 seconds count: one Poison a second never tells PoB of
/// more than 4 (a use counts those before it, the one exactly 4 s old
/// among them), and the count starts from none.
#[test]
fn only_poisons_of_the_last_four_seconds_count() {
    let steps = [step("A")];
    let base = numbers(1.0, 0.0, vec![poison(1.0, 10.0, 4.0, Some(1.0))]);
    let mut answer = one(base);
    // Nothing worked out: every count it is used under is asked for.
    answer.asked = vec![Settings::new()];
    let r = sim(&steps, &[answer], None).unwrap();
    assert_eq!(counts_missing(&r, 0), [0, 2, 4]);
}

/// Every enemy's Poison counts, and past 10 PoB is told 10.
#[test]
fn a_packs_poisons_all_count_up_to_the_maximum() {
    let mut a = step("A");
    a.targets = 0;
    let steps = [a];
    let mut answer = one(numbers(1.0, 0.0, vec![poison(1.0, 10.0, 4.0, Some(1.0))]));
    answer.asked = vec![Settings::new()];
    let r = simulate(&steps, &[answer], 1, None, 8).unwrap();
    assert_eq!(counts_missing(&r, 0), [0, 8, 10]);
}

/// A Bite that turns poisons Necrotic transforms them: it inflicts none.
/// Nor does a poison refused while another is on the enemy count.
#[test]
fn turned_and_refused_poisons_arent_inflicted() {
    let mut bite = step("B");
    bite.necrotic = true;
    let steps = [step("A"), bite];
    let answers = || {
        let mut all = [
            one(numbers(1.0, 0.0, vec![poison(1.0, 10.0, 30.0, Some(1.0))])),
            one(numbers(1.0, 5.0, vec![])),
        ];
        for a in &mut all {
            a.asked = vec![Settings::new()];
        }
        all
    };
    // One A every 2 s: 2 in 4 s for either step. (3 with one exactly 4 s
    // old, which rounds to 4.) The turned ones would make it 6.
    let r = sim(&steps, &answers(), None).unwrap();
    assert!(
        counts_missing(&r, 0).iter().all(|c| *c <= 4),
        "{:?}",
        counts_missing(&r, 0)
    );
    // Without the turn, and one regular poison at a time: one in 30 s.
    let mut plain = answers();
    plain[0].variants[0].one_regular_poison = true;
    let steps = [step("A"), step("B")];
    let r = sim(&steps, &plain, None).unwrap();
    assert_eq!(counts_missing(&r, 0), [0, 2]);
}

/// The count typed in PoB's Configuration doesn't reach a step (the
/// rotation counts its own); one given to the step by hand stands.
#[test]
fn the_configurations_count_doesnt_leak_in() {
    let mut a = step("A");
    for s in a.variants() {
        assert_eq!(s.get(POISONS_RECENTLY), Some(&0.into()));
    }
    a.settings.insert(POISONS_RECENTLY.into(), 6.into());
    let mut answer = one(numbers(1.0, 0.0, vec![poison(1.0, 10.0, 4.0, Some(1.0))]));
    answer.asked = vec![Settings::new()];
    let r = sim(&[a], &[answer], None).unwrap();
    assert_eq!(counts_missing(&r, 0), [6]);
}

/// Between answers alike in every condition, the nearest count is taken;
/// a count never outweighs a condition.
#[test]
fn the_nearest_count_stands_in_for_one_not_worked_out() {
    let s = step("A");
    let under = |ambush: bool, count: i64| {
        let on: &[&str] = if ambush { &[AMBUSHING] } else { &[] };
        let mut s = s.settings_with(on, true);
        s.insert(POISONS_RECENTLY.into(), count.into());
        s
    };
    let answer = StepAnswer {
        asked: vec![under(false, 10), under(true, 0), under(true, 8)],
        variants: [1.0, 2.0, 3.0]
            .map(|hit| numbers(1.0, hit, vec![]))
            .to_vec(),
    };
    assert_eq!(answer.closest(&under(true, 10)).hit, Some(3.0));
    assert_eq!(answer.closest(&under(true, 2)).hit, Some(2.0));
}

/// The numbers told for `setting` that a step was used under, in order.
fn told(r: &RotationResult, step: usize, setting: &str) -> Vec<i64> {
    let mut got: Vec<i64> = r
        .missing
        .iter()
        .filter(|(at, _)| *at == step)
        .filter_map(|(_, s)| s.get(setting).and_then(|v| v.as_i64()))
        .collect();
    got.sort_unstable();
    got.dedup();
    got
}

/// PoB's answer with nothing marked as worked out, so every setting a use
/// is under shows in [`RotationResult::missing`].
fn unasked(n: StepNumbers) -> StepAnswer {
    StepAnswer {
        asked: vec![Settings::new()],
        ..one(n)
    }
}

/// A melee step's numbers: a second a use, 100 damage a hit.
fn strike() -> StepNumbers {
    StepNumbers {
        melee: true,
        ..numbers(1.0, 100.0, vec![])
    }
}

/// Arakaali's Lust (8% more damage for each Poison on the target, up to
/// 40%) was worth nothing to a rotation: PoB was never told of any
/// (Ches, 2026-12-24).
#[test]
fn poisons_on_the_enemy_raise_what_counts_them() {
    let steps = [Step::new("A")];
    let base = numbers(1.0, 100.0, vec![poison(1.0, 1e-3, 10.0, Some(1.0))]);
    let mut answer = StepAnswer::default();
    for poisoned in [false, true] {
        for recent in [false, true] {
            for recently in [0, 2, 4] {
                for on in [0, 1, 2, 3, 4, 5, 10] {
                    let lately: &[&str] = if recent { &[AILMENT_RECENTLY] } else { &[] };
                    let mut s = steps[0].settings_with(lately, poisoned);
                    s.insert(POISONS_RECENTLY.into(), recently.into());
                    s.insert(POISONS_ON_ENEMY.into(), on.into());
                    let mut n = base.clone();
                    n.hit = Some(100.0 * (1.0 + 0.08 * f64::from(on.min(5))));
                    answer.asked.push(s);
                    answer.variants.push(n);
                }
            }
        }
    }
    let r = sim(&steps, &[answer], None).unwrap();
    assert!(r.missing.is_empty(), "{:?}", r.missing);
    // Nine or ten on the enemy whenever it is hit: the 40% maximum.
    assert!(close(r.hit_dps, 140.0), "{}", r.hit_dps);
}

/// Every Poison on the enemy counts, those past the limit too (they are on
/// it, though they deal nothing), exact to 5 and then 5 or 10; none is
/// left once they have run out.
#[test]
fn the_poisons_on_the_enemy_are_counted_as_they_come_and_go() {
    let steps = [Step::new("A")];
    let long = unasked(numbers(1.0, 1.0, vec![poison(1.0, 1.0, 10.0, Some(1.0))]));
    let r = sim(&steps, &[long], None).unwrap();
    assert_eq!(told(&r, 0, POISONS_ON_ENEMY), [0, 1, 2, 3, 4, 5, 10]);
    let short = unasked(numbers(1.0, 1.0, vec![poison(1.0, 1.0, 0.5, Some(1.0))]));
    let r = sim(&steps, &[short], None).unwrap();
    assert_eq!(told(&r, 0, POISONS_ON_ENEMY), [0]);
}

/// The count never contradicts "enemy Poisoned", played out or said by
/// hand; a count given by hand stands; the Configuration's doesn't leak.
#[test]
fn the_poisons_on_the_enemy_agree_with_it_being_poisoned() {
    let answer = || unasked(numbers(1.0, 1.0, vec![poison(1.0, 1.0, 10.0, Some(1.0))]));
    // `step` says "never Poisoned".
    let r = sim(&[step("A")], &[answer()], None).unwrap();
    assert_eq!(told(&r, 0, POISONS_ON_ENEMY), [0]);
    let mut yes = step("A");
    yes.poisoned = Poisoned::Yes;
    let none = unasked(numbers(1.0, 1.0, vec![]));
    let r = sim(&[yes.clone()], &[none], None).unwrap();
    assert_eq!(told(&r, 0, POISONS_ON_ENEMY), [1]);
    yes.settings.insert(POISONS_ON_ENEMY.into(), 3.into());
    let r = sim(&[yes], &[answer()], None).unwrap();
    assert_eq!(told(&r, 0, POISONS_ON_ENEMY), [3]);
    let first: Vec<_> = Step::new("A")
        .variants()
        .iter()
        .map(|s| s.get(POISONS_ON_ENEMY).cloned())
        .collect();
    assert_eq!(first, [Some(0.into()), Some(1.into())]);
}

/// Culmination: a skill gains a Combo from each other melee attack and
/// expends them all when used. Its own uses give it none.
#[test]
fn other_melee_attacks_build_combo() {
    let mut a = step("A");
    a.times = 3;
    let steps = [a, step("B")];
    let r = sim(&steps, &[unasked(strike()), unasked(strike())], None).unwrap();
    assert_eq!(told(&r, 1, COMBO), [3]);
    // A gains one from B, expended by the first of its three uses.
    assert_eq!(told(&r, 0, COMBO), [0, 1]);
    // B alone has none: nothing else builds it.
    let r = sim(&steps[1..], &[unasked(strike())], None).unwrap();
    assert_eq!(told(&r, 0, COMBO), [0]);
}

#[test]
fn combo_stops_at_ten() {
    let mut a = step("A");
    a.times = 14;
    let r = sim(
        &[a, step("B")],
        &[unasked(strike()), unasked(strike())],
        None,
    )
    .unwrap();
    assert_eq!(told(&r, 1, COMBO), [10]);
}

/// Only a melee attack you use builds it: not a spell, not a triggered
/// step.
#[test]
fn spells_and_triggered_steps_build_no_combo() {
    let spell = unasked(numbers(1.0, 100.0, vec![]));
    let r = sim(&[step("A"), step("B")], &[spell, unasked(strike())], None).unwrap();
    assert_eq!(told(&r, 1, COMBO), [0]);
    let mut free = step("A");
    free.free = true;
    let r = sim(
        &[free, step("B")],
        &[unasked(strike()), unasked(strike())],
        None,
    )
    .unwrap();
    assert_eq!(told(&r, 1, COMBO), [0]);
}

/// All of it is lost after 6 seconds without gaining any, and when the
/// weapons are swapped.
#[test]
fn combo_is_lost_after_a_while_and_on_a_weapon_swap() {
    let wait = |seconds: f64| {
        let steps = [step("A"), step("Wait"), step("B")];
        let answers = [
            unasked(strike()),
            unasked(numbers(seconds, 0.0, vec![])),
            unasked(strike()),
        ];
        told(&sim(&steps, &answers, None).unwrap(), 2, COMBO)
    };
    assert_eq!(wait(4.0), [1]);
    assert_eq!(wait(7.0), [0]);
    let in_set = |n: StepNumbers, set: f64| {
        unasked(StepNumbers {
            weapon_set: Some(set),
            ..n
        })
    };
    // Built in set 1, then a trap thrown from set 2.
    let steps = [step("A"), step("Trap"), step("B")];
    let answers = [
        in_set(strike(), 1.0),
        in_set(numbers(1.0, 0.0, vec![]), 2.0),
        in_set(strike(), 1.0),
    ];
    let r = sim(&steps, &answers, None).unwrap();
    assert_eq!(told(&r, 2, COMBO), [0]);
    // An attack with the other set's weapon builds none.
    let steps = [step("A"), step("B")];
    let answers = [in_set(strike(), 2.0), in_set(strike(), 1.0)];
    let r = sim(&steps, &answers, None).unwrap();
    assert_eq!(told(&r, 1, COMBO), [0]);
}

/// What a use sets off of its own skill (Viper's Bite's serpent) comes
/// with the Combo the use expended.
#[test]
fn a_skills_own_triggered_part_has_the_uses_combo() {
    let mut part = step("B");
    part.free = true;
    let r = sim(
        &[step("A"), step("B"), part],
        &[unasked(strike()), unasked(strike()), unasked(strike())],
        None,
    )
    .unwrap();
    assert_eq!(told(&r, 2, COMBO), [1]);
}

/// A skill with Combo rules of its own keeps the Configuration's Combo;
/// one typed for a step stands.
#[test]
fn combo_the_rotation_doesnt_play_out_is_left_alone() {
    let own = StepNumbers {
        own_combo: true,
        ..strike()
    };
    let r = sim(
        &[step("A"), step("B")],
        &[unasked(strike()), unasked(own)],
        None,
    )
    .unwrap();
    let b: Vec<_> = r.missing.iter().filter(|(at, _)| *at == 1).collect();
    assert!(!b.is_empty() && b.iter().all(|(_, s)| !s.contains_key(COMBO)));
    let mut typed = step("B");
    typed.settings.insert(COMBO.into(), 7.into());
    let r = sim(
        &[step("A"), typed],
        &[unasked(strike()), unasked(strike())],
        None,
    )
    .unwrap();
    assert_eq!(told(&r, 1, COMBO), [7]);
}

/// The build of Ches's friend (2026-12-24): Engage Parries, Gladiator's
/// Prowess gives the stances, Cyclone is channelled from them. Every part
/// of the three skills beyond its first counted for nothing, so Cyclone
/// alone looked better than the rotation the friend plays.
fn duelist() -> (Rotation, CalcBuild) {
    let build = calc_build(&[
        ("Engage", 4, 1),
        ("Cyclone", 6, 1),
        ("Gladiator's Prowess", 9, 1),
        ("Ready Stance", 9, 2),
        ("Intimidate", 10, 1),
        ("Shockwave", 10, 2),
    ]);
    let rot = Rotation {
        steps: vec![
            Step::new("Intimidate"),
            Step::new("Engage"),
            Step::new("Gladiator's Prowess"),
            Step {
                times: 10,
                ..Step::new("Cyclone")
            },
        ],
        wait: true,
        ..Rotation::default()
    };
    (rot, build)
}

#[test]
fn the_other_parts_of_the_duelists_skills_are_played() {
    let (rot, build) = duelist();
    let p = rot.played_with(&build);
    let parts: Vec<(&str, Option<u32>)> = p
        .triggered
        .iter()
        .map(|t| (p.steps[t.step].skill.as_str(), p.steps[t.step].part))
        .collect();
    assert_eq!(
        parts,
        [
            ("Shockwave", None),
            ("Engage", Some(2)),
            ("Gladiator's Prowess", Some(2)),
            ("Gladiator's Prowess", Some(3)),
            ("Cyclone", Some(2)),
            ("Cyclone", Some(3)),
        ]
    );
    assert_eq!(p.triggered[0].by, ["Intimidate"]);
    // The skills themselves are their first part, whatever part the build
    // has picked.
    let asks = rot.asks(&build).unwrap();
    assert_eq!(asks[1].part, Some(1));
    assert_eq!(asks[3].part, Some(1));
    // Both spin around you.
    assert_eq!((p.steps[2].targets, p.steps[3].targets), (0, 0));
    // A part made a step by hand isn't added again.
    let mut own = rot.clone();
    own.steps.push(Step {
        part: Some(3),
        free: true,
        ..Step::new("Cyclone")
    });
    assert_eq!(own.played_with(&build).triggered.len(), 5);
    // Another skill's Shockwave isn't Intimidate's.
    let slam = calc_build(&[("Engage", 1, 1), ("Shockwave", 1, 2)]);
    let r = Rotation {
        steps: vec![Step::new("Engage")],
        ..Rotation::default()
    };
    assert_eq!(r.played_with(&slam).triggered.len(), 1);
}

/// Ten 1 s spins after one Gladiator's Prowess: waves every 2 s and disks
/// every 0.333 s for the first 6 s only, then nothing until the next one.
/// Cyclone used without the stances sends out none.
#[test]
fn a_cyclone_from_the_stances_is_enhanced_for_its_first_six_seconds() {
    let (rot, build) = duelist();
    let rot = Rotation {
        steps: rot.steps[2..].to_vec(),
        ..rot
    };
    let run = |rot: &Rotation| {
        let p = rot.played_with(&build);
        let answers: Vec<StepAnswer> = p
            .steps
            .iter()
            .map(|s| {
                one(match (s.skill.as_str(), s.part) {
                    ("Cyclone", Some(3)) => numbers(2.0, 100.0, vec![]),
                    ("Cyclone", Some(2)) => numbers(0.05, 1.0, vec![]),
                    ("Cyclone", _) => numbers(1.0, 10.0, vec![]),
                    _ => numbers(1.0, 5.0, vec![]),
                })
            })
            .collect();
        simulate_with(&p.steps, &answers, rot.steps.len(), None, 1, &p.triggered).unwrap()
    };
    let r = run(&rot);
    let uses = |r: &RotationResult, name: &str| {
        r.steps
            .iter()
            .find(|s| s.label.contains(name))
            .map_or(0.0, |s| s.uses_per_cycle)
    };
    assert!(close(uses(&r, "blood waves"), 3.0), "{:?}", r.steps);
    // 0, 0.333 ... 5.994: 19 disks, each hitting SAND_DISK_HITS times.
    assert!(
        close(
            uses(&r, "Cyclone (its sand disks"),
            19.0 * f64::from(SAND_DISK_HITS)
        ),
        "{:?}",
        r.steps
    );
    assert!(close(uses(&r, "blood explosion"), 1.0));
    let alone = Rotation {
        steps: rot.steps[1..].to_vec(),
        ..rot
    };
    assert!(close(uses(&run(&alone), "blood waves"), 0.0));
}

/// Two enemies, Engage touching one: Parried makes the Cyclone after it
/// hit that one twice as hard, and the other as before.
#[test]
fn parried_counts_only_on_the_enemies_it_was_put_on() {
    let engage = Step {
        effects: vec![Effect {
            setting: PARRIED.into(),
            lasts: Lasts::Seconds(100.0),
        }],
        ..step("E")
    };
    let spin = Step {
        targets: 0,
        ..step("C")
    };
    let answers = [
        by_conditions(0.0, &[], &engage, &[&[], &[PARRIED]]),
        by_conditions(10.0, &[(PARRIED, 10.0)], &spin, &[&[], &[PARRIED]]),
    ];
    let r = simulate(&[engage, spin], &answers, 2, None, 2).unwrap();
    assert!(r.missing.is_empty(), "{:?}", r.missing);
    // A cycle of two 1 s uses: 20 to the Parried one, 10 to the other.
    assert!(close(r.dps, 20.0 / 2.0), "{}", r.dps);
    assert!(close(r.pack_dps, 30.0 / 2.0), "{}", r.pack_dps);
}

/// Intimidate leaves the enemy Intimidated for 8 s, and its next two melee
/// attacks each set off a Shockwave.
#[test]
fn intimidate_empowers_the_next_attacks_with_shockwaves() {
    assert_eq!(
        default_effects(INTIMIDATE),
        [Effect {
            setting: INTIMIDATED.into(),
            lasts: Lasts::Seconds(8.0),
        }]
    );
    let steps = [step("Intimidate"), step("A"), triggered(SHOCKWAVE)];
    let steps = [
        steps[0].clone(),
        Step {
            times: 1,
            ..steps[1].clone()
        },
        steps[1].clone(),
        steps[1].clone(),
        steps[2].clone(),
    ];
    let answers = [
        one(numbers(1.0, 0.0, vec![])),
        one(melee(1.0, 1.0, vec![])),
        one(melee(1.0, 1.0, vec![])),
        one(melee(1.0, 1.0, vec![])),
        one(numbers(1.0, 50.0, vec![])),
    ];
    let trig = [Triggered {
        step: 4,
        by: vec!["Intimidate".into()],
        kind: TriggerKind::AfterWarcry { attacks: 2 },
    }];
    let r = simulate_with(&steps, &answers, 4, None, 1, &trig).unwrap();
    let wave = r
        .steps
        .iter()
        .find(|s| s.label.contains(SHOCKWAVE))
        .unwrap();
    assert!(close(wave.uses_per_cycle, 2.0), "{}", wave.uses_per_cycle);
}

/// `skill` used over and over in a fight of about `fight` seconds (none:
/// the long run).
fn fought(n: StepNumbers, fight: Option<f64>) -> RotationResult {
    let rotation = Rotation {
        steps: vec![step("Strike")],
        fight,
        ..Rotation::default()
    };
    let played = rotation.played_with(&calc_build(&[]));
    let all = vec![one(n); played.steps.len()];
    simulate_rotation(&rotation, &played, &all).unwrap()
}

/// Ches's bosses die in about 10 s (2026-12-25): poison that would still
/// be ticking then is damage a dead boss never took.
#[test]
fn a_short_fight_leaves_long_poisons_unpaid() {
    let poisoned =
        |dps: f64, seconds: f64| numbers(1.0, 0.0, vec![poison(1.0, dps, seconds, Some(100.0))]);
    // The same damage a poison, one paying it out in 2 s, one in 20.
    let (quick, slow) = (poisoned(100.0, 2.0), poisoned(10.0, 20.0));
    let long = |n: &StepNumbers| fought(n.clone(), None).dps;
    assert!(close(long(&quick), 200.0) && close(long(&slow), 200.0));
    // By a fight's end T the slow one has dealt 10 x T²/2: over the
    // fight 5 x T a second. A use lands as it begins, so half a use more.
    let short = |n: &StepNumbers| fought(n.clone(), Some(10.0)).dps;
    assert!((short(&slow) - 56.0).abs() < 2.0, "{}", short(&slow));
    assert!((short(&quick) - 190.0).abs() < 2.0, "{}", short(&quick));
    // A longer fight comes nearer the long run.
    let longer = fought(slow.clone(), Some(100.0)).dps;
    assert!(longer > 175.0 && longer < 200.0, "{longer}");
}

/// A use is counted as its time passes, not whole as it begins: a hit's
/// rate over a fight is its rate, however slow the skill.
#[test]
fn a_slow_hit_isnt_counted_one_time_too_many_in_a_fight() {
    for time in [0.3, 1.0, 3.0, 7.0] {
        let r = fought(numbers(time, 100.0 * time, vec![]), Some(10.0));
        assert!(close(r.dps, 100.0), "{time} s a use: {}", r.dps);
        assert!(close(r.cycle_seconds, time), "{}", r.cycle_seconds);
    }
}

/// A fight's parts add up to its whole, on a pack too, and it starts with
/// everything ready: a cooldown's first use counts in full.
#[test]
fn a_fights_steps_add_up_and_its_opener_counts() {
    let mut big = numbers(1.0, 3000.0, vec![poison(1.0, 50.0, 4.0, Some(5.0))]);
    big.cooldown = Some(30.0);
    let mut opener = step("Opener");
    opener.targets = 0;
    let rotation = Rotation {
        steps: vec![opener, step("Strike")],
        pack: 3,
        fight: Some(10.0),
        ..Rotation::default()
    };
    let played = rotation.played_with(&calc_build(&[]));
    let known: Vec<StepAnswer> = played
        .steps
        .iter()
        .map(|s| match s.skill.as_str() {
            "Opener" => one(big.clone()),
            _ => one(numbers(1.0, 100.0, vec![])),
        })
        .collect();
    let r = simulate_rotation(&rotation, &played, &known).unwrap();
    // 3,000 and its poison's 200 once in every fight of about 10 s, and
    // 100 a second in the rest of its time.
    assert!((r.dps - (3200.0 + 900.0) / 10.0).abs() < 1.0, "{}", r.dps);
    assert!((r.pack_dps - (9600.0 + 900.0) / 10.0).abs() < 1.0);
    let steps: f64 = r.steps.iter().map(|s| s.hit_dps + s.ailment_dps).sum();
    assert!(close(steps, r.dps), "{steps} {}", r.dps);
    let pack: f64 = r.steps.iter().map(|s| s.pack_dps).sum();
    assert!(close(pack, r.pack_dps), "{pack} {}", r.pack_dps);
    // In the long run the opener comes once in 30 s.
    let long = Rotation {
        fight: None,
        ..rotation
    };
    let l = simulate_rotation(&long, &played, &known).unwrap();
    assert!(l.dps < r.dps / 1.5, "{} {}", l.dps, r.dps);
    assert_eq!(l.fight, None);
}

/// A fight that ends while a cooldown is waited out says it waited: a 1 s
/// skill on a 20 s cooldown, in fights of about 10 s, stands about 9 of
/// them idle (audit, 2026-12-26: it said none).
#[test]
fn a_fight_ending_in_a_wait_counts_the_wait() {
    let mut n = numbers(1.0, 100.0, vec![]);
    n.cooldown = Some(20.0);
    let r = fought(n, Some(10.0));
    let idle = r.waiting / r.cycle_seconds;
    assert!((idle - 0.9).abs() < 0.01, "{idle}");
    assert!(r.notes.iter().any(|n| n.contains("waits")), "{:?}", r.notes);
}

/// A cooldown coming up around the fight's end counts for the share of
/// fights it is used in: a hair less cooldown isn't a whole use more.
#[test]
fn a_fight_doesnt_jump_as_a_cooldown_nears_its_end() {
    let dps = |cooldown: f64| {
        let mut n = numbers(1.0, 1000.0, vec![]);
        n.cooldown = Some(cooldown);
        fought(n, Some(10.0)).dps
    };
    let (before, after) = (dps(10.02), dps(9.98));
    assert!((after / before - 1.0).abs() < 0.06, "{before} {after}");
    assert!(dps(8.5) > before);
}

#[test]
fn a_fights_length_is_the_rotations_and_not_for_enemies_that_die() {
    let mut r = Rotation {
        fight: Some(10.0),
        ..Rotation::default()
    };
    assert_eq!(r.fight_given(), Some(10.0));
    r.fight = Some(0.0);
    assert_eq!(r.fight_given(), Some(FIGHT_RANGE.0));
    r.kills = true;
    assert_eq!(r.fight_given(), None);
    // One kept before has none, and none is written: a long search's file
    // is named by what it was asked, the rotation with it.
    let old: Rotation = serde_json::from_str(r#"{"steps":[]}"#).unwrap();
    assert_eq!(old.fight, None);
    assert!(!serde_json::to_string(&old).unwrap().contains("fight"));
}

/// A fight's length typed by hand.
fn given(seconds: f64) -> FightLength {
    FightLength {
        seconds: Some(seconds),
        timed: false,
    }
}

#[test]
fn a_rotation_follows_the_boss_timer_by_whole_seconds() {
    use crate::boss_times::{Average, Averages};
    let average = |seconds, kills| {
        Some(Average {
            seconds,
            kills,
            fastest: seconds,
            slowest: seconds,
        })
    };
    let timer = |map, pinnacle| Averages { map, pinnacle };
    let mut r = Rotation {
        fight: Some(12.0),
        ..Rotation::default()
    };
    // Not unless it's told to.
    assert!(!r.follow_timer(&timer(average(8.2, 5), None)));
    assert_eq!(r.fight, Some(12.0));
    r.fight_timed = true;
    assert!(!r.follow_timer(&timer(average(8.2, 2), None)), "too few");
    assert!(!r.follow_timer(&timer(None, average(60.0, 9))), "not its");
    assert!(r.follow_timer(&timer(average(8.2, 5), None)));
    assert_eq!(r.fight, Some(8.0));
    // A small move isn't worth working everything out again.
    assert!(!r.follow_timer(&timer(average(8.9, 6), None)));
    assert!(r.follow_timer(&timer(average(9.1, 7), None)));
    assert_eq!(r.fight, Some(9.0));
    // Out of what a fight can be: its end, and no change after that.
    assert!(r.follow_timer(&timer(average(1.5, 7), None)));
    assert_eq!(r.fight, Some(FIGHT_RANGE.0));
    assert!(!r.follow_timer(&timer(average(1.5, 7), None)));
    // Against a pinnacle boss, the pinnacle bosses' time.
    r.enemy = Some(Enemy::Pinnacle);
    assert!(r.follow_timer(&timer(average(9.0, 9), average(61.4, 4))));
    assert_eq!(r.fight, Some(61.0));
    // Sent to someone else, it's a length and nothing about a timer.
    r.steps = vec![Step::new("Viper Strike")];
    let sent = Rotation::from_code(&r.code().unwrap()).unwrap();
    assert_eq!((sent.fight, sent.fight_timed), (Some(61.0), false));
    // Kept: every rotation of the build's that follows, the picked or not.
    let mut kept = Kept::default();
    r.name = "Pinnacle".into();
    kept.set_picked("b", &r);
    kept.add("b");
    assert!(kept.follow_timer("b", &timer(None, average(40.0, 4))));
    assert_eq!(kept.named("b", Some("Pinnacle")).unwrap().fight, Some(40.0));
    assert!(!kept.follow_timer("b", &timer(None, average(40.0, 4))));
}

#[test]
fn a_fights_length_is_set_by_name_wherever_the_rotation_is_kept() {
    let named = |name: &str| Rotation {
        name: name.into(),
        ..Rotation::default()
    };
    let mut kept = Kept::default();
    kept.builds.insert("b".into(), named("Bossing"));
    kept.others.insert("b".into(), vec![named("Mapping")]);
    assert!(kept.set_fight("b", "Mapping", given(20.0)));
    assert!(kept.set_fight("b", "Bossing", given(10.0)));
    assert!(!kept.set_fight("b", "Gone", given(5.0)));
    assert!(!kept.set_fight("other build", "Bossing", given(5.0)));
    assert_eq!(kept.builds["b"].fight, Some(10.0));
    assert_eq!(kept.others["b"][0].fight, Some(20.0));
    assert_eq!(kept.names("b"), ["Bossing", "Mapping"]);
}

/// Withering Presence's Withered builds up on each enemy: PoB's numbers are
/// for the stacks it keeps up, which a short fight never reaches. Here PoB
/// counted 10 in a poison's 150 (100, and 5% more of it a stack), from an
/// aura of one a second, the first after half of one.
#[test]
fn withered_builds_up_from_the_aura() {
    let mut a = poison(1.0, 150.0, 60.0, None);
    a.withered = Some(0.05 / 1.5);
    let aura = |endless: bool| WitheredNumbers {
        told: 10.0,
        aura: Some(WitherAura {
            every: 1.0,
            seconds: 3.0,
            endless,
        }),
        ..WitheredNumbers::default()
    };
    let n = StepNumbers {
        withered: Some(aura(true)),
        ..numbers(1.0, 0.0, vec![a])
    };
    let on = |endless: bool| {
        let mut t = Target {
            by_step: vec![0.0],
            wither_aura: aura(endless).aura,
            wither_next: 0.5,
            ..Target::default()
        };
        t.inflict(&n, 0.0, 0, 0.0);
        t
    };
    let mut t = on(true);
    assert!(close(t.rates()[0], 100.0), "none on it yet");
    // Half a second at 100, then a second each at 105, 110 and 115, and
    // half a one at 120.
    t.pass(0.0, 4.0);
    assert!(close(t.by_step[0], 50.0 + 105.0 + 110.0 + 115.0 + 60.0));
    t.pass(4.0, 30.0);
    assert!(close(t.withers(), 10.0), "10 at most, for good");
    assert!(close(t.rates()[0], 150.0), "PoB's own number");
    // Each lasting 3 s: 3 at a time, however long it goes on.
    let mut t = on(false);
    t.pass(0.0, 30.0);
    assert!(close(t.withers(), 3.0), "{:?}", t.withered);

    // Played out: a 10 s fight has less than PoB's number, a settled
    // rotation exactly it.
    let mut plain = n.clone();
    plain.withered = None;
    plain.ailments[0].withered = None;
    let dps = |n: &StepNumbers, length: Length| {
        simulate_enemies(
            &[step("A")],
            &[one(n.clone())],
            1,
            None,
            None,
            Rotation::default().layout(),
            &[],
            None,
            None,
            None,
            length,
            &[],
        )
        .unwrap()
        .dps
    };
    let share = |length: fn() -> Length| dps(&n, length()) / dps(&plain, length());
    let short = share(|| Length::Fight(10.0));
    assert!(short > 100.0 / 150.0 && short < 0.95, "{short}");
    assert!(close(share(|| Length::Settled(90.0)), 1.0));
}

/// Blighted Blade ("50% chance to Wither on Hit for 4 seconds") and
/// Instilled Venom ("10% chance ... per Necrotic Poison on targets"): a
/// hit's chance, certain at most, the second by what is on the enemy.
#[test]
fn hits_wither_by_their_chance_and_the_necrotic_poisons() {
    let mut a = poison(1.0, 100.0, 60.0, None);
    a.withered = Some(0.05);
    let most = |chance: f64, per_necrotic: f64, endless: bool| {
        let n = StepNumbers {
            withered: Some(WitheredNumbers {
                hits: 1.0,
                chance,
                chance_per_necrotic: per_necrotic,
                seconds: 4.0,
                endless,
                ..WitheredNumbers::default()
            }),
            ..numbers(1.0, 0.0, vec![a.clone()])
        };
        // Its own poison turns Necrotic at once and lasts a minute.
        let bite = Step {
            necrotic: true,
            ..step("Bite")
        };
        sim(&[bite], &[one(n)], None).unwrap().notes
    };
    let says = |notes: Vec<String>, n: &str| {
        let want = format!("up to {n} on the enemy");
        assert!(notes.iter().any(|x| x.contains(&want)), "{n}: {notes:?}");
    };
    // A hit a second, each lasting 4 s: 4 at once if every hit does it.
    says(most(0.5, 0.0, false), "2");
    says(most(0.0, 0.1, false), "4");
    says(most(0.5, 0.1, false), "4");
    // With infinite Duration, all 10.
    says(most(0.5, 0.0, true), "10");
}

/// Torturer's Thrill ("4% increased Impale Magnitude per Impale you have
/// extracted in the past 8 seconds, up to 40%"): Impales thrown after some
/// were Extracted are stronger; the first aren't, nor those thrown more
/// than 8 s later.
#[test]
fn impales_grow_with_those_extracted_lately() {
    let dps = |strike_takes: f64| {
        let knives = StepNumbers {
            impales: Some(ImpaleNumbers {
                per_use: 2.0,
                magnitude: 100.0,
                extracted: Some(PerCount {
                    each: 4.0,
                    most: 40.0,
                }),
                ..ImpaleNumbers::default()
            }),
            ..numbers(1.0, 0.0, vec![])
        };
        let strike = StepNumbers {
            attack_hit: true,
            extracts: Some(2.0),
            ..numbers(strike_takes, 0.0, vec![])
        };
        let steps = [step("Ethereal Knives"), step("Viper Strike")];
        sim(&steps, &[one(knives), one(strike)], None).unwrap().dps
    };
    // The last Extraction was 9 s ago, then 4 s ago (two Impales: 8%).
    assert!(close(dps(9.0), 200.0 / 10.0), "{}", dps(9.0));
    assert!(close(dps(4.0), 216.0 / 5.0), "{}", dps(4.0));
}

/// Lines "per Impale on target" (Festering Wounds, Blighted Barbs) are told
/// how many there are, to the nearest 10, once a step Impales; without one
/// the Configuration's number stands.
#[test]
fn the_impales_on_the_enemy_are_told() {
    let knives = StepNumbers {
        impales: Some(ImpaleNumbers {
            per_use: 20.0,
            magnitude: 100.0,
            ..ImpaleNumbers::default()
        }),
        ..numbers(1.0, 0.0, vec![])
    };
    let strike = || {
        unasked(StepNumbers {
            attack_hit: true,
            extracts: Some(12.0),
            ..numbers(1.0, 0.0, vec![])
        })
    };
    let steps = [step("Knives"), step("Strike"), step("Bite")];
    let r = sim(&steps, &[unasked(knives), strike(), strike()], None).unwrap();
    assert_eq!(told(&r, 1, IMPALES_ON_ENEMY), [20]);
    assert_eq!(told(&r, 2, IMPALES_ON_ENEMY), [10]);
    let r = sim(&steps, &[strike(), strike(), strike()], None).unwrap();
    assert!(
        r.missing
            .iter()
            .all(|(_, s)| !s.contains_key(IMPALES_ON_ENEMY))
    );
}

/// A build with two traps, and a rotation of one strike a second for 100
/// in a 10 s fight; each trap hits for its own amount.
fn with_opener(opener: Option<Opener>, trap: StepNumbers) -> (Rotation, Played, Vec<StepAnswer>) {
    let rotation = Rotation {
        steps: vec![step("Strike")],
        fight: Some(10.0),
        opener,
        ..Rotation::default()
    };
    let build = calc_build(&[
        ("Strike", 1, 1),
        ("Shrapnel Trap", 2, 1),
        ("Poison Trap", 3, 1),
    ]);
    let played = rotation.played_with(&build);
    let known = played
        .steps
        .iter()
        .map(|s| match s.skill.as_str() {
            "Strike" => one(numbers(1.0, 100.0, vec![])),
            _ => one(trap.clone()),
        })
        .collect();
    (rotation, played, known)
}

fn a_trap(hit: f64) -> StepNumbers {
    StepNumbers {
        trap: true,
        keeps_stealth: true,
        cooldown: Some(4.0),
        stored_uses: Some(4.0),
        trap_limit: Some(7.0),
        ..numbers(0.6, hit, vec![])
    }
}

fn opener(text: &str) -> Option<Opener> {
    Some(Opener::parse(text).unwrap())
}

/// Traps set while the boss couldn't be hurt go off as it wakes: their
/// damage is all in the fight and their throwing takes none of it (Ches,
/// 2026-12-26).
#[test]
fn traps_set_before_the_fight_cost_it_no_time() {
    let (r, played, known) = with_opener(opener("Shrapnel Trap x4, Poison Trap x3"), a_trap(500.0));
    let out = simulate_rotation(&r, &played, &known).unwrap();
    // 7 x 500 over 10 s, beside the strike's 100 a second untouched.
    assert!(close(out.dps, 450.0), "{}", out.dps);
    assert!(close(out.steps[0].hit_dps, 100.0), "{:?}", out.steps[0]);
    let labels: Vec<_> = out.steps.iter().map(|s| s.label.as_str()).collect();
    assert_eq!(
        labels[1..],
        [
            "Shrapnel Trap x4, before the fight",
            "Poison Trap x3, before the fight"
        ]
    );
    assert_eq!(out.steps[1].before_fight, 4);
    // The same answers play the fight without them.
    let without = simulate_rotation(&r.without_opener(), &played, &known).unwrap();
    assert!(close(without.dps, 100.0), "{}", without.dps);
}

/// Off, in the long run and on enemies that die it counts for nothing, and
/// Path of Building isn't asked about the traps.
#[test]
fn an_opener_counts_only_when_on_and_in_a_fight_with_a_length() {
    let on = with_opener(opener("Poison Trap x3"), a_trap(500.0)).0;
    assert!(on.opener_given().is_some());
    let mut off = on.clone();
    off.opener.as_mut().unwrap().off = true;
    let long = Rotation {
        fight: None,
        ..on.clone()
    };
    let dying = Rotation {
        kills: true,
        ..on.clone()
    };
    let build = calc_build(&[("Strike", 1, 1), ("Poison Trap", 3, 1)]);
    assert_eq!(on.played_with(&build).opener.len(), 3);
    for r in [&off, &long, &dying] {
        assert!(r.opener_given().is_none());
        let played = r.played_with(&build);
        assert!(played.opener.is_empty());
        assert!(played.steps.iter().all(|s| s.skill == "Strike"));
    }
    // A trap the build hasn't got (the trap weapon taken off, say) leaves
    // the rest of the rotation working.
    let gone = on.played_with(&calc_build(&[("Strike", 1, 1)]));
    assert!(gone.opener.is_empty());
}

/// Thrown past the limit, the oldest are gone. One of each in turn: of 4
/// and 3 with a limit of 5, the first Shrapnel and the first Poison go.
#[test]
fn traps_past_the_limit_dont_count() {
    let trap = StepNumbers {
        trap_limit: Some(5.0),
        ..a_trap(500.0)
    };
    let (r, played, known) = with_opener(opener("Shrapnel Trap x4, Poison Trap x3"), trap);
    let out = simulate_rotation(&r, &played, &known).unwrap();
    assert!(close(out.dps, 100.0 + 250.0), "{}", out.dps);
    assert!(close(out.steps[1].hit_dps, 150.0));
    assert!(close(out.steps[2].hit_dps, 100.0));
    assert!(
        out.notes.iter().any(|n| n.contains("last 5 of the 7")),
        "{:?}",
        out.notes
    );
}

/// A trap that's a step of the fight too starts it on cooldown for the ones
/// set before, but for no more than it stores: 7 thrown over a long intro
/// aren't 7 cooldowns to wait.
#[test]
fn an_openers_traps_start_the_fight_on_cooldown() {
    let first = |count: u32| {
        let trap = a_trap(500.0);
        let mut r = with_opener(None, trap.clone()).0;
        r.steps = vec![step("Shrapnel Trap")];
        r.wait = true;
        r.fight = Some(100.0);
        r.opener = (count > 0).then(|| {
            let mut o = Opener::default();
            o.set("Shrapnel Trap", count);
            o
        });
        let played = r.played_with(&calc_build(&[("Shrapnel Trap", 2, 1)]));
        let known = vec![one(trap); played.steps.len()];
        let out = simulate_rotation(&r, &played, &known).unwrap();
        out.steps[0].hit_dps * 100.0 / 500.0
    };
    // In the fight itself: 4 stored and one every 4 s, or only those that
    // come back.
    let (fresh, spent, more) = (first(0), first(4), first(7));
    assert!((fresh - spent - 4.0).abs() < 0.3, "{fresh} {spent}");
    assert!(close(spent, more), "{spent} {more}");
}

/// Which weapon set's bonuses a trap has once you've swapped back isn't
/// settled: the outcome says what it took.
#[test]
fn a_trap_from_the_other_weapon_set_says_so() {
    let trap = StepNumbers {
        weapon_set: Some(2.0),
        ..a_trap(500.0)
    };
    let (r, played, mut known) = with_opener(opener("Poison Trap"), trap);
    let said = |known: &[StepAnswer]| {
        let out = simulate_rotation(&r, &played, known).unwrap();
        // No swap is paid for: it's over before the fight.
        assert!(close(out.dps, 150.0), "{}", out.dps);
        out.notes.iter().any(|n| n.contains("swap back"))
    };
    known[0].variants[0].weapon_set = Some(1.0);
    assert!(said(&known));
    known[0].variants[0].weapon_set = Some(2.0);
    assert!(!said(&known));
}

#[test]
fn an_opener_reads_as_it_is_written() {
    let o = Opener::parse("shrapnel trap x4, Weaver's Trap").unwrap();
    assert_eq!(o.label(), "Shrapnel Trap x4, Weaver's Trap x1");
    assert_eq!(Opener::parse(&o.label()), Ok(o));
    for bad in ["", "Viper Strike x2", "Poison Trap x0", "Poison Trap x99"] {
        assert!(Opener::parse(bad).is_err(), "{bad}");
    }
    // None is written for a rotation without one: a long search's file is
    // named by what it was asked.
    let plain = serde_json::to_string(&Rotation::default()).unwrap();
    assert!(!plain.contains("opener"));
}

/// The first three traps set off as Stealth breaks are told their place, in
/// the order thrown, after the hit that breaks it; with no Stealth in the
/// rotation they go off all the same, but in no place that counts.
#[test]
fn an_openers_traps_go_off_in_turn_as_stealth_breaks() {
    let (mut r, _, _) = with_opener(opener("Poison Trap x2, Shrapnel Trap x2"), a_trap(500.0));
    let build = calc_build(&[
        ("Shroud", 4, 1),
        ("Strike", 1, 1),
        ("Shrapnel Trap", 2, 1),
        ("Poison Trap", 3, 1),
    ]);
    let asked = |r: &Rotation| -> Vec<(String, Option<i64>)> {
        let played = r.played_with(&build);
        let known: Vec<_> = played
            .steps
            .iter()
            .map(|s| match s.skill.as_str() {
                "Strike" | "Shroud" => one(numbers(1.0, 100.0, vec![])),
                _ => one(a_trap(500.0)),
            })
            .collect();
        let out = simulate_rotation(r, &played, &known).unwrap();
        out.missing
            .iter()
            .map(|(i, s)| {
                let place = s.get(TRAP_ORDER).and_then(serde_json::Value::as_i64);
                (played.steps[*i].skill.clone(), place)
            })
            .filter(|(skill, _)| skill.contains("Trap"))
            .collect()
    };
    let placed = |skill: &str, k: Option<i64>| (skill.to_owned(), k);
    assert!(
        asked(&r).iter().all(|(_, k)| k.is_none()),
        "{:?}",
        asked(&r)
    );
    r.steps.insert(0, Step::new("Shroud"));
    // One of each in turn; the fourth has no place.
    assert_eq!(
        asked(&r),
        [
            placed("Poison Trap", Some(1)),
            placed("Shrapnel Trap", Some(2)),
            placed("Poison Trap", Some(3)),
            placed("Shrapnel Trap", None),
        ]
    );
    let orders = r.by_first_trap();
    assert_eq!(orders[0].0, "Shrapnel Trap");
    assert_eq!(asked(&orders[0].1)[0], placed("Shrapnel Trap", Some(1)));
    // One kind: nothing to pick.
    r.opener = opener("Poison Trap x3");
    assert!(r.by_first_trap().is_empty());
    assert!(r.beside_opener(&build).len() == 2);
}

/// Two gas clouds on one enemy: the one with more left to deal is the one
/// that counts, whichever came first.
#[test]
fn the_stronger_of_two_gas_clouds_counts() {
    let cloud = |dps: f64| AilmentNumbers {
        necrotic: Some(true),
        gas: Some(true),
        cloud: Some(8.0),
        ..poison(1.0, dps, 2.0, None)
    };
    let dealt = |first: f64, second: f64| {
        let mut t = Target {
            by_step: vec![0.0],
            ..Target::default()
        };
        t.inflict(&numbers(1.0, 0.0, vec![cloud(first)]), 0.0, 0, 0.0);
        t.inflict(&numbers(1.0, 0.0, vec![cloud(second)]), 0.0, 0, 0.0);
        t.pass(0.0, 20.0);
        t.by_step[0]
    };
    assert!(
        close(dealt(150.0, 100.0), 1500.0),
        "{}",
        dealt(150.0, 100.0)
    );
    assert!(
        close(dealt(100.0, 150.0), 1500.0),
        "{}",
        dealt(100.0, 150.0)
    );
}

/// Batwing Brume: the use hits nothing, the storm it leaves hits by itself
/// while other skills are used, 50% longer from Stealth, and a third storm
/// ends the first.
#[test]
fn a_storm_hits_by_itself_while_other_skills_are_used() {
    let storm = |seconds: f64, limit: f64| StepNumbers {
        storm: Some(StormNumbers {
            every: 0.5,
            seconds,
            limit,
            from_stealth: 0.5,
        }),
        ..numbers(1.0, 10.0, Vec::new())
    };
    let idle = || one(numbers(1.0, 0.0, Vec::new()));
    // Used once, then nine idle seconds: a hit each half second it stands.
    let once = |n: StepNumbers| {
        let steps: Vec<Step> = (0..10)
            .map(|k| step(if k == 0 { "Bats" } else { "Idle" }))
            .collect();
        let mut answers = vec![one(n)];
        answers.extend((1..10).map(|_| idle()));
        simulate_enemies(
            &steps,
            &answers,
            10,
            None,
            None,
            Rotation::default().layout(),
            &[],
            None,
            None,
            None,
            Length::Fight(10.0),
            &[],
        )
        .unwrap()
    };
    // Six hits of 10. A fight's DPS is averaged over lengths around the
    // one asked for, so it isn't exactly 60 over 10 s.
    let r = once(storm(3.0, 2.0));
    assert!((r.dps - 6.0).abs() < 0.2, "{}", r.dps);
    // Used every second for good, 3 s each: two stand, two hits each a
    // second; with room for one, half that.
    let spam = |limit: f64| {
        sim(&[step("Bats")], &[one(storm(3.0, limit))], None)
            .unwrap()
            .dps
    };
    assert!(close(spam(2.0), 40.0), "{}", spam(2.0));
    assert!(close(spam(1.0), 20.0), "{}", spam(1.0));
}

/// Belmund's Bane: strikes that Impale can't Extract, the storm it grants
/// can't Impale and takes them off.
#[test]
fn a_storm_extracts_what_the_strikes_put_on() {
    let strike = StepNumbers {
        impales: Some(ImpaleNumbers {
            per_use: 5.0,
            magnitude: 100.0,
            ..ImpaleNumbers::default()
        }),
        attack_hit: true,
        extracts: Some(0.0),
        ..numbers(1.0, 0.0, Vec::new())
    };
    let bats = |attack_hit: bool| StepNumbers {
        storm: Some(StormNumbers {
            every: 0.5,
            seconds: 12.0,
            limit: 2.0,
            from_stealth: 0.0,
        }),
        attack_hit,
        ..numbers(1.0, 0.0, Vec::new())
    };
    let steps = [step("Bats"), step("Strike"), step("Strike"), step("Strike")];
    let dps = |attack_hit: bool| {
        let s = || one(strike.clone());
        sim(&steps, &[one(bats(attack_hit)), s(), s(), s()], None)
            .unwrap()
            .dps
    };
    assert!(close(dps(false), 0.0), "nothing takes them off");
    assert!(dps(true) > 0.0);
}
