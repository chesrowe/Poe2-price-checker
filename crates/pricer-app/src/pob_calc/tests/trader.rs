//! The Trader's searches and scores, against a clone of Path of Building.

use super::*;

/// One weapon set searched, its skill locked to weapon set 2 (a
/// Duelist's Cyclone): set 2's weapon is the one that counts, so the
/// unique weapons are tried in set 2's slots. The search tried them
/// in set 1's (which can't change set 2's skill) and never in set 2's.
#[test]
#[ignore]
fn a_skill_locked_to_weapon_set_2_gets_set_2s_weapons_searched() {
    use pricer_core::optimize::OptimizeRequest;
    use pricer_core::pob::Change;
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = set_locked_fixture(cache.path());
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    let b = calc.load(&build).unwrap().clone();
    let hv = b.skill_named("High Velocity Rounds");
    let ask = OptimizeRequest {
        gems: false,
        items: true,
        rares: false,
        anoints: false,
        jewels: false,
        socketables: false,
        flasks: false,
        points: 0,
        respec: 0,
        keep: 0.0,
        ..OptimizeRequest::default()
    };
    let info = calc.optimize(&ask, hv, &mut |_| {}).unwrap();
    for m in &info.moves {
        println!("{:<10} {:<60} {}", m.kind, m.text, m.gain);
    }
    let slots: Vec<String> = info
        .changes()
        .iter()
        .filter_map(|c| match c {
            Change::AddItem { slot, .. } => slot.clone(),
            Change::Wear { slot, .. } => Some(slot.clone()),
            _ => None,
        })
        .collect();
    assert!(
        slots.iter().any(|s| s == "Weapon 1 Swap"),
        "no weapon for set 2: {slots:?}"
    );
    assert!(
        !slots.iter().any(|s| s == "Weapon 1" || s == "Weapon 2"),
        "set 1's weapons don't count for set 2's skill: {slots:?}"
    );
    // Put in as edits, set 2's weapon is set 2's: the skill gains by
    // it. (Not checked to the digit: the weapon the fixture's search
    // picks, Penance, grants a skill of its own, which PoB makes a
    // skill group of only once the item is really worn, so the edited
    // build comes out a little above the search's try. That is PoB's
    // calculator, and the same in weapon set 1.)
    let start = calc.optimize_facts(hv).unwrap().build.dps.unwrap();
    let mut last = None;
    for change in info.changes() {
        last = Some(calc.edit(&change, hv).unwrap());
    }
    let planned = last.unwrap().build.dps.unwrap();
    let after = info.after.as_ref().unwrap().dps.unwrap();
    assert!(
        after > start && planned >= after * 0.999,
        "{start} -> {after}, edited {planned}"
    );
}

/// The Trader on weapon set II (Ches, 2026-12-21: a build with other
/// weapons on each set must let one pick the set): set II's weapon
/// slots are listed, PoB's numbers are worked out in set II, a search
/// for its weapon slot is made, and afterwards the build is back on
/// the set it had in use (the helper keeps the build between asks).
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_trades_in_another_weapon_set() {
    use pricer_core::trader::{Augments, SearchOptions};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, cache.path()).unwrap();
    calc.load(&build).unwrap();
    let slots =
        |info: &TraderInfo| -> Vec<String> { info.slots.iter().map(|s| s.slot.clone()).collect() };
    let one = calc.trader(None, None).unwrap();
    assert!(
        slots(&one).contains(&"Weapon 1".to_owned()),
        "{:?}",
        slots(&one)
    );
    assert_eq!(one.weapon_set_in_use, Some(1));
    assert!(one.weapon_sets.unwrap_or(0) >= 2, "{:?}", one.weapon_sets);
    let two = calc.trader(None, Some(2)).unwrap();
    eprintln!("set II: {:?}, worked in {:?}", slots(&two), two.weapon_set);
    assert!(
        !slots(&two).contains(&"Weapon 1".to_owned()),
        "{:?}",
        slots(&two)
    );
    assert!(
        slots(&two).contains(&"Weapon 1 Swap".to_owned()),
        "{:?}",
        slots(&two)
    );
    assert!(slots(&two).contains(&"Helmet".to_owned()));
    assert_eq!(two.weapon_set, Some(2));
    let options = SearchOptions {
        status: "securable".into(),
        weights: pricer_core::trader::default_weights(),
        corrupted: false,
        mirrored: false,
        augments: Augments::Remove,
        max_price: None,
        max_price_type: None,
        max_level: None,
        weapon_set: Some(2),
        rotation: None,
        jewel: None,
        kind: None,
    };
    let query = calc
        .trade_query("Weapon 1 Swap", &options, None, None)
        .unwrap();
    assert_eq!(query["stats"][0]["type"], "weight", "{query}");
    // Put back: set I's slots again.
    let again = calc.trader(None, None).unwrap();
    assert_eq!(slots(&again), slots(&one));
    assert_eq!(again.weapon_set, one.weapon_set);
}

