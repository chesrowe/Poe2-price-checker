//! What the crafting simulator reads from the game: the gear `Mods` that
//! roll as prefixes and suffixes, the gear bases, the stat descriptions,
//! and each Greater and Perfect orb's lowest modifier level
//! (`TieredCurrency`). Which mods each base rolls isn't in the client's
//! files in a form that can be read exactly (`pricer_core::craft::pool`).
//!
//! The layouts were worked out on 1.0's tables (`dat`); each read checks
//! known rows first, so a patch that moves a column fails clearly.

use std::collections::BTreeSet;

use pricer_core::craft::desc;
use pricer_core::craft::omens::OmenKind;
use pricer_core::craft::{Affix, BaseDef, CraftData, CurrencyDef, ModDef, StatRange};
use pricer_core::craft::{abyss, forge, vaal};

use crate::dat::Dat;
use crate::{Error, GameFiles};

pub const MODS: &str = "Data/Balance/Mods.datc64";
pub const STATS: &str = "Data/Balance/Stats.datc64";
pub const MOD_FAMILY: &str = "Data/Balance/ModFamily.datc64";
pub const BASE_ITEMS: &str = "Data/Balance/BaseItemTypes.datc64";
pub const ITEM_CLASSES: &str = "Data/Balance/ItemClasses.datc64";
pub const TIERED_CURRENCY: &str = "Data/Balance/TieredCurrency.datc64";
pub const CURRENCY_ITEMS: &str = "Data/Balance/CurrencyItems.datc64";
pub const STAT_DESCRIPTIONS: &str = "Data/StatDescriptions/stat_descriptions.csd";

/// The files [`read`] needs.
pub const FILES: &[&str] = &[
    MODS,
    STATS,
    MOD_FAMILY,
    BASE_ITEMS,
    ITEM_CLASSES,
    TIERED_CURRENCY,
    CURRENCY_ITEMS,
    STAT_DESCRIPTIONS,
];

/// The mod domain of items (gear); other domains (jewels, flasks...) aren't
/// simulated yet.
const ITEM_DOMAIN: u32 = 1;
/// The domain of the prefixes and suffixes only a desecration reveals
/// (Ulaman's, Amanamu's and Kurgal's, among others).
const DESECRATED_DOMAIN: u32 = 28;
/// The domain of the Bloodforged suffixes, which only a Bloodmark becomes
/// (`forge`). Path of Building's exporter calls it `Bloodmarked`.
const BLOODFORGED_DOMAIN: u32 = 30;

/// Reads it all from the install (`files` opened for [`FILES`]).
pub fn read(files: &GameFiles) -> Result<CraftData, Error> {
    read_with(&|path| files.read(path))
}

/// Reads it all through `read` (a path to the file's bytes).
pub fn read_with(read: &dyn Fn(&str) -> Result<Vec<u8>, Error>) -> Result<CraftData, Error> {
    let dat = |path: &str| -> Result<Dat, Error> {
        let name = path.rsplit('/').next().unwrap_or(path);
        Dat::parse(read(path)?, name)
    };
    let names = |d: &Dat, col: usize| -> Result<Vec<String>, Error> {
        (0..d.rows()).map(|r| d.string(r, col)).collect()
    };
    let stats = names(&dat(STATS)?, 0)?;
    let families = names(&dat(MOD_FAMILY)?, 0)?;
    let classes = names(&dat(ITEM_CLASSES)?, 8)?;
    let base_dat = dat(BASE_ITEMS)?;
    let bases = bases(&base_dat, &classes)?;
    let mods = mods(&dat(MODS)?, &stats, &families)?;
    let used: BTreeSet<&str> = mods
        .iter()
        .flat_map(|m| m.stats.iter().map(|s| s.id.as_str()))
        .collect();
    let text = utf16(&read(STAT_DESCRIPTIONS)?);
    let descriptions = desc::parse(&text, |s| used.contains(s));
    if !descriptions
        .iter()
        .any(|d| d.stats.iter().any(|s| s == "additional_strength"))
    {
        return Err(Error::Format(
            "stat_descriptions.csd: no description of additional_strength".into(),
        ));
    }
    let orb_levels = orb_levels(&dat(TIERED_CURRENCY)?, &base_dat)?;
    let (omens, essences, currencies) = currency(&dat(CURRENCY_ITEMS)?, &base_dat)?;
    Ok(CraftData {
        mods,
        bases,
        descriptions,
        orb_levels,
        omens,
        essences,
        currencies,
        blood: Default::default(),
    })
}

