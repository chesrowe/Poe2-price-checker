//! Checks against a real install: `#[ignore]`, run by hand.
//! POE2_GAME_DIR="F:/SteamLibrary/steamapps/common/Path of Exile 2" cargo test -p pricer-bundle --test live -- --ignored --nocapture

use std::path::PathBuf;
use std::time::Instant;

use pricer_bundle::GameFiles;

fn game_dir() -> PathBuf {
    std::env::var_os("POE2_GAME_DIR")
        .map(PathBuf::from)
        .expect("set POE2_GAME_DIR to the game's folder")
}

#[test]
#[ignore = "reads the game's files"]
fn a_currency_icon_is_read() {
    let path = "Art/2DItems/Currency/CurrencyAddModToRare.dds";
    let started = Instant::now();
    let files = GameFiles::open_for(&game_dir(), &[path, "Art/Not/There.dds"]).unwrap();
    println!(
        "{} files indexed in {:?}",
        files.file_count(),
        started.elapsed()
    );
    assert_eq!(files.file_count(), 1, "only the one that exists");
    assert!(files.contains(path));
    let started = Instant::now();
    let bytes = files.read(path).unwrap();
    println!("{path}: {} bytes in {:?}", bytes.len(), started.elapsed());
    let image = pricer_bundle::dds::decode(&bytes).unwrap();
    println!("{}x{}", image.width, image.height);
    if let Some(out) = std::env::var_os("POE2_ICON_OUT") {
        std::fs::write(&out, pricer_bundle::dds::to_png(&image).unwrap()).unwrap();
        println!("wrote {}", PathBuf::from(out).display());
    }
}

#[test]
#[ignore = "reads the game's files"]
fn the_data_tables_read_with_their_layouts() {
    let started = Instant::now();
    let files = GameFiles::open_for(&game_dir(), pricer_bundle::tables::ALL).unwrap();
    let data = pricer_bundle::tables::read(&files).unwrap();
    println!(
        "{} areas, {} exchange items in {:?}",
        data.areas.len(),
        data.exchange.len(),
        started.elapsed()
    );
    let grelwood = data.area("G1_4").unwrap();
    assert_eq!((grelwood.name.as_str(), grelwood.act), ("The Grelwood", 1));
    for id in [
        "G2_town",
        "G3_town",
        "G4_town",
        "G5_town",
        "MapSpiderWoods",
        "HideoutShoreline",
    ] {
        let a = data.area(id).unwrap();
        println!(
            "{id}: {} (act {}, level {}, town {})",
            a.name, a.act, a.level, a.town
        );
    }
    let mut categories: Vec<(&str, &str)> = data
        .exchange
        .iter()
        .map(|i| (i.category.as_str(), i.subcategory.as_str()))
        .collect();
    categories.sort_unstable();
    categories.dedup();
    println!("{} categories: {categories:?}", categories.len());
    let iron = data
        .exchange
        .iter()
        .find(|i| i.name == "Crimson Iron")
        .unwrap();
    println!("Crimson Iron: {} / {}", iron.category, iron.subcategory);
}
