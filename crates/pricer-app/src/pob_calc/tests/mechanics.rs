//! Lines and mechanics the app's patches add to PoB, and what PoB makes of
//! them, against a clone of Path of Building.

use super::*;

/// The withered patch. PoB knows Withered (5% increased Damage over
/// Time taken a stack) and that Withering Presence Withers, but the
/// enemy's stacks came only from "# of Withered Stacks", empty by
/// default, so the gem added nothing (Ches's rotation, 2026-12-18).
/// With the patch, the stacks it keeps up count: as much as typing that
/// many in the option with the patch off. A count typed in wins.
#[test]
#[ignore]
fn withering_presence_keeps_withered_stacks_on_the_enemy() {
    use pricer_core::rotation::{Rotation, Step};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    // Damage over time on the main target: the fixture's skill used
    // alone, with an ignite/poison or none; and its rotation's DoT.
    let dot_with = |off: &[&str], stacks: Option<f64>| {
        set_patches_off(&off.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&build).unwrap();
        // Poison on every hit, so the skill deals damage over time.
        calc.edit(
            &Change::CustomMods {
                groups: vec![pricer_core::pob::CustomModGroup {
                    title: "Poison".into(),
                    enabled: true,
                    text: "100% chance to Poison on Hit".into(),
                }],
            },
            None,
        )
        .unwrap();
        let mut e = calc
            .edit(
                &Change::AddGem {
                    group: 0,
                    name: "Withering Presence".into(),
                    replace: None,
                },
                None,
            )
            .unwrap();
        if let Some(n) = stacks {
            e = calc
                .edit(
                    &Change::Config {
                        var: "multiplierWitheredStackCount".into(),
                        value: Some(json!(n)),
                    },
                    None,
                )
                .unwrap();
        }
        let skill = e.build.skill.clone().unwrap();
        let one = Rotation {
            steps: vec![Step::new(&skill)],
            ..Rotation::default()
        };
        let r = calc
            .work_rotation(&e.build, &one, None)
            .unwrap()
            .result
            .unwrap();
        r.ailment_dps.values().sum::<f64>()
    };
    let pob_none = dot_with(&["withered"], None);
    let patched = dot_with(&[], None);
    // Withering Presence level 20 or so: 6 s over about 1.4 s, capped
    // at 10; the same count typed in with the patch off.
    let typed_3 = dot_with(&["withered"], Some(3.0));
    let patched_typed_3 = dot_with(&[], Some(3.0));
    set_patches_off(&[]);
    println!(
        "DoT: PoB {pob_none:.2}, patched {patched:.2}, 3 typed {typed_3:.2} / patched {patched_typed_3:.2}"
    );
    assert!(pob_none > 0.0, "no damage over time to compare");
    assert!(patched > pob_none * 1.1, "{patched} vs {pob_none}");
    // A typed count wins over the patch's.
    assert!(
        (patched_typed_3 - typed_3).abs() < 1e-6 * typed_3,
        "{patched_typed_3} vs {typed_3}"
    );
}

/// Grim Bargain (the darkness patch): "Skills count as consuming X%
/// more Darkness" makes an Ambushing hit's Darkness more damage (2% a
/// Darkness) count X% more. PoB maps its stat to nothing (Ches asked
/// for it, 2026-12-18). With the patch, the gem raises an Ambushing
/// hit by (1 + 0.6 (1 + X/100)) / 1.6 (30 Darkness), and nothing when
/// the hit isn't Ambushing.
#[test]
#[ignore]
fn grim_bargain_makes_darkness_count_more() {
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let dps = |ambushing: bool, grim: bool| {
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        let mut last = calc.load(&build).unwrap().dps.unwrap();
        if ambushing {
            last = calc
                .edit(
                    &Change::Config {
                        var: "conditionAmbushing".into(),
                        value: Some(json!(true)),
                    },
                    None,
                )
                .unwrap()
                .build
                .dps
                .unwrap();
        }
        if grim {
            last = calc
                .edit(
                    &Change::AddGem {
                        group: 0,
                        name: "Grim Bargain".into(),
                        replace: None,
                    },
                    None,
                )
                .unwrap()
                .build
                .dps
                .unwrap();
        }
        last
    };
    let plain = dps(false, false);
    let plain_grim = dps(false, true);
    let ambush = dps(true, false);
    let ambush_grim = dps(true, true);
    println!(
        "plain {plain:.2} / with Grim {plain_grim:.2}; ambush {ambush:.2} / with Grim {ambush_grim:.2}"
    );
    assert!(
        (plain_grim - plain).abs() < 1e-6 * plain,
        "{plain_grim} vs {plain}"
    );
    // X is 3% to 36% by gem level: between those bounds.
    let ratio = ambush_grim / ambush;
    let at = |x: f64| (1.0 + 0.6 * (1.0 + x / 100.0)) / 1.6;
    assert!(ratio > at(3.0) - 1e-6 && ratio < at(36.0) + 1e-6, "{ratio}");
}

/// A plan (edits not saved) outlives the helper and a switch to another
/// build, and goes only when saved or dropped. Run by hand like the
/// tests above.
/// The Configuration tab: an option set is saved to the build at once
/// (kept for good), unless a plan is open, which it then joins.
#[test]
#[ignore]
fn a_copy_of_pobs_source_reads_ambush_lines_with_the_patches() {
    use pricer_core::pob::{Change, CustomModGroup};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let lines = "50% increased Damage with Ambushing Skills\n+5 to Maximum Darkness";
    let ambush = |off: &[&str]| {
        set_patches_off(&off.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        let base = calc.load(&build).unwrap().dps.unwrap();
        calc.edit(
            &Change::CustomMods {
                groups: vec![CustomModGroup {
                    title: "Ambush".into(),
                    enabled: true,
                    text: lines.into(),
                }],
            },
            None,
        )
        .unwrap();
        let info = calc.config(None).unwrap();
        let set = calc.edit(
            &Change::Config {
                var: "conditionAmbushing".into(),
                value: Some(json!(true)),
            },
            None,
        );
        // With the ambush patch off, PoB has no such option.
        let dps = match set {
            Ok(e) => e.build.dps.unwrap(),
            Err(e) if off.contains(&"ambush") => {
                assert!(e.to_string().contains("no setting"), "{e}");
                info.build.dps.unwrap()
            }
            Err(e) => panic!("{e}"),
        };
        (base, dps, info)
    };
    // On: both lines read, an Ambushing hit gets 50% increased and
    // Darkness's 2% more per 35 expended (70% more); the enemy's
    // armour stops less of a bigger hit, so it's more than 2.55x.
    let (base, hit, info) = ambush(&[]);
    let unread: Vec<&str> = info.custom_mods[0].unread().collect();
    assert!(unread.is_empty(), "{unread:?}");
    let used = |name: &str| {
        info.patches
            .iter()
            .find(|p| p.name == name)
            .map(|p| p.lines.clone())
            .unwrap()
    };
    assert_eq!(
        used("ambush"),
        ["50% increased Damage with Ambushing Skills"]
    );
    assert_eq!(used("darkness"), ["+5 to Maximum Darkness"]);
    assert!(hit > base * 2.55, "{base} -> {hit}");
    // Darkness off: its line isn't read, its more damage gone.
    let (_, no_dark, info) = ambush(&["darkness"]);
    assert!(no_dark < hit / 1.5 && no_dark > base * 1.5, "{no_dark}");
    let unread: Vec<&str> = info.custom_mods[0].unread().collect();
    assert_eq!(unread, ["+5 to Maximum Darkness"]);
    // Both off: PoB as it is, the ambush line unread.
    let (_, plain, info) = ambush(&["ambush", "darkness"]);
    assert!(info.custom_mods[0].unread().count() == 2);
    set_patches_off(&[]);
    assert!((plain - base).abs() < 0.01, "{base} {plain}");
}

#[test]
#[ignore]
fn a_copy_of_pobs_source_stacks_necrotic_poison_with_the_patch() {
    use pricer_core::pob::{Change, CustomModGroup};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let poison = "100% chance to Poison on Hit\n50% increased Poison Duration";
    let dps = |off: &[&str], extra: &str| {
        set_patches_off(&off.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&build).unwrap();
        let e = calc
            .edit(
                &Change::CustomMods {
                    groups: vec![CustomModGroup {
                        title: "Poison".into(),
                        enabled: true,
                        text: format!("{poison}{extra}"),
                    }],
                },
                None,
            )
            .unwrap();
        e.build.dps.unwrap()
    };
    let plain = dps(&[], "");
    // Necrotic: no stack limit, so more poisons count.
    let necrotic = dps(&[], "\nPoison you inflict is Necrotic");
    assert!(necrotic > plain * 1.2, "{plain} -> {necrotic}");
    // Re-inflicted as Necrotic on expiry: more poisons too.
    let again = dps(
        &[],
        "\nNon-Necrotic Poison you inflict has 50% chance to be re-inflicted as \
         Necrotic Poison after expiring, with an unscalable duration of 16 seconds",
    );
    assert!(again > plain * 1.2, "{plain} -> {again}");
    // The patch off: as PoB has it.
    let off = dps(&["necrotic"], "\nPoison you inflict is Necrotic");
    set_patches_off(&[]);
    assert!((off - plain).abs() < 0.01, "{plain} {off}");
}

/// The Character window tells the Energy Shield and Evasion of the game's
/// own window in town, where there's no Killstreak yet (Ches, 2026-12-25:
/// 3,511 here, 3,053 in the game): the number PoB has with the option at
/// 0. Nothing is told when no Killstreak counts.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_tells_energy_shield_before_a_killstreak() {
    use pricer_core::pob::CustomModGroup;
    use pricer_core::sheet::plain;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, cache.path()).unwrap();
    calc.load(&build).unwrap();
    // Each stat's number, and the line under it when it's the note.
    let mut look = |text: &str, streak: Option<Value>| {
        let mods = Change::CustomMods {
            groups: vec![CustomModGroup {
                title: "Test".into(),
                enabled: true,
                text: format!("+1000 to maximum Energy Shield\n+1000 to Evasion Rating\n{text}"),
            }],
        };
        calc.edit(&mods, None).unwrap();
        let config = Change::Config {
            var: "multiplierKillstreak".into(),
            value: streak,
        };
        calc.edit(&config, None).unwrap();
        let sheet = calc.sheet(None).unwrap();
        ["Energy Shield:", "Evasion rating:"].map(|label| {
            let lines = &sheet.lines;
            let at = lines.iter().position(|l| plain(&l.label) == label).unwrap();
            let note = lines.get(at + 1).map(|l| plain(&l.label));
            let note = note.filter(|n| n.ends_with("in town, before a Killstreak"));
            (plain(lines[at].value.as_deref().unwrap()), note)
        })
    };
    let killstreak = "Gain 1 Killstreak per Power of slain enemies";
    let counted = look(killstreak, None);
    let town = look(killstreak, Some(json!(0)));
    for ((value, note), (town, none)) in counted.iter().zip(&town) {
        assert_ne!(value, town);
        let told = format!("{town} in town, before a Killstreak");
        assert_eq!(note.as_deref(), Some(told.as_str()));
        assert_eq!(*none, None);
    }
    assert!(look("", None).iter().all(|(_, note)| note.is_none()));
}