fn changed(dat: &Dat, what: &str) -> Error {
    Error::Format(format!(
        "{}: {what}; the game changed this table, so it isn't read",
        dat.name()
    ))
}

fn utf16(bytes: &[u8]) -> String {
    let body = bytes.strip_prefix(&[0xFF, 0xFE]).unwrap_or(bytes);
    let units: Vec<u16> = body
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    String::from_utf16_lossy(&units)
}

/// `BaseItemTypes`: id 0, item class 8, name 32, mod domain 120.
fn bases(dat: &Dat, classes: &[String]) -> Result<Vec<BaseDef>, Error> {
    let mut out = Vec::new();
    for row in 0..dat.rows() {
        let domain = u32::try_from(dat.i32(row, 120)?).unwrap_or(0);
        let name = dat.string(row, 32)?;
        if domain != ITEM_DOMAIN || name.is_empty() {
            continue;
        }
        let class = dat
            .row_ref(row, 8)?
            .and_then(|c| classes.get(c).cloned())
            .unwrap_or_default();
        out.push(BaseDef {
            id: dat.string(row, 0)?,
            name,
            class,
            drop_level: u32::try_from(dat.i32(row, 48)?).unwrap_or(0),
        });
    }
    let known = out
        .iter()
        .find(|b| b.name == "Iron Ring")
        .ok_or_else(|| changed(dat, "no Iron Ring"))?;
    if known.class != "Rings" || !known.id.starts_with("Metadata/Items/Rings/") {
        return Err(changed(dat, "the Iron Ring doesn't read as a ring"));
    }
    Ok(out)
}

/// `Mods`: id 0, level 26, four stats 30/46/62/78 (row references), domain
/// 94, name 98, generation type 106 (1 prefix, 2 suffix), families 110 (a
/// list), stat ranges from 126 (min, max for each stat). (Spawn tags are at
/// 158, a list; the weights beside them are empty in the client.)
fn mods(dat: &Dat, stats: &[String], families: &[String]) -> Result<Vec<ModDef>, Error> {
    let mut out = Vec::new();
    for row in 0..dat.rows() {
        let domain = u32::try_from(dat.i32(row, 94)?).unwrap_or(0);
        // Prefixes and suffixes of gear (and the desecrated ones); the
        // corruption enchantments (generation type 5) and their Orb of
        // Sacrifice upgrades (kept with the uniques' type, 3).
        let (affix, enchant) = match (dat.i32(row, 106)?, domain) {
            (1, ITEM_DOMAIN | DESECRATED_DOMAIN) => (Affix::Prefix, false),
            (2, ITEM_DOMAIN | DESECRATED_DOMAIN | BLOODFORGED_DOMAIN) => (Affix::Suffix, false),
            (5, ITEM_DOMAIN) => (Affix::Prefix, true),
            (3, ITEM_DOMAIN) if dat.string(row, 0)?.starts_with("CorruptionUpgrade") => {
                (Affix::Prefix, true)
            }
            _ => continue,
        };
        let mut mod_stats = Vec::new();
        for k in 0..4 {
            if let Some(s) = dat.row_ref(row, 30 + 16 * k)? {
                let id = stats
                    .get(s)
                    .ok_or_else(|| changed(dat, "a stat reference is out of range"))?;
                mod_stats.push(StatRange {
                    id: id.clone(),
                    min: i64::from(dat.i32(row, 126 + 8 * k)?),
                    max: i64::from(dat.i32(row, 130 + 8 * k)?),
                });
            }
        }
        out.push(ModDef {
            id: dat.string(row, 0)?,
            name: dat.string(row, 98)?,
            affix,
            level: u32::try_from(dat.i32(row, 26)?).unwrap_or(0),
            families: dat
                .row_refs(row, 110)?
                .into_iter()
                .filter_map(|f| families.get(f).cloned())
                .collect(),
            stats: mod_stats,
            enchant,
        });
    }
    let known = out
        .iter()
        .find(|m| m.id == "Strength1")
        .ok_or_else(|| changed(dat, "no Strength1"))?;
    let reads_right = known.name == "of the Brute"
        && known.affix == Affix::Suffix
        && known.level == 1
        && known.families == ["Strength"]
        && known.stats
            == [StatRange {
                id: "additional_strength".into(),
                min: 5,
                max: 8,
            }];
    if !reads_right {
        return Err(changed(dat, "Strength1 doesn't read as +(5-8) to Strength"));
    }
    Ok(out)
}

