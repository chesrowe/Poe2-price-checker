//! Hand-picked mod lines and the trade stats they must match (the spec's
//! table test). Ids come from the vendored EE2 data.

use pricer_core::matching::match_item;
use pricer_core::parse;

/// (mod header or kind mark, line(s), expected ids, expected value)
const TABLE: &[(&str, &str, &[&str], Option<f64>)] = &[
    // plain explicit stats
    (
        "{ Prefix Modifier \"a\" }",
        "+161(150-174) to maximum Life",
        &["explicit.stat_3299347043"],
        Some(161.0),
    ),
    (
        "{ Prefix Modifier \"a\" }",
        "+90(90-104) to maximum Mana",
        &["explicit.stat_1050105434"],
        Some(90.0),
    ),
    (
        "{ Suffix Modifier \"a\" }",
        "+32(31-35)% to Fire Resistance",
        &["explicit.stat_3372524247"],
        Some(32.0),
    ),
    (
        "{ Suffix Modifier \"a\" }",
        "+15(11-15)% to Cold Resistance",
        &["explicit.stat_4220027924"],
        Some(15.0),
    ),
    (
        "{ Suffix Modifier \"a\" }",
        "+26(20-30)% to Lightning Resistance",
        &["explicit.stat_1671376347"],
        Some(26.0),
    ),
    (
        "{ Suffix Modifier \"a\" }",
        "+33(31-33) to Strength",
        &["explicit.stat_4080418644"],
        Some(33.0),
    ),
    (
        "{ Suffix Modifier \"a\" }",
        "+45(40-60) to Dexterity",
        &["explicit.stat_3261801346"],
        Some(45.0),
    ),
    (
        "{ Suffix Modifier \"a\" }",
        "+27(25-27) to Intelligence",
        &["explicit.stat_328541901"],
        Some(27.0),
    ),
    (
        "{ Prefix Modifier \"a\" }",
        "29(27-30)% increased Spell Damage",
        &["explicit.stat_2974417149"],
        Some(29.0),
    ),
    (
        "{ Suffix Modifier \"a\" }",
        "+3 to Level of all Spell Skills",
        &["explicit.stat_124131830"],
        Some(3.0),
    ),
    (
        "{ Suffix Modifier \"a\" }",
        "18(10-19)% increased Mana Regeneration Rate",
        &["explicit.stat_789117908"],
        Some(18.0),
    ),
    (
        "{ Prefix Modifier \"a\" }",
        "Minions have 28(26-30)% increased maximum Life",
        &["explicit.stat_770672621"],
        Some(28.0),
    ),
    (
        "{ Prefix Modifier \"a\" }",
        "Gain 28(28-30)% of Damage as Extra Cold Damage",
        &["explicit.stat_2505884597"],
        Some(28.0),
    ),
    // weapon (local) damage, two numbers averaged
    (
        "{ Prefix Modifier \"a\" }",
        "Adds 5(1-5) to 82(62-89) Lightning Damage",
        &["explicit.stat_3336890334"],
        Some(43.5),
    ),
    (
        "{ Prefix Modifier \"a\" }",
        "Adds 27(20-30) to 36(31-46) Fire Damage",
        &["explicit.stat_709508406"],
        Some(31.5),
    ),
    (
        "{ Prefix Modifier \"a\" }",
        "Adds 9(6-9) to 13(10-15) Cold Damage",
        &["explicit.stat_1037193709"],
        Some(11.0),
    ),
    (
        "{ Prefix Modifier \"a\" }",
        "151(135-154)% increased Physical Damage",
        &["explicit.stat_1509134228"],
        Some(151.0),
    ),
    // a local/global pair: both ids until the live list picks one
    (
        "{ Suffix Modifier \"a\" }",
        "+57(41-60) to Accuracy Rating",
        &["explicit.stat_691932474", "explicit.stat_803737631"],
        Some(57.0),
    ),
    (
        "{ Suffix Modifier \"a\" }",
        "15(14-16)% increased Attack Speed",
        &["explicit.stat_210067635", "explicit.stat_681332047"],
        Some(15.0),
    ),
    // decimals
    (
        "{ Suffix Modifier \"a\" }",
        "+3.45(3.11-3.8)% to Critical Hit Chance",
        &["explicit.stat_518292764"],
        Some(3.45),
    ),
    (
        "{ Suffix Modifier \"a\" }",
        "Leeches 9.6(9-9.9)% of Physical Damage as Life",
        &["explicit.stat_55876295"],
        Some(9.6),
    ),
    // negated wordings ("reduced" of an "increased" stat)
    (
        "{ Suffix Modifier \"a\" }",
        "48(50-46)% reduced Duration of Bleeding on You",
        &["explicit.stat_1692879867"],
        Some(-48.0),
    ),
    (
        "{ Suffix Modifier \"a\" }",
        "20% reduced Attribute Requirements",
        &["explicit.stat_3639275092"],
        Some(-20.0),
    ),
    (
        "{ Implicit Modifier }",
        "50% reduced Projectile Range",
        &["implicit.stat_3398402065"],
        Some(-50.0),
    ),
    // a number kept as written, and a wording with no number
    (
        "{ Unique Modifier }",
        "When you kill a Rare monster, you gain its Modifiers for 60 seconds",
        &["explicit.stat_2913235441"],
        None,
    ),
    (
        "{ Implicit Modifier }",
        "Loads an additional bolt",
        &["implicit.stat_1967051901"],
        Some(1.0),
    ),
    // multi-line stats
    (
        "{ Implicit Modifier }",
        "Adds a Mirror of Delirium to a Map\n17 uses remaining",
        &["implicit.stat_3879011313"],
        Some(17.0),
    ),
    (
        "{ Suffix Modifier \"a\" }",
        "11(10-15)% chance when collecting an Elemental Infusion to gain an\nadditional Elemental Infusion of the same type",
        &["explicit.stat_3927679277"],
        Some(11.0),
    ),
    // other kinds take their own ids
    (
        "{ Fractured Suffix Modifier \"a\" }",
        "+37(36-40)% to Cold Resistance",
        &["fractured.stat_4220027924"],
        Some(37.0),
    ),
    (
        "{ Desecrated Prefix Modifier \"a\" }",
        "Adds 21(16-24) to 39(28-42) Physical Damage",
        &["desecrated.stat_1940865751"],
        Some(30.0),
    ),
    (
        "{ Crafted Suffix Modifier \"a\" }",
        "+3.45(3.11-3.8)% to Critical Hit Chance",
        &["crafted.stat_518292764"],
        Some(3.45),
    ),
    (
        "rune",
        "38% increased Physical Damage",
        &["rune.stat_1509134228"],
        Some(38.0),
    ),
    (
        "enchant",
        "45% increased Elemental Damage with Attacks",
        &["enchant.stat_387439868"],
        Some(45.0),
    ),
];

