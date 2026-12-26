//! The rules' tests: hand-made prices against a hand-made list of known
//! names (each rule's behaviour), and the recorded NeverSink file with the
//! recorded poe.ninja answers (the whole filter, as the app would write it).

use super::*;
use crate::loot_filter::exceptional;
use crate::loot_filter::prices::{CurrencyPrice, UniqueBase, UniquePrice};
use crate::loot_filter::settings::Unit;

/// What a small NeverSink file would tell: these names, Gold and Simulacrum
/// Splinter dropping in stacks.
fn known() -> Known {
    let mut k = Known::default();
    for name in [
        "Divine Orb",
        "Exalted Orb",
        "Chaos Orb",
        "Orb of Annulment",
        "Mirror of Kalandra",
        "Simulacrum Splinter",
        "Gold",
        "Heavy Belt",
        "Utility Belt",
        "Gold Ring",
        "Essence of Haste",
    ] {
        k.bases.insert(name.to_lowercase(), name.into());
    }
    k.stacked.insert("Simulacrum Splinter".into());
    k.stacked.insert("Gold".into());
    k
}

fn cur(name: &str, category: &str, value_ex: f64) -> CurrencyPrice {
    CurrencyPrice {
        name: name.into(),
        category: category.into(),
        value_ex,
    }
}

fn unique(name: &str, value_ex: f64, listings: u32) -> UniquePrice {
    UniquePrice {
        name: name.into(),
        value_ex,
        listings,
    }
}

/// A divine at 400 ex, a chaos at 10.
fn prices() -> Prices {
    let mut p = Prices {
        divine_ex: 400.0,
        chaos_ex: 10.0,
        currency: vec![
            cur("Divine Orb", "currency", 395.0),
            cur("Exalted Orb", "currency", 1.0),
            cur("Chaos Orb", "currency", 10.0),
            cur("Orb of Annulment", "currency", 60.0),
            cur("Mirror of Kalandra", "currency", 90000.0),
            cur("Simulacrum Splinter", "fragments", 7.0),
            cur("Essence of Haste", "essences", 2.0),
            cur("Uncut Spirit Gem (Level 20)", "uncutgems", 900.0),
            // Not a name the filter knows: left out.
            cur("Nothing Such", "currency", 50.0),
        ],
        ..Prices::default()
    };
    p.unique_bases.insert(
        "Heavy Belt".into(),
        UniqueBase {
            top_name: "Headhunter".into(),
            max_ex: 8000.0,
            uniques: vec![
                unique("Headhunter", 8000.0, 4),
                unique("Meginord's Girdle", 1.0, 40),
            ],
        },
    );
    p.unique_bases.insert(
        "Gold Ring".into(),
        UniqueBase {
            top_name: "Andvarius".into(),
            max_ex: 2.0,
            uniques: vec![unique("Andvarius", 2.0, 30)],
        },
    );
    p.unique_bases.insert(
        "Utility Belt".into(),
        UniqueBase {
            top_name: "Mageblood".into(),
            max_ex: 3.0,
            // Too few listings to trust: not hidden for being cheap.
            uniques: vec![unique("Mageblood", 3.0, 1)],
        },
    );
    p
}

fn run(s: &Settings) -> (String, Stats) {
    generate(s, &prices(), &known(), "2026-12-19 12:00")
}

/// The rule holding `needle`: its blank-line separated block, without the
/// section heading's comment lines above it.
fn rule_with(text: &str, needle: &str) -> String {
    let block = text
        .split("\n\n")
        .find(|r| r.contains(needle))
        .unwrap_or_else(|| panic!("no rule with {needle:?} in:\n{text}"));
    block
        .lines()
        .skip_while(|l| !(l.starts_with("Show") || l.starts_with("Hide")))
        .collect::<Vec<_>>()
        .join("\n")
}

fn position(text: &str, needle: &str) -> usize {
    text.find(needle)
        .unwrap_or_else(|| panic!("{needle:?} not in:\n{text}"))
}

