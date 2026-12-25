//! A character's import, and which weapon set each skill is used in, against
//! a clone of Path of Building.

use super::*;

/// A skill comes back to a weapon set once that set's weapon fits it
/// again (Ches, 2026-12-23, a friend's Cyclone left on set 2 only: "Why
/// isn't the PoB import getting that right from the start"). GGG's
/// data doesn't say which set a skill is used in; PoB unticks a set
/// whose weapon can't use the skill, never ticks it again, and its
/// import carries the old tick over. A set the user unticked while its
/// weapon fitted stays unticked.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_gives_a_skill_its_weapon_set_back_on_import() {
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let path = cache.path().join("build.xml");
    std::fs::copy(build, &path).unwrap();
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    let bow = |slot: &str| {
        json!({
            "verified": false, "w": 2, "h": 3, "icon": "", "id": slot, "name": "",
            "typeLine": "Elegant Crossbow", "baseType": "Elegant Crossbow",
            "rarity": "Normal", "ilvl": 81, "identified": true, "frameType": 0,
            "inventoryId": slot, "x": 0, "y": 0,
        })
    };
    // The group's ticks for sets 1 and 2, as the saved build has them.
    let ticks = |xml: &str| {
        let gem = xml.find("nameSpec=\"High Velocity Rounds\"").unwrap();
        let group = &xml[xml[..gem].rfind("<Skill ").unwrap()..gem];
        [1, 2].map(|set| group.contains(&format!("set{set}=\"true\"")))
    };
    let mut import = |equipment: Vec<Value>| {
        let character = json!({
            "id": "0", "name": "Fixture", "realm": "poe2", "class": "Mercenary",
            "league": "Standard", "level": 90, "experience": 1, "equipment": equipment,
            "skills": [{
                "typeLine": "High Velocity Rounds", "baseType": "High Velocity Rounds",
                "support": false, "properties": [], "socketedItems": [],
            }],
            "passives": { "hashes": [] }, "jewels": [],
        });
        let xml = calc.import(&path, &character, false).unwrap().xml;
        std::fs::write(&path, &xml).unwrap();
        ticks(&xml)
    };
    // No crossbow in set 1: PoB unticks it.
    assert_eq!(import(vec![bow("Weapon2")]), [false, true]);
    // One in both again: both ticked (set 1 stayed off).
    let both = || vec![bow("Weapon"), bow("Weapon2")];
    assert_eq!(import(both()), [true, true]);
    // And the other way round.
    assert_eq!(import(vec![bow("Weapon")]), [true, false]);
    assert_eq!(import(both()), [true, true]);
    // Unticked by hand while the weapon fits: the user's choice, kept.
    let xml = std::fs::read_to_string(&path).unwrap();
    let gem = xml.find("nameSpec=\"High Velocity Rounds\"").unwrap();
    let group = xml[..gem].rfind("<Skill ").unwrap();
    let edited = format!(
        "{}{}",
        &xml[..group],
        xml[group..].replacen("set1=\"true\"", "set1=\"false\"", 1)
    );
    std::fs::write(&path, edited).unwrap();
    assert_eq!(import(both()), [false, true]);
    assert_eq!(import(both()), [false, true]);
}