/// The Character window's "Elemental DPS", checked against PoB itself:
/// PoB's Hit DPS once the build can "Deal no Non-Elemental Damage" is
/// the elemental part of the hits, whatever way we split them. With one
/// weapon, with two (each hand its own damage), with crits. Ignite is
/// counted while it's Fire, and not once it deals Chaos.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_tells_elemental_dps() {
    use pricer_core::pob::CustomModGroup;
    use pricer_core::sheet::plain;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, cache.path()).unwrap();
    calc.load(&build).unwrap();
    // The elemental line, the note under it, PoB's ignite and raw hit
    // DPS, with these custom modifiers.
    let look = |calc: &mut Calc, text: &str, main: Option<SkillAt>| {
        calc.edit(
            &Change::CustomMods {
                groups: vec![CustomModGroup {
                    title: "Test".into(),
                    enabled: true,
                    text: text.into(),
                }],
            },
            None,
        )
        .unwrap();
        let sheet = calc.sheet(main).unwrap();
        let number = |label: &str| -> Option<f64> {
            let l = sheet.lines.iter().find(|l| plain(&l.label) == label)?;
            plain(l.value.as_deref()?).replace(',', "").parse().ok()
        };
        let at = (sheet.lines.iter()).position(|l| plain(&l.label) == "Elemental DPS:");
        let note = at.map(|i| plain(&sheet.lines[i + 1].label));
        println!("{text:?}: {:?} {note:?}", number("Elemental DPS:"));
        (
            number("Elemental DPS:"),
            note.unwrap_or_default(),
            number("Ignite DPS:").unwrap_or(0.0),
            number("Hit DPS:"),
        )
    };
    let close = |a: f64, b: f64| (a - b).abs() < 0.11 + b.abs() * 1e-4;
    let mods = "Adds 100 to 200 Cold Damage to Attacks\n\
                Adds 10 to 300 Lightning Damage to Attacks\n\
                +30% to Critical Hit Chance";
    let (elemental, note, _, all) = look(&mut calc, mods, None);
    let (_, _, _, only) = look(
        &mut calc,
        &format!("{mods}\nDeal no Non-Elemental Damage"),
        None,
    );
    let (elemental, all, only) = (elemental.unwrap(), all.unwrap(), only.unwrap());
    assert!(close(elemental, only), "{elemental} {only}");
    assert!(elemental < all, "the crossbow's Physical isn't in it");
    assert_eq!(note, "hits only");
    // Its hover: each element, the total, and what isn't counted.
    look(&mut calc, mods, None);
    let lines = calc
        .breakdown("Pricer.ElementalDPS", Some("player"), None)
        .unwrap()
        .plain_lines();
    println!("{lines:#?}");
    assert!(lines.iter().any(|l| l.contains("Cold hits")), "{lines:?}");
    assert!(lines.iter().any(|l| l.contains("Not poison")), "{lines:?}");
    // Ignite: in it while it's Fire damage.
    let fire = "Adds 500 to 900 Fire Damage to Attacks\n100% chance to Ignite";
    let (with, note, ignite, _) = look(&mut calc, fire, None);
    assert!(ignite > 0.0 && note.contains("ignite"), "{ignite} {note}");
    let chaos = format!("{fire}\nIgnite you inflict deals Chaos Damage instead of Fire Damage");
    let (without, note, _, _) = look(&mut calc, &chaos, None);
    assert_eq!(note, "hits only");
    assert!(close(with.unwrap() - ignite, without.unwrap()));
    // None: no line.
    assert_eq!(look(&mut calc, "Deal no Elemental Damage", None).0, None);
    // Two daggers of unlike damage, for a skill told by its average hit:
    // PoB lists no Hit DPS then, so its raw number is asked for.
    for (slot, added) in [("Weapon 1", ""), ("Weapon 2", "Adds 50 to 90 Cold Damage")] {
        let item = format!(
            "Rarity: RARE\nTest Fang\nGlass Shank\n--------\nItem Level: 80\n--------\n\
             Adds 20 to 30 Physical Damage\n{added}\n"
        );
        let slot = slot.into();
        calc.edit(&Change::Equip { slot, item }, None).unwrap();
    }
    let e = calc
        .edit(
            &Change::AddGem {
                group: 0,
                name: "Viper Strike".into(),
                replace: None,
            },
            None,
        )
        .unwrap();
    let at = e.build.skill_named("Viper Strike").expect("Viper Strike");
    let at = Some(SkillAt {
        group: at.group,
        active: at.active,
    });
    let (elemental, ..) = look(&mut calc, mods, at);
    look(
        &mut calc,
        &format!("{mods}\nDeal no Non-Elemental Damage"),
        at,
    );
    let (_, only) = calc.output(&["TotalDPS".to_owned()], false, at).unwrap();
    let only = only["TotalDPS"].as_f64().unwrap();
    assert!(close(elemental.unwrap(), only), "{elemental:?} {only}");
}

/// Viper Strike's "+1 Poisons from this Skill at the same time while
/// you are Dual Wielding" (the viper_dual patch; PoB-PoE2 0.26 maps
/// only the gem's 30% less while dual wielding). Two daggers: its
/// poison limit is 2 with the patch, PoB's 1 without; one dagger: 1
/// either way; Lethal Venom's one regular poison: 1 even dual wielding.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_gives_viper_strike_a_second_poison_dual_wielding() {
    use pricer_core::pob::CustomModGroup;
    use pricer_core::rotation::{Settings, StepAsk};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let dagger = "Rarity: NORMAL\nGlass Shank\n--------\nItem Level: 80\n";
    // Viper Strike's poison limit, as the rotation is given it.
    let limit = |off: &[&str], daggers: usize, extra: &str| {
        set_patches_off(&off.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&build).unwrap();
        for slot in ["Weapon 1", "Weapon 2"].iter().take(daggers) {
            calc.edit(
                &Change::Equip {
                    slot: (*slot).into(),
                    item: dagger.into(),
                },
                None,
            )
            .unwrap();
        }
        // One dagger: the fixture's Weapon 2 is empty (its crossbow
        // takes both hands), so Weapon 1's dagger is wielded alone.
        calc.edit(
            &Change::CustomMods {
                groups: vec![CustomModGroup {
                    title: "Poison".into(),
                    enabled: true,
                    text: format!("100% chance to Poison on Hit{extra}"),
                }],
            },
            None,
        )
        .unwrap();
        let e = calc
            .edit(
                &Change::AddGem {
                    group: 0,
                    name: "Viper Strike".into(),
                    replace: None,
                },
                None,
            )
            .unwrap();
        let at = e.build.skill_named("Viper Strike").expect("Viper Strike");
        let answer = calc
            .rotation(
                &[StepAsk {
                    group: at.group,
                    active: at.active,
                    part: None,
                    variants: vec![Settings::new()],
                }],
                None,
                None,
            )
            .unwrap();
        let poison = answer.steps[0].variants[0]
            .ailments
            .iter()
            .find(|a| a.kind == "Poison")
            .cloned()
            .expect("a poison");
        poison.limit.unwrap_or(f64::INFINITY)
    };
    let dual = limit(&[], 2, "");
    let dual_pob = limit(&["viper_dual"], 2, "");
    let one = limit(&[], 1, "");
    let lethal = limit(
        &[],
        2,
        "\nCannot inflict non-Necrotic Poison on targets already inflicted with \
         non-Necrotic Poison",
    );
    set_patches_off(&[]);
    // Two poisons with two daggers, never three: PoB 0.27 maps the
    // gem's "+1 Poisons ... while Dual Wielding" itself, and the patch
    // then adds nothing (a skill stat PoB maps is PoB's alone). PoB
    // 0.26 maps nothing: there the patch gives the second.
    assert_eq!(dual, 2.0, "two daggers, patched");
    assert!(
        dual_pob == 1.0 || dual_pob == 2.0,
        "two daggers, PoB as it is: {dual_pob}"
    );
    assert_eq!(one, 1.0, "one dagger");
    assert_eq!(lethal, 1.0, "Lethal Venom's one regular poison");
}

/// Patch 1.0.1 in the rotation's numbers (PoB's data from 0.28):
/// Herald of Plague spreads each poison to a number of enemies, and
/// Multitrap deals 20% less damage and takes a cooldown use (its two
/// more traps land apart, so they add nothing on one enemy). On an
/// older PoB none of it is there, and nothing changes.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_counts_patch_1_0_1() {
    use pricer_core::rotation::{Settings, StepAsk};
    let dir = PathBuf::from(std::env::var("POE2_PRICER_POB_DIR").unwrap());
    let gems = std::fs::read_to_string(dir.join("src/Data/Skills/sup_dex.lua")).unwrap();
    let since_1_0_1 = gems.contains("support_multithrow_damage_+%_final");
    // The Herald first, with the claw (it can't be up with a trap).
    let (mut calc, _cache) = one_handed(None);
    for name in ["Herald of Plague", "Viper Strike"] {
        let change = Change::AddGem {
            group: 0,
            name: name.into(),
            replace: None,
        };
        calc.edit(&change, None).unwrap();
    }
    let build = calc.config(None).unwrap().build;
    let at = build.skill_named("Viper Strike").unwrap();
    let ask = StepAsk {
        group: at.group,
        active: at.active,
        part: None,
        variants: vec![Settings::new()],
    };
    let answer = calc.rotation(&[ask], None, None).unwrap();
    let strike = &answer.steps[0].variants[0];
    println!("{strike:?}");
    assert!(strike.poison_spread_on_kill.is_some());
    let most = strike.poison_spread_targets;
    if since_1_0_1 {
        assert!((3.0..=7.0).contains(&most.unwrap()), "{most:?}");
    } else {
        assert_eq!(most, None);
    }
    // Traps are thrown with a trap in hand.
    for slot in ["Weapon 1", "Weapon 1 Swap"] {
        let item =
            "Rarity: RARE\nDoom Snare\nLead Trap\nImplicits: 0\nAdds 20 to 34 Physical Damage";
        calc.edit(
            &Change::Equip {
                slot: slot.into(),
                item: item.into(),
            },
            None,
        )
        .unwrap();
    }
    let add = |calc: &mut Calc, group: u32, name: &str| {
        let change = Change::AddGem {
            group,
            name: name.into(),
            replace: None,
        };
        calc.edit(&change, None).unwrap().build
    };
    let mut group = 0;
    let mut numbers = |support: Option<&str>| {
        let b = match support {
            Some(name) => add(&mut calc, group, name),
            None => add(&mut calc, 0, "Fire Trap"),
        };
        let at = b.skill_named("Fire Trap").unwrap();
        group = at.group;
        let ask = StepAsk {
            group: at.group,
            active: at.active,
            part: None,
            variants: vec![Settings::new()],
        };
        calc.rotation(&[ask], None, None).unwrap().steps[0].variants[0].clone()
    };
    let plain = numbers(None);
    let multi = numbers(Some("Multitrap"));
    println!("{plain:?}\n{multi:?}");
    assert!(plain.trap);
    // The game's limit, which the traps set before a fight count up to.
    if since_1_0_1 {
        assert_eq!(plain.trap_limit, Some(7.0));
    }
    let gain = multi.hit.unwrap() / plain.hit.unwrap();
    if since_1_0_1 {
        assert!((gain - 0.8).abs() < 0.02, "{gain}");
        assert_eq!(
            multi.stored_uses.unwrap_or(1.0),
            plain.stored_uses.unwrap() - 1.0
        );
    } else {
        assert!((gain - 1.0).abs() < 1e-6, "{gain}");
    }
}

/// Poison Trap's cloud is one Necrotic Poison on the enemy, held up for the
/// cloud's 8 s, whichever of the gas_traps patch and PoB itself (since 0.28)
/// reads it. On 0.28 it was read as a poison landing now and then, a
/// twentieth of it (found on Ches's build, 2026-12-26).
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_keeps_a_poison_traps_cloud_up() {
    use pricer_core::rotation::{Settings, StepAsk};
    let (mut calc, _cache) = one_handed(None);
    for slot in ["Weapon 1", "Weapon 1 Swap"] {
        let item =
            "Rarity: RARE\nDoom Snare\nLead Trap\nImplicits: 0\nAdds 20 to 34 Physical Damage";
        calc.edit(
            &Change::Equip {
                slot: slot.into(),
                item: item.into(),
            },
            None,
        )
        .unwrap();
    }
    let change = Change::AddGem {
        group: 0,
        name: "Poison Trap".into(),
        replace: None,
    };
    let b = calc.edit(&change, None).unwrap().build;
    let at = b.skill_named("Poison Trap").unwrap();
    let ask = StepAsk {
        group: at.group,
        active: at.active,
        part: None,
        variants: vec![Settings::new()],
    };
    let trap = calc.rotation(&[ask], None, None).unwrap().steps[0].variants[0].clone();
    let cloud = trap.ailments.iter().find(|a| a.kind == "Poison").unwrap();
    println!("{cloud:?}");
    assert_eq!((cloud.gas, cloud.necrotic), (Some(true), Some(true)));
    assert_eq!(cloud.per_use, 1.0);
    assert!(cloud.cloud.unwrap() >= 8.0 && cloud.limit.is_none());
}