#[test]
fn the_default_settings_mark_the_valuable_and_hide_the_cheap() {
    let (text, st) = run(&Settings::default());
    assert_eq!(st.threshold_ex, 10.0);
    // Valuable: Chaos (10, at the threshold), Annulment (60, high),
    // Mirror (a divine or more: apex). Divine has its own spotlight.
    let apex = rule_with(&text, "\"Mirror of Kalandra\"");
    assert!(
        apex.contains("PlayAlertSound 6 300") && apex.contains("MinimapIcon 0 Yellow Star"),
        "{apex}"
    );
    let high = rule_with(&text, "\"Orb of Annulment\"");
    assert!(high.contains("\"Chaos Orb\""), "{high}");
    assert!(high.contains("MinimapIcon 1 Yellow Star"), "{high}");
    // Cheap: hidden, uniques only when every unique on the base is trusted.
    let cheap = rule_with(&text, "BaseType == \"Essence of Haste\"");
    assert!(cheap.starts_with("Hide"), "{cheap}");
    // The exalted, the unit, is never hidden for its price.
    assert!(!cheap.contains("\"Exalted Orb\""), "{cheap}");
    let cheap_uniques = rule_with(&text, "\"Gold Ring\"");
    assert!(
        cheap_uniques.starts_with("Hide\n    Rarity Unique"),
        "{cheap_uniques}"
    );
    // Mageblood's base: too few listings to hide for being cheap.
    assert!(
        !text.contains("Hide\n    Rarity Unique\n    BaseType == \"Gold Ring\" \"Utility Belt\"")
    );
    // Headhunter's base is valuable.
    let hh = rule_with(&text, "BaseType == \"Heavy Belt\"\n    SetFontSize 44");
    assert!(hh.starts_with("Show\n    Rarity Unique"), "{hh}");
    assert_eq!(st.valuable_uniques, 1);
    assert_eq!(st.cheap_uniques, 1);
    // A Divine Orb is shown in its spotlight before anything priced.
    assert!(
        position(&text, "BaseType == \"Divine Orb\"") < position(&text, "\"Orb of Annulment\"")
    );
    // The uncut gem (900 ex) has no value group to go to: nothing for it.
    assert!(!text.contains("Uncut Spirit"));
    // A stack of 2 splinters reaches 10 ex; 58 to reach a divine is past
    // the stacks that drop.
    let stack = rule_with(&text, "StackSize >= 2");
    assert!(stack.contains("\"Simulacrum Splinter\""), "{stack}");
    assert_eq!(st.stack_rules, 1);
    // Always show, chance bases, pinnacle keys: on by default.
    assert!(rule_with(&text, "ALWAYS SHOW").contains("BaseType == \"Mirror of Kalandra\""));
    let chance = rule_with(
        &text,
        "Rarity Normal\n    BaseType == \"Heavy Belt\" \"Utility Belt\"",
    );
    assert!(chance.contains("MinimapIcon 2 Cyan Circle"));
    assert!(text.contains("Class == \"Pinnacle Keys\""));
    // Albino Rhoa Feather isn't a name this filter knows: said so.
    assert!(
        st.warnings
            .iter()
            .any(|w| w.contains("Albino Rhoa Feather")),
        "{:?}",
        st.warnings
    );
}

#[test]
fn dim_shows_the_cheap_small_and_leave_writes_no_hide() {
    let dim = Settings {
        cheap: Cheap::Dim,
        ..Settings::default()
    };
    let (text, _) = run(&dim);
    let r = rule_with(&text, "BaseType == \"Essence of Haste\"");
    assert!(r.starts_with("Show") && r.contains("SetFontSize 18"), "{r}");
    let leave = Settings {
        cheap: Cheap::Leave,
        ..Settings::default()
    };
    let (text, st) = run(&leave);
    assert!(!text.contains("\"Essence of Haste\""));
    assert_eq!(st.cheap_uniques, 0);
}