/// `TieredCurrency`: the orb 0 (a base item), its tier 16 (2 Greater, 3
/// Perfect), the lowest modifier level 20.
fn orb_levels(dat: &Dat, bases: &Dat) -> Result<Vec<(String, u32)>, Error> {
    let mut out = Vec::new();
    for row in 0..dat.rows() {
        let Some(base) = dat.row_ref(row, 0)?.filter(|&b| b < bases.rows()) else {
            continue;
        };
        let name = bases.string(base, 32)?;
        let tier = dat.i32(row, 16)?;
        let level = u32::try_from(dat.i32(row, 20)?).unwrap_or(0);
        let expected_tier = if name.starts_with("Greater ") {
            2
        } else if name.starts_with("Perfect ") {
            3
        } else {
            return Err(changed(dat, "an orb is neither Greater nor Perfect"));
        };
        if tier != expected_tier || !(1..=100).contains(&level) {
            return Err(changed(dat, "an orb's tier or level reads wrong"));
        }
        out.push((name, level));
    }
    if !out.iter().any(|(n, _)| n == "Greater Exalted Orb") {
        return Err(changed(dat, "no Greater Exalted Orb"));
    }
    Ok(out)
}

/// The omens, the essences and alloys, and the other currency the simulator
/// uses ([`pricer_core::craft::vaal`], [`pricer_core::craft::abyss`]).
type Currencies = (Vec<CurrencyDef>, Vec<CurrencyDef>, Vec<CurrencyDef>);

