//! Every fixture in `fixtures/items/` parses, leaves nothing unparsed, and
//! matches its snapshot.

use std::fs;
use std::path::{Path, PathBuf};

use pricer_core::item::{ModKind, Rarity};
use pricer_core::parse;
use proptest::prelude::*;

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/items")
}

fn fixture(name: &str) -> String {
    fs::read_to_string(fixtures_dir().join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn all_fixtures() -> Vec<(String, String)> {
    let mut found: Vec<_> = fs::read_dir(fixtures_dir())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "txt"))
        .map(|p| {
            (
                p.file_name().unwrap().to_string_lossy().into_owned(),
                fs::read_to_string(&p).unwrap(),
            )
        })
        .collect();
    found.sort();
    found
}

#[test]
fn every_fixture_parses_with_nothing_unparsed() {
    let fixtures = all_fixtures();
    assert!(fixtures.len() >= 30, "only {} fixtures", fixtures.len());
    for (name, text) in fixtures {
        let item = parse(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(
            item.unparsed_lines.is_empty(),
            "{name} left lines unparsed: {:#?}",
            item.unparsed_lines
        );
        assert!(item.base_type.is_some(), "{name} has no base type");
    }
}

#[test]
fn snapshots() {
    insta::glob!("../../../fixtures/items", "*.txt", |path| {
        let item = parse(&fs::read_to_string(path).unwrap()).unwrap();
        insta::assert_json_snapshot!(item);
    });
}

#[test]
fn the_spec_s_example_bow() {
    let item = parse(&fixture("ee2_rare_item.txt")).unwrap();
    assert_eq!(
        (item.rarity, item.name.as_str(), item.base_type.as_deref()),
        (Rarity::Rare, "Oblivion Strike", Some("Rider Bow"))
    );
    assert_eq!(item.item_level, Some(80));
    assert_eq!(item.requirements.dex, Some(103));
    assert_eq!(item.properties.elemental_damage.len(), 3);
    let accuracy = item
        .mods
        .iter()
        .flat_map(|m| &m.lines)
        .find(|l| l.text == "+57 to Accuracy Rating")
        .unwrap();
    assert_eq!(
        (
            accuracy.rolls[0].value,
            accuracy.rolls[0].min,
            accuracy.rolls[0].max
        ),
        (57.0, Some(41.0), Some(60.0))
    );
}

#[test]
fn every_mod_kind_is_read() {
    let item = parse(&fixture("ee2_item_all_the_modifier_types.txt")).unwrap();
    let kinds: Vec<ModKind> = item.mods.iter().map(|m| m.kind).collect();
    use ModKind::*;
    assert_eq!(
        kinds,
        [
            Enchant, Rune, Implicit, Fractured, Explicit, Explicit, Explicit, Desecrated, Explicit
        ]
    );
    assert!(item.flags.corrupted && item.flags.fractured);
    assert_eq!(item.granted_skills, ["Level 18 Cackling Companions"]);
    assert_eq!(item.properties.rune_sockets, Some(2));
}

#[test]
fn a_fractured_line_under_a_plain_header_makes_a_fractured_mod() {
    let item = parse(&fixture("ee2_fractured_item.txt")).unwrap();
    assert_eq!(
        item.mods
            .iter()
            .filter(|m| m.kind == ModKind::Fractured)
            .count(),
        1
    );
}

#[test]
fn a_two_line_stat_stays_one_mod() {
    let item = parse(&fixture("rare_jewel_multiline_stat.txt")).unwrap();
    let infusion = item
        .mods
        .iter()
        .find(|m| m.name.as_deref() == Some("of Infusion"))
        .unwrap();
    assert_eq!(infusion.lines.len(), 2);
    assert_eq!(
        infusion.lines[1].text,
        "additional Elemental Infusion of the same type"
    );
}

#[test]
fn currency_uniques_gems_and_unidentified_items() {
    let exalt = parse(&fixture("currency_exalted_stack.txt")).unwrap();
    assert_eq!(
        (
            exalt.base_type.as_deref(),
            exalt.stack_size.map(|s| s.value)
        ),
        (Some("Exalted Orb"), Some(17))
    );

    let hh = parse(&fixture("unique_corrupted_headhunter.txt")).unwrap();
    assert!(hh.flags.corrupted);
    assert!(
        hh.mods
            .iter()
            .filter(|m| m.kind == ModKind::Explicit)
            .all(|m| m.unique)
    );
    assert_eq!(hh.text_sections.len(), 1, "the flavour text");

    let gem = parse(&fixture("ee2_meta_skill_gem.txt")).unwrap();
    assert_eq!(
        (gem.class.as_deref(), gem.properties.gem_level),
        (None, Some(14))
    );
    assert_eq!(gem.properties.gem_tags[0], "Buff");

    let unid = parse(&fixture("ee2_unidentified_tier.txt")).unwrap();
    assert!(unid.flags.unidentified);
    assert_eq!(unid.unidentified_tier, Some(4));

    let magic = parse(&fixture("ee2_magic_item.txt")).unwrap();
    assert_eq!(magic.base_type.as_deref(), Some("Temple Maul"));

    let waystone = parse(&fixture("ee2_rare_map.txt")).unwrap();
    assert_eq!(waystone.properties.waystone_tier, Some(14));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn line_noise_after_a_valid_item_never_panics(noise in proptest::collection::vec(
        prop_oneof![
            any::<String>(),
            Just("--------".to_owned()),
            "\\{[ -~—]{0,40}\\}",
            "[A-Za-z ]{1,20}: [-+0-9.,%()/ a-z]{0,20}",
            "[-+0-9().%a-z ]{0,30} \\((rune|enchant|implicit|fractured)\\)",
        ],
        0..12,
    )) {
        let mut text = fixture("ee2_item_all_the_modifier_types.txt");
        for line in noise {
            text.push('\n');
            text.push_str(&line);
        }
        let item = parse(&text).unwrap();
        prop_assert_eq!(item.name, "Storm Core");
    }

    #[test]
    fn any_text_at_all_never_panics(text in any::<String>()) {
        let _ = parse(&text);
        let _ = parse(&format!("Rarity: Rare\n{text}"));
    }
}

fn default_options(pct: u32) -> pricer_core::query::QueryOptions<'static> {
    pricer_core::query::QueryOptions {
        stat_range_pct: pct,
        listing_status: pricer_core::ListingStatus::Securable,
        match_base_type: false,
        // Off, so the snapshots show only what the item decides.
        collapse_listings: false,
        trade_stats: None,
        quick_mods: true,
    }
}

