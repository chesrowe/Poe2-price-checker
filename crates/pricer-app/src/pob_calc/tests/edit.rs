//! The build looked at and edited (skills, items, tree, configuration, the
//! plan), against Path of Building.

use super::*;

#[test]
fn a_copy_of_pobs_source_runs_from_its_src_folder() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("Launch.lua"), "").unwrap();
    assert_eq!(find(dir.path().to_str().unwrap()).unwrap(), src);
}

#[test]
#[ignore]
fn a_copy_of_pobs_source_answers_on_any_system() {
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, cache.path()).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let b = calc.load(&build).unwrap().clone();
    println!("{b:?}");
    assert!(b.dps.unwrap_or(0.0) > 0.0 && b.life.unwrap_or(0.0) > 0.0);
    let ring = "Item Class: Rings\nRarity: Rare\nGlyph Loop\nAmethyst Ring\n--------\n\
                Item Level: 80\n--------\n+12% to Chaos Resistance (implicit)\n--------\n\
                +80 to maximum Life\n+40% to Fire Resistance\n+20 to Dexterity";
    let (slots, _) = calc.compare(ring, None).unwrap();
    println!("{slots:?}");
    assert!(slots.iter().any(|s| s.slot.starts_with("Ring")));
    let passives = calc.passives(3, None).unwrap();
    assert!(!passives.nodes.is_empty());
    let gems = calc.gems(None, None).unwrap();
    assert!(!gems.candidates.is_empty());
    // PoB's sidebar: its life line says what the build's facts do.
    let sheet = calc.sheet(None).unwrap();
    let plain = pricer_core::sheet::plain;
    let life = sheet
        .lines
        .iter()
        .find(|l| plain(&l.label) == "Total Life:")
        .and_then(|l| l.value.as_deref())
        .map(|v| plain(v).replace(',', ""));
    assert_eq!(life, Some(format!("{}", b.life.unwrap())));
    assert_eq!(
        sheet
            .lines
            .iter()
            .find(|l| plain(&l.label) == "Total Life:")
            .unwrap()
            .breakdown
            .as_deref(),
        Some("Life")
    );
    assert_eq!(sheet.title(), "Level 90 Ranger");
    assert!(!sheet.warnings.is_empty());
    // Its breakdown, as hovering it in PoB shows: base, increased,
    // total, and the table of where the base comes from. PoB writes
    // the formula only when something scales the base (CalcDefence:
    // increased, more, converted...). On PoB 0.26 the fixture's quest
    // rewards (Configuration options then) gave "5% increased maximum
    // Life"; PoB 0.27 made quest rewards tree nodes, the fixture has
    // none allocated, and its Life is the plain sum of its bases: no
    // formula, only the table, as PoB itself shows it.
    let life_breakdown = calc.breakdown("Life", Some("player"), None).unwrap();
    let lines = life_breakdown.plain_lines();
    println!("{lines:#?}");
    assert!(lines.iter().any(|l| l == "Total Base:"), "{lines:?}");
    assert!(lines.iter().any(|l| l.contains("| Base |")), "{lines:?}");
    if lines.iter().any(|l| l.ends_with("(base)")) {
        assert!(
            lines.contains(&format!("= {}", b.life.unwrap())),
            "{lines:?}"
        );
    }
    assert!(calc.breakdown("NoSuchStat", None, None).is_err());
    // The Calcs tab: its Life box, and a cell's breakdown.
    // The skill rotation: the main skill alone, used over and over, is
    // PoB's own damage for it; a skill the build lacks is a problem.
    {
        use pricer_core::rotation::{Rotation, Step};
        let name = b.skill.clone().unwrap();
        let one = Rotation {
            steps: vec![Step::new(&name)],
            ..Rotation::default()
        };
        let worked = calc.work_rotation(&b, &one, None).unwrap();
        let dps = worked.result.as_ref().unwrap().dps;
        let pob = b.dps.unwrap();
        assert!((dps - pob).abs() <= 0.01 * pob, "{dps} vs PoB's {pob}");
        let missing = Rotation {
            steps: vec![Step::new("No Such Skill")],
            ..Rotation::default()
        };
        let worked = calc.work_rotation(&b, &missing, None).unwrap();
        assert!(worked.result.is_none());
        assert!(worked.problem.unwrap().contains("No Such Skill"));
        // The build's own numbers are back as they were.
        let again = calc.load(&build).unwrap().clone();
        assert_eq!(again.dps, b.dps);
    }
    let calcs = calc.calcs(None).unwrap();
    let life_box = calcs.sections.iter().find(|s| s.id == "Life").unwrap();
    let total_base = life_box.subsections[0]
        .rows
        .iter()
        .find(|r| r.label.as_deref() == Some("Total Base"))
        .unwrap();
    let at = total_base.cells[0].at.unwrap();
    let lines = calc.calc_breakdown(at, None).unwrap().plain_lines();
    assert!(lines.iter().any(|l| l.contains("Strength")), "{lines:?}");
    assert!(calc.calc_breakdown([999, 1, 1, 1], None).is_err());
    // A stat the sidebar names no breakdown for: the Calcs tab's, by
    // the main hand's numbers.
    let average = sheet
        .lines
        .iter()
        .find(|l| plain(&l.label) == "Average Damage:")
        .unwrap();
    assert_eq!(average.breakdown.as_deref(), Some("MainHand.AverageDamage"));
    let lines = calc
        .breakdown("MainHand.AverageDamage", Some("player"), None)
        .unwrap()
        .plain_lines();
    assert_eq!(
        lines.last().map(String::as_str),
        Some("= 140.1"),
        "{lines:?}"
    );
    // Nothing of PoB's is written but under the cache folder.
    assert!(calc.alive());
}

/// The Configuration window leaves out PoB's options that only Path of
/// Exile 1 can make true (Chaotic Might, Adrenaline, Unnerve, Covered
/// in Ash or Frost): PoB-PoE2 shows them to every build, yet nothing in
/// PoE2 (gear, passives, skills) gives them. One set anyway (a build
/// from before, or a by-hand test) still shows, so it can be cleared.
/// The Check-up's facts, on the fixture build: what is short and what needs
/// it, gems its crossbow can and can't use, and supports that do nothing.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_tells_the_check_up_its_facts() {
    use pricer_core::checkup::{Facts, check};
    use pricer_core::pob::Change;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let builds = tempfile::tempdir().unwrap();
    let a = builds.path().join("A.xml");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    std::fs::copy(fixture, &a).unwrap();
    let mut calc = Calc::start(&pob, cache.path()).unwrap();
    calc.load(&a).unwrap();
    let ids =
        |f: &Facts| -> Vec<String> { check(f, &[]).findings.into_iter().map(|f| f.id).collect() };

    let facts = calc.checkup(None).unwrap();
    assert_eq!(facts.level, 90);
    let strength = &facts.attributes[0];
    assert_eq!(strength.name, "Strength");
    assert!(strength.need > strength.have && !strength.needs.is_empty());
    assert_eq!(ids(&facts)[0], "attribute:Strength");
    // Its crossbow uses every gem it has. The gems must be the character's
    // own, not the skill picker's list, which goes by `skills`: with that
    // one read, every skill was "can't use" (2026-12-26).
    assert!(!facts.gems.is_empty());
    assert!(facts.gems.iter().all(|g| g.usable), "{:?}", facts.gems);
    // The temple's limbs are slots nearly every character leaves empty.
    let empty = check(&facts, &[]).findings;
    let empty = empty.iter().find(|f| f.id == "empty-slots").unwrap();
    assert!(empty.details.iter().any(|d| d.text == "Helmet"));
    assert!(!empty.details.iter().any(|d| d.text.contains("Arm ")));

    let add = |calc: &mut Calc, name: &str, group: u32| {
        let change = Change::AddGem {
            group,
            name: name.into(),
            replace: None,
        };
        calc.edit(&change, None).unwrap();
        calc.checkup(None).unwrap()
    };
    // A support for melee strikes on a crossbow skill does nothing.
    let facts = add(&mut calc, "Fist of War I", 1);
    let idle = &facts.gems[0].idle;
    assert_eq!(idle.len(), 1, "{:?}", facts.gems[0]);
    assert_eq!(
        (idle[0].name.as_str(), idle[0].why.as_str()),
        ("Fist of War I", "no_effect")
    );
    // One that helps isn't said to.
    let facts = add(&mut calc, "Brutality I", 1);
    assert_eq!(facts.gems[0].idle.len(), 1, "{:?}", facts.gems[0]);
    // A melee skill can't be used with a crossbow.
    let facts = add(&mut calc, "Viper Strike", 0);
    let viper = facts
        .gems
        .iter()
        .find(|g| g.name == "Viper Strike")
        .unwrap();
    assert!(!viper.usable);
    assert!(ids(&facts).contains(&"unusable-skills".to_owned()));
    // Level 90 is enough for a level 20 Herald of Plague, but it needs 157
    // Dexterity by then: only what the build's own allows is suggested.
    let facts = add(&mut calc, "Herald of Plague", 0);
    let dex = facts
        .attributes
        .iter()
        .find(|a| a.name == "Dexterity")
        .unwrap();
    assert!(dex.have < 157.0, "{dex:?}");
    let herald = facts
        .gems
        .iter()
        .find(|g| g.name == "Herald of Plague")
        .unwrap();
    assert!(herald.best_level < 20, "{herald:?} with {dex:?}");
    assert!(herald.reserves && !viper.reserves);
    // A support that brings a skill of its own (Impaling Blade) isn't idle.
    let groups = calc.skills(None).unwrap().groups;
    let at = groups
        .iter()
        .position(|g| g.gems.first().is_some_and(|g| g.name == "Viper Strike"))
        .unwrap();
    let facts = add(&mut calc, "Impaling Blade I", at as u32 + 1);
    assert!(
        !facts
            .gems
            .iter()
            .any(|g| g.idle.iter().any(|i| i.name.starts_with("Impaling"))),
        "{:?}",
        facts.gems
    );
}