/// The trap_order patch: what the first, second and third trap set off by
/// breaking Stealth get (Careful Planning, Prospero's Pact, Devastating
/// Devices, in the tree's words), only for the trap in that place, and
/// Rearming counted as going off again. With the patch off PoB reads none of
/// it (Ches, 2026-12-26: which trap to throw first).
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_counts_traps_by_their_order() {
    use pricer_core::pob::CustomModGroup;
    use pricer_core::rotation::{Settings, StepAsk, StepNumbers, TRAP_ORDER};
    let run = |off: &[&str], text: &str| -> Vec<StepNumbers> {
        set_patches_off(&off.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let (mut calc, _cache) = one_handed(None);
        for slot in ["Weapon 1", "Weapon 1 Swap"] {
            let item =
                "Rarity: RARE\nDoom Snare\nLead Trap\nImplicits: 0\nAdds 20 to 34 Physical Damage";
            calc.edit(
                &Change::Equip {
                    slot: slot.into(),
                    item: item.into(),
                },
                None,
            )
            .unwrap();
        }
        calc.edit(
            &Change::CustomMods {
                groups: vec![CustomModGroup {
                    title: "Traps".into(),
                    enabled: true,
                    text: text.into(),
                }],
            },
            None,
        )
        .unwrap();
        let b = calc
            .edit(
                &Change::AddGem {
                    group: 0,
                    name: "Fire Trap".into(),
                    replace: None,
                },
                None,
            )
            .unwrap()
            .build;
        let at = b.skill_named("Fire Trap").unwrap();
        // Not set off by breaking Stealth, then in each place.
        let variants = (0..=3)
            .map(|k| match k {
                0 => Settings::new(),
                k => Settings::from([(TRAP_ORDER.to_owned(), k.into())]),
            })
            .collect();
        let ask = StepAsk {
            group: at.group,
            active: at.active,
            part: None,
            variants,
        };
        let answer = calc.rotation(&[ask], None, None).unwrap();
        answer.steps[0].variants.clone()
    };
    let gains = |of: &[StepNumbers], plain: &StepNumbers| -> Vec<f64> {
        of.iter()
            .map(|n| n.hit.unwrap() / plain.hit.unwrap())
            .collect()
    };
    let plain = run(&[], "").remove(0);
    let careful = gains(&run(&[], "First Trap: 50% increased Damage"), &plain);
    let lucky = gains(
        &run(
            &[],
            "First Trap: 11% chance for Damage with Hits to be Lucky\nSecond Trap: 33% chance for Damage with Hits to be Lucky\nThird Trap: 66% chance for Damage with Hits to be Lucky",
        ),
        &plain,
    );
    let rearm = gains(
        &run(
            &[],
            "First Trap: +10% Surpassing chance to Rearm\nSecond Trap: +20% Surpassing chance to Rearm\nThird Trap: +40% Surpassing chance to Rearm\nTraps have 100% Surpassing Chance to Rearm",
        ),
        &plain,
    );
    let unread = gains(
        &run(&["trap_order"], "First Trap: 50% increased Damage"),
        &plain,
    );
    set_patches_off(&[]);
    println!("{careful:?}\n{lucky:?}\n{rearm:?}\n{unread:?}");
    let near = |got: f64, want: f64| (got - want).abs() < 1e-3;
    assert!(careful[1] > 1.1, "{careful:?}");
    assert!([0, 2, 3].iter().all(|&k| near(careful[k], 1.0)));
    assert!(near(lucky[0], 1.0) && lucky[1] > 1.0);
    assert!(lucky[2] > lucky[1] && lucky[3] > lucky[2], "{lucky:?}");
    for (got, want) in rearm.iter().zip([2.0, 2.1, 2.2, 2.4]) {
        assert!(near(*got, want), "{rearm:?}");
    }
    assert!(unread.iter().all(|&g| near(g, 1.0)), "{unread:?}");
}

/// The impale patch's lines (PoB gap scan, 2026-12-19: every Impale
/// line on the tree, coins and jewels was unread). With them, Ethereal
/// Knives' Impales are 50% stronger and 25 can stay on an enemy, a
/// dagger attack hit Extracts 1.5, and Festering Wounds' poison
/// magnitude counts per Impale on the enemy; with the patch off the
/// lines are unread, as PoB has them.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_reads_impale_lines_with_the_patch() {
    use pricer_core::pob::CustomModGroup;
    use pricer_core::rotation::{Settings, StepAsk, StepNumbers};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let dagger = "Rarity: NORMAL\nGlass Shank\n--------\nItem Level: 80\n";
    let lines = "50% increased Impale Magnitude\n\
                 You can apply +5 Maximum Impales on targets\n\
                 50% Surpassing chance to extract an additional Impale\n\
                 Impales inflicted are Spectral\n\
                 10% increased Magnitude of Poison you inflict per Impale on target";
    // The knives' and the strike's rotation numbers, and what PoB's
    // Configuration window says of the custom lines.
    let run = |off: &[&str], text: &str| {
        set_patches_off(&off.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&build).unwrap();
        for slot in ["Weapon 1", "Weapon 2"] {
            calc.edit(
                &Change::Equip {
                    slot: slot.into(),
                    item: dagger.into(),
                },
                None,
            )
            .unwrap();
        }
        calc.edit(
            &Change::CustomMods {
                groups: vec![CustomModGroup {
                    title: "Impale".into(),
                    enabled: true,
                    text: format!("100% chance to Poison on Hit\n{text}"),
                }],
            },
            None,
        )
        .unwrap();
        for gem in ["Ethereal Knives", "Viper Strike"] {
            calc.edit(
                &Change::AddGem {
                    group: 0,
                    name: gem.into(),
                    replace: None,
                },
                None,
            )
            .unwrap();
        }
        let info = calc.config(None).unwrap();
        let b = info.build.clone();
        let ask = |name: &str| {
            let at = b.skill_named(name).expect(name);
            StepAsk {
                group: at.group,
                active: at.active,
                part: None,
                variants: vec![Settings::new()],
            }
        };
        let answer = calc
            .rotation(&[ask("Ethereal Knives"), ask("Viper Strike")], None, None)
            .unwrap();
        let first = |i: usize| -> StepNumbers { answer.steps[i].variants[0].clone() };
        (first(0), first(1), info, calc, cache)
    };
    let (plain_k, plain_s, _, _, _) = run(&[], "");
    // Festering Wounds' line with no Impales set: nothing (PoB's own
    // count would have taken PoE1's 5).
    let (_, festering, _, _, _) = run(
        &[],
        "10% increased Magnitude of Poison you inflict per Impale on target",
    );
    let (k, s, info, mut calc, _keep) = run(&[], lines);
    let unread: Vec<&str> = info.custom_mods[0].unread().collect();
    assert!(unread.is_empty(), "{unread:?}");
    let pk = plain_k.impales.clone().expect("Ethereal Knives Impale");
    let ik = k.impales.clone().expect("Ethereal Knives Impale");
    println!("plain {pk:?} / {plain_s:?}\npatched {ik:?} / {s:?}");
    assert!(
        (ik.magnitude / pk.magnitude - 1.5).abs() < 0.01,
        "{} -> {}",
        pk.magnitude,
        ik.magnitude
    );
    assert_eq!(pk.limit, None);
    assert_eq!(ik.limit, Some(25.0));
    assert!(!pk.spectral && ik.spectral);
    assert!(plain_s.attack_hit && s.attack_hit);
    assert_eq!(plain_s.extracts, None);
    assert_eq!(s.extracts, Some(1.5));
    // What an Extracted Impale's damage is worth to the strike's Poison:
    // one application over the damage PoB worked it out from. Poison is
    // 20% of the hit a second, times the build's Poison magnitude
    // (Viper Strike's own more is why it is past 0.2).
    let worth = plain_s
        .ailments
        .iter()
        .find(|a| a.kind == "Poison")
        .and_then(|a| a.per_damage)
        .expect("the Poison's worth per point of damage");
    println!("poison a second per point of damage: {worth}");
    assert!(worth > 0.2 && worth < 2.0, "{worth}");
    // Festering Wounds' line: more poison with Impales on the enemy.
    let poison = |n: &StepNumbers| -> f64 {
        n.ailments
            .iter()
            .find(|a| a.kind == "Poison")
            .map(|a| a.each_dps)
            .unwrap_or(0.0)
    };
    assert!(
        (poison(&festering) - poison(&plain_s)).abs() < 1e-9,
        "no Impales set: {} vs {}",
        poison(&festering),
        poison(&plain_s)
    );
    let before = poison(&s);
    calc.edit(
        &Change::Config {
            var: "impalesOnEnemyPatched".into(),
            value: Some(json!(10)),
        },
        None,
    )
    .unwrap();
    let b = calc.config(None).unwrap().build;
    let at = b.skill_named("Viper Strike").unwrap();
    let again = calc
        .rotation(
            &[StepAsk {
                group: at.group,
                active: at.active,
                part: None,
                variants: vec![Settings::new()],
            }],
            None,
            None,
        )
        .unwrap();
    let after = poison(&again.steps[0].variants[0]);
    assert!(
        after > before * 1.3,
        "10 Impales x 10% more poison: {before} -> {after}"
    );
    // The patch off: the lines unread, as PoB has them.
    let (_, _, info, _, _) = run(&["impale"], lines);
    set_patches_off(&[]);
    assert_eq!(info.custom_mods[0].unread().count(), 5);
}

/// Necrosectomy's and Weak Points' own lines (Ches, 2026-12-26): both
/// were unread, so neither gave a rotation anything. Necrosectomy's
/// reaches the Impales as what one Necrotic Poison adds, an "increased"
/// beside the build's others, and its most; Weak Points' counts only
/// while an Impale was Extracted lately, on top of its ailment line.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_reads_necrosectomy_and_weak_points() {
    use pricer_core::pob::CustomModGroup;
    use pricer_core::rotation::{
        AILMENT_RECENTLY, IMPALE_EXTRACTED, Settings, StepAsk, StepNumbers,
    };
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let run = |text: &str| -> (Vec<StepNumbers>, Vec<StepNumbers>) {
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&build).unwrap();
        for slot in ["Weapon 1", "Weapon 2"] {
            calc.edit(
                &Change::Equip {
                    slot: slot.into(),
                    item: "Rarity: NORMAL\nGlass Shank\n--------\nItem Level: 80\n".into(),
                },
                None,
            )
            .unwrap();
        }
        calc.edit(
            &Change::CustomMods {
                groups: vec![CustomModGroup {
                    title: "Passives".into(),
                    enabled: true,
                    text: text.into(),
                }],
            },
            None,
        )
        .unwrap();
        for gem in ["Ethereal Knives", "Viper Strike"] {
            calc.edit(
                &Change::AddGem {
                    group: 0,
                    name: gem.into(),
                    replace: None,
                },
                None,
            )
            .unwrap();
        }
        let info = calc.config(None).unwrap();
        let unread: Vec<&str> = info.custom_mods[0].unread().collect();
        assert!(unread.is_empty(), "{unread:?}");
        let ask = |name: &str| {
            let at = info.build.skill_named(name).expect(name);
            let under = |on: &[&str]| -> Settings {
                [AILMENT_RECENTLY, IMPALE_EXTRACTED]
                    .iter()
                    .map(|s| ((*s).to_owned(), json!(on.contains(s))))
                    .collect()
            };
            StepAsk {
                group: at.group,
                active: at.active,
                part: None,
                variants: vec![
                    under(&[]),
                    under(&[AILMENT_RECENTLY]),
                    under(&[AILMENT_RECENTLY, IMPALE_EXTRACTED]),
                ],
            }
        };
        let a = calc
            .rotation(&[ask("Ethereal Knives"), ask("Viper Strike")], None, None)
            .unwrap();
        (a.steps[0].variants.clone(), a.steps[1].variants.clone())
    };
    let (knives, _) = run("50% increased Impale Magnitude\n\
         15% increased Impale Magnitude per Necrotic Poison on target, up to a maximum of 45%");
    let i = knives[0].impales.clone().expect("Ethereal Knives Impale");
    let n = i.necrotic.expect("Necrosectomy's line");
    // 50% increased already: 15% more of the base is 15 of 150.
    assert!((n.each / i.magnitude - 0.1).abs() < 1e-6, "{n:?}");
    assert!((n.most / i.magnitude - 0.3).abs() < 1e-6, "{n:?}");
    let (knives, strike) = run(
        "50% increased Damage if your Hits have Extracted Impale in the past 8 seconds\n\
         50% increased Damage if you've inflicted a Damaging Ailment in the past 8 seconds",
    );
    assert_eq!(knives[0].impales.clone().unwrap().necrotic, None);
    let hit: Vec<f64> = strike.iter().map(|s| s.hit.unwrap()).collect();
    println!("neither, the ailment, both: {hit:?}");
    assert!(hit[1] > hit[0] * 1.1 && hit[2] > hit[1] * 1.1, "{hit:?}");
    // Equal lines of "increased" add up: each gives the same.
    let (one, two) = (hit[1] - hit[0], hit[2] - hit[1]);
    assert!((two / one - 1.0).abs() < 0.1, "{hit:?}");
}