#[test]
fn a_threshold_in_divines_converts_and_a_value_group_takes_its_share() {
    let s = Settings {
        min_value: 0.1,
        unit: Unit::Divine,
        groups: vec![
            Group {
                name: "Big".into(),
                mode: GroupMode::Value,
                threshold: 2.0,
                unit: Unit::Divine,
                ..Group::default()
            },
            Group {
                name: "Too low".into(),
                mode: GroupMode::Value,
                threshold: 5.0,
                unit: Unit::Exalted,
                ..Group::default()
            },
        ],
        ..Settings::default()
    };
    let (text, st) = run(&s);
    assert_eq!(st.threshold_ex, 40.0);
    assert!(
        st.warnings.iter().any(|w| w.contains("Too low")),
        "{:?}",
        st.warnings
    );
    // 800 ex and up: the Mirror, Headhunter's base, the level 20 spirit gem.
    let big = &text[position(&text, "YOUR VALUE GROUP: BIG")..];
    assert!(rule_with(big, "\"Mirror of Kalandra\"").contains("MinimapIcon 1 Purple Diamond"));
    assert!(rule_with(big, "Rarity Unique\n    BaseType == \"Heavy Belt\"").starts_with("Show"));
    assert!(
        rule_with(big, "BaseType \"Uncut Spirit Gem\"\n    GemLevel == 20").starts_with("Show")
    );
    // Chaos (10 ex) is now cheap; Annulment (60) still valuable.
    assert!(rule_with(&text, "\"Chaos Orb\"").starts_with("Hide"));
    assert!(rule_with(&text, "\"Orb of Annulment\"").starts_with("Show"));
}

#[test]
fn the_threshold_off_marks_and_hides_nothing_by_price() {
    let s = Settings {
        threshold_off: true,
        ..Settings::default()
    };
    let (text, st) = run(&s);
    assert!(!text.contains("\"Orb of Annulment\""));
    assert!(!text.contains("BELOW THE THRESHOLD"));
    assert_eq!(st.valuable_currency, 0);
    assert!(text.contains("Value threshold: off"));
}

#[test]
fn hide_groups_come_first_but_never_hide_a_valuable_unique_by_another_name() {
    let s = Settings {
        groups: vec![
            Group {
                name: "Junk".into(),
                mode: GroupMode::Hide,
                items: vec![
                    "Meginord's Girdle".into(),
                    "Gold Ring".into(),
                    "Heavy Belt".into(),
                    "Utility Belt|nonunique".into(),
                    "No Such Thing".into(),
                ],
                ..Group::default()
            },
            Group {
                name: "Keep".into(),
                mode: GroupMode::Show,
                always: true,
                items: vec!["Simulacrum Splinter|x15".into(), "Exalted Orb".into()],
                ..Group::default()
            },
        ],
        ..Settings::default()
    };
    let (text, st) = run(&s);
    let w = st.warnings.join("\n");
    assert!(
        w.contains("\"Meginord's Girdle\" in \"Junk\" isn't hidden"),
        "{w}"
    );
    assert!(
        w.contains("\"Junk\" hides every Heavy Belt, Headhunter too"),
        "{w}"
    );
    assert!(w.contains("\"No Such Thing\""), "{w}");
    let hide = &text[position(&text, "YOUR HIDE GROUP: JUNK")..];
    assert!(
        rule_with(
            hide,
            "Rarity Normal Magic Rare\n    BaseType == \"Utility Belt\""
        )
        .starts_with("Hide")
    );
    assert!(rule_with(hide, "BaseType == \"Gold Ring\" \"Heavy Belt\"").starts_with("Hide"));
    // The stack entry comes before everything, hide groups too.
    assert!(position(&text, "StackSize >= 15") < position(&text, "YOUR HIDE GROUP"));
    // "Always" show groups beat the divine spotlight; Exalted shown there.
    let keep = position(&text, "YOUR SHOW GROUP: KEEP\n");
    assert!(keep < position(&text, "# DIVINE ORB"));
    assert!(rule_with(&text[keep..], "\"Exalted Orb\"").starts_with("Show"));
}

/// A typo in a show group used to write no rule and say nothing, where the
/// hide groups and the lists warn (audit, 2026-12-26).
#[test]
fn a_show_groups_unknown_name_is_told() {
    let s = Settings {
        groups: vec![Group {
            name: "Mine".into(),
            mode: GroupMode::Show,
            items: [
                "Gold Rnig",
                "Gold Ring",
                "Splintr|x15",
                "Simulacrum Splinter|x15",
            ]
            .map(String::from)
            .to_vec(),
            ..Group::default()
        }],
        ..Settings::default()
    };
    let told: Vec<String> = run(&s)
        .1
        .warnings
        .into_iter()
        .filter(|w| w.contains("\"Mine\""))
        .collect();
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(told[0].contains("Gold Rnig") && told[1].contains("Splintr|x15"));
}