#[test]
#[ignore]
fn a_copy_of_pobs_source_leaves_out_poe1_only_options() {
    use pricer_core::pob::Change;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, cache.path()).unwrap();
    calc.load(&build).unwrap();
    let listed = |calc: &mut Calc| -> Vec<String> {
        let info = calc.config(None).unwrap();
        info.sections
            .iter()
            .flat_map(|s| s.options.iter().map(|o| o.var.clone()))
            .collect()
    };
    let vars = listed(&mut calc);
    for gone in POE1_ONLY_OPTIONS {
        assert!(!vars.iter().any(|v| v == gone), "{gone} listed");
    }
    // PoE2's own buffs PoB shows the same way are still there.
    for kept in [
        "buffOnslaught",
        "buffArcaneSurge",
        "conditionEnemyIntimidated",
    ] {
        assert!(vars.iter().any(|v| v == kept), "{kept} missing");
    }
    // Set, it shows (as PoB's red "set but unused" options do).
    calc.edit(
        &Change::Config {
            var: "buffChaoticMight".into(),
            value: Some(json!(true)),
        },
        None,
    )
    .unwrap();
    assert!(listed(&mut calc).iter().any(|v| v == "buffChaoticMight"));
}

/// Audit (2026-12-18), finding 4: the optimizer's tree change
/// (`set_tree`) had no undo tab, so its history entry held no PoB undo
/// state and Undo did nothing while saying it had. Undone, the tree is
/// as it was; redone, as the change made it. The fixture's build has no
/// tree, so this takes a build that has one:
/// POE2_PRICER_AUDIT_BUILD=<a copy of a build> (e.g. Ches's).
/// A kept plan PoB can't load is set aside (kept, not deleted) and the
/// build loads from its file. Audit: the load failed every time, and
/// "Drop the plan" needs a loaded build, so the build could never be
/// opened again until the plan file was found and removed by hand.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_sets_aside_a_plan_it_cant_load() {
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = cache.path().join("build.xml");
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml"),
        &build,
    )
    .unwrap();
    let mut calc = Calc::start(&pob, cache.path()).unwrap();
    let plan = calc.plan_file(&build);
    std::fs::create_dir_all(plan.parent().unwrap()).unwrap();
    std::fs::write(&plan, "<PathOfBuilding2><Build").unwrap();
    let loaded = calc.load(&build).map(|b| b.dps);
    assert!(loaded.is_ok(), "{loaded:?}");
    assert!(!plan.exists(), "the plan is out of the way");
    let aside: Vec<_> = std::fs::read_dir(plan.parent().unwrap())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().contains("unreadable"))
        .collect();
    assert_eq!(aside.len(), 1, "and kept beside it");
    assert!(!calc.edits.unsaved, "the file's build, no plan");
}

#[test]
#[ignore]
fn a_copy_of_pobs_source_undoes_a_tree_put_in_at_once() {
    use pricer_core::pob::Change;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = std::path::PathBuf::from(
        std::env::var("POE2_PRICER_AUDIT_BUILD")
            .expect("POE2_PRICER_AUDIT_BUILD: a copy of a build with a tree"),
    );
    let mut calc = Calc::start(&pob, cache.path()).unwrap();
    calc.load(&build).unwrap();
    let mut before = calc.tree_alloc(None).unwrap().alloc;
    before.sort_unstable();
    assert!(before.len() > 10, "{before:?}");
    // A smaller tree: the last few passives dropped.
    let fewer: Vec<u32> = before[..before.len() - 5].to_vec();
    calc.edit(
        &Change::SetTree {
            nodes: fewer.clone(),
            chosen: Default::default(),
            weapon_sets: None,
        },
        None,
    )
    .unwrap();
    let mut now = calc.tree_alloc(None).unwrap().alloc;
    now.sort_unstable();
    assert!(
        now.len() < before.len(),
        "{} vs {}",
        now.len(),
        before.len()
    );
    let changed = now.clone();
    calc.undo(None).unwrap();
    let mut undone = calc.tree_alloc(None).unwrap().alloc;
    undone.sort_unstable();
    assert_eq!(undone, before, "undo put the tree back");
    calc.redo(None).unwrap();
    let mut redone = calc.tree_alloc(None).unwrap().alloc;
    redone.sort_unstable();
    assert_eq!(redone, changed);
}

/// Audit (2026-12-18), finding 5: removing a skill group before the
/// build's own main one shifted PoB's main group but not the driver's
/// note of it (`own_main`), so the next edit, and the save, picked the
/// group after it.
#[test]
#[ignore]
fn a_copy_of_pobs_source_keeps_the_main_skill_when_an_earlier_group_goes() {
    use pricer_core::pob::Change;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let builds = tempfile::tempdir().unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    // The fixture with its second group (High Velocity Rounds) as main.
    let text = std::fs::read_to_string(&fixture).unwrap().replacen(
        "mainSocketGroup=\"1\"",
        "mainSocketGroup=\"2\"",
        1,
    );
    let a = builds.path().join("A.xml");
    std::fs::write(&a, text).unwrap();
    let mut calc = Calc::start(&pob, cache.path()).unwrap();
    let loaded = calc.load(&a).unwrap().clone();
    assert_eq!(loaded.skill.as_deref(), Some("High Velocity Rounds"));
    let edited = calc.edit(&Change::RemoveGroup { group: 1 }, None).unwrap();
    assert_eq!(edited.build.skill.as_deref(), Some("High Velocity Rounds"));
    // The next edit works the build out for its own main skill again.
    let next = calc.edit(&Change::Level { level: 89 }, None).unwrap();
    assert_eq!(next.build.skill.as_deref(), Some("High Velocity Rounds"));
    // Undone, the group is back and the main skill still the same.
    calc.undo(None).unwrap();
    let undone = calc.undo(None).unwrap();
    assert_eq!(undone.build.skill.as_deref(), Some("High Velocity Rounds"));
    let again = calc.edit(&Change::Level { level: 88 }, None).unwrap();
    assert_eq!(again.build.skill.as_deref(), Some("High Velocity Rounds"));
    // Removed again and saved: the file names the same skill's group.
    calc.edit(&Change::RemoveGroup { group: 1 }, None).unwrap();
    calc.save(true).unwrap();
    let saved = std::fs::read_to_string(&a).unwrap();
    assert!(saved.contains("mainSocketGroup=\"1\""), "{}", &saved[..400]);
}