/// Bucklers are Shields to PoB up to 0.27 (its bases' type), but a category of
/// their own on the trade site: a worn buckler was searched for among
/// the shields, where the site lists none (2026-12-24, from Ches's "I
/// wonder if I should expand to focus' and other offhands?").
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_worn_buckler_is_searched_among_the_bucklers() {
    let options = crate::trader::options(&pricer_core::Config::default(), None);
    for (worn, wanted) in [(A_SHIELD, "armour.shield"), (A_BUCKLER, "armour.buckler")] {
        let (mut calc, _cache) = one_handed(Some(worn));
        let query = calc.trade_query("Weapon 2", &options, None, None).unwrap();
        assert_eq!(category(&query), wanted);
    }
}

/// The off-hand's other kinds: which it can hold, a search for each in
/// its own category with mods that kind has, and a listing scored there.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn an_off_hand_is_searched_for_other_kinds() {
    let options = |kind: Option<&str>| pricer_core::trader::SearchOptions {
        kind: kind.map(str::to_owned),
        max_level: Some(90),
        ..crate::trader::options(&pricer_core::Config::default(), None)
    };
    let (mut calc, _cache) = one_handed(Some(A_SHIELD));
    let info = calc.trader(None, None).unwrap();
    let hand = |info: &TraderInfo, slot: &str| {
        info.slots
            .iter()
            .find(|s| s.slot == slot)
            .and_then(|s| s.hand.clone())
    };
    let held = hand(&info, "Weapon 2").expect("an off-hand");
    assert_eq!(held.worn, "Shield");
    assert_eq!(held.every, ["Shield", "Buckler", "Focus", "Sceptre"]);
    assert!(held.kinds.iter().any(|k| k == "Dagger"), "{held:?}");
    assert!(!held.kinds.iter().any(|k| k == "Quiver"), "{held:?}");
    // The main hand keeps to the kind the build's skills use.
    assert_eq!(hand(&info, "Weapon 1"), None);
    let before = calc.build_code().unwrap();
    let mut mods = |kind| -> (String, f64, Vec<String>) {
        let q = calc
            .trade_query("Weapon 2", &options(kind), None, None)
            .unwrap();
        let ids = q["stats"][0]["filters"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["id"].as_str().unwrap().to_owned())
            .collect();
        (
            category(&q).to_owned(),
            pricer_core::trader::min_weight(&q),
            ids,
        )
    };
    let (worn, _, _) = mods(None);
    assert_eq!(worn, "armour.shield");
    assert_eq!(mods(Some("Buckler")).0, "armour.buckler");
    let (focus, min, ids) = mods(Some("Focus"));
    assert_eq!(focus, "armour.focus");
    assert!(ids.len() > 3, "{ids:?}");
    // Something has to be beaten: the worn shield's 60 life and block.
    assert!(min > 0.0, "{min}");
    assert_eq!(mods(Some("Sceptre")).0, "weapon.sceptre");
    // The stand-in item isn't left in the build.
    assert_eq!(calc.build_code().unwrap(), before);
    let err = calc
        .trade_query("Weapon 2", &options(Some("Quiver")), None, None)
        .unwrap_err();
    assert!(err.to_string().contains("Quiver"), "{err}");
    let focus = "Rarity: RARE\nMind Song\nTwig Focus\nImplicits: 0\n+90 to maximum Life";
    let scores = calc
        .trade_score("Weapon 2", &[focus.into()], &options(None), None, None)
        .unwrap();
    assert!(
        scores[0].error.is_none() && scores[0].score.is_some(),
        "{scores:?}"
    );
    // Nothing worn: the first kind it can hold, not a wand's mods.
    let (mut calc, _cache) = one_handed(None);
    let info = calc.trader(None, None).unwrap();
    assert_eq!(hand(&info, "Weapon 2").unwrap().worn, "Shield");
    let q = calc
        .trade_query("Weapon 2", &options(None), None, None)
        .unwrap();
    assert_eq!(category(&q), "armour.shield");
}