#[test]
fn the_sliders_show_from_their_value_and_hide_below() {
    let s = Settings {
        rare_tier: Slider::From(4),
        rare_jewel_tier: Slider::From(5),
        quality: 15,
        waystone_tier: Slider::From(14),
        uncut_gem_level: Slider::Hide,
        uncut_support_level: Slider::From(4),
        hide_other_gear: true,
        ..Settings::default()
    };
    let (text, _) = run(&s);
    assert!(rule_with(&text, "UnidentifiedItemTier >= 4").contains("Class == \"Amulets\""));
    assert!(
        rule_with(
            &text,
            "Class == \"Jewels\"\n    Rarity Rare\n    UnidentifiedItemTier >= 5"
        )
        .contains("PlayEffect Yellow")
    );
    assert!(rule_with(&text, "Quality >= 15").starts_with("Show"));
    let w = position(&text, "WaystoneTier >= 14");
    assert!(text[w..].contains("Hide\n    Class == \"Waystones\""));
    assert!(text.contains("Hide\n    BaseType \"Uncut Skill Gem\" \"Uncut Spirit Gem\"\n\n"));
    assert!(rule_with(&text, "GemLevel >= 4").contains("\"Uncut Support Gem\""));
    // The gear hide is last, with the exceptional bases shown just before.
    let hide = position(&text, "HIDE ALL OTHER NORMAL, MAGIC AND RARE EQUIPMENT");
    assert!(position(&text, "Sockets >= 3") < hide);
    assert!(text[hide..].contains("Class == \"Amulets\" \"Belts\""));
}

#[test]
fn currency_kinds_and_single_currencies_are_shown_or_hidden_as_chosen() {
    use crate::loot_filter::settings::Choice;
    let mut s = Settings::default();
    // Every essence shown, cheap or not; every plain currency hidden but
    // the Chaos Orb (its own choice beats its kind's); and the exalted
    // shown on its own (the old "Hide Exalted Orbs" is its "Hide" now).
    s.currency_kinds.insert("essences".into(), Choice::Show);
    s.currency_kinds.insert("currency".into(), Choice::Hide);
    s.currency_items.insert("Chaos Orb".into(), Choice::Show);
    s.currency_items.insert("Exalted Orb".into(), Choice::Show);
    let (text, st) = run(&s);

    // Hidden: Annulment (valuable, 60 ex), the Mirror and the Divine Orb
    // too, in one rule above the divine spotlight and every price look.
    let hide = rule_with(&text, "\"Orb of Annulment\"");
    assert_eq!(
        hide,
        "Hide\n    BaseType == \"Divine Orb\" \"Mirror of Kalandra\" \"Orb of Annulment\""
    );
    assert!(position(&text, "CURRENCY YOU HIDE") < position(&text, "# DIVINE ORB"));
    assert_eq!(st.hidden_currency, 3);
    // Not also marked valuable further down.
    assert!(!text.contains("PlayAlertSound 6 300\n\n# --- Currency"));
    assert_eq!(text.matches("\"Orb of Annulment\"").count(), 1);

    // Shown: the essence (2 ex, cheap) in its own colours, quietly, and
    // the exalted; never in the cheap hide. The Chaos Orb (10 ex) reaches
    // the threshold, so it keeps its louder valuable look instead.
    let shown = position(&text, "CURRENCY YOU SHOW");
    let essence = rule_with(&text[shown..], "\"Essence of Haste\"");
    assert!(essence.starts_with("Show"), "{essence}");
    assert!(
        essence.contains("SetTextColor 225 120 255 255"),
        "{essence}"
    );
    assert!(!essence.contains("PlayAlertSound"), "{essence}");
    assert!(rule_with(&text[shown..], "\"Exalted Orb\"").starts_with("Show"));
    assert_eq!(st.shown_currency, 2);
    assert!(shown < position(&text, "BELOW THE THRESHOLD"));
    let chaos = rule_with(&text, "\"Chaos Orb\"");
    assert!(chaos.contains("MinimapIcon 1 Yellow Star"), "{chaos}");
    // The cheap hide is left with the splinter alone.
    let cheap = &text[position(&text, "BELOW THE THRESHOLD")..];
    assert!(rule_with(cheap, "BaseType ==").ends_with("\"Simulacrum Splinter\""));
    assert_eq!(st.cheap_currency, 1);
    // A stack of splinters still gets its stack look before anything.
    assert!(text.contains("StackSize >= 2"));
}