#[test]
#[ignore]
fn a_copy_of_pobs_source_edits_skills_as_its_tab_does() {
    use pricer_core::pob::Change;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let builds = tempfile::tempdir().unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let a = builds.path().join("A.xml");
    std::fs::copy(&fixture, &a).unwrap();

    let mut calc = Calc::start(&pob, cache.path()).unwrap();
    calc.load(&a).unwrap();
    let info = calc.skills(None).unwrap();
    assert_eq!(info.groups[0].gems[0].name, "Fragmentation Rounds");
    assert!(info.groups[0].main && info.groups[0].editable());
    assert!(
        info.groups.iter().any(|g| !g.editable()),
        "the weapon's own skill"
    );
    assert!(info.catalogue.len() > 300, "{}", info.catalogue.len());
    assert!(!info.find_gems("brutality", Some(true), 5).is_empty());

    // A support added: the skill hits harder; taken out: as it was.
    let dps = info.build.dps.unwrap();
    let added = Change::AddGem {
        group: 1,
        name: "brutality i".into(),
        replace: None,
    };
    let e = calc.edit(&added, None).unwrap();
    assert!(e.build.dps.unwrap() > dps && e.edits.unsaved);
    let info = calc.skills(None).unwrap();
    assert_eq!(info.groups[0].gems[1].name, "Brutality I");
    assert!(info.groups[0].gems[1].support);
    // In its place, as an optimizer's gem swap does.
    calc.edit(
        &Change::AddGem {
            group: 1,
            name: "Brutality II".into(),
            replace: Some(2),
        },
        None,
    )
    .unwrap();
    let info = calc.skills(None).unwrap();
    assert_eq!(info.groups[0].gems.len(), 2);
    assert_eq!(info.groups[0].gems[1].name, "Brutality II");
    // The supports tried for a group named.
    let gems = calc.gems(None, Some(1)).unwrap();
    assert!(gems.supports.iter().any(|s| s.name == "Brutality II"));
    assert!(calc.gems(None, Some(99)).is_err());
    calc.edit(&Change::RemoveGem { group: 1, gem: 2 }, None)
        .unwrap();
    assert_eq!(calc.skills(None).unwrap().groups[0].gems.len(), 1);
    assert!(
        calc.edit(
            &Change::AddGem {
                group: 1,
                name: "No Such Gem".into(),
                replace: None,
            },
            None
        )
        .is_err()
    );

    // A new group, labelled; then removed.
    let n = calc.skills(None).unwrap().groups.len();
    calc.edit(
        &Change::AddGem {
            group: 0,
            name: "Lightning Arrow".into(),
            replace: None,
        },
        None,
    )
    .unwrap();
    let info = calc.skills(None).unwrap();
    assert_eq!(info.groups.len(), n + 1);
    let at = info
        .groups
        .iter()
        .position(|g| g.gems.first().is_some_and(|x| x.name == "Lightning Arrow"))
        .unwrap() as u32
        + 1;
    calc.edit(
        &Change::Group {
            group: at,
            enabled: Some(false),
            full_dps: None,
            label: Some("Clear".into()),
            weapon_sets: None,
        },
        None,
    )
    .unwrap();
    let g = &calc.skills(None).unwrap().groups[at as usize - 1];
    assert!(!g.enabled && g.own_label == "Clear");
    calc.edit(&Change::RemoveGroup { group: at }, None).unwrap();
    assert_eq!(calc.skills(None).unwrap().groups.len(), n);
    // Undo brings it back.
    calc.undo(None).unwrap();
    assert_eq!(calc.skills(None).unwrap().groups.len(), n + 1);
    // A minion skill as the main skill: PoB's minion choices for it, and
    // the minion's skill picked as its sidebar does.
    assert!(
        info.build.minions.is_none(),
        "not for a skill without minions"
    );
    calc.edit(
        &Change::AddGem {
            group: 0,
            name: "Raise Zombie".into(),
            replace: None,
        },
        None,
    )
    .unwrap();
    let info = calc.skills(None).unwrap();
    let at = info
        .groups
        .iter()
        .position(|g| g.gems.first().is_some_and(|x| x.name == "Raise Zombie"))
        .unwrap() as u32
        + 1;
    let main = Some(pricer_core::pob::SkillAt {
        group: at,
        active: 1,
    });
    // A skill only the plan has is found by name, as the windows pick it.
    assert_eq!(
        calc.build.as_ref().unwrap().skill_named("Raise Zombie"),
        main
    );
    let build = calc.skills(main).unwrap().build;
    let minions = build.minions.expect("Raise Zombie's minion choices");
    assert_eq!(minions.minions.len(), 1, "{minions:?}");
    assert!(!minions.skills.is_empty(), "{minions:?}");
    assert_eq!(minions.skill, Some(1));
    let e = calc
        .edit(
            &Change::Minion {
                minion: None,
                skill: Some(1),
            },
            main,
        )
        .unwrap();
    assert!(e.build.minion, "the numbers are the minion's");
    assert!(
        calc.edit(
            &Change::Minion {
                minion: Some("No Such Minion".into()),
                skill: None,
            },
            main,
        )
        .is_err()
    );
}

#[test]
#[ignore]
fn a_copy_of_pobs_source_wears_the_builds_items_as_its_tab_does() {
    use pricer_core::pob::Change;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let builds = tempfile::tempdir().unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let a = builds.path().join("A.xml");
    std::fs::copy(&fixture, &a).unwrap();

    let mut calc = Calc::start(&pob, cache.path()).unwrap();
    calc.load(&a).unwrap();
    let info = calc.items(None).unwrap();
    assert_eq!(info.slots[0].slot, "Weapon 1");
    assert_eq!(info.worn_in(13), Some("Weapon 1"));
    let ring = info.for_slot("Ring 1");
    assert!(ring.iter().any(|i| i.id == 5), "{ring:?}");

    // PoB's tooltip: the item, then what wearing it would change.
    let tip = calc.item_tooltip(5, Some("Ring 1"), None).unwrap();
    let plain: Vec<String> = tip.iter().map(|l| pricer_core::sheet::plain(l)).collect();
    assert_eq!(plain[0], "Sapphire Ring of the Penguin");
    assert!(
        plain
            .iter()
            .any(|l| l.starts_with("Equipping this item in Ring 1")),
        "{plain:?}"
    );
    assert!(!plain.iter().any(|l| l.starts_with("Tip: ")));

    let life = info.build.life.unwrap();
    let e = calc
        .edit(
            &Change::Wear {
                slot: "Ring 1".into(),
                id: 5,
            },
            None,
        )
        .unwrap();
    assert!(e.edits.unsaved && e.build.life.unwrap() < life);
    assert_eq!(calc.items(None).unwrap().worn_in(5), Some("Ring 1"));
    assert!(
        calc.edit(
            &Change::Wear {
                slot: "Helmet".into(),
                id: 5
            },
            None
        )
        .is_err()
    );
    calc.edit(
        &Change::Unequip {
            slot: "Gloves".into(),
        },
        None,
    )
    .unwrap();
    assert_eq!(calc.items(None).unwrap().worn_in(11), None);

    // PoB's item database: a unique found, its tooltip, added and worn.
    use pricer_core::pob::NewItem;
    let db = calc.item_db("unique", "andvarius", None).unwrap();
    let andvarius = &db.items[0];
    assert_eq!(andvarius.name, "Andvarius, Gold Ring");
    assert_eq!(andvarius.slot.as_deref(), Some("Ring 1"));
    assert!(db.types.iter().any(|t| t == "Ring"), "{:?}", db.types);
    let unique = NewItem::Unique {
        name: andvarius.name.clone(),
    };
    let tip = calc.new_item_tooltip(&unique, None).unwrap();
    assert_eq!(pricer_core::sheet::plain(&tip[0]), "Andvarius");
    assert!(
        tip.iter()
            .any(|l| l.contains("Equipping this item in Ring")),
        "{tip:?}"
    );
    calc.edit(
        &Change::AddItem {
            item: unique,
            wear: true,
            slot: Some("Ring 2".into()),
            active: false,
        },
        None,
    )
    .unwrap();
    let items = calc.items(None).unwrap();
    let id = items
        .items
        .iter()
        .find(|i| i.name == "Andvarius, Gold Ring")
        .unwrap()
        .id;
    assert_eq!(items.worn_in(id), Some("Ring 2"));
    // A base: a Normal item of it, kept in the build, not worn.
    let bases = calc.item_db("base", "emerald ring", None).unwrap();
    assert_eq!(bases.items[0].name, "Emerald Ring");
    calc.edit(
        &Change::AddItem {
            item: NewItem::Base {
                name: "Emerald Ring".into(),
            },
            wear: false,
            slot: None,
            active: false,
        },
        None,
    )
    .unwrap();
    let items = calc.items(None).unwrap();
    let ring = items
        .items
        .iter()
        .find(|i| i.name == "Emerald Ring")
        .unwrap();
    assert_eq!(ring.rarity.as_deref(), Some("NORMAL"));
    assert_eq!(items.worn_in(ring.id), None);

    // Edited as PoB's "Edit..." saves it: the same id, worn where it was.
    let gloves = items.items.iter().find(|i| i.id == 11).unwrap();
    assert!(gloves.raw.contains("Cultist Gauntlets"), "{}", gloves.raw);
    calc.edit(
        &Change::Wear {
            slot: "Gloves".into(),
            id: 11,
        },
        None,
    )
    .unwrap();
    calc.edit(
        &Change::EditItem {
            id: 11,
            item: "Rarity: RARE\nHarness Grip\nCultist Gauntlets\n+40 to maximum Life".into(),
            slot: None,
        },
        None,
    )
    .unwrap();
    let items = calc.items(None).unwrap();
    let edited = items.items.iter().find(|i| i.id == 11).unwrap();
    assert_eq!(edited.name, "Harness Grip, Cultist Gauntlets");
    assert!(edited.raw.contains("+40 to maximum Life"), "{}", edited.raw);
    assert_eq!(items.worn_in(11), Some("Gloves"));
    let unread = calc.edit(
        &Change::EditItem {
            id: 11,
            item: "nothing like an item".into(),
            slot: None,
        },
        None,
    );
    assert!(unread.is_err());
    // PoB's "Add modifier...": the gloves' prefixes, one added.
    let text = edited.raw.clone();
    let mods = calc.item_mods(&text).unwrap();
    let labels: Vec<&str> = mods.sources.iter().map(|s| s.label.as_str()).collect();
    assert!(
        labels.contains(&"Prefix") && labels.contains(&"Suffix"),
        "{labels:?}"
    );
    let prefixes = &mods.sources.iter().find(|s| s.id == "PREFIX").unwrap().mods;
    let life = prefixes
        .iter()
        .find(|m| m.lines.iter().any(|l| l.contains("maximum Life")))
        .expect("a life prefix for gloves");
    let added = calc.item_add_mod(&text, "PREFIX", &life.id).unwrap();
    assert!(added.contains("+40 to maximum Life"), "{added}");
    assert_eq!(
        added.lines().filter(|l| l.contains("maximum Life")).count(),
        2,
        "{added}"
    );
    // Its tooltip shows the roll, not the range (PoB's database view does).
    let rolled = pricer_core::pob_items::set_range(
        &added,
        pricer_core::pob_items::ranged_lines(&added)
            .iter()
            .find(|r| r.text.contains("maximum Life"))
            .unwrap()
            .line,
        1.0,
    );
    let tip = calc
        .new_item_tooltip(&NewItem::Text { item: rolled }, None)
        .unwrap();
    let plain: Vec<String> = tip.iter().map(|l| pricer_core::sheet::plain(l)).collect();
    assert!(
        !plain
            .iter()
            .any(|l| l.contains("to maximum Life") && l.contains('(')),
        "{plain:?}"
    );
    // Its sockets: what PoB lets go in them; one rune put in.
    let runes = calc.item_runes(&added, None).unwrap();
    assert!(runes.socket_limit > 0, "{runes:?}");
    let rune = runes.runes.first().expect("a rune for gloves");
    let socketed = pricer_core::pob_items::set_sockets(&added, std::slice::from_ref(&rune.name));
    calc.edit(
        &Change::EditItem {
            id: 11,
            item: socketed,
            slot: None,
        },
        None,
    )
    .unwrap();
    assert!(
        rune.label.starts_with(&format!("{}: ", rune.name)),
        "{rune:?}"
    );
    // Written again by PoB: the rune's own lines come with it.
    let rewritten = calc
        .item_text(&pricer_core::pob_items::set_sockets(
            &added,
            std::slice::from_ref(&rune.name),
        ))
        .unwrap();
    assert!(rewritten.contains("{rune}"), "{rewritten}");
    let items = calc.items(None).unwrap();
    let gloves = items.items.iter().find(|i| i.id == 11).unwrap();
    assert_eq!(
        pricer_core::pob_items::sockets(&gloves.raw),
        std::slice::from_ref(&rune.name)
    );
    // Taken out of the build, and off.
    calc.edit(&Change::RemoveItem { id: 11 }, None).unwrap();
    let items = calc.items(None).unwrap();
    assert!(!items.items.iter().any(|i| i.id == 11));
    assert_eq!(items.worn_in(11), None);
}

