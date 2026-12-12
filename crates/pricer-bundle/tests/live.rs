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