/// The Skills window's weapon set boxes (Ches, 2026-12-23: "where is
/// the weapon set button?"): a friend's skill left on set 2 only is put
/// on set 1 too, saved, and still is after the character is imported
/// again; so is one taken off a set, also once its supports have
/// changed in the game (PoB forgets a group's boxes then).
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_keeps_the_weapon_sets_ticked_through_an_import() {
    use pricer_core::pob::Change;
    use pricer_core::pob_skills::{SetsFixed, SkillGroup};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let path = set_locked_fixture(cache.path());
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    calc.load(&path).unwrap();
    let hv = |calc: &mut Calc| -> (u32, SkillGroup) {
        let groups = calc.skills(None).unwrap().groups;
        let at = (groups.iter())
            .position(|g| g.gems[0].name == "High Velocity Rounds")
            .unwrap();
        (at as u32 + 1, groups[at].clone())
    };
    let on = |g: &SkillGroup| g.weapon_sets.iter().map(|t| t.on).collect::<Vec<_>>();
    let put = |calc: &mut Calc, group: u32, sets: Vec<u32>| {
        calc.edit(
            &Change::Group {
                group,
                enabled: None,
                full_dps: None,
                label: None,
                weapon_sets: Some(sets),
            },
            None,
        )
    };
    let (at, g) = hv(&mut calc);
    assert_eq!(on(&g), [false, true]);
    assert!(g.weapon_sets.iter().all(|t| t.fits), "a crossbow in each");
    assert!(g.set_editable(1) && !g.set_editable(2));
    // The weapon's own attack is on its weapon's set, and stays there.
    let groups = calc.skills(None).unwrap().groups;
    let own = (groups.iter())
        .position(|g| g.sets_fixed == Some(SetsFixed::Weapon))
        .expect("the crossbow's own attack");
    let refused = put(&mut calc, own as u32 + 1, vec![1, 2])
        .unwrap_err()
        .to_string();
    assert!(refused.contains("comes with a weapon"), "{refused}");

    // Ticked in the window, and saved.
    put(&mut calc, at, vec![1, 2]).unwrap();
    assert_eq!(on(&hv(&mut calc).1), [true, true]);
    calc.save(false).unwrap();
    let import = |calc: &mut Calc, supports: &[&str]| {
        let bow = |slot: &str| {
            json!({
                "verified": false, "w": 2, "h": 3, "icon": "", "id": slot, "name": "",
                "typeLine": "Elegant Crossbow", "baseType": "Elegant Crossbow",
                "rarity": "Normal", "ilvl": 81, "identified": true, "frameType": 0,
                "inventoryId": slot, "x": 0, "y": 0,
            })
        };
        let socketed: Vec<Value> = (supports.iter())
            .map(|s| json!({"typeLine": s, "baseType": s, "support": true, "properties": []}))
            .collect();
        let character = json!({
            "id": "0", "name": "Fixture", "realm": "poe2", "class": "Mercenary",
            "league": "Standard", "level": 90, "experience": 1,
            "equipment": [bow("Weapon"), bow("Weapon2")],
            "skills": [{
                "typeLine": "High Velocity Rounds", "baseType": "High Velocity Rounds",
                "support": false, "properties": [], "socketedItems": socketed,
            }],
            "passives": { "hashes": [] }, "jewels": [],
        });
        let xml = calc.import(&path, &character, false).unwrap().xml;
        std::fs::write(&path, &xml).unwrap();
        calc.load(&path).unwrap();
        hv(calc).1
    };
    assert_eq!(on(&import(&mut calc, &[])), [true, true]);
    assert_eq!(on(&import(&mut calc, &[])), [true, true]);
    // Taken off set 2, then imported, then with a support added.
    let (at, _) = hv(&mut calc);
    put(&mut calc, at, vec![1]).unwrap();
    calc.save(false).unwrap();
    assert_eq!(on(&import(&mut calc, &[])), [true, false]);
    let g = import(&mut calc, &["Brutality I"]);
    assert_eq!(g.gems.len(), 2, "{g:?}");
    assert_eq!(on(&g), [true, false], "kept though its supports changed");
}

/// Every skill is listed whichever set the main one is used in (Ches,
/// 2026-12-23: a friend's Cyclone "isn't showing up as a skill" in the
/// optimizer, nor in the Skills window). The build's main skill is on
/// set 2 only and set 1 is the one in use: PoB works the build out in
/// set 2, and set 1's skills were taken to be none. Only from the
/// helper's second load on (PoB has every list filled in the first),
/// so the build is loaded twice, as an import has the app do.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_lists_set_1s_skills_beside_a_set_2_main_skill() {
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let first = set_locked_fixture(cache.path());
    let xml = std::fs::read_to_string(&first).unwrap();
    let xml = xml.replacen("mainSocketGroup=\"1\"", "mainSocketGroup=\"2\"", 1);
    assert!(xml.contains("mainSocketGroup=\"2\""));
    std::fs::write(&first, &xml).unwrap();
    let again = cache.path().join("again.xml");
    std::fs::write(&again, &xml).unwrap();
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    for path in [&first, &again] {
        // The lists the optimizer and the skill pickers offer.
        let build = calc.load(path).unwrap().clone();
        assert_eq!(build.main_name(), Some("High Velocity Rounds"));
        for name in ["Fragmentation Rounds", "High Velocity Rounds"] {
            assert!(
                build.skill_named(name).is_some(),
                "{name} missing from {path:?}: {:?}",
                build.skills
            );
        }
        // And the Skills window's rows.
        for g in calc.skills(None).unwrap().groups {
            assert!(!g.skills.is_empty(), "no skill in {}", g.title());
        }
    }
}