#[test]
#[ignore]
fn a_copy_of_pobs_source_anoints_with_the_games_recipes() {
    use pricer_core::pob::NewItem;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let builds = tempfile::tempdir().unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let a = builds.path().join("A.xml");
    std::fs::copy(&fixture, &a).unwrap();
    let amulet = "Rarity: RARE\nDoom Charm\nCrimson Amulet\n--------\nItem Level: 80\n--------\n+50 to maximum Life\n";

    // Before the game's recipes are read. PoB 0.26's 1.0 tree has no
    // recipes: nothing to anoint with, and it says so. PoB 0.27's has
    // its own (960 of them): those, and "recipes" known (it said none,
    // so the Items window asked for the game's files for nothing).
    let mut calc = Calc::start(&pob, cache.path()).unwrap();
    calc.load(&a).unwrap();
    let none = calc.item_anoints(amulet).unwrap();
    assert!(none.anointable, "{none:?}");
    let pobs_own = !none.notables.is_empty();
    assert_eq!(none.recipes, pobs_own, "{:?}", none.notables.len());
    if !pobs_own {
        // The game's recipes, as the app keeps them: read when first
        // asked, even after the helper started.
        std::fs::write(
            crate::game_data::anoints_file(cache.path()),
            r#"{"ailments38": ["Paranoia", "Greed", "Isolation"], "no_such_node": ["Ire", "Ire", "Ire"]}"#,
        )
        .unwrap();
        drop(calc);
        calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&a).unwrap();
    }
    let info = calc.item_anoints(amulet).unwrap();
    assert!(info.recipes, "{info:?}");
    if !pobs_own {
        assert_eq!(info.notables.len(), 1, "{info:?}");
    }
    // The same recipe either way (the game's, and PoB 0.27's export).
    let toxins = info
        .notables
        .iter()
        .find(|n| n.name == "Fast Acting Toxins")
        .expect("Fast Acting Toxins");
    assert_eq!(toxins.name, "Fast Acting Toxins");
    assert_eq!(toxins.emotions, ["Paranoia", "Greed", "Isolation"]);
    assert!(toxins.matches("ailments faster"), "{toxins:?}");
    assert!(info.current.is_empty());

    // Anointed: PoB's line, which its calculation reads as the passive.
    let anointed = calc
        .item_anoint(amulet, Some("Fast Acting Toxins"))
        .unwrap();
    assert!(
        anointed.contains("Allocates Fast Acting Toxins"),
        "{anointed}"
    );
    assert_eq!(
        calc.item_anoints(&anointed).unwrap().current,
        ["Fast Acting Toxins"]
    );
    let tip = calc
        .new_item_tooltip(
            &NewItem::Text {
                item: anointed.clone(),
            },
            None,
        )
        .unwrap();
    let plain: Vec<String> = tip.iter().map(|l| pricer_core::sheet::plain(l)).collect();
    assert!(
        plain.iter().any(|l| l == "Allocates Fast Acting Toxins"),
        "{plain:?}"
    );
    // Taken off again; an unknown notable is refused; a ring can't be.
    let off = calc.item_anoint(&anointed, None).unwrap();
    assert!(!off.contains("Allocates"), "{off}");
    assert!(
        calc.item_anoint(amulet, Some("Heart of the Warrior"))
            .is_err()
    );
    let ring = "Rarity: NORMAL\nGold Ring\n";
    assert!(!calc.item_anoints(ring).unwrap().anointable);
}