/// A search weighs the ordinary mods of what it looks for. PoB
/// 0.28.0's Trader lost every one a shield can have, and most of a
/// quarterstaff's, when it split up its kinds (2026-12-24): a search
/// for a shield was made of runes alone. The app puts them back
/// (driver.lua, hands.restore_trade_mods), and leaves 0.27's be.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn shields_and_quarterstaves_are_searched_by_their_own_mods() {
    // The explicit mods a search weighs, by trade id.
    let weighed = |slot: &str, main: Option<SkillAt>, calc: &mut Calc| {
        let options = pricer_core::trader::SearchOptions {
            max_level: Some(90),
            ..crate::trader::options(&pricer_core::Config::default(), None)
        };
        let q = calc.trade_query(slot, &options, main, None).unwrap();
        let ids: Vec<String> = q["stats"][0]["filters"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|f| f["id"].as_str())
            .filter(|id| id.starts_with("explicit."))
            .map(str::to_owned)
            .collect();
        (category(&q).to_owned(), ids)
    };
    // "+# to maximum Life", which each of these can have.
    const LIFE: &str = "explicit.stat_3299347043";
    for (worn, wanted) in [
        (A_SHIELD, "armour.shield"),
        (
            "Rarity: RARE\nDoom Ward\nHardwood Targe\nImplicits: 0\n+10 to maximum Life",
            "armour.shield",
        ),
        (A_BUCKLER, "armour.buckler"),
    ] {
        let (mut calc, _cache) = one_handed(Some(worn));
        let (found, ids) = weighed("Weapon 2", None, &mut calc);
        println!("{wanted}: {ids:?}");
        assert_eq!(found, wanted);
        assert!(ids.iter().any(|id| id == LIFE), "{wanted}: {ids:?}");
        assert!(ids.len() > 5, "{wanted}: {ids:?}");
    }
    let (mut calc, _cache) = one_handed(None);
    // For a skill used with one, or no weapon mod is worth a thing.
    for slot in ["Weapon 1", "Weapon 1 Swap"] {
        let item = "Rarity: RARE\nGale Song\nWrapped Quarterstaff\nImplicits: 0\nAdds 5 to 9 Physical Damage";
        calc.edit(
            &Change::Equip {
                slot: slot.into(),
                item: item.into(),
            },
            None,
        )
        .unwrap();
    }
    let strike = Change::AddGem {
        group: 0,
        name: "Falling Thunder".into(),
        replace: None,
    };
    let build = calc.edit(&strike, None).unwrap().build;
    let at = build.skill_named("Falling Thunder").unwrap();
    let main = SkillAt {
        group: at.group,
        active: at.active,
    };
    let (found, ids) = weighed("Weapon 1", Some(main), &mut calc);
    println!("quarterstaff: {ids:?}");
    assert_eq!(found, "weapon.warstaff");
    // "#% increased Attack Speed" and "Adds # to # Physical Damage"
    // (a weapon's own).
    for id in ["explicit.stat_210067635", "explicit.stat_1940865751"] {
        assert!(ids.iter().any(|i| i == id), "{id}: {ids:?}");
    }
}