/// The cooldown_uses, critical_weakness and withered patches' new
/// pieces (PoB gap scan, 2026-12-19): Expert Planning's and
/// Engineering Enigma's cooldown uses, Find Weakness showing PoB's
/// "Is the enemy Critically Weak", Cospri's infinite Withered.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_reads_cooldown_weakness_and_withered_lines() {
    use pricer_core::pob::CustomModGroup;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let lines = "Non-Instant Skills with Cooldowns have +1 Cooldown Use\n\
                 Skills which Throw Traps have +1 Cooldown Use\n\
                 Parrying applies 10 Stacks of Critical Weakness\n\
                 Withered you inflict has infinite Duration";
    let start = |off: &[&str], text: &str, gems: &[&str]| {
        set_patches_off(&off.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        let base = calc.load(&build).unwrap().clone();
        let main = base.skill_named(base.skill.as_deref().unwrap()).unwrap();
        calc.edit(
            &Change::CustomMods {
                groups: vec![CustomModGroup {
                    title: "Lines".into(),
                    enabled: true,
                    text: format!("100% chance to Poison on Hit\n{text}"),
                }],
            },
            None,
        )
        .unwrap();
        for gem in gems {
            // Supports go in the main skill's group; others alone.
            let group = if gem.contains("Weakness") {
                main.group
            } else {
                0
            };
            calc.edit(
                &Change::AddGem {
                    group,
                    name: (*gem).into(),
                    replace: None,
                },
                None,
            )
            .unwrap();
        }
        (calc.config(None).unwrap(), calc, cache)
    };
    let vars = |info: &ConfigInfo| -> Vec<String> {
        info.sections
            .iter()
            .flat_map(|s| s.options.iter().map(|o| o.var.clone()))
            .collect()
    };
    // Every line read.
    let (info, _, _) = start(&[], lines, &[]);
    let unread: Vec<&str> = info.custom_mods[0].unread().collect();
    assert!(unread.is_empty(), "{unread:?}");
    // Find Weakness: PoB's Critical Weakness option shows (it didn't).
    let (info, _, _) = start(&[], "", &["Find Weakness"]);
    assert!(
        vars(&info)
            .iter()
            .any(|v| v == "conditionEnemyCriticalWeakness"),
        "patched: the option shows"
    );
    let (info, _, _) = start(&["critical_weakness"], "", &["Find Weakness"]);
    assert!(
        !vars(&info)
            .iter()
            .any(|v| v == "conditionEnemyCriticalWeakness"),
        "PoB as it is: no option"
    );
    // Cospri's: Withering Presence's stacks at the cap of 10, so the
    // poison (damage over time) build does more than with the aura's
    // own few stacks.
    let dot = |text: &str| {
        let (info, _, _keep) = start(&[], text, &["Withering Presence"]);
        info.build.dps.unwrap()
    };
    let plain = dot("");
    let infinite = dot("Withered you inflict has infinite Duration");
    set_patches_off(&[]);
    println!("Withering Presence: {plain} -> infinite {infinite}");
    assert!(infinite > plain * 1.02, "{plain} -> {infinite}");
}

/// Pure Brutality's "30% more Physical Damage" counts (the
/// pure_brutality patch). Ches's friend, an all-physical Cyclone with
/// extra damage gained as Physical on the weapon, was told Pure
/// Brutality adds +0.0% and Brutality II is worth +25% in its place
/// (2026-12-24): PoB 0.27.0 lost the gem's reading of its one damage
/// stat. This sets up the same thing (no elemental damage, 20% gained
/// as extra Physical, Pure Brutality in the group) and asks the same
/// list. 1.2 x 1.3 = 1.56 beats Brutality II's 1.2 + 0.3 = 1.5.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_counts_pure_brutality() {
    use pricer_core::pob::CustomModGroup;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    // DPS with Pure Brutality in; without it; with Brutality II in its
    // place.
    let numbers = |off: &[&str]| {
        set_patches_off(&off.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&build).unwrap();
        calc.edit(
            &Change::CustomMods {
                groups: vec![CustomModGroup {
                    title: "All physical".into(),
                    enabled: true,
                    text: "Deal no Elemental Damage\n\
                           Gain 20% of Damage as Extra Physical Damage"
                        .into(),
                }],
            },
            None,
        )
        .unwrap();
        let config = calc.config(None).unwrap();
        let unread: Vec<&str> = config.custom_mods[0].unread().collect();
        assert!(unread.is_empty(), "{unread:?}");
        let group = calc.gems(None, None).unwrap().group.unwrap();
        calc.edit(
            &Change::AddGem {
                group,
                name: "Pure Brutality".into(),
                replace: None,
            },
            None,
        )
        .unwrap();
        let gems = calc.gems(None, None).unwrap();
        let worn = gems
            .supports
            .iter()
            .find(|s| s.name == "Pure Brutality")
            .unwrap();
        let two = gems
            .candidates
            .iter()
            .find(|c| c.name == "Brutality II")
            .unwrap();
        // One of the family per skill: only ever in Pure's place.
        assert_eq!(two.tries.len(), 1);
        assert_eq!(two.tries[0].target, worn.index);
        (
            gems.build.dps.unwrap(),
            worn.without.as_ref().unwrap().dps_after.unwrap(),
            two.tries[0].outcome.dps_after.unwrap(),
        )
    };
    let (pure, none, two) = numbers(&[]);
    // PoB's own reading, whatever it is: shows when the patch has
    // nothing left to do.
    let (bare, _, _) = numbers(&["pure_brutality"]);
    set_patches_off(&[]);
    println!("Pure {pure} (unpatched {bare}), none {none}, Brutality II {two}");
    // At least 30%: a bigger hit also loses less to armour.
    assert!(pure >= none * 1.299, "{none} -> {pure}");
    assert!(pure > two, "Pure {pure} should beat Brutality II {two}");
    // Never counted twice, whichever of PoB and the patch reads it. A
    // hit works out to between its gain (1.3) and, where armour stops
    // nearly all of it, that gain squared; twice over it starts at 1.69.
    assert!(pure < none * 1.69, "{none} -> {pure}");
}