#[test]
#[ignore]
fn a_copy_of_pobs_source_lays_out_and_allocates_the_tree() {
    use pricer_core::pob::Change;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let builds = tempfile::tempdir().unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let a = builds.path().join("A.xml");
    std::fs::copy(&fixture, &a).unwrap();

    let mut calc = Calc::start(&pob, cache.path()).unwrap();
    calc.load(&a).unwrap();
    let layout = calc.tree().unwrap();
    assert!(layout.nodes.len() > 3000, "{}", layout.nodes.len());
    assert!(layout.links.len() > 3000, "{}", layout.links.len());
    assert!(layout.links.iter().any(|l| l.arc.is_some()));
    assert!(layout.nodes.iter().any(|n| n.start == Some(true)));
    let before = calc.tree_alloc(None).unwrap();
    assert!(layout.fits(&before));
    assert!(before.alloc.is_empty(), "{:?}", before.alloc);

    // PoB's tooltip: the passive, then what taking the path would give.
    let tip = calc.node_tooltip(55, None).unwrap();
    let plain: Vec<String> = tip
        .lines
        .iter()
        .map(|l| pricer_core::sheet::plain(l))
        .collect();
    assert_eq!(plain[0], "Fast Acting Toxins");
    assert_eq!(tip.path.len(), 16, "{:?}", tip.path);
    assert!(
        plain.iter().any(|l| l.contains("points to node")),
        "{plain:?}"
    );

    let e = calc
        .edit(
            &Change::Alloc {
                node: 55,
                attribute: None,
                weapon_set: None,
            },
            None,
        )
        .unwrap();
    assert!(e.edits.unsaved);
    let after = calc.tree_alloc(None).unwrap();
    assert!(
        after.alloc.contains(&55) && after.alloc.len() == 16,
        "{:?}",
        after.alloc
    );
    assert_eq!(after.used, 16);
    calc.edit(&Change::Dealloc { node: 55 }, None).unwrap();
    assert!(!calc.tree_alloc(None).unwrap().alloc.contains(&55));

    // An attribute passive, given what PoB's hotkeys pick, and switched.
    let attr = layout
        .nodes
        .iter()
        .find(|n| n.attribute == Some(true) && n.asc.is_none())
        .unwrap()
        .id;
    let path = calc.node_tooltip(attr, None).unwrap().path;
    calc.edit(
        &Change::Alloc {
            node: attr,
            attribute: Some("Dexterity".into()),
            weapon_set: None,
        },
        None,
    )
    .unwrap();
    let a = calc.tree_alloc(None).unwrap();
    assert_eq!(a.chosen.get(&attr).map(String::as_str), Some("Dexterity"));
    // Every attribute passive on the way too (passives allocated
    // before keep theirs).
    let on_path: Vec<&String> = path.iter().filter_map(|id| a.chosen.get(id)).collect();
    assert!(on_path.len() > 1, "{path:?} {:?}", a.chosen);
    assert!(on_path.iter().all(|c| *c == "Dexterity"), "{:?}", a.chosen);
    let mut int = || {
        let (_, v) = calc.output(&["Int".to_owned()], false, None).unwrap();
        v["Int"].as_f64().unwrap()
    };
    let int_before = int();
    calc.edit(
        &Change::Alloc {
            node: attr,
            attribute: Some("Intelligence".into()),
            weapon_set: None,
        },
        None,
    )
    .unwrap();
    let a = calc.tree_alloc(None).unwrap();
    assert_eq!(
        a.chosen.get(&attr).map(String::as_str),
        Some("Intelligence")
    );
    // Counted at once, not from the next edit on (until 2026-12-25 only
    // the pick changed).
    let (_, v) = calc.output(&["Int".to_owned()], false, None).unwrap();
    assert_eq!(v["Int"].as_f64().unwrap(), int_before + 5.0);

    // A jewel socket: allocated, a jewel put in it, its radius ring.
    assert!(a.sockets.is_empty(), "{:?}", a.sockets);
    let socket = 60735;
    calc.edit(
        &Change::Alloc {
            node: socket,
            attribute: None,
            weapon_set: None,
        },
        None,
    )
    .unwrap();
    let slot = format!("Jewel {socket}");
    let jewel = "Item Class: Jewels\nRarity: Rare\nGloom Spark\nTime-Lost Ruby\n\
                 --------\nRadius: Small\nItem Level: 80\n--------\n\
                 +12% to Fire Resistance\n8% increased maximum Life\n";
    calc.edit(
        &Change::Equip {
            slot: slot.clone(),
            item: jewel.into(),
        },
        None,
    )
    .unwrap();
    let a = calc.tree_alloc(None).unwrap();
    let s = &a.sockets[&socket];
    assert_eq!(s.slot, slot);
    let id = s.jewel.expect("the jewel is in the socket");
    assert_eq!(s.fits, [id]);
    assert!(s.ring.is_some_and(|[_, outer]| outer > 0.0), "{s:?}");
    // The passives in its reach: some, all near the socket.
    let reach = calc.tree().unwrap().in_radius(&a);
    assert!(!reach[&socket].is_empty(), "{reach:?}");
    assert_eq!(a.jewels[0].name, "Gloom Spark, Time-Lost Ruby");
    // PoB's tooltip for the socket is its jewel's.
    let tip = calc.node_tooltip(socket, None).unwrap();
    assert_eq!(pricer_core::sheet::plain(&tip.lines[0]), "Gloom Spark");
    calc.edit(&Change::Unequip { slot }, None).unwrap();
    assert_eq!(calc.tree_alloc(None).unwrap().sockets[&socket].jewel, None);
}

/// A search's result sent to the in-game planner is the build it was
/// found on with its changes, under a name of its own; the build and
/// the plan open on it stay as they are, undo steps too.
#[test]
#[ignore]
fn a_copy_of_pobs_source_sends_a_find_beside_the_plan() {
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let builds = tempfile::tempdir().unwrap();
    let games = tempfile::tempdir().unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let a = builds.path().join("A.xml");
    std::fs::copy(&fixture, &a).unwrap();

    // The find's tree: a passive and the way to it, taken in a plan
    // and then dropped.
    let alloc = |node| Change::Alloc {
        node,
        attribute: None,
        weapon_set: None,
    };
    let mut calc = Calc::start(&pob, cache.path()).unwrap();
    calc.load(&a).unwrap();
    calc.edit(&alloc(55), None).unwrap();
    let shown = calc.tree_alloc(None).unwrap();
    assert!(shown.alloc.len() > 1);
    calc.drop_plan().unwrap();
    // Another plan is open meanwhile.
    calc.edit(&Change::Level { level: 50 }, None).unwrap();

    let result = PlannerBuild {
        name: optimizer_planner_name(Some(&a)),
        xml: std::fs::read_to_string(&a).unwrap(),
        changes: vec![
            Change::SetTree {
                nodes: shown.alloc.clone(),
                chosen: Default::default(),
                weapon_sets: None,
            },
            Change::Unequip {
                slot: "Gloves".into(),
            },
        ],
        note: Some("A note.".into()),
    };
    let helper = Calc::start(&pob, cache.path()).unwrap();
    let sent = result.send(helper, Some(games.path())).unwrap();
    assert_eq!(sent.path.file_name().unwrap(), "A (optimizer).build");
    assert!(sent.line().ends_with("A note."), "{}", sent.line());
    let made: pricer_core::planner::Build =
        serde_json::from_str(&std::fs::read_to_string(&sent.path).unwrap()).unwrap();
    assert_eq!(made.name, "A (optimizer)");
    assert_eq!(made.passives.len(), shown.alloc.len());
    assert!(
        made.inventory_slots
            .iter()
            .any(|s| s.inventory_id == "Weapon1")
    );
    assert!(
        !made
            .inventory_slots
            .iter()
            .any(|s| s.inventory_id == "Gloves1")
    );

    // The plan is as it was, and only it is kept.
    assert_eq!(calc.tree_alloc(None).unwrap().alloc.len(), 0);
    assert_eq!((calc.edits().undo, calc.edits().unsaved), (1, true));
    let plans = std::fs::read_dir(cache.path().join("plans")).unwrap();
    assert_eq!(plans.count(), 2, "one plan and what it stands on");

    // The same find beside the build: what differs, and nothing of the
    // plan open meanwhile.
    let helper = Calc::start(&pob, cache.path()).unwrap();
    let skill = calc.load(&a).unwrap().main_name().unwrap().to_owned();
    let played = pricer_core::rotation::Rotation {
        steps: vec![pricer_core::rotation::Step::parse(&skill).unwrap()],
        ..Default::default()
    };
    let compared = result
        .compare(
            helper,
            None,
            None,
            &[("One".into(), Default::default()), ("Two".into(), played)],
        )
        .unwrap();
    for r in &compared.rows {
        eprintln!("{r:?}");
    }
    let two = &compared.rotations[1];
    assert!(!two.change().expect("worked out").1, "less damage: {two:?}");
    assert!(compared.skill.is_some());
    assert!(!compared.rows.is_empty() && compared.unchanged > 3);
    assert!(compared.rows.iter().all(|r| r.before != r.after));
    assert!(
        compared.rotations[0].change().is_none(),
        "one with no steps"
    );

    // A change PoB refuses: nothing half done is written. (A slot there
    // isn't; taking the gloves off twice, as here before, is no error since
    // #287: an empty slot already is as asked.)
    std::fs::remove_file(&sent.path).unwrap();
    let mut bad = result.clone();
    bad.changes.push(Change::Unequip {
        slot: "Third Glove".into(),
    });
    let helper = Calc::start(&pob, cache.path()).unwrap();
    assert!(bad.send(helper, Some(games.path())).is_err());
    assert_eq!(std::fs::read_dir(games.path()).unwrap().count(), 0);
}

