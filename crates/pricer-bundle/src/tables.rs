//! The game's data tables the overlay uses, read with the layouts worked
//! out by hand (GGG publishes none; see `dat`). Each read checks a row
//! whose values are known before trusting the rest: when a patch moves a
//! column, the read fails with a clear error instead of giving wrong data.

use pricer_core::game_data::{Anoint, AreaInfo, ExchangeItem, GameData, GemArt};

use crate::dat::Dat;
use crate::{Error, GameFiles};

pub const WORLD_AREAS: &str = "Data/Balance/WorldAreas.datc64";
pub const EXCHANGE: &str = "Data/Balance/CurrencyExchange.datc64";
pub const EXCHANGE_CATEGORIES: &str = "Data/Balance/CurrencyExchangeCategories.datc64";
pub const BASE_ITEMS: &str = "Data/Balance/BaseItemTypes.datc64";
pub const ITEM_VISUALS: &str = "Data/Balance/ItemVisualIdentity.datc64";
pub const ANOINT_RECIPES: &str = "Data/Balance/BlightCraftingRecipes.datc64";
pub const ANOINT_RESULTS: &str = "Data/Balance/BlightCraftingResults.datc64";
pub const EMOTIONS: &str = "Data/Balance/BlightCraftingItems.datc64";
pub const PASSIVES: &str = "Data/Balance/PassiveSkills.datc64";
pub const ACTIVE_SKILLS: &str = "Data/Balance/ActiveSkills.datc64";

/// Every table [`read`] needs, for `GameFiles::open_for`.
pub const ALL: &[&str] = &[
    WORLD_AREAS,
    EXCHANGE,
    EXCHANGE_CATEGORIES,
    BASE_ITEMS,
    ITEM_VISUALS,
    ANOINT_RECIPES,
    ANOINT_RESULTS,
    EMOTIONS,
    PASSIVES,
    ACTIVE_SKILLS,
];

/// Reads everything `GameData` holds.
pub fn read(files: &GameFiles) -> Result<GameData, Error> {
    let dat = |path: &str| -> Result<Dat, Error> {
        let name = path.rsplit('/').next().unwrap_or(path);
        Dat::parse(files.read(path)?, name)
    };
    let bases = dat(BASE_ITEMS)?;
    // Pictures are a nicety: without them, the rest still reads.
    let pictures = dat(ITEM_VISUALS).and_then(|visuals| pictures(&bases, &visuals));
    let (gems, items) = match pictures {
        Ok((gems, items)) => (Ok(gems), items),
        Err(e) => (Err(e), Vec::new()),
    };
    // So are anoints.
    let anointed = (|| {
        anoints(
            &dat(ANOINT_RECIPES)?,
            &dat(ANOINT_RESULTS)?,
            &dat(EMOTIONS)?,
            &dat(PASSIVES)?,
        )
    })();
    // And skills' icons.
    let skills = dat(ACTIVE_SKILLS).and_then(|active| skill_icons(&active));
    Ok(GameData {
        skill_art: skills.as_ref().map(Clone::clone).unwrap_or_default(),
        skill_art_error: skills.err().map(|e| e.to_string()),
        item_art: items,
        areas: areas(&dat(WORLD_AREAS)?)?,
        exchange: exchange(&dat(EXCHANGE)?, &dat(EXCHANGE_CATEGORIES)?, &bases)?,
        gem_art: gems.as_ref().map(Clone::clone).unwrap_or_default(),
        gem_art_error: gems.err().map(|e| e.to_string()),
        anoint_error: anointed.as_ref().err().map(|e| e.to_string()),
        anoints: anointed.unwrap_or_default(),
    })
}

fn changed(dat: &Dat, what: &str) -> Error {
    Error::Format(format!(
        "{}: {what}; the game changed this table, so it isn't read",
        dat.name()
    ))
}