/// Lucky damage feeds the poison (the lucky_ailments patch; Ches asked
/// 2026-12-19 while comparing dagger bases, the Engraved Knife's
/// "Damage of Ambushing Hits with this weapon is Lucky" against his
/// Mail Breaker). PoB-PoE2 0.26 makes the hit's average Lucky but
/// works ailments out from the unchanged min and max, so a Lucky hit's
/// poison was no stronger. In the game the poison's magnitude comes
/// from the hit's damage, Lucky roll included.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_makes_lucky_hits_poison_harder() {
    use pricer_core::pob::CustomModGroup;
    use pricer_core::rotation::{Settings, StepAsk};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    // Viper Strike's hit (PoB's average hit) and its poison (one
    // application's DPS, as the rotation counts one poison), with a dagger base, the
    // lines, and the hit Ambushing or not.
    let run = |off: &[&str], base: &str, text: &str, ambushing: bool| {
        set_patches_off(&off.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&build).unwrap();
        calc.edit(
            &Change::Equip {
                slot: "Weapon 1".into(),
                item: format!("Rarity: NORMAL\n{base}\n--------\nItem Level: 80\n"),
            },
            None,
        )
        .unwrap();
        calc.edit(
            &Change::CustomMods {
                groups: vec![CustomModGroup {
                    title: "Lucky".into(),
                    enabled: true,
                    text: format!("100% chance to Poison on Hit\n{text}"),
                }],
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
        // (The option is the ambush patch's: gone with it off.)
        if ambushing && !off.contains(&"ambush") {
            calc.edit(
                &Change::Config {
                    var: "conditionAmbushing".into(),
                    value: Some(json!(true)),
                },
                None,
            )
            .unwrap();
        }
        let info = calc.config(None).unwrap();
        let unread: Vec<&str> = info.custom_mods[0].unread().collect();
        assert!(unread.is_empty(), "{unread:?}");
        let b = info.build;
        let at = b.skill_named("Viper Strike").unwrap();
        let answer = calc
            .rotation(
                &[StepAsk {
                    group: at.group,
                    active: at.active,
                    part: None,
                    variants: vec![Settings::new()],
                }],
                None,
                None,
            )
            .unwrap();
        let n = answer.steps[0].variants[0].clone();
        let poison = n
            .ailments
            .iter()
            .find(|a| a.kind == "Poison")
            .and_then(|a| a.single_dps)
            .expect("Viper Strike poisons");
        let bleed = n
            .ailments
            .iter()
            .find(|a| a.kind == "Bleed")
            .map(|a| a.each_dps);
        (n.hit.expect("Viper Strike hits"), poison, bleed)
    };
    // Every hit Lucky: the hit and its poison both go up, by the same
    // share for a dagger that deals only physical damage (Glass Shank
    // 4-7: (4/3 + 14/3) / 5.5 = 1.09 on the weapon's own damage).
    let (hit, poison, _) = run(&[], "Glass Shank", "", false);
    let (lucky_hit, lucky_poison, _) = run(
        &[],
        "Glass Shank",
        "100% chance for Damage with Hits to be Lucky",
        false,
    );
    println!("hit {hit} -> {lucky_hit}, poison {poison} -> {lucky_poison}");
    assert!(lucky_hit > hit * 1.02, "{hit} -> {lucky_hit}");
    assert!(
        lucky_poison > poison * 1.02,
        "Lucky hits poison harder: {poison} -> {lucky_poison}"
    );
    // PoB as it is: the hit Lucky, the poison not.
    let (off_hit, off_poison, _) = run(
        &["lucky_ailments"],
        "Glass Shank",
        "100% chance for Damage with Hits to be Lucky",
        false,
    );
    assert!((off_hit - lucky_hit).abs() < 1e-6 * lucky_hit.max(1.0));
    assert!(
        (off_poison - poison).abs() < 1e-6 * poison.max(1.0),
        "PoB's own: {poison} vs {off_poison}"
    );
    // The Engraved Knife's implicit (the ambush patch reads it): its
    // Ambushing poison goes up with this patch, and only when Ambushing.
    // (Pasted item text carries its implicit only with "Implicits:".)
    let knife_base =
        "Engraved Knife\nImplicits: 1\nDamage of Ambushing Hits with this weapon is Lucky";
    let (_, knife, _) = run(&["lucky_ailments"], knife_base, "", true);
    let (_, knife_lucky, _) = run(&[], knife_base, "", true);
    let (_, knife_plain, _) = run(&[], knife_base, "", false);
    let (_, knife_plain_off, _) = run(&["lucky_ailments"], knife_base, "", false);
    set_patches_off(&[]);
    println!("Engraved Knife ambushing poison {knife} -> {knife_lucky}");
    assert!(knife_lucky > knife * 1.05, "{knife} -> {knife_lucky}");
    assert!((knife_plain - knife_plain_off).abs() < 1e-6 * knife_plain.max(1.0));
    // The Obsidian Dagger's implicit: Ambushing Hits Bleed (the ambush
    // patch reads it), only while Ambushing.
    let obsidian =
        "Obsidian Dagger\nImplicits: 1\nAmbushing Hits with this weapon inflict Bleeding";
    let (_, _, bleed) = run(&[], obsidian, "", true);
    let (_, _, no_ambush) = run(&[], obsidian, "", false);
    let (_, _, unread) = run(&["ambush"], obsidian, "", true);
    set_patches_off(&[]);
    println!("Obsidian Dagger ambushing bleed {bleed:?}");
    assert!(bleed.is_some_and(|b| b > 0.0), "{bleed:?}");
    assert_eq!(no_ambush, None);
    assert_eq!(unread, None);
}

/// The Assassin's nodes PoB doesn't read (PoB gap scan, 2026-12-19):
/// Elusive Shade's "Deflect all Hits while in Stealth" (deflect chance
/// 100 once "Are you in Stealth?" is ticked) and Soul Collector's
/// Killstreak (its milestones: 25 more Evasion and ES, 150 Damage,
/// 250 Skill Speed; the option empty counts 250).
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_reads_the_assassins_deflect_and_killstreak() {
    use pricer_core::pob::CustomModGroup;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let lines = "Deflect all Hits while in Stealth\n\
                 Gain 1 Killstreak per Power of slain enemies";
    let keys: Vec<String> = ["DeflectChance", "Evasion", "Speed", "TotalDPS"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    // The stats with the lines (or none) and these settings.
    let run = |off: &[&str], text: &str, config: &[(&str, Value)]| {
        set_patches_off(&off.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&build).unwrap();
        calc.edit(
            &Change::CustomMods {
                groups: vec![CustomModGroup {
                    title: "Lines".into(),
                    enabled: true,
                    // Some Evasion, so "more Evasion" shows.
                    text: format!("+500 to Evasion Rating\n{text}"),
                }],
            },
            None,
        )
        .unwrap();
        for (var, value) in config {
            calc.edit(
                &Change::Config {
                    var: (*var).into(),
                    value: Some(value.clone()),
                },
                None,
            )
            .unwrap();
        }
        let info = calc.config(None).unwrap();
        let (_, values) = calc.output(&keys, false, None).unwrap();
        let num = |k: &str| values.get(k).and_then(Value::as_f64).unwrap_or(0.0);
        (
            info.custom_mods[0].unread().count(),
            num("DeflectChance"),
            num("Evasion"),
            num("Speed"),
            num("TotalDPS"),
        )
    };
    let (unread, plain_deflect, plain_evasion, plain_speed, plain_dps) = run(&[], "", &[]);
    assert_eq!(unread, 0);
    // Both lines read; out of Stealth the deflect chance is PoB's own.
    let (unread, deflect, evasion, speed, dps) = run(&[], lines, &[]);
    assert_eq!(unread, 0);
    assert!(
        (deflect - plain_deflect).abs() < 1e-6,
        "{plain_deflect} -> {deflect}"
    );
    // Killstreak empty: 250 counted, so 15% more Evasion and 8% speed.
    assert!(
        (evasion / plain_evasion - 1.15).abs() < 0.01,
        "{plain_evasion} -> {evasion}"
    );
    assert!(
        (speed / plain_speed - 1.08).abs() < 0.01,
        "{plain_speed} -> {speed}"
    );
    // And 30% increased Damage from 150 (patch 1.0.1): more DPS than
    // the 8% speed alone gives.
    assert!(dps > plain_dps * 1.10, "{plain_dps} -> {dps}");
    // In Stealth: every hit deflected.
    let (_, deflect, _, _, _) = run(&[], lines, &[("conditionInStealth", json!(true))]);
    assert_eq!(deflect, 100.0);
    // A streak of 30: only the first milestone.
    let (_, _, evasion, speed, dps) = run(&[], lines, &[("multiplierKillstreak", json!(30))]);
    assert!((evasion / plain_evasion - 1.15).abs() < 0.01);
    assert!(
        (speed - plain_speed).abs() < 1e-6,
        "{plain_speed} -> {speed}"
    );
    assert!((dps - plain_dps).abs() < 1e-6, "{plain_dps} -> {dps}");
    // A streak of 0: nothing.
    let (_, _, evasion, _, _) = run(&[], lines, &[("multiplierKillstreak", json!(0))]);
    assert!((evasion - plain_evasion).abs() < 1e-6);
    // The patches off: the lines unread, as PoB has them.
    let (unread, _, _, _, _) = run(&["elusive_shade", "killstreak"], lines, &[]);
    set_patches_off(&[]);
    assert_eq!(unread, 2);
}

/// The Poison Shadow uniques the unique review found PoB blind to
/// (2026-12-20, Ches said go ahead): Atsak's Sight's "Ambushing Hits
/// inflict Poison" (the ambush patch), Fidelio's Lucky Deflect after
/// Stealth breaks (lucky_deflect: PoB's own DeflectIsLucky, under
/// "Has Stealth broken Recently?" or "Is the hit Ambushing?"),
/// Sorrowshroud's infinite Shades (shade: the option left empty counts
/// the Shade Limit, 3 plus "+N to Shade Limit"), and Killjoy's and Grip
/// of Kulemak's doubled Killstreak (killstreak: empty counts 500 with
/// one, 1000 with both, so Culling Strike against a Unique).
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_reads_the_poison_shadow_uniques() {
    use pricer_core::pob::CustomModGroup;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let keys: Vec<String> = ["DeflectChance", "Evasion", "CullPercent"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    // The unread lines and these stats, with the lines and settings.
    let run = |off: &[&str], text: &str, config: &[(&str, Value)]| {
        set_patches_off(&off.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&build).unwrap();
        calc.edit(
            &Change::CustomMods {
                groups: vec![CustomModGroup {
                    title: "Lines".into(),
                    enabled: true,
                    // Some Deflection Rating, so a deflect chance shows;
                    // an Ambushing line, so the ambush option shows.
                    text: format!(
                        "+800 to Deflection Rating\n\
                         1% increased Damage with Ambushing Skills\n{text}"
                    ),
                }],
            },
            None,
        )
        .unwrap();
        for (var, value) in config {
            calc.edit(
                &Change::Config {
                    var: (*var).into(),
                    value: Some(value.clone()),
                },
                None,
            )
            .unwrap();
        }
        let info = calc.config(None).unwrap();
        let unread: Vec<String> = info.custom_mods[0].unread().map(String::from).collect();
        let (_, values) = calc.output(&keys, false, None).unwrap();
        let num = |k: &str| values.get(k).and_then(Value::as_f64).unwrap_or(0.0);
        (
            unread,
            num("DeflectChance"),
            num("Evasion"),
            num("CullPercent"),
        )
    };

    // Fidelio: Lucky only once Stealth has broken (or the hit ambushes).
    let fidelio = "Chance to Deflect Hits is Lucky if Stealth has broken Recently";
    let (unread, plain, _, _) = run(&[], fidelio, &[]);
    assert!(unread.is_empty(), "{unread:?}");
    assert!(plain > 0.0 && plain < 100.0, "{plain}");
    let lucky = 100.0 * (1.0 - (1.0 - plain / 100.0).powi(2));
    for var in ["conditionStealthBrokenRecently", "conditionAmbushing"] {
        let (_, deflect, _, _) = run(&[], fidelio, &[(var, json!(true))]);
        assert!(
            (deflect - lucky).abs() < 1e-6,
            "{var}: {plain} -> {deflect}, not {lucky}"
        );
    }
    let (unread, deflect, _, _) = run(
        &["lucky_deflect"],
        fidelio,
        &[("conditionStealthBrokenRecently", json!(true))],
    );
    assert_eq!(unread, [fidelio]);
    assert!((deflect - plain).abs() < 1e-6);

    // Atsak's Sight: read (by the ambush patch); unread without it.
    let atsak = "Ambushing Hits inflict Poison";
    let (unread, _, _, _) = run(&[], atsak, &[]);
    assert!(unread.is_empty(), "{unread:?}");
    let (unread, _, _, _) = run(&["ambush"], atsak, &[]);
    assert!(unread.contains(&atsak.to_string()), "{unread:?}");

    // Sorrowshroud: +10 Evasion per Shade shows how many are counted.
    let per_shade = "+10 to Evasion Rating per Shade you have";
    let (unread, _, none, _) = run(&[], per_shade, &[]);
    assert!(unread.is_empty(), "{unread:?}");
    let evasion = |text: &str, config: &[(&str, Value)]| {
        let (unread, _, e, _) = run(&[], &format!("{per_shade}\n{text}"), config);
        assert!(unread.is_empty(), "{unread:?}");
        e
    };
    let shades = |e: f64| e - none;
    // (Evasion has increases on the fixture: compare ratios to one Shade.)
    let one = shades(evasion("", &[("multiplierShade", json!(1))]));
    assert!(one > 0.0);
    let infinite = shades(evasion("Shade duration is infinite", &[]));
    assert!((infinite / one - 3.0).abs() < 1e-6, "{infinite} vs {one}");
    let raised = shades(evasion(
        "Shade duration is infinite\n+1 to Shade Limit",
        &[],
    ));
    assert!((raised / one - 4.0).abs() < 1e-6, "{raised} vs {one}");
    // A count typed in wins.
    let typed = shades(evasion(
        "Shade duration is infinite",
        &[("multiplierShade", json!(1))],
    ));
    assert!((typed / one - 1.0).abs() < 1e-6, "{typed} vs {one}");

    // Killjoy and Grip of Kulemak: both double the streak to 1000,
    // Culling Strike against a Unique (a boss). One alone: 500, no cull.
    let soul = "Gain 1 Killstreak per Power of slain enemies";
    let killjoy = "On-Kill Effects happen twice";
    let grip = "Targets affected by Abyssal Wasting in your Presence have double Power";
    let boss = [("enemyIsBoss", json!("Boss"))];
    let (unread, _, _, cull) = run(&[], &format!("{soul}\n{killjoy}"), &boss);
    assert!(unread.is_empty(), "{unread:?}");
    assert_eq!(cull, 0.0);
    let (unread, _, _, cull) = run(&[], &format!("{soul}\n{killjoy}\n{grip}"), &boss);
    assert!(unread.is_empty(), "{unread:?}");
    assert!(cull > 0.0, "{cull}");
    // A streak typed in wins over the doublings.
    let (_, _, _, cull) = run(
        &[],
        &format!("{soul}\n{killjoy}\n{grip}"),
        &[boss[0].clone(), ("multiplierKillstreak", json!(300))],
    );
    assert_eq!(cull, 0.0);
    set_patches_off(&[]);
}

/// Viper's Pledge's (and the Bloodletting Dagger's) implicit: an
/// Ambushing hit stores Corrupted Blood worth X% of its damage, paid
/// out by the hits after it (corrupted_blood: X% more hit damage while
/// Ambushing, worked out after the ailments, so the poison is the same).
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_reads_ambush_corrupted_blood_and_poison() {
    use pricer_core::pob::CustomModGroup;
    use pricer_core::rotation::{Settings, StepAsk};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    // Viper Strike's hit and its poison (None if it doesn't poison),
    // with the dagger, the lines, and the hit Ambushing or not.
    let run = |off: &[&str], dagger: &str, text: &str, ambushing: bool| {
        set_patches_off(&off.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&build).unwrap();
        calc.edit(
            &Change::Equip {
                slot: "Weapon 1".into(),
                item: format!("Rarity: NORMAL\n{dagger}\n--------\nItem Level: 80\n"),
            },
            None,
        )
        .unwrap();
        calc.edit(
            &Change::CustomMods {
                groups: vec![CustomModGroup {
                    title: "Lines".into(),
                    enabled: true,
                    text: format!("1% increased Damage with Ambushing Skills\n{text}"),
                }],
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
        if ambushing && !off.contains(&"ambush") {
            calc.edit(
                &Change::Config {
                    var: "conditionAmbushing".into(),
                    value: Some(json!(true)),
                },
                None,
            )
            .unwrap();
        }
        let info = calc.config(None).unwrap();
        let b = info.build;
        let at = b.skill_named("Viper Strike").unwrap();
        let answer = calc
            .rotation(
                &[StepAsk {
                    group: at.group,
                    active: at.active,
                    part: None,
                    variants: vec![Settings::new()],
                }],
                None,
                None,
            )
            .unwrap();
        let n = answer.steps[0].variants[0].clone();
        let poison = n
            .ailments
            .iter()
            .find(|a| a.kind == "Poison")
            .and_then(|a| a.single_dps);
        (n.hit.expect("Viper Strike hits"), poison)
    };
    // PoB's data splits the implicit in two; a copied item has it whole.
    let split = "Bloodletting Dagger\nImplicits: 2\n\
                 Ambushing Hits with this Weapon inflict Corrupted Blood on\n\
                 Hit equal to 30% of Damage dealt";
    let whole = "Bloodletting Dagger\nImplicits: 1\n\
                 Ambushing Hits with this Weapon inflict Corrupted Blood on Hit \
                 equal to 30% of Damage dealt";
    for dagger in [split, whole] {
        let (hit, poison) = run(&[], dagger, "", false);
        let (cb_hit, cb_poison) = run(&[], dagger, "", true);
        let (off_hit, off_poison) = run(&["corrupted_blood"], dagger, "", true);
        println!("Corrupted Blood: {hit} / {off_hit} -> {cb_hit}");
        // The ambush's own 1% (and the hit's Ambushing lines) aside, the
        // patch adds 30% of the Ambushing hit.
        assert!(off_hit > hit, "{hit} -> {off_hit}");
        assert!(
            (cb_hit / off_hit - 1.3).abs() < 1e-6,
            "{off_hit} -> {cb_hit}"
        );
        // The poison isn't fed by it.
        let (p, q) = (cb_poison.unwrap(), off_poison.unwrap());
        assert!((p - q).abs() < 1e-6 * q.max(1.0), "{q} -> {p}");
        assert!(poison.is_some());
    }

    set_patches_off(&[]);
}

/// Jagged Edge and Ghost Dance (PoB gap scan, 2026-12-19: PoB maps
/// none of their stats). Jagged Edge's shards add damage to a dagger's
/// Viper Strike only once the build can Impale (the shards come from
/// extracting Impales), or as many as the option says; Ghost Dance
/// regenerates Energy Shield from Evasion once you've been Hit
/// Recently.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_counts_jagged_edge_and_ghost_dance() {
    use pricer_core::pob::{CustomModGroup, SkillAt};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let dagger = "Rarity: NORMAL\nGlass Shank\n--------\nItem Level: 80\n";
    let keys: Vec<String> = ["TotalDPS", "EnergyShieldRegenRecovery"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    // Viper Strike's average hit and the ES regeneration, with these
    // lines, the Spirit gem (or none) and these settings.
    let run = |off: &[&str], text: &str, gem: Option<&str>, config: &[(&str, Value)]| {
        set_patches_off(&off.iter().map(|s| s.to_string()).collect::<Vec<_>>());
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
                    title: "Lines".into(),
                    enabled: true,
                    text: format!("+2000 to Evasion Rating\n{text}"),
                }],
            },
            None,
        )
        .unwrap();
        let mut e = calc
            .edit(
                &Change::AddGem {
                    group: 0,
                    name: "Viper Strike".into(),
                    replace: None,
                },
                None,
            )
            .unwrap();
        if let Some(gem) = gem {
            e = calc
                .edit(
                    &Change::AddGem {
                        group: 0,
                        name: gem.into(),
                        replace: None,
                    },
                    None,
                )
                .unwrap();
        }
        for (var, value) in config {
            calc.edit(
                &Change::Config {
                    var: (*var).into(),
                    value: Some(value.clone()),
                },
                None,
            )
            .unwrap();
        }
        let at = e.build.skill_named("Viper Strike").expect("Viper Strike");
        let main = SkillAt {
            group: at.group,
            active: at.active,
        };
        let (_, values) = calc.output(&keys, false, Some(main)).unwrap();
        let num = |k: &str| values.get(k).and_then(Value::as_f64).unwrap_or(0.0);
        (num("TotalDPS"), num("EnergyShieldRegenRecovery"))
    };
    let impale = "25% chance to Impale Enemies on Hit";
    let (plain, _) = run(&[], impale, None, &[]);
    let (no_impale, _) = run(&[], "", None, &[]);
    let (jagged_no_impale, _) = run(&[], "", Some("Jagged Edge"), &[]);
    let (jagged, _) = run(&[], impale, Some("Jagged Edge"), &[]);
    let (jagged_none, _) = run(
        &[],
        impale,
        Some("Jagged Edge"),
        &[("jaggedEdgeShards", json!(0))],
    );
    let (jagged_off, _) = run(&["jagged_edge"], impale, Some("Jagged Edge"), &[]);
    let (_, regen_plain) = run(&[], "", Some("Ghost Dance"), &[]);
    let (_, regen_hit) = run(
        &[],
        "",
        Some("Ghost Dance"),
        &[("conditionBeenHitRecently", json!(true))],
    );
    let (_, regen_off) = run(
        &["ghost_dance"],
        "",
        Some("Ghost Dance"),
        &[("conditionBeenHitRecently", json!(true))],
    );
    set_patches_off(&[]);
    println!(
        "Jagged Edge: {plain} -> {jagged} (no impale {no_impale} -> {jagged_no_impale}); \
         Ghost Dance regen {regen_plain} -> {regen_hit} (off {regen_off})"
    );
    assert!(jagged > plain * 1.05, "{plain} -> {jagged}");
    assert!((jagged_no_impale - no_impale).abs() < 1e-6);
    assert!((jagged_none - plain).abs() < 1e-6);
    assert!((jagged_off - plain).abs() < 1e-6);
    // 2% of 2000+ Evasion a second, at least.
    assert!(
        regen_hit >= regen_plain + 40.0,
        "{regen_plain} -> {regen_hit}"
    );
    assert!((regen_off - regen_plain).abs() < 1e-6);
}

/// The skill rotation audit (2026-12-18): PoB's poison DPS for a skill
/// used over and over is the strongest of the poisons overlapping (past
/// the limit, PoB shifts each one's roll towards the top), but a poison
/// that always counts (Necrotic) is one application at the average
/// roll. The rotation's numbers carry that one application
/// (`single_dps`): it must be what PoB itself gives each poison once
/// they are all Necrotic. And the necrotic patch's re-inflicted poisons
/// add that much each, not the top-shifted number (they added ~1.5x).
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_gives_one_poisons_own_damage() {
    use pricer_core::pob::{Change, CustomModGroup};
    use pricer_core::rotation::{Settings, StepAsk};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    // Poisons that last long enough to overlap past the limit of 1.
    let poison = "100% chance to Poison on Hit\n300% increased Poison Duration";
    let start = |extra: &str| {
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&build).unwrap();
        let e = calc
            .edit(
                &Change::CustomMods {
                    groups: vec![CustomModGroup {
                        title: "Poison".into(),
                        enabled: true,
                        text: format!("{poison}{extra}"),
                    }],
                },
                None,
            )
            .unwrap();
        (calc, e.build, cache)
    };
    let (mut calc, plain, _keep) = start("");
    let at = plain.skill_named(plain.skill.as_deref().unwrap()).unwrap();
    let mut necrotic = Settings::new();
    necrotic.insert("necroticFromVipersBite".into(), true.into());
    let ask = StepAsk {
        group: at.group,
        active: at.active,
        part: None,
        variants: vec![Settings::new(), necrotic],
    };
    let answer = calc.rotation(&[ask], None, None).unwrap();
    let poison_of = |v: usize| {
        answer.steps[0].variants[v]
            .ailments
            .iter()
            .find(|a| a.kind == "Poison")
            .cloned()
            .unwrap()
    };
    let (regular, all_count) = (poison_of(0), poison_of(1));
    println!("regular {regular:?}\nNecrotic {all_count:?}");
    let stacks = regular.stacks.unwrap();
    let single = regular.single_dps.unwrap();
    assert!(stacks > 1.5, "the poisons overlap past the limit: {stacks}");
    assert!(
        regular.each_dps > single * 1.05,
        "PoB's top-shifted {} vs one application {single}",
        regular.each_dps
    );
    assert!(
        (all_count.each_dps - single).abs() <= 0.01 * single,
        "PoB's own Necrotic poison {} vs one application {single}",
        all_count.each_dps
    );
    // Re-inflicted as Necrotic (50%, 16 s): the poisons that expire each
    // second (one counted, the limit) x 0.5 x 16 s more, each one
    // application.
    let (_calc, again, _keep2) = start(
        "\nNon-Necrotic Poison you inflict has 50% chance to be re-inflicted as \
         Necrotic Poison after expiring, with an unscalable duration of 16 seconds",
    );
    let added = again.dps.unwrap() - plain.dps.unwrap();
    let expected = stacks.min(1.0) / regular.duration * 0.5 * 16.0 * single;
    assert!(
        (added - expected).abs() <= 0.02 * expected,
        "re-inflicted poisons added {added}, one application each is {expected}"
    );
    // The Assassin's "Cannot inflict non-Necrotic Poison on targets
    // already inflicted with non-Necrotic Poison": a second regular
    // poison never lands while one is on, so none is ever the strongest
    // of an overlap. PoB still shifted the one poison's roll towards
    // the top as if ten overlapped (Ches's Viper Strike: 2.2x).
    let (mut calc, one_rule, _keep3) = start(
        "\nCannot inflict non-Necrotic Poison on targets already inflicted with \
         non-Necrotic Poison",
    );
    let at = one_rule
        .skill_named(one_rule.skill.as_deref().unwrap())
        .unwrap();
    let answer = calc
        .rotation(
            &[StepAsk {
                group: at.group,
                active: at.active,
                part: None,
                variants: vec![Settings::new()],
            }],
            None,
            None,
        )
        .unwrap();
    let p = answer.steps[0].variants[0]
        .ailments
        .iter()
        .find(|a| a.kind == "Poison")
        .cloned()
        .unwrap();
    println!("one at a time {p:?}");
    assert!(
        (p.each_dps - single).abs() <= 0.01 * single,
        "one regular poison at a time: PoB's {} vs one application {single}",
        p.each_dps
    );
}