/// The item editor's essences: the game's name for the kind
/// ("Warstaff", "TowerShield") is neither PoB 0.27's nor 0.28's.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn shields_and_quarterstaves_take_essences() {
    let (mut calc, _cache) = one_handed(None);
    for base in [
        "Splintered Tower Shield",
        "Hardwood Targe",
        "Leather Buckler",
        "Wrapped Quarterstaff",
        "Ashen Staff",
    ] {
        let item = format!("Rarity: RARE\nDoom Ward\n{base}\nImplicits: 0");
        let mods = calc.item_mods(&item).unwrap();
        let essence = mods.sources.iter().find(|s| s.id == "ESSENCE");
        let first = essence.map(|s| s.mods[0].id.clone());
        let first = first.unwrap_or_else(|| panic!("{base}: no essences"));
        calc.item_add_mod(&item, "ESSENCE", &first).unwrap();
    }
}

/// The Trader's uniques (Ches, 2026-12-24), on PoB's own source: the
/// ones that gain most in the slot, best first, and none left in the
/// build; for an off-hand, of the kinds asked; none too dear or above
/// the character.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn the_uniques_that_help_a_slot_most_are_picked() {
    let options = |max_level| pricer_core::trader::SearchOptions {
        max_level,
        ..crate::trader::options(&pricer_core::Config::default(), None)
    };
    let (mut calc, _cache) = one_handed(Some(A_SHIELD));
    let before = calc.build_code().unwrap();
    let mut picks = |slot: &str, kinds: &[&str], skip: &[String], level| {
        let kinds: Vec<String> = kinds.iter().map(|k| (*k).to_owned()).collect();
        let picks = calc
            .trade_uniques(slot, &kinds, skip, &options(level), None, None)
            .unwrap();
        eprintln!("{slot} {kinds:?} {level:?}: {picks:?}");
        picks
    };
    for slot in ["Ring 1", "Helmet", "Body Armour", "Belt"] {
        let best = picks(slot, &[], &[], None);
        assert_eq!(best.len(), pricer_core::trader::UNIQUES_LOOKED_UP, "{slot}");
        assert!(best.is_sorted_by(|a, b| a.score >= b.score), "{best:?}");
        assert!(best.iter().all(|u| u.score > 0.0 && !u.base.is_empty()));
        // Too dear: the next best moves up.
        let without = picks(slot, &[], &[best[0].name.clone()], None);
        assert_eq!(without[0].name, best[1].name);
    }
    // A level 1 character can wear next to none of them.
    let low = picks("Body Armour", &[], &[], Some(1));
    let any = picks("Body Armour", &[], &[], None);
    assert_ne!(low, any);
    // An off-hand's: the kind worn, or those asked.
    let shields = picks("Weapon 2", &[], &[], None);
    assert_eq!(shields, picks("Weapon 2", &["Shield"], &[], None));
    assert_eq!(calc.build_code().unwrap(), before);
    // Nothing worn: no kind to go by, so only the kinds asked. (Beside
    // the shield no unique focus gains anything.)
    let (mut calc, _cache) = one_handed(None);
    let mut picks = |kinds: &[String]| {
        calc.trade_uniques("Weapon 2", kinds, &[], &options(None), None, None)
            .unwrap()
    };
    assert_eq!(picks(&[]), []);
    let foci = picks(&["Focus".to_owned()]);
    assert!(!foci.is_empty());
    assert!(foci.iter().all(|u| u.base.ends_with("Focus")), "{foci:?}");
}