/// The in-game planner's file, made by PoB's own data: game ids for the
/// gems (BaseItemTypes, some `Gem/` not `Gems/`, as the game has them),
/// the gear slots by the game's inventory names, and a plan's change in
/// it (the optimizer's results go out as the plan).
#[test]
#[ignore]
fn a_copy_of_pobs_source_makes_an_in_game_planner_build() {
    use pricer_core::pob::Change;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let builds = tempfile::tempdir().unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let a = builds.path().join("A.xml");
    std::fs::copy(&fixture, &a).unwrap();

    let mut calc = Calc::start(&pob, cache.path()).unwrap();
    calc.load(&a).unwrap();
    let made = calc.planner(None).unwrap();
    let b = &made.build;
    assert_eq!(b.problem(), None);
    assert_eq!(b.name, "A");
    let gems: Vec<&str> = b.skills.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(
        gems,
        [
            "Metadata/Items/Gem/SkillGemFragmentationRounds",
            "Metadata/Items/Gem/SkillGemHighVelocityRounds"
        ]
    );
    let slots: Vec<&str> = b
        .inventory_slots
        .iter()
        .map(|s| s.inventory_id.as_str())
        .collect();
    assert!(
        slots.contains(&"Weapon1") && slots.contains(&"Gloves1"),
        "{slots:?}"
    );
    let gloves = b
        .inventory_slots
        .iter()
        .find(|s| s.inventory_id == "Gloves1")
        .unwrap();
    assert!(
        gloves
            .additional_text
            .as_deref()
            .unwrap()
            .starts_with("<silver>{Cultist Gauntlets}"),
        "{gloves:?}"
    );

    // A passive put in the plan is in the file, by its game id, with
    // the class's start left out (the game gives it).
    // The plain passive nearest the class's start: PoB allocates the
    // path to it.
    let tree = calc.tree().unwrap();
    let start = tree.nodes.iter().find(|n| n.start == Some(true)).unwrap();
    let near = tree
        .nodes
        .iter()
        .filter(|n| n.kind == "Normal" && n.asc.is_none() && n.attribute.is_none())
        .min_by(|x, y| {
            let d = |n: &pricer_core::pob_tree::TreeNode| {
                (n.x - start.x).powi(2) + (n.y - start.y).powi(2)
            };
            d(x).total_cmp(&d(y))
        })
        .unwrap()
        .id;
    calc.edit(
        &Change::Alloc {
            node: near,
            attribute: None,
            weapon_set: None,
        },
        None,
    )
    .unwrap();
    let named = calc.planner(Some("Planned")).unwrap();
    assert_eq!(named.build.name, "Planned");
    assert!(
        named.build.passives.len() > made.build.passives.len(),
        "{:?}",
        named.build.passives
    );
    assert!(
        named
            .build
            .passives
            .iter()
            .all(|p| !p.id.is_empty() && p.id.parse::<u32>().is_err())
    );
}

#[test]
#[ignore]
fn a_copy_of_pobs_source_keeps_notes_and_makes_a_build_code() {
    use pricer_core::pob::Change;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let builds = tempfile::tempdir().unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let a = builds.path().join("A.xml");
    std::fs::copy(&fixture, &a).unwrap();

    let mut calc = Calc::start(&pob, cache.path()).unwrap();
    calc.load(&a).unwrap();
    assert!(calc.notes().unwrap().text.starts_with("Hand-written"));

    // The code is PoB's: base64url of the zlib-packed build.
    let code = calc.build_code().unwrap();
    assert!(code.starts_with("eJ"), "{}", &code[..20]);
    assert!(!code.contains(['+', '/']));

    // Notes are kept at once (no plan open), as Configuration is.
    let (e, backup) = calc
        .set_config(
            &Change::Notes {
                text: "Hello\r\n^xFF0000red".into(),
            },
            None,
        )
        .unwrap();
    assert!(backup.is_some() && !e.edits.unsaved);
    assert_eq!(calc.notes().unwrap().text, "Hello\n^xFF0000red");
    let xml = std::fs::read_to_string(&a).unwrap();
    assert!(xml.contains("Hello"), "the notes weren't saved");
    calc.undo(None).unwrap();
    assert!(calc.notes().unwrap().text.starts_with("Hand-written"));
}

#[test]
#[ignore]
fn a_copy_of_pobs_source_keeps_configuration_in_the_build() {
    use pricer_core::pob::Change;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let builds = tempfile::tempdir().unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let a = builds.path().join("A.xml");
    std::fs::copy(&fixture, &a).unwrap();

    let mut calc = Calc::start(&pob, cache.path()).unwrap();
    calc.load(&a).unwrap();
    let info = calc.config(None).unwrap();
    let find_opt = |info: &ConfigInfo, var: &str| {
        info.sections
            .iter()
            .flat_map(|s| &s.options)
            .find(|o| o.var == var)
            .cloned()
    };
    let blinded = find_opt(&info, "conditionEnemyBlinded").expect("PoB shows Blinded");
    assert!(!blinded.on());
    let boss = find_opt(&info, "enemyIsBoss").unwrap();
    assert!(boss.list.as_ref().is_some_and(|l| l.len() > 1));

    let set = Change::Config {
        var: "conditionEnemyBlinded".into(),
        value: Some(json!(true)),
    };
    let (edited, backup) = calc.set_config(&set, None).unwrap();
    assert!(backup.is_some(), "saved at once");
    assert!(!edited.edits.unsaved);
    assert!(
        std::fs::read_to_string(&a)
            .unwrap()
            .contains("conditionEnemyBlinded")
    );
    drop(calc);
    let mut calc = Calc::start(&pob, cache.path()).unwrap();
    calc.load(&a).unwrap();
    assert!(
        find_opt(&calc.config(None).unwrap(), "conditionEnemyBlinded")
            .unwrap()
            .on()
    );

    // Custom Modifiers: PoB reads each line; an on group adds to the
    // character, and is saved with the build.
    let life = calc.config(None).unwrap().build.life.unwrap();
    let groups = vec![pricer_core::pob::CustomModGroup {
        title: "Tests".into(),
        enabled: true,
        text: "+100 to maximum Life\nnot a mod at all".into(),
    }];
    let (edited, backup) = calc
        .set_config(&Change::CustomMods { groups }, None)
        .unwrap();
    assert!(backup.is_some() && !edited.edits.unsaved);
    let info = calc.config(None).unwrap();
    assert!(
        info.build.life.unwrap() > life,
        "{life} -> {:?}",
        info.build.life
    );
    let group = &info.custom_mods[0];
    assert_eq!(group.title, "Tests");
    assert!(group.lines[0].ok && !group.lines[1].ok, "{:?}", group.lines);
    assert_eq!(group.unread().collect::<Vec<_>>(), ["not a mod at all"]);
    assert!(
        std::fs::read_to_string(&a)
            .unwrap()
            .contains("+100 to maximum Life")
    );
    let mut off = group.group();
    off.enabled = false;
    calc.set_config(&Change::CustomMods { groups: vec![off] }, None)
        .unwrap();
    assert_eq!(calc.config(None).unwrap().build.life.unwrap(), life);

    // With a plan open, the option joins it, nothing is written.
    calc.edit(&Change::Level { level: 1 }, None).unwrap();
    let before = std::fs::read(&a).unwrap();
    let off = Change::Config {
        var: "conditionEnemyBlinded".into(),
        value: Some(json!(false)),
    };
    let (edited, backup) = calc.set_config(&off, None).unwrap();
    assert!(backup.is_none() && edited.edits.unsaved);
    assert_eq!(std::fs::read(&a).unwrap(), before);
    assert!(calc.set_config(&Change::Level { level: 2 }, None).is_err());
}