#[test]
fn chosen_currency_shows_with_the_threshold_off_too() {
    use crate::loot_filter::settings::Choice;
    let mut s = Settings {
        threshold_off: true,
        ..Settings::default()
    };
    s.currency_items
        .insert("Orb of Annulment".into(), Choice::Show);
    let (text, st) = run(&s);
    // NeverSink's strict levels hide low currency: ours shows it anyway.
    assert!(rule_with(&text, "\"Orb of Annulment\"").starts_with("Show"));
    assert_eq!(st.shown_currency, 1);
    assert!(!text.contains("BELOW THE THRESHOLD"));
}

#[test]
fn long_lists_are_split_and_typed_text_cant_break_a_line() {
    let mut k = known();
    let names: Vec<String> = (0..20).map(|i| format!("Thing {i}")).collect();
    for n in &names {
        k.bases.insert(n.to_lowercase(), n.clone());
    }
    let s = Settings {
        groups: vec![Group {
            name: "Bad\nName \"q\"".into(),
            mode: GroupMode::Show,
            items: names,
            ..Group::default()
        }],
        ..Settings::default()
    };
    let mut s2 = s.clone();
    s2.normalize();
    let (text, _) = generate(&s2, &prices(), &k, "now");
    assert!(text.contains("YOUR SHOW GROUP: BAD NAME Q"), "{text}");
    let first = rule_with(&text, "\"Thing 0\"");
    assert_eq!(first.matches("\"Thing").count(), 15);
    assert!(rule_with(&text, "\"Thing 19\"").contains("\"Thing 15\""));
    // Even unnormalised, a line break in a name becomes a space.
    let (raw, _) = generate(&s, &prices(), &k, "now");
    assert!(raw.contains("YOUR SHOW GROUP: BAD NAME \"Q\""), "{raw}");
}

/// The recorded NeverSink file with the recorded poe.ninja answers: the
/// whole filter as the app writes it, every name ours known to the game.
#[test]
fn the_recorded_filter_and_prices_make_a_whole_filter_the_check_passes() {
    use crate::ninja::{ExchangeOverview, ItemOverview};
    use crate::price::Rates;
    let read = |p: &str| {
        std::fs::read_to_string(format!("{}/../../fixtures/{p}", env!("CARGO_MANIFEST_DIR")))
            .unwrap()
    };
    let base = read("neversink/NeverSink's filter 2 - 3-STRICT.filter");
    let currency: ExchangeOverview =
        serde_json::from_str(&read("http/ninja/exchange_currency.json")).unwrap();
    let other: Vec<(&str, ExchangeOverview)> = [
        ("Ritual", "exchange_ritual.json"),
        ("Runes", "exchange_runes.json"),
        ("SoulCores", "exchange_soul_cores.json"),
        ("UncutGems", "exchange_uncut_gems.json"),
    ]
    .into_iter()
    .map(|(k, f)| {
        (
            k,
            serde_json::from_str(&read(&format!("http/ninja/{f}"))).unwrap(),
        )
    })
    .collect();
    // No unique overview with lines is recorded: these are hand-written.
    let uniques: ItemOverview = serde_json::from_str(
        r#"{"core":{"primary":"divine"},"lines":[
            {"name":"Headhunter","baseType":"Heavy Belt","primaryValue":30,"listingCount":12},
            {"name":"Andvarius","baseType":"Gold Ring","primaryValue":0.001,"listingCount":50},
            {"name":"No Such","baseType":"Not A Base","primaryValue":5,"listingCount":5}]}"#,
    )
    .unwrap();
    let rates = Rates::from_overview(&currency).unwrap();
    let mut exchange = vec![("Currency", &currency)];
    exchange.extend(other.iter().map(|(k, o)| (*k, o)));
    let p = Prices::from_ninja(&rates, &exchange, &[&uniques]).unwrap();
    let s = Settings {
        hide_other_gear: true,
        rare_tier: Slider::From(4),
        waystone_tier: Slider::From(15),
        // Every class name the class hides write must be one NeverSink's
        // file names (the self-check would drop it otherwise).
        hide_off_class: true,
        class: "Shadow".into(),
        build_weapons: vec!["Daggers".into()],
        ..Settings::default()
    };
    let (text, st) = crate::loot_filter::build(&s, &p, &base, "2026-12-19 12:00");
    assert!(text.contains("GEAR YOUR CHARACTER CAN'T USE"));
    assert!(st.unknown_names.is_empty(), "{:?}", st.unknown_names);
    assert_eq!(st.dropped_rules, 0);
    assert!(st.valuable_currency > 0 && st.cheap_currency > 0, "{st:?}");
    assert_eq!((st.valuable_uniques, st.cheap_uniques), (1, 1), "{st:?}");
    // Ours sits after NeverSink's header, before its first section.
    let ours = position(&text, crate::loot_filter::neversink::BLOCK_START);
    assert!(ours > position(&text, "# AUTHOR:   NeverSink"));
    assert!(ours < position(&text, "=\n# [[0100]] Gold\n#="));
    // NeverSink's text is all there, around ours.
    let end = position(&text, crate::loot_filter::neversink::BLOCK_END)
        + crate::loot_filter::neversink::BLOCK_END.len()
        + 2;
    assert_eq!(format!("{}{}", &text[..ours], &text[end..]), base);

    // A CRLF copy (git's autocrlf on Windows broke this test's release
    // build, 2026-12-19) gives the same filter.
    let (crlf, _) =
        crate::loot_filter::build(&s, &p, &base.replace('\n', "\r\n"), "2026-12-19 12:00");
    assert_eq!(crlf, text);
}