#[test]
fn hand_picked_lines_match_their_trade_ids() {
    let mut failures = Vec::new();
    for (header, lines, ids, value) in TABLE {
        let section = match *header {
            "rune" | "enchant" => lines
                .lines()
                .map(|l| format!("{l} ({header})"))
                .collect::<Vec<_>>()
                .join("\n"),
            _ => format!("{header}\n{lines}"),
        };
        let item = parse(&format!(
            "Item Class: Bows\nRarity: Rare\nX\nRider Bow\n--------\n{section}"
        ))
        .unwrap();
        let matched = match_item(&item);
        let got: Vec<(Vec<String>, Option<f64>)> = matched
            .stats
            .iter()
            .map(|s| (s.trade_ids.clone(), s.value))
            .collect();
        let want = vec![(
            ids.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            *value,
        )];
        if got != want || !matched.unmatched.is_empty() {
            failures.push(format!(
                "{lines:?}\n   want {want:?}\n   got  {got:?} unmatched {:?}",
                matched.unmatched
            ));
        }
    }
    assert!(TABLE.len() >= 30);
    assert!(
        failures.is_empty(),
        "{} of {} lines wrong:\n{}",
        failures.len(),
        TABLE.len(),
        failures.join("\n")
    );
}

#[test]
fn every_rare_fixture_matches_all_but_known_lines() {
    // Lines the vendored data has no stat for (checked by hand).
    const KNOWN_UNMATCHED: &[&str] = &["+26% to Monster Critical Damage Bonus"];
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/items");
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|x| x != "txt") {
            continue;
        }
        let item = parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        for u in match_item(&item).unmatched {
            assert!(
                KNOWN_UNMATCHED.contains(&u.text.as_str()),
                "{}: unmatched {:?} ({:?})",
                path.display(),
                u.text,
                u.kind
            );
        }
    }
}