/// `WorldAreas`: id 0, name 8, act 16, is-town 20, has-waypoint 21,
/// connections 22 (a list), area level 38.
pub fn areas(dat: &Dat) -> Result<Vec<AreaInfo>, Error> {
    let mut out = Vec::with_capacity(dat.rows().min(1 << 16));
    for row in 0..dat.rows() {
        out.push(AreaInfo {
            id: dat.string(row, 0)?,
            name: dat.string(row, 8)?,
            act: u32::try_from(dat.i32(row, 16)?).unwrap_or(0),
            town: dat.bool(row, 20)?,
            waypoint: dat.bool(row, 21)?,
            level: u32::try_from(dat.i32(row, 38)?).unwrap_or(0),
        });
    }
    let known = out
        .iter()
        .find(|a| a.id == "G1_town")
        .ok_or_else(|| changed(dat, "no G1_town"))?;
    if known.name != "Clearfell Encampment" || known.act != 1 || !known.town {
        return Err(changed(
            dat,
            "G1_town doesn't read as act 1's town, Clearfell Encampment",
        ));
    }
    if !(1..=100).contains(&known.level) {
        return Err(changed(dat, "G1_town's area level is out of range"));
    }
    Ok(out)
}

/// `CurrencyExchange`: the base item 0, category 16, subcategory 32 (row
/// references); `CurrencyExchangeCategories`: id 0, name 8;
/// `BaseItemTypes`: id 0, name 32.
pub fn exchange(exchange: &Dat, categories: &Dat, bases: &Dat) -> Result<Vec<ExchangeItem>, Error> {
    let category_names = (0..categories.rows())
        .map(|r| categories.string(r, 8))
        .collect::<Result<Vec<_>, _>>()?;
    let name_of = |r: Option<usize>| -> String {
        r.and_then(|r| category_names.get(r).cloned())
            .unwrap_or_default()
    };
    let mut out = Vec::with_capacity(exchange.rows().min(1 << 16));
    for row in 0..exchange.rows() {
        let base = exchange
            .row_ref(row, 0)?
            .filter(|&b| b < bases.rows())
            .ok_or_else(|| changed(exchange, "an item names no base item"))?;
        let name = bases.string(base, 32)?;
        if name.is_empty() {
            continue;
        }
        out.push(ExchangeItem {
            name,
            category: name_of(exchange.row_ref(row, 16)?),
            subcategory: name_of(exchange.row_ref(row, 32)?),
        });
    }
    let known = out.iter().find(|i| i.name == "Orb of Augmentation");
    if known.is_none_or(|i| i.category != "Currency") {
        return Err(changed(exchange, "the Orb of Augmentation isn't Currency"));
    }
    Ok(out)
}

/// Gems' ids in `BaseItemTypes`: most are under `Gems/`, some (Ambrosia I,
/// Fireball, Rageforged I...) under `Gem/`.
const GEM_IDS: [&str; 2] = ["Metadata/Items/Gems/", "Metadata/Items/Gem/"];
/// Where gems' pictures are.
const GEM_ART: &str = "Art/2DItems/Gems/";

/// Each skill and support gem's picture: `BaseItemTypes` (id 0, name 32)
/// names its `ItemVisualIdentity` row, whose picture is a `.dds` path.
/// Those two columns aren't pinned down by hand: each is the one that
/// reads right for most rows (the visuals' column whose strings are
/// `.dds` paths; the bases' column that takes the gems to the most
/// different pictures under `Art/2DItems/Gems/`), and a patch that leaves
/// no such column is an error.
pub fn gem_art(bases: &Dat, visuals: &Dat) -> Result<Vec<GemArt>, Error> {
    pictures(bases, visuals).map(|(gems, _)| gems)
}