/// An exceptional price, scanned on 2026-12-19 at 10:00.
fn exceptional_price(
    base: &str,
    kind: Kind,
    min: u32,
    value_ex: f64,
    listings: u32,
) -> exceptional::Price {
    exceptional::Price {
        base: base.into(),
        class: String::new(),
        kind,
        min,
        min_ilvl: 82,
        max_ilvl: 0,
        value_ex,
        listings,
        samples: listings.min(8),
        scanned_at: "2026-12-19T10:00:00Z".into(),
    }
}

#[test]
fn exceptional_bases_are_marked_or_hidden_by_their_price() {
    let mut k = known();
    for name in ["Sekhema Sandals", "Vile Robe", "Ancestral Tiara"] {
        k.bases.insert(name.to_lowercase(), name.into());
    }
    let mut p = prices();
    let at = crate::price::parse_time("2026-12-19T10:00:00Z").unwrap();
    p.set_exceptional(
        vec![
            exceptional_price("Sekhema Sandals", Kind::Sockets, 2, 150.0, 12),
            exceptional_price("Vile Robe", Kind::Quality, 21, 1.0, 40),
            // Cheap, but too few listings to trust: left alone.
            exceptional_price("Ancestral Tiara", Kind::Quality, 21, 1.0, 4),
        ],
        at + std::time::Duration::from_secs(3600),
        exceptional::MAX_AGE_TO_HIDE_SHARED,
    );
    let s = Settings {
        hide_other_gear: true,
        ..Settings::default()
    };
    let (text, st) = generate(&s, &p, &k, "2026-12-19 12:00");
    assert_eq!((st.valuable_exceptional, st.cheap_exceptional), (1, 1));
    let valuable = rule_with(&text, "BaseType == \"Sekhema Sandals\"");
    assert!(valuable.starts_with("Show"), "{valuable}");
    for line in [
        "Sockets >= 2",
        "ItemLevel >= 82",
        "Corrupted False",
        "Rarity Normal Magic Rare",
        "PlayEffect Cyan",
    ] {
        assert!(valuable.contains(line), "{line}: {valuable}");
    }
    let cheap = rule_with(&text, "BaseType == \"Vile Robe\"");
    assert!(cheap.starts_with("Hide"), "{cheap}");
    assert!(
        cheap.contains("Quality >= 21") && cheap.contains("Rarity Normal Magic\n"),
        "{cheap}"
    );
    assert!(
        !text.contains("\"Ancestral Tiara\""),
        "untrusted cheap price hid it"
    );
    // The unpriced ones are shown from the lowest priced item level up.
    let unpriced = rule_with(&text, "Sockets >= 3\n    ItemLevel >= 82");
    assert!(unpriced.starts_with("Show"), "{unpriced}");
    // Valuable before the cheap hides and before the blanket gear hide.
    assert!(position(&text, "\"Sekhema Sandals\"") < position(&text, "\"Vile Robe\""));

    // A stale price no longer hides anything.
    p.set_exceptional(
        p.exceptional.clone(),
        at + std::time::Duration::from_secs(48 * 3600),
        exceptional::MAX_AGE_TO_HIDE_SHARED,
    );
    let (text, st) = generate(&s, &p, &k, "2026-12-21 10:00");
    assert_eq!(st.cheap_exceptional, 0);
    assert!(!text.contains("\"Vile Robe\""));
}