#[test]
fn request_snapshots() {
    insta::glob!("../../../fixtures/items", "*.txt", |path| {
        let item = parse(&fs::read_to_string(path).unwrap()).unwrap();
        let request = pricer_core::query::build(&item, &default_options(10)).to_request();
        insta::assert_json_snapshot!("request", request);
    });
}

#[test]
fn every_item_falls_inside_its_own_search() {
    for pct in [0, 10, 25] {
        for (name, text) in all_fixtures() {
            let plan = pricer_core::query::build(&parse(&text).unwrap(), &default_options(pct));
            for s in plan.stats.iter().filter(|s| s.option.is_none()) {
                let Some(v) = s.value else { continue };
                assert!(
                    s.min.is_none_or(|m| m <= v) && s.max.is_none_or(|m| m >= v),
                    "{name} at {pct}%: {} = {v} outside {:?}..{:?}",
                    s.text,
                    s.min,
                    s.max
                );
            }
            if let Some(dps) = plan.dps {
                assert!(dps.min <= dps.value, "{name}: dps");
            }
        }
    }
}

/// Where each fixture's price would come from.
#[test]
fn every_fixture_has_a_route() {
    let mut routes = Vec::new();
    for (name, text) in all_fixtures() {
        let item = parse(&text).unwrap();
        routes.push(format!("{name}: {:?}", pricer_core::route::route(&item)));
    }
    insta::assert_snapshot!("routes", routes.join("\n"));
}