/// The Trader's jewel sockets (Ches, 2026-12-23), on PoB's own source:
/// an allocated socket is listed with the kinds it takes and which one
/// it is, each kind makes a search of its own (its mods, or the unique
/// by name), a listing is scored in the socket, and "Put in build"
/// puts it there. An item's own jewel socket (a weapon's, which PoB's
/// Trader takes for the weapon) is searched for jewels too.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_trades_for_jewels() {
    use pricer_core::trader::{Augments, JewelKind, SearchOptions};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let cache = tempfile::tempdir().unwrap();
    let mut calc = Calc::start(&pob, cache.path()).unwrap();
    calc.load(&build).unwrap();
    let sockets = |info: &TraderInfo| -> Vec<pricer_core::trader::TraderSlot> {
        info.slots
            .iter()
            .filter(|s| s.jewel.is_some())
            .cloned()
            .collect()
    };
    // No socket allocated: none listed.
    assert_eq!(sockets(&calc.trader(None, None).unwrap()), vec![]);
    calc.edit(
        &Change::Alloc {
            node: 60735,
            attribute: None,
            weapon_set: None,
        },
        None,
    )
    .unwrap();
    let listed = sockets(&calc.trader(None, None).unwrap());
    eprintln!("{listed:#?}");
    assert_eq!(listed.len(), 1);
    let jewel = listed[0].jewel.clone().unwrap();
    assert_eq!(listed[0].slot, "Jewel 60735");
    assert_eq!(listed[0].name(), "Jewel 1");
    assert_eq!(jewel.kinds, JewelKind::ALL);
    assert!(jewel.near.is_some_and(|n| !n.is_empty()));
    let options = |kind: JewelKind| SearchOptions {
        status: "securable".into(),
        weights: pricer_core::trader::default_weights(),
        corrupted: true,
        mirrored: false,
        augments: Augments::CopyCurrent,
        max_price: None,
        max_price_type: None,
        max_level: None,
        weapon_set: None,
        rotation: None,
        jewel: Some(kind),
        kind: None,
    };
    let mods = |q: &Value| -> Vec<String> {
        q["stats"][0]["filters"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["id"].as_str().unwrap().to_owned())
            .collect()
    };
    let category = "/filters/type_filters/filters/category/option";
    let mut asked = std::collections::HashMap::new();
    for kind in JewelKind::ALL {
        let started = std::time::Instant::now();
        // What a unique adds may be nothing to the fixture's build:
        // then PoB says it found no mods, not a search of nothing.
        match calc.trade_query("Jewel 60735", &options(kind), None, None) {
            Ok(q) => {
                eprintln!(
                    "{kind:?}: {} mods in {:.1}s, min {}",
                    mods(&q).len(),
                    started.elapsed().as_secs_f64(),
                    q["stats"][0]["value"]["min"]
                );
                match kind {
                    JewelKind::Regular | JewelKind::TimeLost => {
                        assert_eq!(q.pointer(category), Some(&json!("jewel")), "{q}");
                    }
                    _ => assert_eq!(q["name"], kind.label(), "{q}"),
                }
                asked.insert(kind.label(), mods(&q));
            }
            Err(e) => {
                eprintln!("{kind:?}: {e:#}");
                assert!(!matches!(
                    kind,
                    JewelKind::Regular | JewelKind::Megalomaniac
                ));
                assert!(e.to_string().contains("helps the build"), "{e:#}");
            }
        }
    }
    if let Some(lost) = asked.get("Time-Lost") {
        assert_ne!(&asked["Regular"], lost);
    }
    // Scored in the socket, and put in it.
    let ruby = |line: &str| {
        format!("Rarity: RARE\nTest Spark\nRuby\n--------\nItem Level: 80\n--------\n{line}\n")
    };
    let good = ruby("20% increased Projectile Damage");
    let scores = calc
        .trade_score(
            "Jewel 60735",
            &[good.clone(), ruby("10% increased Light Radius")],
            &options(JewelKind::Regular),
            None,
            None,
        )
        .unwrap();
    eprintln!("{scores:#?}");
    assert!(scores.iter().all(|s| s.error.is_none()), "{scores:?}");
    assert!(scores[0].score > scores[1].score, "{scores:?}");
    // A Megalomaniac's notables aren't weighed up by what the jewel
    // worn already gives. Weights are shares of the build's numbers, so
    // a better build makes them all smaller; what must stay is how the
    // least of them compares with the best (PoB's own way added the
    // worn jewel's worth to each, which brings them together).
    let spread = |c: &mut Calc| {
        let q = c
            .trade_query("Jewel 60735", &options(JewelKind::Megalomaniac), None, None)
            .unwrap();
        let weights = q["stats"][0]["filters"].as_array().unwrap().clone();
        let of = |i: usize| weights[i]["value"]["weight"].as_f64().unwrap();
        of(weights.len() - 1) / of(0)
    };
    let empty = spread(&mut calc);
    calc.edit(
        &Change::Equip {
            slot: "Jewel 60735".into(),
            item: ruby("200% increased Projectile Damage"),
        },
        None,
    )
    .unwrap();
    let worn = spread(&mut calc);
    eprintln!("least / best notable: {empty} with the socket empty, {worn} with a jewel in");
    assert!((worn - empty).abs() < 0.1, "{empty} {worn}");
    let listed = sockets(&calc.trader(None, None).unwrap());
    assert!(listed[0].item.as_deref().unwrap().contains("Test Spark"));

    // A weapon with a jewel socket of its own (weapon set I asked for:
    // the Trader opens on the main skill's set, and this bow isn't it).
    calc.edit(
        &Change::Equip {
            slot: "Weapon 1".into(),
            item: "Rarity: RARE\nTest Bow\nCrude Bow\nItem Level: 80\nSockets: J\n\
                   Implicits: 0\n"
                .into(),
        },
        None,
    )
    .unwrap();
    let info = calc.trader(None, Some(1)).unwrap();
    let inside = sockets(&info)
        .into_iter()
        .find(|s| s.slot.starts_with("Weapon 1 Jewel Socket"));
    eprintln!("{inside:?}");
    let inside = inside.expect("the bow's jewel socket");
    assert_eq!(inside.jewel.unwrap().kinds, [JewelKind::Regular]);
    let in_set_one = |kind| SearchOptions {
        weapon_set: Some(1),
        ..options(kind)
    };
    let q = calc
        .trade_query(&inside.slot, &in_set_one(JewelKind::Regular), None, None)
        .unwrap();
    assert_eq!(q.pointer(category), Some(&json!("jewel")), "{q}");
    let e = calc
        .trade_query(&inside.slot, &in_set_one(JewelKind::TimeLost), None, None)
        .unwrap_err();
    assert!(e.to_string().contains("doesn't take"), "{e:#}");
}