#[test]
#[ignore]
fn a_copy_of_pobs_source_keeps_a_plan_until_saved_or_dropped() {
    use pricer_core::pob::Change;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let builds = tempfile::tempdir().unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let a = builds.path().join("A.xml");
    let b = builds.path().join("B.xml");
    std::fs::copy(&fixture, &a).unwrap();
    std::fs::copy(&fixture, &b).unwrap();
    let original = std::fs::read(&a).unwrap();

    let mut calc = Calc::start(&pob, cache.path()).unwrap();
    let start = calc.load(&a).unwrap().clone();
    let planned = calc.edit(&Change::Level { level: 1 }, None).unwrap();
    assert!(planned.build.life < start.life);
    assert!(has_plan(cache.path(), &a));
    // Another build, then back: the plan with it.
    let other = calc.load(&b).unwrap().clone();
    assert_eq!(other.life, start.life);
    assert!(!calc.edits().unsaved);
    let back = calc.load(&a).unwrap().clone();
    assert_eq!(back.life, planned.build.life);
    assert!(calc.edits().unsaved);
    drop(calc);

    // A new helper (the app started again): the plan still.
    let mut calc = Calc::start(&pob, cache.path()).unwrap();
    assert_eq!(calc.load(&a).unwrap().life, planned.build.life);
    assert!(calc.edits().unsaved);
    assert_eq!(
        std::fs::read(&a).unwrap(),
        original,
        "the file isn't touched"
    );
    // The file changed under the plan (an import): no save over it.
    std::thread::sleep(Duration::from_millis(20));
    std::fs::write(&a, String::from_utf8(original.clone()).unwrap() + "\n").unwrap();
    let err = calc.save(false).unwrap_err().to_string();
    assert!(err.contains("was changed since it was loaded"), "{err}");
    // Dropped: the file's build, and no plan left.
    let dropped = calc.drop_plan().unwrap().clone();
    assert_eq!(dropped.life, start.life);
    assert!(!calc.edits().unsaved);
    assert!(!has_plan(cache.path(), &a));
    // Saved: in the file, and no plan left.
    calc.edit(&Change::Level { level: 1 }, None).unwrap();
    calc.save(false).unwrap();
    assert!(!has_plan(cache.path(), &a));
    let mut fresh = Calc::start(&pob, cache.path()).unwrap();
    assert_eq!(fresh.load(&a).unwrap().life, planned.build.life);
    assert!(!fresh.edits().unsaved);
}

/// PoB 0.27 moved the campaign's quest rewards onto the tree (nodes
/// PoB allocates "for free": `isQuestReward`/`isFreeAllocate`, not
/// counted as points spent). Next passives offered them as passives
/// to spend a point on: Uhtred's Boon's "+10 to Spirit" came first,
/// and allocating it spent no point (`a_copy_of_pobs_source_edits_
/// undoes_and_saves` saw "used" stay put). Neither Next passives nor
/// the optimizer's list of passives to ask for may hold one. On PoB
/// 0.26 (no quest nodes) this holds with nothing to check.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_offers_no_quest_reward_as_a_passive() {
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let builds = tempfile::tempdir().unwrap();
    let build = builds.path().join("Quests.xml");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    std::fs::copy(&fixture, &build).unwrap();
    let mut calc = Calc::start(&pob, cache.path()).unwrap();
    calc.load(&build).unwrap();
    let quests: std::collections::HashSet<u32> = calc
        .tree()
        .unwrap()
        .nodes
        .iter()
        .filter(|n| n.quest == Some(true))
        .map(|n| n.id)
        .collect();
    println!("{} quest reward nodes on the tree", quests.len());
    // Deep enough to reach the detached quest nodes (one step each).
    let next = calc.passives(3, None).unwrap();
    let offered: Vec<&str> = next
        .nodes
        .iter()
        .filter(|n| n.id.is_some_and(|id| quests.contains(&(id as u32))))
        .map(|n| n.name.as_str())
        .collect();
    assert!(offered.is_empty(), "quest rewards offered: {offered:?}");
    // Each one offered costs what PoB counts: the first one allocated
    // is `points` more passives spent.
    let used = next.used.unwrap();
    let first = &next.nodes[0];
    calc.edit(
        &Change::Alloc {
            node: first.id.unwrap() as u32,
            attribute: None,
            weapon_set: None,
        },
        None,
    )
    .unwrap();
    assert_eq!(
        calc.passives(1, None).unwrap().used,
        Some(used + first.points),
        "{}",
        first.name
    );
    let facts = calc.optimize_facts(None).unwrap();
    let asked: Vec<&str> = facts
        .passives
        .iter()
        .filter(|p| quests.contains(&p.id))
        .map(|p| p.name.as_str())
        .collect();
    assert!(asked.is_empty(), "quest rewards to ask for: {asked:?}");
}

/// Editing the loaded build in PoB's memory: passives, settings, gems,
/// items and level, one undo list across them, and saving (with a
/// backup, refused over a file changed meanwhile). Run by hand like the
/// test above.
#[test]
#[ignore]
fn a_copy_of_pobs_source_edits_undoes_and_saves() {
    use pricer_core::pob::Change;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let builds = tempfile::tempdir().unwrap();
    let build = builds.path().join("Edited.xml");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    std::fs::copy(&fixture, &build).unwrap();
    let mut calc = Calc::start(&pob, cache.path()).unwrap();
    let start = calc.load(&build).unwrap().clone();
    let used = calc.passives(1, None).unwrap().used.unwrap();
    let node = calc.passives(1, None).unwrap().nodes[0].id.unwrap() as u32;

    let close = |a: Option<f64>, b: Option<f64>| {
        let (a, b) = (a.unwrap(), b.unwrap());
        (a - b).abs() <= 1e-6 * a.abs().max(1.0)
    };
    let alloc = calc
        .edit(
            &Change::Alloc {
                node,
                attribute: None,
                weapon_set: None,
            },
            None,
        )
        .unwrap();
    println!("alloc: {:?}", alloc.lines);
    assert_eq!(calc.passives(1, None).unwrap().used, Some(used + 1));
    let boss = calc
        .edit(
            &Change::Config {
                var: "enemyIsBoss".into(),
                value: Some(json!("Uber")),
            },
            None,
        )
        .unwrap();
    println!("boss: {:?}", boss.lines);
    let gem = calc
        .edit(
            &Change::Gem {
                group: 1,
                gem: 1,
                level: Some(1),
                quality: None,
                enabled: None,
            },
            None,
        )
        .unwrap();
    assert!(gem.build.dps.unwrap() < boss.build.dps.unwrap(), "{gem:?}");
    assert!(!gem.lines.is_empty());
    let level = calc.edit(&Change::Level { level: 1 }, None).unwrap();
    assert!(level.build.life.unwrap() < gem.build.life.unwrap());
    let off = calc
        .edit(
            &Change::Unequip {
                slot: "Gloves".into(),
            },
            None,
        )
        .unwrap();
    assert!(!off.lines.is_empty(), "{off:?}");
    let ring = "Item Class: Rings\nRarity: Rare\nGlyph Loop\nAmethyst Ring\n--------\n\
                Item Level: 80\n--------\n+12% to Chaos Resistance (implicit)\n--------\n\
                +80 to maximum Life\n+40% to Fire Resistance\n+20 to Dexterity";
    let on = calc
        .edit(
            &Change::Equip {
                slot: "Ring 1".into(),
                item: ring.into(),
            },
            None,
        )
        .unwrap();
    assert!(on.lines.iter().any(|l| l.text.contains("Life")), "{on:?}");
    assert_eq!(on.edits.undo, 6);
    assert!(on.edits.unsaved);
    // A wrong change is refused and leaves nothing to undo.
    assert!(calc.edit(&Change::Dealloc { node: 1 }, None).is_err());
    assert!(
        calc.edit(
            &Change::Config {
                var: "enemyIsBoss".into(),
                value: Some(json!("Nope"))
            },
            None
        )
        .is_err()
    );
    assert_eq!(calc.edits().undo, 6);

    // Loading the same file keeps the edits.
    let kept = calc.load(&build).unwrap().clone();
    assert_eq!(calc.edits().undo, 6, "{kept:?}");

    // Each undo lands on the numbers before its edit, across tabs.
    let before = [
        (off.build.dps, off.build.life),
        (level.build.dps, level.build.life),
        (gem.build.dps, gem.build.life),
        (boss.build.dps, boss.build.life),
        (alloc.build.dps, alloc.build.life),
        (start.dps, start.life),
    ];
    for (dps, life) in before {
        let u = calc.undo(None).unwrap();
        assert!(
            close(u.build.dps, dps) && close(u.build.life, life),
            "{u:?}"
        );
    }
    assert!(calc.undo(None).is_err());
    let back = calc.redo(None).unwrap();
    assert_eq!((back.edits.undo, back.edits.redo), (1, 5));
    assert!(close(back.build.dps, alloc.build.dps) && close(back.build.life, alloc.build.life));
    let again = back;

    // Saved: a backup of the file as it was, and the edits in the file.
    let backup = calc.save(false).unwrap();
    assert_eq!(
        std::fs::read(&backup).unwrap(),
        std::fs::read(&fixture).unwrap()
    );
    assert!(!calc.edits().unsaved);
    let mut fresh = Calc::start(&pob, cache.path()).unwrap();
    let reread = fresh.load(&build).unwrap().clone();
    assert!(close(reread.dps, again.build.dps) && close(reread.life, again.build.life));
    assert_eq!(fresh.passives(1, None).unwrap().used, Some(used + 1));

    // A file changed meanwhile isn't written over unless asked.
    calc.edit(&Change::Level { level: 50 }, None).unwrap();
    std::thread::sleep(Duration::from_millis(20));
    let theirs = std::fs::read_to_string(&build).unwrap() + "\n";
    std::fs::write(&build, &theirs).unwrap();
    let err = calc.save(false).unwrap_err().to_string();
    assert!(err.contains("was changed since it was loaded"), "{err}");
    assert_eq!(std::fs::read_to_string(&build).unwrap(), theirs);
    calc.save(true).unwrap();
    assert_ne!(std::fs::read_to_string(&build).unwrap(), theirs);
}