/// Gems' pictures ([`gem_art`]), and every other named item's (gear,
/// flasks, runes...: `Metadata/Items/` bases whose picture is under
/// `Art/2DItems/`), by the same columns. Each name once, sorted.
pub fn pictures(bases: &Dat, visuals: &Dat) -> Result<(Vec<GemArt>, Vec<GemArt>), Error> {
    // The visuals' columns of pictures: strings that are `Art/...dds` paths
    // in most of the first rows. (A table can have several, and a column
    // read from the middle of a string can look like one too: the pair of
    // columns that reads the gems right decides.)
    let sample = visuals.rows().min(200);
    let dds_cols: Vec<usize> = (0..visuals.row_size().saturating_sub(7))
        .filter(|&col| {
            let paths = (0..sample)
                .filter(|&r| {
                    visuals
                        .string(r, col)
                        .is_ok_and(|s| s.starts_with("Art/") && s.ends_with(".dds"))
                })
                .count();
            paths * 2 > sample
        })
        .collect();
    if dds_cols.is_empty() {
        return Err(changed(visuals, "no column of .dds paths"));
    }
    let art_of = |r: usize, dds_col: usize| -> Option<String> {
        (r < visuals.rows())
            .then(|| visuals.string(r, dds_col).ok())
            .flatten()
            .filter(|s| s.ends_with(".dds"))
    };
    let mut gems = Vec::new();
    let mut others = Vec::new();
    for row in 0..bases.rows() {
        let id = bases.string(row, 0)?;
        let gem = GEM_IDS.iter().any(|p| id.starts_with(p));
        if gem || id.starts_with("Metadata/Items/") {
            let name = bases.string(row, 32)?;
            if name.is_empty() {
            } else if gem {
                gems.push((row, name));
            } else {
                others.push((row, name));
            }
        }
    }
    if gems.len() < 10 {
        return Err(changed(bases, "too few gems"));
    }
    // After the name and the columns read by hand (drop level 48): the
    // pair taking the gems to the most different pictures (a column of
    // zeros would take every gem to the first row's).
    let mut best = (0, 0, 0, 0); // distinct, hits, base column, visuals column
    for &dds_col in &dds_cols {
        for col in 52..bases.row_size().saturating_sub(7) {
            let arts: Vec<String> = gems
                .iter()
                .filter_map(|(row, _)| {
                    bases
                        .row_ref(*row, col)
                        .ok()
                        .flatten()
                        .and_then(|r| art_of(r, dds_col))
                })
                .filter(|a| a.starts_with(GEM_ART))
                .collect();
            let distinct = arts.iter().collect::<std::collections::HashSet<_>>().len();
            if distinct > best.0 {
                best = (distinct, arts.len(), col, dds_col);
            }
        }
    }
    let (_, hits, col, dds_col) = best;
    if hits * 5 < gems.len() * 4 {
        return Err(changed(
            bases,
            "no column takes the gems to their pictures under Art/2DItems/Gems/",
        ));
    }
    let arts = |list: Vec<(usize, String)>, under: &str| {
        let mut out: Vec<GemArt> = list
            .into_iter()
            .filter_map(|(row, name)| {
                let art = bases
                    .row_ref(row, col)
                    .ok()
                    .flatten()
                    .and_then(|r| art_of(r, dds_col))
                    .filter(|a| a.starts_with(under))?;
                Some(GemArt { name, art })
            })
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out.dedup_by(|a, b| a.name == b.name);
        out
    };
    Ok((arts(gems, ""), arts(others, "Art/2DItems/")))
}

/// A skill every patch has, to find `ActiveSkills`' name column by: its
/// id, and the name the game shows.
const KNOWN_SKILL: (&str, &str) = ("viper_strike", "Viper Strike");
/// Where skills' icons are (the skill bar's pictures).
const SKILL_ICONS: &str = "Art/2DArt/SkillIcons/";