/// The Trader with the main skill kept to weapon set II while the build
/// is on set I (Ches, 2026-12-23, a Duelist's Cyclone: "no skill of the
/// build can be used in set I: numbers are for set II"). It opens on
/// the skill's own set, with that set's weapons; set I picked by hand
/// takes a skill that can be used there; both say which set the build
/// keeps the skill to. Set I used to list set I's weapons with set
/// II's numbers. Afterwards the build is on set I again.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_trades_with_a_skill_kept_to_the_other_set() {
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = set_locked_fixture(cache.path());
    let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
    let hv = calc
        .load(&build)
        .unwrap()
        .skill_named("High Velocity Rounds");
    assert!(hv.is_some());
    let weapon = |info: &TraderInfo| {
        info.slots
            .iter()
            .find(|s| s.slot.starts_with("Weapon 1"))
            .map(|s| s.slot.clone())
    };
    for _ in 0..2 {
        // Twice: the first ask must leave the build as it was.
        let opened = calc.trader(hv, None).unwrap();
        assert_eq!(opened.weapon_set_in_use, Some(1));
        assert_eq!(opened.weapon_set, Some(2));
        assert_eq!(weapon(&opened).as_deref(), Some("Weapon 1 Swap"));
        assert_eq!(opened.build.main_name(), Some("High Velocity Rounds"));
        let kept = opened.skill_sets.as_ref().unwrap();
        assert_eq!(
            (kept.skill.as_str(), &kept.sets[..]),
            ("High Velocity Rounds", &[2][..])
        );
        let one = calc.trader(hv, Some(1)).unwrap();
        assert_eq!(one.weapon_set, Some(1), "worked out in the set picked");
        assert_eq!(weapon(&one).as_deref(), Some("Weapon 1"));
        // The skill only set I has: the crossbow's own attack.
        assert_eq!(one.build.main_name(), Some("Crossbow Shot"));
        assert_eq!(one.skill_sets, opened.skill_sets);
    }
    // A skill used in both sets has nothing to say.
    let frag = calc
        .build
        .as_ref()
        .unwrap()
        .skill_named("Fragmentation Rounds");
    assert_eq!(calc.trader(frag, None).unwrap().skill_sets, None);
}

