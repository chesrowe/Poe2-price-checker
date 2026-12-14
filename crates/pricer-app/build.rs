//! Puts the icon (assets/poe2-pricer.ico) into poe2-pricer.exe on Windows.

fn main() {
    println!("cargo:rerun-if-changed=assets/poe2-pricer.rc");
    println!("cargo:rerun-if-changed=assets/poe2-pricer.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile_for(
            "assets/poe2-pricer.rc",
            ["poe2-pricer"],
            embed_resource::NONE,
        )
        .manifest_optional()
        .unwrap();
    }
}