/// The real thing, on the app's own PoB copy (or `POE2_PRICER_POB_DIR`)
/// and the newest build: run by hand (`cargo build`, then `--ignored`)
/// where the app has run and has a build.
#[test]
#[ignore]
fn the_apps_pob_answers_for_an_item() {
    let pob = resolve(&crate::paths::Paths::discover().unwrap().cache_dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, cache.path()).unwrap();
    let mut watched = crate::pob::Watched::default();
    watched.current("").unwrap();
    let path = watched.path().unwrap().to_owned();
    // A broken build first: an error, and the helper still works after.
    let broken = cache.path().join("broken.xml");
    std::fs::write(&broken, "<PathOfBuilding2><Build level=\"1\"").unwrap();
    let err = calc.load(&broken).map(|_| ()).unwrap_err();
    println!("broken build: {err:#}");
    assert!(calc.alive());
    // The same build in a folder whose name the ANSI code page can't
    // spell: read by the app and sent whole, so PoB loads it too.
    let odd = cache.path().join("Документы ビルド");
    std::fs::create_dir_all(&odd).unwrap();
    let copy = odd.join("build.xml");
    std::fs::copy(&path, &copy).unwrap();
    let from_odd = calc.load(&copy).unwrap().clone();
    let b = calc.load(&path).unwrap().clone();
    assert_eq!(from_odd, b, "the same build either way");
    println!("{b:?}");
    let ring = "Item Class: Rings\nRarity: Rare\nTest Coil\nRuby Ring\n--------\nItem Level: 80\n--------\n+25% to Fire Resistance (implicit)\n--------\n+80 to maximum Life\n+30% to Cold Resistance\n";
    let (slots, _) = calc.compare(ring, None).unwrap();
    println!("{slots:#?}");
    assert!(!slots.is_empty());
    // Another of the build's skills picked, then the build's own back.
    if let Some(other) = b.skills.iter().find(|s| Some(s.at) != b.main) {
        let (_, picked) = calc.compare(ring, Some(other.at)).unwrap();
        println!("for {}: {picked:?}", other.name);
        assert_eq!(picked.main, Some(other.at));
        assert_eq!(picked.main_name(), Some(other.name.as_str()));
        let (_, back) = calc.compare(ring, None).unwrap();
        assert_eq!(back.main, b.main);
        assert_eq!(back.dps, b.dps);
    }
}

/// The skill gem planner, with the app's PoB copy: run by hand like the
/// tests above. The fixture build's main skill gets Brutality I; PoB
/// says what it adds, tries other supports in its place and in a new
/// socket (Brutality's family only in its place), and keeps nothing.
#[test]
#[ignore]
fn the_installed_pob_plans_support_gems() {
    let pob = resolve(&crate::paths::Paths::discover().unwrap().cache_dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = cache.path().join("build.xml");
    let xml = include_str!("../../../../../fixtures/pob/build.xml").replacen(
        "</Skill>",
        "\t<Gem nameSpec=\"Brutality I\" skillId=\"SupportBrutalityPlayer\" \
         gemId=\"Metadata/Items/Gems/SkillGemBrutalitySupport\" level=\"1\" quality=\"0\" \
         enabled=\"true\" count=\"1\"/>\n\t\t\t</Skill>",
        1,
    );
    std::fs::write(&build, xml).unwrap();
    let mut calc = Calc::start(&pob, &cache.path().join("calc")).unwrap();
    let before = calc.load(&build).unwrap().clone();
    let started = std::time::Instant::now();
    let info = calc.gems(None, None).unwrap();
    println!(
        "{} gems, {} supports, in {:.1}s; dps {:?}",
        info.candidates.len(),
        info.supports.len(),
        started.elapsed().as_secs_f64(),
        info.build.dps
    );
    let brutality = info
        .supports
        .iter()
        .find(|s| s.name == "Brutality I")
        .expect("Brutality I is the skill's support");
    println!("{brutality:?}");
    let without = brutality.without.as_ref().unwrap().dps_after.unwrap();
    assert!(without < before.dps.unwrap(), "Brutality adds damage");
    assert!(!info.candidates.is_empty());
    let new_socket = info.new_socket.unwrap();
    assert!(
        info.candidates
            .iter()
            .any(|c| c.tries.iter().any(|t| t.target == new_socket))
    );
    for c in info
        .candidates
        .iter()
        .filter(|c| c.family.as_deref() == Some("Brutality"))
    {
        assert!(
            c.tries.iter().all(|t| t.target == brutality.index),
            "{} only in Brutality's place: {:?}",
            c.name,
            c.tries.iter().map(|t| t.target).collect::<Vec<_>>()
        );
    }
    let top = pricer_core::gems::ranked(
        &info,
        &pricer_core::passives::RankBy::Damage,
        pricer_core::gems::Place::Best,
        Default::default(),
    );
    for (c, t) in top.iter().take(10) {
        println!(
            "{} {}: {:?}",
            c.name,
            info.place_text(t.target),
            info.changes(&t.outcome, &pricer_core::passives::RankBy::Damage)
        );
    }
    // Nothing was kept: the build's numbers are as they were.
    let again = calc.gems(None, None).unwrap();
    assert_eq!(again.build.dps, before.dps);
    assert_eq!(again.supports.len(), info.supports.len());
}

/// The item a price check sends PoB is taken at its own quality: an
/// item copied in game that's already worn compares as no change
/// (PoB's own paste raised a weapon with no Unique ID to 20%, so a
/// worn 0% dagger read as an upgrade over itself). Run by hand like
/// the test above.
#[test]
#[ignore]
fn the_installed_pob_takes_an_item_at_its_own_quality() {
    let pob = resolve(&crate::paths::Paths::discover().unwrap().cache_dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    // The fixture's crossbow at 0% quality, with fixed rolls.
    // (A Windows checkout may have turned the lines to CRLF.)
    let fixture = include_str!("../../../../../fixtures/pob/build.xml").replace("\r\n", "\n");
    let ranged = "{tags:physical_damage,damage,physical,attack}{enchant}{range:1}(15-25)% increased Physical Damage";
    let rolled = "Adds (20-30) to (40-60) Physical Damage";
    let quality = "Quality: 20\n";
    let range = "\t\t\t<ModRange range=\"1\" id=\"1\"/>\n";
    for part in [ranged, rolled, quality, range] {
        assert!(fixture.contains(part), "{part}");
    }
    let built = fixture
        .replace(ranged, "{enchant}25% increased Physical Damage")
        .replace(rolled, "Adds 25 to 50 Physical Damage")
        .replace(quality, "Quality: 0\n")
        .replace(range, "");
    let build = cache.path().join("build.xml");
    std::fs::write(&build, built).unwrap();
    let mut calc = Calc::start(&pob, &cache.path().join("calc")).unwrap();
    calc.load(&build).unwrap();
    // The same crossbow as text with no quality line, as the game
    // copies a 0% item (and no Unique ID).
    let worn = "Rarity: RARE\nStorm Core\nElegant Crossbow\nItem Level: 81\nSockets: S S\nRune: Greater Iron Rune\nRune: Greater Iron Rune\nLevelReq: 78\nImplicits: 3\n{enchant}{rune}36% increased Physical Damage\n{enchant}25% increased Physical Damage\n21% chance to Pierce an Enemy\n160% increased Physical Damage\nAdds 25 to 50 Physical Damage\n+6 to Level of all Attack Skills\n";
    let (slots, _) = calc.compare(worn, None).unwrap();
    println!("{slots:#?}");
    let weapon = slots.iter().find(|s| s.slot == "Weapon 1").unwrap();
    let (before, after) = (weapon.dps_before.unwrap(), weapon.dps_after.unwrap());
    assert!(before > 0.0, "{weapon:?}");
    assert!(
        (after - before).abs() < before * 1e-6,
        "the worn crossbow is no change: {before} -> {after}"
    );
}