/// The Trader by the skill rotation's DPS (Ches, 2026-12-21: "give you
/// the option to search by skill rotation dps"): with "RotationDPS" in
/// the weights, PoB's own Trader weighs the slot's mods and scores the
/// listings by the rotation the app plays out for each calculation. A
/// ring adding attack damage raises the rotation (Viper Strike on a
/// dagger) and says so in its lines; a ring of life doesn't; asked
/// without a rotation, the search is refused with what to do.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_trades_by_the_rotations_dps() {
    use pricer_core::rotation::{Rotation, Step};
    use pricer_core::trader::{Augments, ROTATION_STAT, SearchOptions, StatWeight};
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
    let main = Some(strike);
    let rotation = Rotation {
        steps: vec![Step::new("Viper Strike")],
        ..Rotation::default()
    };
    let options = SearchOptions {
        status: "securable".into(),
        weights: vec![StatWeight {
            stat: ROTATION_STAT.into(),
            weight: 1.0,
        }],
        corrupted: false,
        mirrored: false,
        augments: Augments::Remove,
        max_price: None,
        max_price_type: None,
        max_level: None,
        weapon_set: None,
        rotation: None,
        jewel: None,
        kind: None,
    };
    // No rotation: refused, saying where to make one.
    let e = calc
        .trade_query("Ring 1", &options, main, None)
        .unwrap_err()
        .to_string();
    assert!(e.contains("Skill rotation window"), "{e}");
    // PoB's search, weighted by the rotation.
    let started = std::time::Instant::now();
    let query = calc
        .trade_query("Ring 1", &options, main, Some(&rotation))
        .unwrap();
    let filters = query["stats"][0]["filters"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    eprintln!(
        "{} mods weighed in {:.1}s",
        filters.len(),
        started.elapsed().as_secs_f64()
    );
    assert_eq!(query["stats"][0]["type"], "weight", "{query}");
    assert!(!filters.is_empty(), "{query}");
    // The listings, scored by it.
    let attack = "Rarity: RARE\nTest Loop\nRuby Ring\n--------\nItem Level: 80\n--------\n\
                  Adds 10 to 20 Physical Damage to Attacks\n";
    let life = "Rarity: RARE\nTest Band\nRuby Ring\n--------\nItem Level: 80\n--------\n\
                +50 to maximum Life\n";
    let scores = calc
        .trade_score(
            "Ring 1",
            &[attack.to_owned(), life.to_owned()],
            &options,
            main,
            Some(&rotation),
        )
        .unwrap();
    eprintln!("{scores:#?}");
    let (a, l) = (&scores[0], &scores[1]);
    assert!(a.error.is_none() && l.error.is_none(), "{scores:?}");
    let gain = |s: &Score| {
        s.details
            .iter()
            .find(|d| d.stat == ROTATION_STAT)
            .map(|d| d.change)
            .expect("the rotation's change")
    };
    assert!(gain(a) > 1.0, "{a:?}");
    assert!(gain(l).abs() < 0.5, "{l:?}");
    assert!(gain(a) > gain(l));
    assert!(
        a.lines
            .iter()
            .any(|x| x.text.contains("Skill rotation DPS") && x.good),
        "{:?}",
        a.lines
    );
    // Really worn (the upgrade watch), it gains what its score said, by the
    // rotation and by PoB's own stats; taken off again, nothing.
    let both = SearchOptions {
        weights: [
            options.weights.clone(),
            pricer_core::trader::default_weights(),
        ]
        .concat(),
        ..options.clone()
    };
    let scored = calc
        .trade_score("Ring 1", &[attack.to_owned()], &both, main, Some(&rotation))
        .unwrap()[0]
        .score
        .unwrap();
    calc.trade_worn_mark(&both, main, Some(&rotation)).unwrap();
    calc.edit(
        &Change::Equip {
            slot: "Ring 1".into(),
            item: attack.to_owned(),
        },
        main,
    )
    .unwrap();
    let on = calc.trade_worn(&both, main, Some(&rotation)).unwrap();
    assert!((on.score.unwrap() - scored).abs() < 0.5, "{scored} {on:?}");
    assert_eq!(on.details.len(), 3, "{on:?}");
    assert_eq!(on.speed_before, on.speed);
    calc.undo(main).unwrap();
    let off = calc.trade_worn(&both, main, Some(&rotation)).unwrap();
    assert!(off.score.unwrap().abs() < 0.01, "{off:?}");
    // The helper is still in step: PoB's own weights work after.
    let plain = SearchOptions {
        weights: pricer_core::trader::default_weights(),
        ..options
    };
    calc.trade_query("Ring 1", &plain, main, None).unwrap();
    // A jewel socket by the rotation: Megalomaniac's notables are
    // worked out by allocating each, which the rotation must play out
    // too, not only an item put in a slot.
    calc.edit(
        &Change::Alloc {
            node: 60735,
            attribute: None,
            weapon_set: None,
        },
        None,
    )
    .unwrap();
    use pricer_core::trader::JewelKind;
    for kind in [JewelKind::Regular, JewelKind::Megalomaniac] {
        let by_rotation = SearchOptions {
            weights: vec![StatWeight {
                stat: ROTATION_STAT.into(),
                weight: 1.0,
            }],
            jewel: Some(kind),
            ..plain.clone()
        };
        let started = std::time::Instant::now();
        let q = calc
            .trade_query("Jewel 60735", &by_rotation, main, Some(&rotation))
            .unwrap();
        let filters = q["stats"][0]["filters"].as_array().map_or(0, Vec::len);
        eprintln!(
            "{kind:?} by the rotation: {filters} mods in {:.1}s",
            started.elapsed().as_secs_f64()
        );
        assert!(filters > 0, "{q}");
    }
}

/// An item that can't be worn where asked is refused whole. Audit: it
/// was added to the build's items first, so the refused edit still
/// left a stray item behind (and no undo step for it).
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn a_copy_of_pobs_source_adds_nothing_when_the_item_cant_be_worn_there() {
    use pricer_core::pob::{Change, NewItem};
    let dir = std::env::var("POE2_PRICER_POB_DIR")
        .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
    let pob = find(&dir).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
    let mut calc = Calc::start(&pob, cache.path()).unwrap();
    calc.load(&build).unwrap();
    let before = calc.items(None).unwrap();
    let amulet = "Rarity: RARE\nDoom Charm\nCrimson Amulet\n--------\nItem Level: 80\n--------\n+50 to maximum Life\n";
    let refused = calc.edit(
        &Change::AddItem {
            item: NewItem::Text {
                item: amulet.into(),
            },
            wear: true,
            slot: Some("Helmet".into()),
            active: false,
        },
        None,
    );
    assert!(refused.is_err(), "{refused:?}");
    let after = calc.items(None).unwrap();
    assert_eq!(after.items.len(), before.items.len(), "no stray item");
    assert_eq!(after.edits, before.edits, "no edit made");
}