/// Every active skill's icon, by the name the game shows it under:
/// `ActiveSkills` (id 0; the name 8 and the icon 40 in PoE2 1.0, a `.dds`
/// path under `Art/2DArt/SkillIcons/`). Neither column is trusted by
/// number: the name's is the column holding "Viper Strike" on
/// `viper_strike`'s row, the icon's the column most rows hold a skill
/// icon's path in, so a patch that adds a column before them still reads
/// right, and one that leaves neither is an error. Names with a
/// placeholder in them ("Cloud of Vipers (<<support_context_attack>>)",
/// a support's own attack) are left out; a name used by several rows
/// keeps the first row's icon. Each name once, sorted.
pub fn skill_icons(active: &Dat) -> Result<Vec<GemArt>, Error> {
    let last_col = active.row_size().saturating_sub(7);
    let known = (0..active.rows())
        .find(|&r| active.string(r, 0).is_ok_and(|id| id == KNOWN_SKILL.0))
        .ok_or_else(|| changed(active, "no viper_strike row"))?;
    let name_col = (8..last_col)
        .find(|&c| active.string(known, c).is_ok_and(|n| n == KNOWN_SKILL.1))
        .ok_or_else(|| changed(active, "no column names Viper Strike"))?;
    let icon_of = |r: usize, c: usize| {
        active
            .string(r, c)
            .ok()
            .filter(|s| s.starts_with(SKILL_ICONS) && s.ends_with(".dds"))
    };
    let (icon_col, icons) = (0..last_col)
        .map(|c| {
            (
                c,
                (0..active.rows())
                    .filter(|&r| icon_of(r, c).is_some())
                    .count(),
            )
        })
        .max_by_key(|&(_, n)| n)
        .unwrap_or((0, 0));
    if icons * 2 < active.rows() {
        return Err(changed(active, "no column of skill icons"));
    }
    let mut out: Vec<GemArt> = (0..active.rows())
        .filter_map(|r| {
            let name = active.string(r, name_col).ok()?;
            if name.trim().is_empty() || name.contains("<<") {
                return None;
            }
            Some(GemArt {
                name,
                art: icon_of(r, icon_col)?,
            })
        })
        .collect();
    // Stable: among rows of one name, the first row's stays first.
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out.dedup_by(|a, b| a.name == b.name);
    Ok(out)
}

/// A Distilled Emotion every anoint is made of (the game's short names).
const KNOWN_EMOTION: &str = "Paranoia";