/// `CurrencyItems`: the item 0 (a base item; its name at 32), what it
/// does 56. The omens the simulator applies ([`OmenKind`]), the essences
/// and alloys, and the Vaal Orb, Architect's Orb, Orbs of Sacrifice,
/// bones and reforging materials.
fn currency(dat: &Dat, bases: &Dat) -> Result<Currencies, Error> {
    let mut omens = Vec::new();
    let mut essences = Vec::new();
    let mut others = Vec::new();
    for row in 0..dat.rows() {
        let Some(base) = dat.row_ref(row, 0)?.filter(|&b| b < bases.rows()) else {
            continue;
        };
        let id = bases.string(base, 0)?;
        if vaal::Corrupting::from_id(&id).is_some()
            || abyss::Bone::from_id(&id).is_some()
            || forge::Material::from_id(&id).is_some()
        {
            let name = bases.string(base, 32)?;
            let text = shown(&dat.string(row, 56)?);
            others.push(CurrencyDef { id, name, text });
            continue;
        }
        let omen = OmenKind::from_id(&id).is_some();
        let essence = id.starts_with("Metadata/Items/Currency/Currency")
            && (id.contains("Essence") || id.contains("VerisiumAlloy"));
        if !omen && !essence {
            continue;
        }
        let name = bases.string(base, 32)?;
        let text = shown(&dat.string(row, 56)?);
        if omen {
            if !name.starts_with("Omen of ") {
                return Err(changed(dat, "an omen's name reads wrong"));
            }
            omens.push(CurrencyDef { id, name, text });
        } else if text.starts_with("Upgrades a Magic item to a Rare item")
            || text.starts_with("Removes a random modifier and augments")
        {
            // Incubators and fossils that name essences say otherwise.
            essences.push(CurrencyDef { id, name, text });
        }
    }
    let named = |list: &[CurrencyDef], id: &str, name: &str| {
        list.iter()
            .any(|o| o.id == id && o.name == name && !o.text.is_empty())
    };
    if !named(
        &omens,
        OmenKind::GreaterExaltation.id(),
        "Omen of Greater Exaltation",
    ) {
        return Err(changed(dat, "no Omen of Greater Exaltation"));
    }
    if !named(
        &essences,
        "Metadata/Items/Currency/CurrencyEssenceLife",
        "Essence of the Body",
    ) {
        return Err(changed(dat, "no Essence of the Body"));
    }
    if !named(&others, vaal::VAAL_ORB, "Vaal Orb") {
        return Err(changed(dat, "no Vaal Orb"));
    }
    if !named(
        &others,
        "Metadata/Items/Currency/AbyssalBenchTicketWeaponLow",
        "Gnawed Jawbone",
    ) {
        return Err(changed(dat, "no Gnawed Jawbone"));
    }
    Ok((omens, essences, others))
}

