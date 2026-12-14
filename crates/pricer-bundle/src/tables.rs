//! The game's data tables the overlay uses, read with the layouts worked
//! out by hand (GGG publishes none; see `dat`). Each read checks a row
//! whose values are known before trusting the rest: when a patch moves a
//! column, the read fails with a clear error instead of giving wrong data.

use pricer_core::game_data::{AreaInfo, ExchangeItem, GameData};

use crate::dat::Dat;
use crate::{Error, GameFiles};

pub const WORLD_AREAS: &str = "Data/Balance/WorldAreas.datc64";
pub const EXCHANGE: &str = "Data/Balance/CurrencyExchange.datc64";
pub const EXCHANGE_CATEGORIES: &str = "Data/Balance/CurrencyExchangeCategories.datc64";
pub const BASE_ITEMS: &str = "Data/Balance/BaseItemTypes.datc64";

/// Every table [`read`] needs, for `GameFiles::open_for`.
pub const ALL: &[&str] = &[WORLD_AREAS, EXCHANGE, EXCHANGE_CATEGORIES, BASE_ITEMS];

/// Reads everything `GameData` holds.
pub fn read(files: &GameFiles) -> Result<GameData, Error> {
    let dat = |path: &str| -> Result<Dat, Error> {
        let name = path.rsplit('/').next().unwrap_or(path);
        Dat::parse(files.read(path)?, name)
    };
    Ok(GameData {
        areas: areas(&dat(WORLD_AREAS)?)?,
        exchange: exchange(
            &dat(EXCHANGE)?,
            &dat(EXCHANGE_CATEGORIES)?,
            &dat(BASE_ITEMS)?,
        )?,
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
}