/// Anoints: `BlightCraftingRecipes` (the result 8, a row reference; the
/// emotions 24, a list of `BlightCraftingItems` rows), `BlightCraftingResults`
/// (the notable 24, a `PassiveSkills` row), `BlightCraftingItems` (tier 16;
/// the short name: the string column that reads as the emotions' names,
/// "Paranoia" among them), `PassiveSkills` (id 0, as Path of Building's
/// tree names its nodes' `stringId`). Each anoint is three emotions, the
/// first recipe the lowest emotion three times.
pub fn anoints(
    recipes: &Dat,
    results: &Dat,
    emotions: &Dat,
    passives: &Dat,
) -> Result<Vec<Anoint>, Error> {
    let name_col = (0..emotions.row_size().saturating_sub(7))
        .find(|&col| {
            let names: Vec<String> = (0..emotions.rows())
                .filter_map(|r| emotions.string(r, col).ok())
                .collect();
            names.len() == emotions.rows()
                && names.iter().any(|n| n == KNOWN_EMOTION)
                && names
                    .iter()
                    .all(|n| !n.is_empty() && n.len() < 30 && !n.contains('/'))
        })
        .ok_or_else(|| changed(emotions, "no column of the emotions' names"))?;
    let names: Vec<String> = (0..emotions.rows())
        .map(|r| emotions.string(r, name_col))
        .collect::<Result<_, _>>()?;
    let tiers: Vec<i32> = (0..emotions.rows())
        .map(|r| emotions.i32(r, 16))
        .collect::<Result<_, _>>()?;
    let mut out = Vec::with_capacity(recipes.rows().min(1 << 14));
    let mut empty = 0;
    for row in 0..recipes.rows() {
        let items = recipes.row_refs(row, 24)?;
        if items.len() != 3 || items.iter().any(|&i| i >= names.len()) {
            return Err(changed(recipes, "a recipe isn't three emotions"));
        }
        let result = recipes
            .row_ref(row, 8)?
            .filter(|&r| r < results.rows())
            .ok_or_else(|| changed(recipes, "a recipe names no result"))?;
        // Some results are wholly empty (no passive: retired anoints, 58 of
        // 1018 in 1.0): their recipes give nothing.
        let Some(passive) = results.row_ref(result, 24)? else {
            empty += 1;
            continue;
        };
        if passive >= passives.rows() {
            return Err(changed(
                results,
                "a result names a passive past the table's end",
            ));
        }
        let node = passives.string(passive, 0)?;
        if node.is_empty() {
            return Err(changed(passives, "a passive has no id"));
        }
        if row == 0 {
            let lowest = tiers.iter().min().copied();
            if items.iter().any(|&i| Some(tiers[i]) != lowest) {
                return Err(changed(
                    recipes,
                    "the first recipe isn't the lowest emotion thrice",
                ));
            }
        }
        out.push(Anoint {
            node,
            emotions: items.iter().map(|&i| names[i].clone()).collect(),
        });
    }
    if out.len() < 100 || empty * 4 > recipes.rows() {
        return Err(changed(recipes, "too few anoints"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dat::tests::{table, utf16};

    /// A string field: the offset its text will have in `var`.
    fn put(var: &mut Vec<u8>, s: &str) -> [u8; 8] {
        let at = 8 + var.len() as u64;
        var.extend(utf16(s));
        at.to_le_bytes()
    }

    fn area_row(
        var: &mut Vec<u8>,
        id: &str,
        name: &str,
        act: i32,
        town: bool,
        level: i32,
    ) -> Vec<u8> {
        let mut row = Vec::new();
        row.extend(put(var, id));
        row.extend(put(var, name));
        row.extend(act.to_le_bytes());
        row.push(u8::from(town));
        row.push(1);
        row.extend([0; 16]);
        row.extend(level.to_le_bytes());
        row.extend([0; 6]); // more columns the overlay doesn't read
        row
    }

    #[test]
    fn areas_read_and_are_checked() {
        let mut var = Vec::new();
        let rows = [
            area_row(&mut var, "G1_town", "Clearfell Encampment", 1, true, 15),
            area_row(&mut var, "G1_4", "The Grelwood", 1, false, 4),
        ];
        let dat = Dat::parse(table(&rows, &var), "worldareas").unwrap();
        let read = areas(&dat).unwrap();
        assert_eq!(
            read[1],
            AreaInfo {
                id: "G1_4".into(),
                name: "The Grelwood".into(),
                act: 1,
                town: false,
                waypoint: true,
                level: 4,
            }
        );

        // The known row reading wrong means the layout moved.
        let mut var = Vec::new();
        let rows = [area_row(
            &mut var,
            "G1_town",
            "Clearfell Encampment",
            2,
            true,
            15,
        )];
        let dat = Dat::parse(table(&rows, &var), "worldareas").unwrap();
        let err = areas(&dat).unwrap_err().to_string();
        assert!(err.contains("the game changed this table"), "{err}");
    }

    #[test]
    fn exchange_items_get_their_names_and_categories() {
        let mut cat_var = Vec::new();
        let cats = ["Currency", "Conquerors"]
            .map(|c| [put(&mut cat_var, c), put(&mut cat_var, c)].concat());
        let categories = Dat::parse(table(&cats, &cat_var), "cats").unwrap();

        let mut base_var = Vec::new();
        let bases = ["Orb of Augmentation", "Crimson Iron"].map(|n| {
            let mut row = put(&mut base_var, "Metadata/x").to_vec();
            row.extend([0; 24]);
            row.extend(put(&mut base_var, n));
            row
        });
        let bases = Dat::parse(table(&bases, &base_var), "bases").unwrap();

        let rref = |r: u64| [r.to_le_bytes(), [0; 8]].concat();
        let none = [0xFE; 16].to_vec();
        let rows = [
            [rref(0), rref(0), rref(0)].concat(),
            [rref(1), rref(1), none].concat(),
        ];
        let exchange_dat = Dat::parse(table(&rows, &[]), "exchange").unwrap();
        let items = exchange(&exchange_dat, &categories, &bases).unwrap();
        assert_eq!(
            items[1],
            ExchangeItem {
                name: "Crimson Iron".into(),
                category: "Conquerors".into(),
                subcategory: String::new(),
            }
        );
        assert_eq!(items[0].category, "Currency");
    }

    /// Bases: id 0, name 32, then a visual identity reference at 60 among
    /// other numbers; visuals: id 0, picture 8.
    #[test]
    fn gems_pictures_are_found_by_the_columns_that_read_right() {
        let mut vis_var = Vec::new();
        let visuals: Vec<Vec<u8>> = (0..12)
            .map(|i| {
                let art = if i == 11 {
                    "Art/2DItems/Rings/IronRing.dds".to_owned()
                } else {
                    format!("Art/2DItems/Gems/New/Gem{i}.dds")
                };
                [
                    put(&mut vis_var, &format!("Vis{i}")),
                    put(&mut vis_var, &art),
                ]
                .concat()
            })
            .collect();
        let visuals = Dat::parse(table(&visuals, &vis_var), "visuals").unwrap();
        let mut base_var = Vec::new();
        let base = |var: &mut Vec<u8>, id: &str, name: &str, vis: u64| {
            let mut row = put(var, id).to_vec();
            row.extend([0; 24]);
            row.extend(put(var, name));
            row.extend([7; 20]); // drop level and others
            row.extend(vis.to_le_bytes());
            row.extend([0; 8]);
            row.extend(3u32.to_le_bytes());
            row
        };
        let mut rows: Vec<Vec<u8>> = (0..11)
            .map(|i| {
                base(
                    &mut base_var,
                    &format!("{}Gem{i}", GEM_IDS[i as usize % 2]),
                    &format!("Gem {i}"),
                    i,
                )
            })
            .collect();
        rows.push(base(
            &mut base_var,
            "Metadata/Items/Rings/Ring1",
            "Iron Ring",
            11,
        ));
        let bases = Dat::parse(table(&rows, &base_var), "bases").unwrap();
        let (art, items) = pictures(&bases, &visuals).unwrap();
        assert_eq!(art, gem_art(&bases, &visuals).unwrap());
        assert_eq!(
            items,
            [GemArt {
                name: "Iron Ring".into(),
                art: "Art/2DItems/Rings/IronRing.dds".into()
            }]
        );
        assert_eq!(art.len(), 11);
        let three = art.iter().find(|g| g.name == "Gem 3").unwrap();
        assert_eq!(three.art, "Art/2DItems/Gems/New/Gem3.dds");
        assert!(!art.iter().any(|g| g.name == "Iron Ring"));

        // No gems' pictures anywhere: the read says the table changed.
        let mut vis_var = Vec::new();
        let rows: Vec<Vec<u8>> = (0..12)
            .map(|i| {
                [
                    put(&mut vis_var, "x"),
                    put(&mut vis_var, &format!("Art/Other/{i}.dds")),
                ]
                .concat()
            })
            .collect();
        let visuals = Dat::parse(table(&rows, &vis_var), "visuals").unwrap();
        let err = gem_art(&bases, &visuals).unwrap_err().to_string();
        assert!(err.contains("the game changed this table"), "{err}");
    }

    /// Skills' icons: the name column found by Viper Strike's row, the
    /// icon column by the paths it holds; placeholders left out, a name
    /// kept once (its first row's icon).
    #[test]
    fn skills_icons_are_found_by_the_columns_that_read_right() {
        let mut var = Vec::new();
        let skill = |var: &mut Vec<u8>, id: &str, name: &str, icon: &str| {
            let mut row = put(var, id).to_vec();
            row.extend(put(var, "a description, not a name"));
            row.extend(put(var, name));
            row.extend([0; 12]);
            row.extend(put(var, icon));
            row.extend([1; 9]);
            row
        };
        let rows = vec![
            skill(
                &mut var,
                "shroud",
                "Shroud",
                "Art/2DArt/SkillIcons/ShadowSmokeBomb.dds",
            ),
            skill(
                &mut var,
                "viper_strike",
                "Viper Strike",
                "Art/2DArt/SkillIcons/ShadowVirulentStrike.dds",
            ),
            skill(
                &mut var,
                "viper_strike_2",
                "Viper Strike",
                "Art/2DArt/SkillIcons/Other.dds",
            ),
            skill(
                &mut var,
                "cloud_attack",
                "Cloud of Vipers (<<support_context_attack>>)",
                "Art/2DArt/SkillIcons/iconbasicattack.dds",
            ),
            skill(&mut var, "no_icon", "Nothing Drawn", ""),
        ];
        let active = Dat::parse(table(&rows, &var), "ActiveSkills.datc64").unwrap();
        let icons = skill_icons(&active).unwrap();
        assert_eq!(
            icons,
            [
                GemArt {
                    name: "Shroud".into(),
                    art: "Art/2DArt/SkillIcons/ShadowSmokeBomb.dds".into()
                },
                GemArt {
                    name: "Viper Strike".into(),
                    art: "Art/2DArt/SkillIcons/ShadowVirulentStrike.dds".into()
                },
            ]
        );

        // No Viper Strike: the read says the table changed.
        let rows = vec![skill(
            &mut var,
            "shroud",
            "Shroud",
            "Art/2DArt/SkillIcons/A.dds",
        )];
        let active = Dat::parse(table(&rows, &var), "ActiveSkills.datc64").unwrap();
        let err = skill_icons(&active).unwrap_err().to_string();
        assert!(err.contains("the game changed this table"), "{err}");
    }

    /// Read from the game's own table, when one is at hand
    /// (`POE2_ACTIVE_SKILLS=<ActiveSkills.datc64>`): Ches's build's skills
    /// get their skill-bar icons.
    #[test]
    #[ignore]
    fn the_games_skills_have_icons() {
        let path = std::env::var("POE2_ACTIVE_SKILLS").expect("POE2_ACTIVE_SKILLS");
        let active = Dat::parse(std::fs::read(path).unwrap(), "ActiveSkills.datc64").unwrap();
        let icons = skill_icons(&active).unwrap();
        let of = |n: &str| icons.iter().find(|g| g.name == n).map(|g| g.art.as_str());
        assert_eq!(
            of("Viper Strike"),
            Some("Art/2DArt/SkillIcons/ShadowVirulentStrike.dds")
        );
        assert_eq!(
            of("Bloodstalker"),
            Some("Art/2DArt/SkillIcons/AssassinBloodstalkerSkill.dds")
        );
        assert_eq!(
            of("Shroud"),
            Some("Art/2DArt/SkillIcons/ShadowSmokeBomb.dds")
        );
        println!("{} skills with icons", icons.len());
    }

    /// A list field: the offset its row references will have in `var`.
    fn put_refs(var: &mut Vec<u8>, refs: &[u64]) -> [u8; 16] {
        let at = 8 + var.len() as u64;
        for r in refs {
            var.extend(r.to_le_bytes());
            var.extend([0; 8]);
        }
        let mut f = [0; 16];
        f[..8].copy_from_slice(&(refs.len() as u64).to_le_bytes());
        f[8..].copy_from_slice(&at.to_le_bytes());
        f
    }

    fn key(r: u64) -> Vec<u8> {
        let mut k = r.to_le_bytes().to_vec();
        k.extend([0; 8]);
        k
    }

    #[test]
    fn anoints_are_three_emotions_to_a_notable() {
        // BlightCraftingItems: base 0, tier 16, achievements 20, use 36,
        // short name 40, a map mod 48.
        let mut ev = Vec::new();
        let emotions: Vec<Vec<u8>> = ["Ire", "Paranoia", "Greed"]
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let mut row = key(0x462 + i as u64);
                row.extend((i as i32 + 1).to_le_bytes());
                row.extend([0; 16]);
                row.extend(0i32.to_le_bytes());
                row.extend(put(&mut ev, name));
                row.extend(key(0x1752));
                row
            })
            .collect();
        let emotions = Dat::parse(table(&emotions, &ev), "items").unwrap();
        let mut pv = Vec::new();
        let passives: Vec<Vec<u8>> = ["fire75", "ailments38"]
            .iter()
            .map(|id| {
                let mut row = put(&mut pv, id).to_vec();
                row.extend([0; 12]);
                row
            })
            .collect();
        let passives = Dat::parse(table(&passives, &pv), "passives").unwrap();
        let mut sv = Vec::new();
        // A wholly empty result (a retired anoint) is the third.
        let results: Vec<Vec<u8>> = [0u64, 1, 0xFEFE_FEFE_FEFE_FEFE]
            .iter()
            .map(|&p| {
                let mut row = put(&mut sv, "Key").to_vec();
                row.extend(key(0xFEFE_FEFE_FEFE_FEFE));
                row.extend(key(p));
                row
            })
            .collect();
        let results = Dat::parse(table(&results, &sv), "results").unwrap();
        let recipe = |var: &mut Vec<u8>, result: u64, items: &[u64]| {
            let mut row = put(var, "0").to_vec();
            row.extend(key(result));
            row.extend(put_refs(var, items));
            row
        };
        let mut rv = Vec::new();
        let rows = vec![
            recipe(&mut rv, 0, &[0, 0, 0]),
            recipe(&mut rv, 1, &[1, 2, 0]),
        ];
        let recipes = Dat::parse(table(&rows, &rv), "recipes").unwrap();
        // Too few to trust as a whole table, but read right.
        let err = anoints(&recipes, &results, &emotions, &passives).unwrap_err();
        assert!(err.to_string().contains("too few anoints"), "{err}");
        let many: Vec<Vec<u8>> = (0..150)
            .map(|i| {
                let result = if i % 6 == 5 { 2 } else { i % 2 };
                recipe(
                    &mut rv,
                    result,
                    if i == 0 { &[0, 0, 0] } else { &[1, 2, 0] },
                )
            })
            .collect();
        let recipes = Dat::parse(table(&many, &rv), "recipes").unwrap();
        let got = anoints(&recipes, &results, &emotions, &passives).unwrap();
        assert_eq!(got.len(), 125, "the empty results' recipes left out");
        assert_eq!(got[0].node, "fire75");
        assert_eq!(got[0].emotions, ["Ire", "Ire", "Ire"]);
        assert_eq!(got[1].node, "ailments38");
        assert_eq!(got[1].emotions, ["Paranoia", "Greed", "Ire"]);
        // A first recipe that isn't the lowest emotion thrice: a moved column.
        // Mostly empty results: a moved column too.
        let blank: Vec<Vec<u8>> = (0..120)
            .map(|i| {
                recipe(
                    &mut rv,
                    if i % 2 == 0 { 2 } else { 0 },
                    if i == 0 { &[0, 0, 0] } else { &[1, 2, 0] },
                )
            })
            .collect();
        let recipes = Dat::parse(table(&blank, &rv), "recipes").unwrap();
        assert!(anoints(&recipes, &results, &emotions, &passives).is_err());
        let moved: Vec<Vec<u8>> = (0..120).map(|_| recipe(&mut rv, 1, &[1, 2, 0])).collect();
        let recipes = Dat::parse(table(&moved, &rv), "recipes").unwrap();
        assert!(anoints(&recipes, &results, &emotions, &passives).is_err());
    }
}