#[test]
#[ignore]
fn a_copy_of_pobs_source_reads_ailments_inflicted_lately_with_the_patch() {
    use pricer_core::pob::{Change, CustomModGroup};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let line = "50% increased Damage if you've inflicted a Damaging Ailment in the past 8 seconds";
    let dps = |off: &[&str], on: bool| {
        set_patches_off(&off.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        let base = calc.load(&build).unwrap().dps.unwrap();
        let e = calc
            .edit(
                &Change::CustomMods {
                    groups: vec![CustomModGroup {
                        title: "Weak Points".into(),
                        enabled: true,
                        text: line.into(),
                    }],
                },
                None,
            )
            .unwrap();
        if !on {
            return (base, e.build.dps.unwrap());
        }
        let set = calc.edit(
            &Change::Config {
                var: pricer_core::rotation::AILMENT_RECENTLY.into(),
                value: Some(json!(true)),
            },
            None,
        );
        match set {
            Ok(e) => (base, e.build.dps.unwrap()),
            Err(e) => {
                assert!(off.contains(&"ailment_recently"), "{e}");
                (base, f64::NAN)
            }
        }
    };
    // The line counts only while the condition is set.
    let (base, unset) = dps(&[], false);
    assert!((unset - base).abs() < 0.01, "{base} {unset}");
    let (_, set) = dps(&[], true);
    assert!(set > base * 1.3, "{base} -> {set}");
    // The patch off: PoB has no such option.
    let (_, off) = dps(&["ailment_recently"], true);
    set_patches_off(&[]);
    assert!(off.is_nan());
}

/// Defiance of Destiny's "Recover X% of Missing Life before being Hit by
/// an Enemy" (Ches, 2026-12-24): PoB can't read it, so it counted
/// nothing. It adds to the Hits survived, and so to Effective Hit Pool;
/// the biggest single Hit from full Life stays; more of it (or more Life)
/// is never worth less; and Hits too small to ever get through it still
/// give a number, since the optimizer can't rank an endless one.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_counts_missing_life_recovered_before_hits() {
    use pricer_core::pob::CustomModGroup;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let keys: Vec<String> = [
        "NumberOfDamagingHits",
        "TotalEHP",
        "PhysicalMaximumHitTaken",
        "Life",
        "totalTakenHit",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    // The unread lines, and `keys`, with these lines. The enemy's Hit is
    // plain physical damage of a set size, and nothing but Life takes it,
    // so what each Hit leaves can be worked out by hand below.
    let run = |off: &[&str], hit: u32, text: &str| {
        set_patches_off(&off.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&build).unwrap();
        calc.edit(
            &Change::CustomMods {
                groups: vec![CustomModGroup {
                    title: "Lines".into(),
                    enabled: true,
                    text: format!("+3000 to maximum Life\n{text}"),
                }],
            },
            None,
        )
        .unwrap();
        for (var, value) in [
            ("enemyPhysicalDamage", hit),
            ("enemyLightningDamage", 0),
            ("enemyColdDamage", 0),
            ("enemyFireDamage", 0),
            ("enemyChaosDamage", 0),
        ] {
            calc.edit(
                &Change::Config {
                    var: var.into(),
                    value: Some(json!(value)),
                },
                None,
            )
            .unwrap();
        }
        let info = calc.config(None).unwrap();
        let unread: Vec<String> = info.custom_mods[0].unread().map(String::from).collect();
        let (_, values) = calc.output(&keys, false, None).unwrap();
        let v: Vec<f64> = keys
            .iter()
            .map(|k| {
                values
                    .get(k)
                    .and_then(Value::as_f64)
                    .unwrap_or_else(|| panic!("no {k}: endless?"))
            })
            .collect();
        (unread, v)
    };
    let line = |x: &str| format!("Recover {x}% of Missing Life before being Hit by an Enemy");

    let (_, plain) = run(&[], 1500, "");
    let (unread, with) = run(&[], 1500, &line("25"));
    let (unread_off, off) = run(&["missing_life"], 1500, &line("25"));
    let (_, more) = run(&[], 1500, &line("30"));
    let (_, small_plain) = run(&[], 300, "");
    let (_, small) = run(&[], 300, &line("25"));
    let (_, tiny_plain) = run(&[], 20, "");
    let (_, tiny) = run(&[], 20, &line("25"));
    set_patches_off(&[]);
    println!(
        "{plain:?} -> {with:?} (30%: {more:?}); small {small_plain:?} -> {small:?}; \
         tiny {tiny_plain:?} -> {tiny:?}"
    );
    assert!(unread.is_empty(), "{unread:?}");
    // Off, the line is unread and counts nothing, as in PoB.
    assert_eq!(unread_off, [line("25")]);
    assert_eq!(off, plain);

    // Played by hand: a pool the fixture's Hits empty in `plain` Hits,
    // each taking `taken`; a quarter of what's missing back before each
    // Hit but the first, ten times at most.
    let by_hand = |plain: &[f64], share: f64| {
        let (taken, pool) = (plain[4], plain[0] * plain[4]);
        let (mut life, mut hits) = (pool, 0.0);
        while life > 0.0 {
            if (1.0..=10.0).contains(&hits) {
                life += (pool - life) * share;
            }
            life -= taken;
            hits += 1.0;
        }
        hits + life / taken
    };
    for (what, plain, with, share) in [
        ("25%", &plain, &with, 0.25),
        ("30%", &plain, &more, 0.30),
        ("small Hits", &small_plain, &small, 0.25),
        ("tiny Hits", &tiny_plain, &tiny, 0.25),
    ] {
        let hand = by_hand(plain, share);
        assert!(
            (with[0] - hand).abs() < 0.05,
            "{what}: {with:?}, not {hand}"
        );
        assert!(with[1] > plain[1], "{what}: {plain:?} -> {with:?}");
        // One Hit from full Life: nothing was missing.
        assert_eq!(with[2], plain[2], "{what}");
    }
    assert!(more[0] > with[0]);
    // The small Hits take under 25% of Life: PoB's even Hits would never
    // get through, and the count is still a number.
    assert!(small[4] < small[3] * 0.25);
    assert!(small[0] < small_plain[0] + 10.0);
}

/// Raging Cry's Rage in the skill rotation, and how fast Rage is lost (the
/// `rage` patch). A warcry with Raging Cry and Echoing Cry beside a boss:
/// 20 Power, halved, is 8 Rage, 8% more damage for the attacks after it.
/// Before the patch the support was worth nothing (Ches's Whispers of the
/// Damned, 2026-12-25), and PoB lost Rage twice as fast and twice as soon
/// as the game.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_counts_the_rage_a_warcry_grants() {
    use pricer_core::rotation::{Enemy, RAGE, Rotation, Step};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    // The rotation of a cry and an attack; `typed`: the
    // Rage in the Configuration.
    let run = |off: &[&str], typed: Option<u32>| {
        set_patches_off(&off.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&build).unwrap();
        // The cry and Viper Strike both need a dagger, which the
        // fixture's crossbow isn't (PoB then leaves them out).
        let dagger = Change::Equip {
            slot: "Weapon 1".into(),
            item: "Rarity: NORMAL\nGlass Shank\n--------\nItem Level: 80\n".into(),
        };
        calc.edit(&dagger, None).unwrap();
        let viper = Change::AddGem {
            group: 0,
            name: "Viper Strike".into(),
            replace: None,
        };
        calc.edit(&viper, None).unwrap();
        // A socket group of its own for the cry, its supports in it.
        let mut group = 0;
        for gem in ["Whispers of the Damned", "Raging Cry", "Echoing Cry"] {
            let change = Change::AddGem {
                group,
                name: gem.into(),
                replace: None,
            };
            let b = calc.edit(&change, None).unwrap().build;
            group = b.skill_named("Whispers of the Damned").unwrap().group;
        }
        let change = Change::Config {
            var: RAGE.into(),
            value: typed.map(|n| json!(n)),
        };
        let b = calc.edit(&change, None).unwrap().build;
        let rotation = Rotation {
            steps: vec![
                Step::new("Whispers of the Damned"),
                Step::new("Viper Strike"),
            ],
            enemy: Some(Enemy::Boss),
            ..Rotation::default()
        };
        let w = calc.work_rotation(&b, &rotation, None).unwrap();
        set_patches_off(&[]);
        // The hits alone: this level 1 Viper Strike's poisons, one at a time
        // on the enemy, go by which is the strongest, not by the Rage.
        let steps = &w.result.as_ref().unwrap().steps;
        let dps: f64 = steps.iter().map(|s| s.hit_dps).sum();
        (w.numbers, dps)
    };
    let (on, on_dps) = run(&[], None);
    let cry = on[0].variants[0].rage.clone().expect("Rage");
    assert_eq!(
        (cry.per_5_power, cry.enemy_power, cry.power_times),
        (4.0, 20.0, 0.5),
        "{cry:?}"
    );
    assert_eq!((cry.max, cry.loss, cry.delay), (30.0, 5.0, 4.0), "{cry:?}");
    // The attack was asked for with the cry's 8, and is worth 8% more.
    let attack = &on[1];
    let hit = |rage: Option<i64>| {
        attack
            .asked
            .iter()
            .zip(&attack.variants)
            .filter(|(s, _)| s.get(RAGE).and_then(|v| v.as_i64()) == rage)
            .filter_map(|(_, n)| n.hit)
            .fold(0.0, f64::max)
    };
    let more = hit(Some(8)) / hit(None);
    assert!((more - 1.08).abs() < 0.02, "{more}");
    // Without the patch: PoB's own loss, and no Rage in the rotation.
    let (off, off_dps) = run(&["rage"], None);
    let theirs = off[0].variants[0].rage.clone().expect("Rage");
    assert_eq!(
        (theirs.per_5_power, theirs.loss, theirs.delay),
        (0.0, 10.0, 2.0)
    );
    assert!(on_dps > off_dps * 1.02, "{} {}", on_dps, off_dps);
    // A number typed in the Configuration stands: nothing else is asked.
    let (typed, typed_dps) = run(&[], Some(20));
    assert!(typed[1].asked.iter().all(|s| !s.contains_key(RAGE)));
    assert!(typed_dps > on_dps, "{} {}", typed_dps, on_dps);
}