/// The game's text as it shows: `[Prefix|prefix]` → `prefix`, lines
/// joined by spaces.
fn shown(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        out.push_str(&rest[..open]);
        let Some(close) = rest[open..].find(']') else {
            out.push_str(&rest[open..]);
            rest = "";
            break;
        };
        let inner = &rest[open + 1..open + close];
        out.push_str(inner.rsplit('|').next().unwrap_or(inner));
        rest = &rest[open + close + 1..];
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dat::tests::{table, utf16 as utf16z};

    #[test]
    fn orb_levels_read_and_are_checked() {
        let mut var = Vec::new();
        let mut put = |s: &str| {
            let at = 8 + var.len() as u64;
            var.extend(utf16z(s));
            at.to_le_bytes()
        };
        let base_rows: Vec<Vec<u8>> = ["Greater Exalted Orb", "Perfect Exalted Orb"]
            .iter()
            .map(|n| {
                let mut row = put("Metadata/x").to_vec();
                row.extend([0; 24]);
                row.extend(put(n));
                row
            })
            .collect();
        let bases = Dat::parse(table(&base_rows, &var), "bases").unwrap();
        let row = |base: u64, tier: i32, level: i32| {
            let mut r = base.to_le_bytes().to_vec();
            r.extend([0; 8]);
            r.extend(tier.to_le_bytes());
            r.extend(level.to_le_bytes());
            r.extend([0xFE; 16]);
            r
        };
        let good = Dat::parse(table(&[row(0, 2, 35), row(1, 3, 50)], &[]), "tiered").unwrap();
        assert_eq!(
            orb_levels(&good, &bases).unwrap(),
            [
                ("Greater Exalted Orb".to_owned(), 35),
                ("Perfect Exalted Orb".to_owned(), 50)
            ]
        );
        let moved = Dat::parse(table(&[row(0, 35, 2)], &[]), "tiered").unwrap();
        assert!(orb_levels(&moved, &bases).is_err());
    }

    #[test]
    fn omens_and_essences_read_with_their_text_as_shown() {
        let mut var = Vec::new();
        let mut put = |s: &str| {
            let at = 8 + var.len() as u64;
            var.extend(utf16z(s));
            at.to_le_bytes()
        };
        let base = |put: &mut dyn FnMut(&str) -> [u8; 8], id: &str, name: &str| {
            let mut row = put(id).to_vec();
            row.extend([0; 24]);
            row.extend(put(name));
            row
        };
        let base_rows = vec![
            base(
                &mut put,
                OmenKind::GreaterExaltation.id(),
                "Omen of Greater Exaltation",
            ),
            base(
                &mut put,
                "Metadata/Items/Currency/CurrencyAddModToRare",
                "Exalted Orb",
            ),
            base(
                &mut put,
                "Metadata/Items/Currency/CurrencyEssenceLife",
                "Essence of the Body",
            ),
            base(
                &mut put,
                "Metadata/Items/Currency/CurrencyIncubationEssence",
                "Whispering Incubator",
            ),
            base(&mut put, vaal::VAAL_ORB, "Vaal Orb"),
            base(
                &mut put,
                "Metadata/Items/Currency/AbyssalBenchTicketWeaponLow",
                "Gnawed Jawbone",
            ),
            base(
                &mut put,
                "Metadata/Items/Currency/ConquerorsReforgeWeaponHigh",
                "Sovereign Iron",
            ),
        ];
        let bases = Dat::parse(table(&base_rows, &var), "bases").unwrap();
        let mut var = Vec::new();
        let mut put = |s: &str| {
            let at = 8 + var.len() as u64;
            var.extend(utf16z(s));
            at.to_le_bytes()
        };
        let omen = put(
            "While this item is active in your inventory your next\r\n[ExaltedOrb|Exalted Orb] will add two random [Modifier|modifiers]",
        );
        let essence = put(
            "Upgrades a [ItemRarity|Magic] item to a [ItemRarity|Rare] item, adding a guaranteed modifier",
        );
        let incubator = put("Adds an incubated Essence item to an equippable item");
        let vaal_text = put("Modifies an item unpredictably and [Corrupted|Corrupts] it");
        let bone = put("[Abyssalify|Desecrates] a [ItemRarity|Rare] Weapon or [Quiver]");
        let iron = put("Replaces a modifier with a [Forgemark|Perfect Forgemark]");
        let row = |base: u64, text: [u8; 8]| {
            let mut r = base.to_le_bytes().to_vec();
            r.extend([0; 48]);
            r.extend(text);
            r
        };
        let rows = [
            row(0, omen),
            row(1, omen),
            row(2, essence),
            row(3, incubator),
            row(4, vaal_text),
            row(5, bone),
            row(6, iron),
        ];
        let items = Dat::parse(table(&rows, &var), "currency").unwrap();
        let (omens, essences, others) = currency(&items, &bases).unwrap();
        assert_eq!(
            others
                .iter()
                .map(|c| (c.name.as_str(), c.text.as_str()))
                .collect::<Vec<_>>(),
            [
                ("Vaal Orb", "Modifies an item unpredictably and Corrupts it"),
                ("Gnawed Jawbone", "Desecrates a Rare Weapon or Quiver"),
                (
                    "Sovereign Iron",
                    "Replaces a modifier with a Perfect Forgemark"
                )
            ]
        );
        assert_eq!(omens.len(), 1, "only omens");
        assert_eq!(omens[0].name, "Omen of Greater Exaltation");
        assert_eq!(
            omens[0].text,
            "While this item is active in your inventory your next Exalted Orb will add two random modifiers"
        );
        assert_eq!(essences.len(), 1, "not the incubator");
        assert_eq!(
            essences[0].text,
            "Upgrades a Magic item to a Rare item, adding a guaranteed modifier"
        );
        let without = |skip: usize| {
            let kept: Vec<Vec<u8>> = rows
                .iter()
                .enumerate()
                .filter(|&(i, _)| i != skip)
                .map(|(_, r)| r.clone())
                .collect();
            Dat::parse(table(&kept, &var), "currency").unwrap()
        };
        // Each one the reader checks for: missing, the table isn't read.
        for skip in [2, 4, 5] {
            assert!(currency(&without(skip), &bases).is_err(), "row {skip}");
        }
        let no_omen = Dat::parse(table(&rows[1..], &var), "currency").unwrap();
        assert!(currency(&no_omen, &bases).is_err());
    }
}
