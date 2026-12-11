//! Prints how every fixture's mod lines match stats: `cargo run -p pricer-core --example match_fixtures`.

fn main() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/items");
    let mut paths: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "txt"))
        .collect();
    paths.sort();
    for path in paths {
        let item = pricer_core::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let matched = pricer_core::matching::match_item(&item);
        println!("=== {}", path.file_name().unwrap().to_string_lossy());
        for s in &matched.stats {
            println!(
                "  {:<10} {:<55} -> {:<45} v={:?} ids={:?}",
                format!("{:?}", s.kind),
                s.text.replace('\n', " / "),
                s.reference.replace('\n', " / "),
                s.value,
                s.trade_ids
            );
        }
        for u in &matched.unmatched {
            println!("  UNMATCHED {:?}: {}", u.kind, u.text);
        }
    }
}