/// A set 1 skill picked in the optimizer sticks, with a main skill on
/// set 2 (Ches, 2026-12-23: "clicking cyclone will just keep the
/// selected skill to engage"). A pick is found by name in the build as
/// it was loaded, and that list was short of set 1's skills, while the
/// window's own answer had them once another ask had worked set 1 out:
/// they were offered, and picking one quietly fell back to the build's
/// main skill. The same asks as the app's, in that order.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_keeps_a_set_1_skill_picked_beside_a_set_2_main_skill() {
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let path = set_locked_fixture(cache.path());
    let xml = std::fs::read_to_string(&path).unwrap();
    let xml = xml.replacen("mainSocketGroup=\"1\"", "mainSocketGroup=\"2\"", 1);
    std::fs::write(&path, &xml).unwrap();
    let again = cache.path().join("again.xml");
    std::fs::write(&again, &xml).unwrap();
    let start = |j: &Job| Calc::start(&pob, &j.calc_dir);
    let (mut calc, mut memo) = (None, Memo::default());
    let mut ask = |build: &Path, skill: &str, ask: TraderAsk| {
        let mut job = job(1, cache.path(), false);
        job.build = build.to_owned();
        job.skill = skill.to_owned();
        run_trader(&mut calc, &mut memo, &job, &ask, &start).unwrap()
    };
    // The first load has every list filled; the second is the case.
    ask(&path, "", TraderAsk::OptimizeFacts);
    // Another window works set 1 out.
    let info = TraderAsk::Info {
        weapon_set: Some(1),
    };
    ask(&again, "", info);
    for name in ["Fragmentation Rounds", "High Velocity Rounds"] {
        let TraderAnswer::Optimized(facts) = ask(&again, name, TraderAsk::OptimizeFacts) else {
            panic!("not the optimizer's facts");
        };
        assert_eq!(facts.build.main_name(), Some(name));
    }
}

/// A character's first build: a new, empty build with the character
/// imported into it. Run by hand like the test above.
#[test]
#[ignore]
fn a_copy_of_pobs_source_makes_a_characters_first_build() {
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let answer = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/character.json"),
    )
    .unwrap();
    let character = pricer_core::account::read_character(&answer).unwrap();
    let name = character["name"].as_str().unwrap().to_owned();
    let mut calc = Calc::start(&pob, cache.path()).unwrap();
    let made = calc.import_new(&name, &character, true).unwrap();
    println!("{} {:?} {:?}", made.status, made.messages, made.build);
    let build = pricer_core::pob::read(&made.xml).unwrap();
    assert_eq!(
        build.character_hash.as_deref(),
        Some(pricer_net::account::character_hash(&name).as_str())
    );
    assert!(!build.equipped().is_empty());
    assert!(made.build.life.unwrap_or(0.0) > 0.0);
    // Then it loads from its file like any build.
    let builds = tempfile::tempdir().unwrap();
    let path = builds.path().join(format!("{name}.xml"));
    std::fs::write(&path, &made.xml).unwrap();
    let loaded = calc.load(&path).unwrap().clone();
    assert_eq!(loaded.life, made.build.life);
}