/// A waystone's mods on the build, by PoB: each changes what it should and
/// nothing else, and the build is left as it was (the first run, a map
/// without mods, asked again at the end comes out the same).
#[test]
#[ignore]
fn a_waystones_mods_change_the_build_and_leave_it_alone() {
    use pricer_core::map_effect::{Asked, MapEffect, Numbers};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, cache.path()).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    calc.load(&build).unwrap();
    // The fixture has no resistances or armour: nothing for penetration,
    // lower maximums or broken armour to take. With these it has.
    calc.edit(
        &Change::CustomMods {
            groups: vec![pricer_core::pob::CustomModGroup {
                title: "Defences".into(),
                enabled: true,
                text: "+200% to all Elemental Resistances\n+3000 to Armour\n\
                       Regenerate 100 Life per second"
                    .into(),
            }],
        },
        None,
    )
    .unwrap();
    let mods = [
        "30% increased Monster Damage",
        "Monsters deal 40% of Damage as Extra Cold",
        "Monster Damage Penetrates 20% Elemental Resistances",
        "Monsters have 300% increased Critical Hit Chance",
        "-10% maximum Player Resistances",
        "Players have 50% less Recovery Rate of Life and Energy Shield",
        "+40% Monster Elemental Resistances",
        "Monsters Break Armour equal to 36% of Physical Damage dealt",
        "Monsters have 50% increased Accuracy Rating",
    ];
    let text = format!(
        "Item Class: Waystones\nRarity: Rare\nDesolate Route\nWaystone (Tier 15)\n--------\n\
         Item Level: 80\n--------\n{}",
        mods.map(|m| format!("{{ Prefix Modifier \"X\" (Tier: 1) }}\n{m}\n"))
            .concat()
    );
    let item = pricer_core::parse(&text).unwrap();
    let check = pricer_core::waystone::check(&item, &[], &[]).unwrap();
    let asked = Asked::new(&item, &check);
    let before = calc.sheet(None).unwrap();
    let mut runs = asked.runs.clone();
    runs.push(runs[0].clone());
    let mut answer = calc.map_effect(&runs, None).unwrap();
    let again = answer.runs.pop().unwrap();
    let plain = answer.runs[0].clone();
    assert_eq!(plain, again, "the runs before left something behind");
    assert_eq!(before.lines, calc.sheet(None).unwrap().lines);

    // Runs 2 on are the mods alone, in order.
    let alone = |i: usize| &answer.runs[i + 2];
    let ratio = |a: Option<f64>, b: Option<f64>| a.unwrap() / b.unwrap();
    let hit = |n: &Numbers, t: &str| n.hits[t];
    for t in pricer_core::map_effect::TYPES {
        let r = hit(alone(0), t) / hit(&plain, t);
        assert!((r - 1.0 / 1.3).abs() < 0.001, "{t}: {r}");
    }
    assert!(ratio(alone(0).ehp, plain.ehp) < 0.9);
    // Extra damage isn't in PoB's biggest hit (the app adds it), but is in
    // the hit pool.
    assert_eq!(alone(1).hits, plain.hits);
    assert!(ratio(alone(1).ehp, plain.ehp) < 0.95);
    for t in ["Fire", "Cold", "Lightning"] {
        assert!(hit(alone(2), t) < hit(&plain, t), "penetration: {t}");
    }
    assert_eq!(hit(alone(2), "Physical"), hit(&plain, "Physical"));
    assert_eq!(hit(alone(2), "Chaos"), hit(&plain, "Chaos"));
    assert!(ratio(alone(3).crit, plain.crit) > 3.9);
    assert!(ratio(alone(3).ehp, plain.ehp) < 1.0);
    for t in ["Fire", "Cold", "Lightning"] {
        // Ten points more is taken: of about 25% (the build's maximums
        // aren't all 75%), so the share taken before comes out near that.
        let r = hit(alone(4), t) / hit(&plain, t);
        let taken = 0.1 * r / (1.0 - r);
        assert!(
            (0.2..0.3).contains(&taken),
            "maximum resistance, {t}: {taken}"
        );
    }
    assert!((ratio(alone(5).life_regen, plain.life_regen) - 0.5).abs() < 0.02);
    assert!(alone(6).dps <= plain.dps);
    let effect = MapEffect::new(&asked, &answer).unwrap();
    println!("{effect:#?}");
    // Penetration is what hurts this one most, resistances capped.
    assert!(effect.rows[2].hurts);
}

