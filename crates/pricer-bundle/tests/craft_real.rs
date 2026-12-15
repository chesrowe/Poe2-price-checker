//! The crafting simulator's reads, against real files: the game's tables
//! (extracted with `poe2-pricer game-files --extract` into one folder, by
//! their lowercase file names) and Craft of Exile's data file. Run by hand:
//!
//! ```sh
//! POE2_CRAFT_GAME_FILES=<folder> POE2_CRAFT_COE=<data.json> \
//!   cargo test -p pricer-bundle --test craft_real -- --ignored --nocapture
//! ```

use pricer_bundle::Error;
use pricer_core::craft::desc::Descriptions;
use pricer_core::craft::{coe, item, pool};

fn files() -> Option<(String, String)> {
    Some((
        std::env::var("POE2_CRAFT_GAME_FILES").ok()?,
        std::env::var("POE2_CRAFT_COE").ok()?,
    ))
}

#[test]
#[ignore = "needs the game's files and Craft of Exile's data"]
fn real_items_match_the_games_mods() {
    let Some((dir, coe_path)) = files() else {
        panic!("set POE2_CRAFT_GAME_FILES and POE2_CRAFT_COE");
    };
    let read = |path: &str| -> Result<Vec<u8>, Error> {
        let name = path.rsplit('/').next().unwrap().to_lowercase();
        std::fs::read(format!("{dir}/{name}")).map_err(|source| Error::Io {
            path: name.into(),
            source,
        })
    };
    let data = pricer_bundle::craft_tables::read_with(&read).expect("the game's tables");
    let coe = coe::parse(&std::fs::read_to_string(coe_path).unwrap(), "test").unwrap();
    let d = Descriptions::new(data.descriptions.clone());
    println!(
        "{} mods, {} bases, {} descriptions, orbs {:?}",
        data.mods.len(),
        data.bases.len(),
        data.descriptions.len(),
        data.orb_levels
    );
    // Every omen the simulator applies, named and described by the game.
    for o in &data.omens {
        println!("{}: {}", o.name, o.text);
    }
    assert_eq!(
        data.omens.len(),
        pricer_core::craft::omens::OmenKind::ALL.len()
    );
    // Every essence Craft of Exile has is named by the game, and every mod
    // it adds is one of the game's.
    println!("{} essences in the game's files", data.essences.len());
    for e in &coe.essences {
        let named = data.essences.iter().find(|d| d.id == e.item);
        assert!(named.is_some(), "{} isn't in the game's files", e.item);
        for ids in e.mods.values() {
            for id in ids {
                assert!(
                    data.mod_by_id(id).is_some(),
                    "{}: {id} isn't one of the game's mods",
                    e.item
                );
            }
        }
    }
    println!(
        "{} of Craft of Exile's essences checked",
        coe.essences.len()
    );
    // Every mod of every pool shows its lines with no stat left out.
    let mut unshown = std::collections::BTreeMap::new();
    let mut pooled = std::collections::BTreeSet::new();
    let mut missing_total = 0;
    for b in &data.bases {
        let (p, missing) = pool::pool_for(&data, &coe, b);
        missing_total += missing;
        for e in p {
            pooled.insert(e.m.id.clone());
        }
    }
    for id in &pooled {
        let m = data.mod_by_id(id).unwrap();
        let stats: Vec<_> = m
            .stats
            .iter()
            .map(|s| {
                (
                    s.id.as_str(),
                    pricer_core::craft::desc::Value {
                        min: s.min,
                        max: s.max,
                    },
                )
            })
            .collect();
        let (lines, problems) = d.lines(&stats);
        if !problems.is_empty() || lines.is_empty() {
            unshown.insert(id.clone(), format!("{problems:?} {lines:?}"));
        }
    }
    println!(
        "{} pooled mods; {} not shown fully; {missing_total} pool entries not gear affixes",
        pooled.len(),
        unshown.len()
    );
    for (id, why) in unshown.iter().take(40) {
        println!("  {id}: {why}");
    }
    // The fixtures, and a folder of other copies (POE2_CRAFT_ITEMS).
    let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/items");
    let mut entries: Vec<_> = std::fs::read_dir(fixtures).unwrap().flatten().collect();
    let more = std::env::var("POE2_CRAFT_ITEMS").ok();
    if let Some(more) = &more {
        entries.extend(std::fs::read_dir(more).unwrap().flatten());
    }
    entries.sort_by_key(|e| e.path());
    let mut checked_tiers = 0;
    for e in entries {
        let path = e.path();
        let fresh = more.as_ref().is_some_and(|m| path.starts_with(m));
        if path.extension().is_none_or(|x| x != "txt") {
            continue;
        }
        let Ok(parsed) = pricer_core::parse(&std::fs::read_to_string(&path).unwrap()) else {
            continue;
        };
        match item::from_parsed(&parsed, &data, &coe, &d) {
            Ok((it, base)) => {
                println!(
                    "{}: {} ({}) ilvl {}",
                    path.file_name().unwrap().to_string_lossy(),
                    base.name,
                    base.id,
                    it.item_level
                );
                let (p, _) = pool::pool_for(&data, &coe, base);
                // Each matched mod's tier is the one the game's copy shows.
                for pm in &parsed.mods {
                    let Some(shown) = pm.tier else { continue };
                    let lines: Vec<String> = pm.lines.iter().map(|l| l.text.clone()).collect();
                    let ours = it
                        .mods
                        .iter()
                        .find(|m| m.lines == lines && m.id.is_some())
                        .and_then(|m| data.mod_by_id(m.id.as_deref()?))
                        .map(|d| pricer_core::craft::orbs::tier(d, &p));
                    if let Some(ours) = ours {
                        checked_tiers += 1;
                        // The fixtures are older patches' copies (a tier
                        // added since moves the rest); the folder's are 1.0.
                        if ours != shown as usize {
                            println!("  tier {shown} in the copy, {ours} now: {:?}", pm.name);
                            assert!(!fresh, "{}: {:?}", path.display(), pm.name);
                        }
                    }
                }
                for m in &it.mods {
                    let tier =
                        m.id.as_deref()
                            .and_then(|id| data.mod_by_id(id))
                            .map(|d| pricer_core::craft::orbs::tier(d, &p));
                    println!(
                        "    {:?} {:?} {:?} tier {tier:?} {:?} {:?}",
                        m.affix, m.name, m.id, m.values, m.lines
                    );
                }
            }
            Err(why) => println!(
                "{}: not opened: {why}",
                path.file_name().unwrap().to_string_lossy()
            ),
        }
    }
    println!("{checked_tiers} tiers checked against the copies");
}