#[test]
fn a_shadows_filter_hides_armour_and_the_weapons_it_doesnt_use() {
    let s = Settings {
        hide_off_class: true,
        hide_other_gear: true,
        class: "Shadow".into(),
        build_weapons: vec!["Daggers".into()],
        keep_weapons: vec!["Traps".into()],
        ..Settings::default()
    };
    let (text, st) = run(&s);
    let at = position(
        &text,
        "GEAR YOUR CHARACTER CAN'T USE (normal and magic): SHADOW",
    );
    // Last in our block: after the unpriced exceptional bases' shows.
    assert!(position(&text, "EXCEPTIONAL BASES (not priced: shown)") < at);
    let mine = &text[at..];
    // Armour (Str) only: evasion and energy shield stay.
    let armour = rule_with(mine, "BaseArmour > 0");
    assert!(
        armour.starts_with("Hide\n    Rarity Normal Magic"),
        "{armour}"
    );
    assert!(armour.contains("\"Body Armours\""), "{armour}");
    assert!(!mine.contains("BaseEvasion") && !mine.contains("BaseEnergyShield"));
    // Weapons: all but daggers and traps.
    let weapons = rule_with(mine, "\"Bows\"");
    assert!(weapons.contains("Rarity Normal Magic"), "{weapons}");
    assert!(!weapons.contains("\"Daggers\"") && !weapons.contains("\"Traps\""));
    // Rares are never part of it.
    assert!(!mine.contains("Rarity Rare") && !mine.contains("Normal Magic Rare"));
    assert!(
        st.warnings
            .iter()
            .all(|w| !w.contains("character can't use"))
    );
}

#[test]
fn an_unknown_class_or_no_weapons_hide_nothing_of_that_kind() {
    let s = Settings {
        hide_off_class: true,
        ..Settings::default()
    };
    let (text, st) = run(&s);
    assert!(!text.contains("CAN'T USE") && !text.contains("DOESN'T USE"));
    assert!(st.warnings.iter().any(|w| w.contains("No class known")));
    let s = Settings {
        hide_off_class: true,
        class: "Warrior".into(),
        ..Settings::default()
    };
    let (text, st) = run(&s);
    let mine = &text[position(&text, "CAN'T USE")..];
    assert!(mine.contains("BaseEvasion > 0") && mine.contains("BaseEnergyShield > 0"));
    assert!(!mine.contains("BaseArmour"));
    assert!(st.warnings.iter().any(|w| w.contains("No weapons known")));
}

/// Whether the game would show an item under `filter`, read as the game
/// reads it: the first block whose every condition holds decides, except
/// `Continue` blocks (NeverSink's decorators), which only restyle.
///
/// `item` is condition -> value; one left out is `False`, 0 or no such
/// name. Reading the whole file this way, NeverSink's rules included, is
/// what catches an item "falling through" ours: checking our own lines
/// missed that rares below the chosen tier did (Ches, 2026-12-24).
fn shows(filter: &str, item: &[(&str, &str)]) -> bool {
    let has = |key: &str| item.iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
    let holds = |line: &str| {
        let (key, rest) = line.split_once(' ').unwrap_or((line, ""));
        let rest = rest.trim();
        if rest.contains('"') {
            // `==` asks for the whole name, no sign for a part of it.
            let whole = rest.starts_with("==");
            return has(key).is_some_and(|v| {
                rest.split('"')
                    .skip(1)
                    .step_by(2)
                    .any(|n| if whole { n == v } else { v.contains(n) })
            });
        }
        if key == "Rarity" {
            return rest.split(' ').any(|r| Some(r) == has(key));
        }
        if rest == "True" || rest == "False" {
            return rest == has(key).unwrap_or("False");
        }
        let (op, n) = rest.split_once(' ').unwrap_or(("==", rest));
        let n: i64 = n.parse().unwrap_or_else(|_| panic!("condition {line:?}"));
        let v: i64 = has(key).map_or(0, |v| v.parse().unwrap());
        match op {
            ">=" => v >= n,
            "<=" => v <= n,
            ">" => v > n,
            "<" => v < n,
            "==" => v == n,
            _ => panic!("condition {line:?}"),
        }
    };
    let is_look =
        |l: &str| l.starts_with("Set") || l.starts_with("Play") || l.starts_with("Minimap");
    // (shown, every condition so far holds, only restyles)
    let mut block: Option<(bool, bool, bool)> = None;
    for line in filter.lines().map(str::trim).chain(["Show"]) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with("Show") || line.starts_with("Hide") {
            if let Some((shown, true, false)) = block {
                return shown;
            }
            block = Some((line.starts_with("Show"), true, false));
        } else if let Some(b) = &mut block {
            if line == "Continue" {
                b.2 = true;
            } else if !is_look(line) && !line.starts_with("DisableDropSound") {
                b.1 = b.1 && holds(line);
            }
        }
    }
    true
}

