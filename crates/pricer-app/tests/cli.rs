//! The program as a user runs it.

use std::process::{Command, Output};

fn pricer(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_poe2-pricer"))
        .args(args)
        .output()
        .expect("the program runs")
}

#[test]
fn config_writes_the_defaults_once_then_reads_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let path_arg = path.to_str().unwrap();

    let first = pricer(&["config", "--config", path_arg]);
    assert!(first.status.success(), "{first:?}");
    assert!(String::from_utf8_lossy(&first.stderr).contains("wrote the default config"));
    let written = std::fs::read_to_string(&path).unwrap();
    assert!(String::from_utf8_lossy(&first.stdout).ends_with(&written));

    std::fs::write(
        &path,
        written.replace("stat_range_pct = 10", "stat_range_pct = 15"),
    )
    .unwrap();
    let second = pricer(&["--config", path_arg, "config"]);
    assert!(second.status.success(), "{second:?}");
    assert!(!String::from_utf8_lossy(&second.stderr).contains("wrote the default config"));
    assert!(String::from_utf8_lossy(&second.stdout).contains("stat_range_pct = 15"));
}

#[test]
fn a_broken_config_fails_with_its_path() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    std::fs::write(&path, "overlay_timeout_secs = 0\n").unwrap();
    let out = pricer(&["config", "--config", path.to_str().unwrap()]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("config.toml") && stderr.contains("overlay_timeout_secs"),
        "{stderr}"
    );
}

#[test]
fn unbuilt_commands_say_which_milestone_brings_them() {
    let out = pricer(&["parse", "--file", "item.txt"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("M1"));
}