/// The Shadow's passives Ches asked for on 2026-12-26, all unread before:
/// Torturer's Thrill, Excruciation, Blighted Barbs (Impales), Blighted
/// Blade and Instilled Venom (Withered from hits) and Dark Entropy. Each
/// line is read, reaches the rotation's numbers as the rotation needs it,
/// and counts only when its condition holds.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_reads_the_shadows_impale_and_withered_passives() {
    use pricer_core::pob::CustomModGroup;
    use pricer_core::rotation::{IMPALES_ON_ENEMY, Settings, StepAsk, StepNumbers};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, cache.path()).unwrap();
    calc.load(&build).unwrap();
    for slot in ["Weapon 1", "Weapon 2"] {
        calc.edit(
            &Change::Equip {
                slot: slot.into(),
                item: "Rarity: NORMAL\nGlass Shank\n--------\nItem Level: 80\n".into(),
            },
            None,
        )
        .unwrap();
    }
    for gem in ["Ethereal Knives", "Viper Strike", "Withering Presence"] {
        calc.edit(
            &Change::AddGem {
                group: 0,
                name: gem.into(),
                replace: None,
            },
            None,
        )
        .unwrap();
    }
    // Ethereal Knives, then Viper Strike: as they are, Ambushing, with 10
    // Impales on the enemy and against a Pinned one.
    let mut run = |text: &str| -> (Vec<StepNumbers>, Vec<StepNumbers>, f64) {
        calc.edit(
            &Change::CustomMods {
                groups: vec![CustomModGroup {
                    title: "Passives".into(),
                    enabled: true,
                    text: format!("50% increased Impale Magnitude\n{text}"),
                }],
            },
            None,
        )
        .unwrap();
        let info = calc.config(None).unwrap();
        let unread: Vec<&str> = info.custom_mods[0].unread().collect();
        assert!(unread.is_empty(), "{unread:?}");
        let ask = |name: &str| {
            let at = info.build.skill_named(name).expect(name);
            let with = |var: &str, value| Settings::from([(var.to_owned(), value)]);
            StepAsk {
                group: at.group,
                active: at.active,
                part: None,
                variants: vec![
                    Settings::new(),
                    with("conditionAmbushing", json!(true)),
                    with(IMPALES_ON_ENEMY, json!(10)),
                    with("conditionEnemyPinned", json!(true)),
                ],
            }
        };
        let a = calc
            .rotation(&[ask("Ethereal Knives"), ask("Viper Strike")], None, None)
            .unwrap();
        (
            a.steps[0].variants.clone(),
            a.steps[1].variants.clone(),
            calc.output(&["PhysicalMaximumHitTaken".to_string()], false, None)
                .unwrap()
                .1["PhysicalMaximumHitTaken"]
                .as_f64()
                .expect("the sidebar's maximum hit"),
        )
    };
    let (knives_plain, strike, tanked) = run("");
    let plain = knives_plain[0].impales.clone().unwrap();
    assert!(plain.extracted.is_none() && plain.necrotic.is_none());
    // Withering Presence alone: how many PoB counted, what puts them on.
    let w = strike[0].withered.clone().expect("the build Withers");
    let aura = w.aura.clone().expect("Withering Presence");
    println!("{w:?}");
    let held = (aura.seconds / aura.every).min(10.0);
    assert!(
        w.told == held.floor() && w.told > 1.0,
        "PoB counts whole ones"
    );
    assert_eq!((w.chance, w.chance_per_necrotic), (0.0, 0.0));
    // A stack's 5% over 100 and the counted stacks' own.
    let poison = strike[0].ailments.iter().find(|a| a.kind == "Poison");
    let each = poison.expect("Viper Strike poisons").withered.unwrap();
    assert!((each - 0.05 / (1.0 + 0.05 * w.told)).abs() < 1e-6, "{each}");

    let (knives, _, _) = run(
        "4% increased Impale Magnitude per Impale you have extracted in the past 8 seconds, up to 40%\n\
         Impales inflicted on targets Pinned by you have 50% increased Magnitude",
    );
    let i = knives[0].impales.clone().unwrap();
    let grow = i.extracted.expect("Torturer's Thrill's line");
    // 50% increased already: 4% more of the base is 4 of 150.
    assert!((grow.each / i.magnitude - 4.0 / 150.0).abs() < 1e-6);
    assert!((grow.most / i.magnitude - 40.0 / 150.0).abs() < 1e-6);
    assert!((i.magnitude / plain.magnitude - 1.0).abs() < 1e-6);
    let pinned = knives[3].impales.clone().unwrap().magnitude;
    // Against the same without the line: the fixture has a line of its own
    // for Immobilised enemies, which a Pinned one is.
    let up = pinned / knives_plain[3].impales.as_ref().unwrap().magnitude;
    assert!((up - 200.0 / 150.0).abs() < 1e-6, "{up}");

    let (_, strike, tankier) = run(
        "50% chance to Wither on Hit for 4 seconds with Ambushing Dagger Skills\n\
         10% chance to Wither on Hit for 4 seconds per Necrotic Poison on targets\n\
         Withered you inflict has infinite Duration\n\
         Withered also causes enemies to deal 1% reduced Damage",
    );
    let (calm, ambush) = (
        strike[0].withered.clone().unwrap(),
        strike[1].withered.clone().unwrap(),
    );
    assert_eq!((calm.chance, calm.chance_per_necrotic), (0.0, 0.1));
    assert_eq!((ambush.chance, ambush.chance_per_necrotic), (0.5, 0.1));
    assert!(ambush.hits > 0.5 && ambush.hits <= 2.0, "{ambush:?}");
    assert!(ambush.endless && ambush.aura.unwrap().endless);
    assert!((ambush.told - 10.0).abs() < 1e-6);
    // Dark Entropy: 10 Withered, 10% less of the enemy's damage.
    println!("{tanked} -> {tankier}");
    assert!((tankier / tanked - 1.0 / 0.9).abs() < 0.03);

    // Blighted Barbs: a Curse's effect, by the Impales told.
    // Despair lowers Chaos Resistance: the poison's damage.
    let poison = |s: &StepNumbers| {
        let a = s.ailments.iter().find(|a| a.kind == "Poison");
        a.expect("Viper Strike poisons").each_dps
    };
    calc.edit(
        &Change::AddGem {
            group: 0,
            name: "Despair".into(),
            replace: None,
        },
        None,
    )
    .unwrap();
    let mut run = |text: &str| {
        calc.edit(
            &Change::CustomMods {
                groups: vec![CustomModGroup {
                    title: "Passives".into(),
                    enabled: true,
                    text: text.into(),
                }],
            },
            None,
        )
        .unwrap();
        let info = calc.config(None).unwrap();
        assert_eq!(info.custom_mods[0].unread().count(), 0);
        let at = info.build.skill_named("Viper Strike").unwrap();
        let told = |n: i64| Settings::from([(IMPALES_ON_ENEMY.to_owned(), json!(n))]);
        let ask = StepAsk {
            group: at.group,
            active: at.active,
            part: None,
            variants: vec![told(0), told(10), told(20)],
        };
        let a = calc.rotation(&[ask], None, None).unwrap();
        a.steps[0].variants.iter().map(poison).collect::<Vec<_>>()
    };
    let without = run("30% increased Area of Effect of Curses");
    let with =
        run("2% increased Magnitude of Curses you inflict on targets per Impale on them up to 20%");
    println!("poison with 0, 10 and 20 Impales: {without:?} {with:?}");
    assert!((without[0] - without[2]).abs() < 1e-6);
    assert!(with[1] > with[0] * 1.001, "10 Impales strengthen the Curse");
    assert!((with[2] - with[1]).abs() < 1e-6, "20% at most");
}

/// Perfect Crime (Ches, 2026-12-26): "20% of Damage from Hits is taken
/// from your nearest Shade's Life before you" was unread. The Shade's Life
/// comes from its own Scapegoat, grown to the character's level, and takes
/// a fifth of each Hit until it runs out; a weaker Shade, or one typed in,
/// takes less.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn perfect_crimes_shade_takes_part_of_each_hit() {
    use super::audit_optimizer::{Player, of_class};
    let shadow = |off: &[&str]| {
        set_patches_off(&off.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let name = ["Shadow", "Infiltrator", "Shadow2"];
        Player::new(|x: String| of_class(&x, name, [4, 2], "nodes=\"\">"))
    };
    let hit = |p: &mut Player| p.number("PhysicalMaximumHitTaken");
    let set = |p: &mut Player, life: Option<f64>| {
        p.does(&Change::Config {
            var: "TotalRadianceSentinelLife".into(),
            value: life.map(|n| json!(n)),
        });
    };
    let mut p = shadow(&[]);
    let without = hit(&mut p);
    assert_eq!(p.number("TotalRadianceSentinelLife"), 0.0);
    p.takes("Perfect Crime");
    let life = p.number("TotalRadianceSentinelLife");
    let with = hit(&mut p);
    println!("Shade's Life {life}, biggest hit {without} -> {with}");
    // Level 90: just under the 1,586 of the skill's level for 90.5.
    assert!((1570.0..1586.0).contains(&life), "{life}");
    // A fifth of the hit is the Shade's.
    assert!((with / without - 1.0 / 0.8).abs() < 0.03);
    // A second skill that makes Shades never raises it: the weakest counts.
    p.uses("Shroud", &[]);
    let weaker = p.number("TotalRadianceSentinelLife");
    println!("with Shroud's Shade too: {weaker}");
    assert!(weaker > 0.0 && weaker <= life);
    // Typed in: none up; then one that dies to a small part of the hit.
    set(&mut p, Some(0.0));
    assert!((hit(&mut p) / without - 1.0).abs() < 1e-3);
    set(&mut p, Some(50.0));
    let small = hit(&mut p);
    assert!((small - without - 50.0).abs() < 5.0, "{without} {small}");
    // The patch off: unread, as PoB has it.
    let mut p = shadow(&["perfect_crime"]);
    let without = hit(&mut p);
    p.takes("Perfect Crime");
    assert!((hit(&mut p) - without).abs() < 1.0);
    set_patches_off(&[]);
}

/// Belmund's Bane (Ches, 2026-12-26: "worth modeling to see"): "Hits with
/// this Weapon Impale 5 times", and, by the game's own rule, "Hits that can
/// inflict Impale cannot Extract Impale". So with a shield beside it every
/// strike Impales and none Extracts; with another dagger beside it, that
/// one's hit Extracts.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn belmunds_bane_impales_with_every_hit_and_extracts_with_none() {
    use pricer_core::rotation::{Settings, StepAsk, StepNumbers};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let bane = "Rarity: UNIQUE\nBelmund's Bane\nWinged Dagger\n--------\nItem Level: 80\n--------\n\
                250% increased Physical Damage\n+6% to Critical Hit Chance\n\
                Hits with this Weapon Impale 5 times\n";
    let plain = "Rarity: NORMAL\nGlass Shank\n--------\nItem Level: 80\n";
    let used = |skill: &str, main: &str, off: &str| -> StepNumbers {
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&build).unwrap();
        for (slot, item) in [("Weapon 1", main), ("Weapon 2", off)] {
            calc.edit(
                &Change::Equip {
                    slot: slot.into(),
                    item: item.into(),
                },
                None,
            )
            .unwrap();
        }
        let added = Change::AddGem {
            group: 0,
            name: "Viper Strike".into(),
            replace: None,
        };
        let build = calc.edit(&added, None).unwrap().build;
        let at = build.skill_named(skill).unwrap();
        let ask = StepAsk {
            group: at.group,
            active: at.active,
            part: None,
            variants: vec![Settings::new()],
        };
        let a = calc.rotation(&[ask], None, None).unwrap();
        a.steps[0].variants[0].clone()
    };
    let strike = |main: &str, off: &str| used("Viper Strike", main, off);
    let shield = "Rarity: NORMAL\nSplintered Tower Shield\n--------\nItem Level: 80\n";
    let n = strike(bane, shield);
    let i = n.impales.clone().expect("Belmund's Bane Impales");
    println!("with a shield: {i:?}, hit {:?}", n.hit);
    assert!(
        i.per_use > 3.0 && i.per_use <= 5.0,
        "5 for each hit that lands"
    );
    assert!(!n.attack_hit && n.extracts.is_none(), "and takes none off");
    // Both hands strike at once: one Impales, the other Extracts.
    let both = strike(bane, plain);
    println!(
        "with a plain dagger: {:?} {:?}",
        both.impales, both.extracts
    );
    let b = both.impales.expect("still Impales");
    assert!(both.attack_hit);
    assert!(b.per_use > 2.0 && b.per_use <= 5.0);
    // Without it nothing Impales.
    let none = strike(plain, shield);
    assert!(none.impales.is_none() && none.attack_hit);
    // The storm of the skill it grants "cannot Impale", so its hits are
    // the ones that Extract. Its own numbers are the game's: a hit every
    // 0.33 s for 12 s, two at most, 50% longer from Stealth.
    let granted = bane.replace(
        "250% increased",
        "Grants Skill: Level 20 Batwing Brume\n250% increased",
    );
    let bats = used("Batwing Brume", &granted, shield);
    println!("the bats: {bats:?}");
    let storm = bats.storm.expect("a storm left behind");
    assert!((storm.every - 0.33).abs() < 0.01, "{storm:?}");
    assert!(storm.seconds >= 12.0 && storm.limit == 2.0, "{storm:?}");
    assert_eq!(storm.from_stealth, 0.5);
    assert!(bats.attack_hit && bats.impales.is_none());
    assert!(bats.use_time.is_some_and(|t| t > 0.3 && t < 3.0));
    // PoB rounds a cooldown up to a server tick (4.026).
    assert!(bats.cooldown.is_some_and(|c| (c - 4.0).abs() < 0.05));
}