/// (Ches, 2026-12-20: "I have set my resistance penalty to act 4
/// multiple times now and it says endgame again") PoB's own import of
/// the passive tree sets "Elemental Resistance penalty" from its guess
/// at the character's act (ImportTab: EstimatePlayerProgress, by points
/// spent), and the app imports the character again every 15 minutes:
/// each import put Endgame back over the Act 4 Ches had picked in the
/// Configuration window. An import now keeps the penalty the build has.
#[test]
#[ignore]
fn a_copy_of_pobs_source_keeps_the_resistance_penalty_through_an_import() {
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = cache.path().join("build.xml");
    std::fs::copy(
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/pob/build.xml"),
        &build,
    )
    .unwrap();
    let answer = include_str!("../../../../../fixtures/pob/character.json");
    let character = pricer_core::account::read_character(answer).unwrap();
    let mut calc = Calc::start(&pob, &cache.path().join("calc")).unwrap();
    calc.load(&build).unwrap();
    calc.set_config(
        &Change::Config {
            var: "resistancePenalty".into(),
            value: Some(json!(-30)),
        },
        None,
    )
    .unwrap();
    let saved = std::fs::read_to_string(&build).unwrap();
    assert!(
        saved.contains(r#"<Input name="resistancePenalty" number="-30"/>"#),
        "not saved"
    );
    let imported = calc.import(&build, &character, true).unwrap();
    assert!(
        imported
            .xml
            .contains(r#"<Input name="resistancePenalty" number="-30"/>"#),
        "the import put back its own guess: {}",
        imported
            .xml
            .lines()
            .find(|l| l.contains("resistancePenalty"))
            .unwrap_or("(none)")
    );
}

/// Ches's build (2026-12-24) had a support PoB didn't know (Toxic Residue):
/// the import leaves it out, and must name it, or the optimizer takes its
/// full socket for an empty one.
#[test]
#[ignore]
fn a_copy_of_pobs_source_names_the_supports_an_import_skipped() {
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = cache.path().join("build.xml");
    std::fs::copy(
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/pob/build.xml"),
        &build,
    )
    .unwrap();
    let answer = include_str!("../../../../../fixtures/pob/character.json");
    let mut character = pricer_core::account::read_character(answer).unwrap();
    character["skills"] = json!([{
        "typeLine": "Viper Strike", "baseType": "Viper Strike", "support": false,
        "properties": [], "gemSockets": ["W", "W", "W"],
        "socketedItems": [{ "typeLine": "No Such Support", "baseType": "No Such Support",
            "support": true, "properties": [] }],
    }]);
    let mut calc = Calc::start(&pob, &cache.path().join("calc")).unwrap();
    let imported = calc.import(&build, &character, false).unwrap();
    assert_eq!(
        imported.skipped,
        ["No Such Support"],
        "{:?}",
        imported.messages
    );
    let sockets = pricer_core::account::gem_sockets(&character, &imported.skipped);
    assert_eq!(sockets[0].sockets, 2, "one of the three is full");
}

/// Ches, 2026-12-25: a support PoB didn't know (Toxic Residue) needed 5
/// Dexterity, his build was 3 short for it, and the app said nothing. What
/// it needs is on PoB's own number and in PoB's own warning, for the build
/// and for a scratch copy of it, and for no other build.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_counts_what_an_unknown_support_needs() {
    use pricer_core::account::{GemSockets, Needs};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let cache = tempfile::tempdir().unwrap();
    let theirs = cache.path().join("theirs.xml");
    let other = cache.path().join("other.xml");
    std::fs::copy(&fixture, &theirs).unwrap();
    std::fs::copy(&fixture, &other).unwrap();
    // Far more than the fixture has, so the supports' total is what counts.
    let skill = GemSockets {
        name: "Poison Trap".into(),
        sockets: 1,
        unknown_needs: Needs {
            str: 0,
            dex: 900,
            int: 0,
        },
    };
    crate::gem_sockets::keep(cache.path(), &theirs, vec![skill]).unwrap();
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    let needed = |calc: &mut Calc, build: &Path| {
        calc.load(build).unwrap();
        let (_, v) = calc.output(&["ReqDex".to_owned()], false, None).unwrap();
        let warned = calc
            .sheet(None)
            .unwrap()
            .warnings
            .iter()
            .any(|w| w.contains("Dexterity support gems"));
        (v["ReqDex"].as_f64().unwrap(), warned)
    };
    let (plain, plain_warned) = needed(&mut calc, &other);
    assert!(plain < 900.0 && !plain_warned, "{plain}");
    let (dex, warned) = needed(&mut calc, &theirs);
    assert!((900.0..1000.0).contains(&dex) && warned, "{dex} {warned}");
    assert_eq!(
        needed(&mut calc, &other),
        (plain, false),
        "the last build's"
    );
    calc.copy_of(&theirs);
    calc.reload(&other).unwrap();
    assert_eq!(needed(&mut calc, &other), (dex, true), "a copy of theirs");
}

/// The Prospero's Coins a character wears come into the build (Ches,
/// 2026-12-24: "Both slots are full", and both were empty after every
/// import). GGG sends both as inventory "AssassinCoins", told apart by
/// `x`; PoB (0.28.1) knows only "AssassinCoin1" and "AssassinCoin2", names
/// GGG never sends, and drops what it doesn't know without a word. The
/// shape below is GGG's own, read from other characters on poe.ninja that
/// day (the second slot listed first, no `x` in the first, the space
/// before the name); the lines are those of Ches's two coins.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_imports_the_prosperos_coins_worn() {
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let path = cache.path().join("build.xml");
    std::fs::copy(build, &path).unwrap();
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    let coin = |x: Option<u32>, name: &str, mods: Value, lines: [&str; 2]| {
        let mut coin = json!({
            "id": name, "inventoryId": "AssassinCoins", "frameType": 1, "ilvl": 78,
            "w": 1, "h": 1, "name": "", "icon": "", "verified": false,
            "typeLine": format!(" Prospero's Coin - {name}"), "baseType": "Prospero's Coin",
            "rarity": "Magic", "identified": true, "corrupted": true,
            "mods": { "explicit": mods }, "explicitMods": lines,
            "properties": [{ "name": "[AssassinCoin|Coin]", "values": [], "displayMode": 0 }],
        });
        if let Some(x) = x {
            coin["x"] = json!(x);
        }
        coin
    };
    let character = json!({
        "id": "0", "name": "Fixture", "realm": "poe2", "class": "Assassin",
        "league": "Standard", "level": 90, "experience": 1,
        "equipment": [
            coin(
                Some(1),
                "Weapon Mastery: Conviction",
                json!([
                    { "id": "AssassinCoinWeaponMasteryConviction2",
                      "stats": { "physical_damage_is_lucky": 1 } },
                    { "id": "AssassinCoinPrefixAilmentEffect1",
                      "stats": { "ailment_effect_+%": 13 } },
                ]),
                [
                    "13% increased [Magnitude] of [Ailment|Ailments] you inflict",
                    "[Physical] Damage with [HitDamage|Hits] is [Lucky]",
                ],
            ),
            coin(
                None,
                "Integrated Efficiency",
                json!([
                    { "id": "AssassinIntegratedEfficiency2", "stats": { "skills_gain_skill_speed_+%_per_sockted_or_adjacent_green_support_gem": 4 } },
                    { "id": "AssassinCoinPrefixAilmentEffect2", "stats": { "ailment_effect_+%": 14 } },
                ]),
                [
                    "14% increased [Magnitude] of [Ailment|Ailments] you inflict",
                    "Skills have 4% increased [SkillSpeed|Skill Speed] per [Connected] Green [SupportGem|Support Gem]",
                ],
            ),
        ],
        "skills": [], "passives": { "hashes": [] }, "jewels": [],
    });
    let imported = calc.import(&path, &character, false).unwrap();
    let after = pricer_core::pob::read(&imported.xml).unwrap();
    let worn: Vec<(String, String)> = after
        .equipped()
        .into_iter()
        .map(|(slot, item)| (slot.to_string(), item.title()))
        .collect();
    let in_slot = |slot: &str| {
        let found = worn.iter().find(|(s, _)| s == slot);
        found.map_or("", |(_, title)| title.as_str())
    };
    assert!(
        in_slot("Prospero's Coin 1").contains("Integrated Efficiency"),
        "{worn:?}"
    );
    assert!(
        in_slot("Prospero's Coin 2").contains("Conviction"),
        "{worn:?}"
    );
    // Every line is kept, with the rolls it has.
    let equipped = after.equipped();
    let lines: Vec<&str> = equipped.iter().flat_map(|(_, i)| i.lines()).collect();
    for line in [
        "14% increased Magnitude of Ailments you inflict",
        "Skills have 4% increased Skill Speed per Connected Green Support Gem",
        "13% increased Magnitude of Ailments you inflict",
        "Physical Damage with Hits is Lucky",
    ] {
        assert!(lines.contains(&line), "{line} missing: {lines:?}");
    }
}