/// The recorded NeverSink Strict filter with our rules for `s` in it.
fn whole_filter(s: &Settings) -> String {
    let base = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/neversink/NeverSink's filter 2 - 3-STRICT.filter"
    ))
    .unwrap();
    crate::loot_filter::build(s, &prices(), &base, "2026-12-24 12:00").0
}

/// An unidentified rare Gold Ring from a level 82 area, with `more` (which
/// comes first, so it can change any of it).
fn rare_ring<'a>(more: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
    let mut item = more.to_vec();
    item.extend([
        ("Rarity", "Rare"),
        ("Class", "Rings"),
        ("BaseType", "Gold Ring"),
        ("ItemLevel", "82"),
        ("AreaLevel", "82"),
        ("UnidentifiedItemTier", "3"),
    ]);
    item
}

#[test]
fn rares_below_the_chosen_tier_are_hidden() {
    // Ches's settings on 2026-12-24: tier 5 and up, "hide other gear" off.
    let mut s = Settings {
        rare_tier: Slider::From(5),
        ..Settings::default()
    };
    let text = whole_filter(&s);
    assert!(shows(&text, &rare_ring(&[("UnidentifiedItemTier", "5")])));
    for tier in ["1", "2", "3", "4"] {
        let ring = rare_ring(&[("UnidentifiedItemTier", tier)]);
        assert!(!shows(&text, &ring), "a tier {tier} rare shows");
    }
    // In the campaign too.
    assert!(!shows(&text, &rare_ring(&[("AreaLevel", "30")])));
    // An identified rare has no tier to go by: NeverSink still decides.
    assert!(shows(&text, &rare_ring(&[("Identified", "True")])));

    // Tier 1 is every rare: nothing is hidden (Ches's campaign setting),
    // whatever the game says the tier of a rare without one is.
    s.rare_tier = Slider::From(1);
    let text = whole_filter(&s);
    for tier in ["0", "1", "4"] {
        assert!(shows(&text, &rare_ring(&[("UnidentifiedItemTier", tier)])));
    }
}

#[test]
fn a_low_tier_rare_worth_having_for_another_reason_still_shows() {
    let mut s = Settings {
        rare_tier: Slider::From(5),
        quality: 15,
        always_show: vec!["Heavy Belt".into()],
        ..Settings::default()
    };
    let text = whole_filter(&s);
    let boots = ("Class", "Boots");
    let base = ("BaseType", "Drakeskin Boots");
    // A plain pair is hidden, so what shows the others is what they have.
    assert!(!shows(&text, &rare_ring(&[boots, base])));
    // NeverSink's own reasons: extra sockets, quality over the usual 20%,
    // corrupted twice, and what the game itself marks "always show".
    for why in [
        ("Sockets", "2"),
        ("TwiceCorrupted", "True"),
        ("AlwaysShow", "True"),
    ] {
        assert!(shows(&text, &rare_ring(&[why, boots, base])), "{why:?}");
    }
    // The player's: the quality slider, and "always show".
    assert!(shows(&text, &rare_ring(&[("Quality", "15"), boots, base])));
    let belt = [("Class", "Belts"), ("BaseType", "Heavy Belt")];
    assert!(shows(&text, &rare_ring(&belt)));
    // Without the quality slider, 21% still counts as exceptional.
    s.quality = 0;
    let text = whole_filter(&s);
    assert!(!shows(&text, &rare_ring(&[("Quality", "15"), boots, base])));
    assert!(shows(&text, &rare_ring(&[("Quality", "21"), boots, base])));
}