/// A skill an item grants is in the build once, and reserves what the
/// game says (Ches, 2026-12-25: "-57" Spirit left of 100). GGG lists
/// Cospri's Will's Withering Presence on the item and, with its supports,
/// among the skills; PoB kept both, each reserving 30. In the game the
/// item's reserves nothing itself, only its supports do (Clarity II: 20).
/// The shapes are GGG's, as read from other characters on poe.ninja.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_counts_an_items_skill_once() {
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let path = cache.path().join("build.xml");
    std::fs::copy(build, &path).unwrap();
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    let support = |name: &str| json!({ "typeLine": name, "baseType": name, "support": true, "properties": [] });
    let presence = |reserves: bool, supports: Vec<Value>| {
        let mut properties = vec![json!({ "name": "Level", "values": [["16", 0]] })];
        if reserves {
            properties.push(json!({ "name": "Reservation", "values": [["30 [Spirit]", 0]] }));
        }
        json!({
            "typeLine": "Withering Presence", "baseType": "Withering Presence",
            "support": false, "properties": properties, "socketedItems": supports,
        })
    };
    let character = |skills: Vec<Value>| {
        json!({
            "id": "0", "name": "Fixture", "realm": "poe2", "class": "Assassin",
            "league": "Standard", "level": 90, "experience": 1,
            "equipment": [{
                "id": "chest", "inventoryId": "BodyArmour", "frameType": 3, "ilvl": 75,
                "w": 2, "h": 3, "x": 0, "y": 0, "icon": "", "verified": false,
                "name": "Cospri's Will", "typeLine": "Assassin Garb",
                "baseType": "Assassin Garb", "rarity": "Unique", "identified": true,
                "grantedSkills": [{
                    "name": "Grants Skill", "displayMode": 0,
                    "values": [["Level 16 Withering Presence", 25]],
                }],
                "explicitMods": ["32% to [Resistances|Chaos Resistance]"],
            }],
            "skills": skills, "passives": { "hashes": [] }, "jewels": [],
        })
    };
    let mut check = |skills: Vec<Value>, groups: usize, reserved: f64| {
        let imported = calc.import(&path, &character(skills), false).unwrap();
        // As the overlay does it: the saved text, loaded again.
        let saved = cache.path().join("saved.xml");
        std::fs::write(&saved, &imported.xml).unwrap();
        for file in [None, Some(&saved)] {
            if let Some(file) = file {
                calc.load(file).unwrap();
            }
            let info = calc.output(&["Spirit".into(), "SpiritUnreserved".into()], false, None);
            let (_, values) = info.unwrap();
            let num = |k: &str| values.get(k).and_then(Value::as_f64).unwrap_or(0.0);
            assert_eq!(num("Spirit") - num("SpiritUnreserved"), reserved);
        }
        let named = imported
            .xml
            .matches("nameSpec=\"Withering Presence\"")
            .count();
        assert_eq!(named, groups, "{}", imported.xml);
    };
    // The item's alone: once, with only its support's 20.
    check(vec![presence(false, vec![support("Clarity II")])], 1, 20.0);
    // Imported again, as every few minutes.
    check(vec![presence(false, vec![support("Clarity II")])], 1, 20.0);
    // The gem worn as well, at the same level: both, and the gem's 30.
    check(
        vec![
            presence(true, vec![]),
            presence(false, vec![support("Clarity II")]),
        ],
        2,
        50.0,
    );
}

/// PoB's own import code, with the app's PoB copy: run by hand like
/// the test above. The hand-written character's ring replaces the
/// fixture build's rings, and the build names the character.
#[test]
#[ignore]
fn the_installed_pob_imports_a_character() {
    let pob = resolve(&crate::paths::Paths::discover().unwrap().cache_dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = cache.path().join("build.xml");
    std::fs::copy(
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/pob/build.xml"),
        &build,
    )
    .unwrap();
    let answer = include_str!("../../../../../fixtures/pob/character.json");
    let character = pricer_core::account::read_character(answer).unwrap();
    let mut calc = Calc::start(&pob, &cache.path().join("calc")).unwrap();
    let imported = calc.import(&build, &character, false).unwrap();
    println!("{}\n{:?}", imported.status, imported.messages);
    let after = pricer_core::pob::read(&imported.xml).unwrap();
    let worn: Vec<String> = after
        .equipped()
        .into_iter()
        .map(|(s, i)| format!("{s}: {}", i.title()))
        .collect();
    println!("{worn:?}");
    assert!(
        worn.iter().any(|w| w == "Ring 1: Test Coil, Ruby Ring"),
        "{worn:?}"
    );
    assert!(
        !worn.iter().any(|w| w.contains("Doom Loop")),
        "the old gear is cleared: {worn:?}"
    );
    assert_eq!(
        after.character_hash.as_deref(),
        Some(pricer_net::account::character_hash("Fixture Shadow").as_str())
    );
    // The helper still answers for the imported build.
    assert!(calc.alive());
}
