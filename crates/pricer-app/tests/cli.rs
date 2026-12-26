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
    std::fs::write(&path, "stat_range_pct = 101\n").unwrap();
    let out = pricer(&["config", "--config", path.to_str().unwrap()]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("config.toml") && stderr.contains("stat_range_pct"),
        "{stderr}"
    );
}

#[test]
fn parse_prints_the_item_as_json() {
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/items/ee2_rare_item.txt"
    );
    let out = pricer(&["parse", "--file", fixture]);
    assert!(out.status.success(), "{out:?}");
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["name"], "Oblivion Strike");
    assert_eq!(json["base_type"], "Rider Bow");
}

/// An item file saved as UTF-8 with a BOM (Notepad can) reads like one
/// without. Fifth audit, finding 24.
#[test]
fn an_item_file_with_a_bom_parses() {
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/items/ee2_rare_item.txt"
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bom.txt");
    let text = std::fs::read_to_string(fixture).unwrap();
    std::fs::write(&path, format!("\u{feff}{text}")).unwrap();
    let out = pricer(&["parse", "--file", path.to_str().unwrap()]);
    assert!(out.status.success(), "{out:?}");
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["name"], "Oblivion Strike");
}

#[test]
fn parse_explains_text_that_is_not_an_item() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("note.txt");
    std::fs::write(&path, "just a note").unwrap();
    let out = pricer(&["parse", "--file", path.to_str().unwrap()]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("note.txt") && stderr.contains("not an item"),
        "{stderr}"
    );
}

#[test]
fn query_prints_the_request_and_names_unmatched_lines() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/items/ee2_rare_map.txt"
    );
    let out = pricer(&[
        "query",
        "--config",
        config.to_str().unwrap(),
        "--file",
        fixture,
    ]);
    assert!(out.status.success(), "{out:?}");
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        json["query"]["filters"]["type_filters"]["filters"]["category"]["option"],
        "map.waystone"
    );
    assert_eq!(json["sort"]["price"], "asc");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("[ ? ] +26% to Monster Critical Damage Bonus"),
        "{stderr}"
    );
}

fn fixture(path: &str) -> String {
    format!("{}/../../fixtures/{path}", env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn check_needs_a_contact_email() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    let out = pricer(&[
        "check",
        "--config",
        config.to_str().unwrap(),
        "--file",
        &fixture("items/ee2_rare_item.txt"),
    ]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("set contact_email"), "{stderr}");
}

/// Both sites mocked: a currency item priced by poe.ninja, then the same
/// again, answered from the cache.
#[tokio::test(flavor = "multi_thread")]
async fn check_prices_from_poe_ninja_and_a_repeat_costs_nothing() {
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let ninja = MockServer::start().await;
    let trade = MockServer::start().await;
    let body = |name: &str| std::fs::read_to_string(fixture(name)).unwrap();
    Mock::given(method("GET"))
        .and(path("/poe2/api/economy/leagues"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_raw(body("http/ninja/leagues.json"), "application/json"),
        )
        .expect(1)
        .mount(&ninja)
        .await;
    Mock::given(method("GET"))
        .and(path("/poe2/api/economy/exchange/current/overview"))
        .and(query_param("type", "Currency"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            body("http/ninja/exchange_currency.json"),
            "application/json",
        ))
        .expect(1)
        .mount(&ninja)
        .await;

    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    // A game folder with no game in it: the test doesn't read whatever
    // install this machine has (its tables only name areas and items).
    let no_game = dir.path().join("no-game");
    std::fs::create_dir(&no_game).unwrap();
    std::fs::write(
        &config,
        format!(
            "contact_email = \"tester@example.com\"\ngame_dir = {:?}\n",
            no_game.to_str().unwrap()
        ),
    )
    .unwrap();
    let item = dir.path().join("chaos.txt");
    std::fs::write(
        &item,
        "Item Class: Stackable Currency\nRarity: Currency\nChaos Orb\n--------\nStack Size: 4/20\n",
    )
    .unwrap();
    let args: Vec<String> = [
        "check",
        "--config",
        config.to_str().unwrap(),
        "--cache-dir",
        dir.path().join("cache").to_str().unwrap(),
        "--league",
        "Early Access",
        "--file",
        item.to_str().unwrap(),
        "--file",
        item.to_str().unwrap(),
    ]
    .map(String::from)
    .to_vec();
    let (trade_url, ninja_url) = (trade.uri(), ninja.uri());
    let out = tokio::task::spawn_blocking(move || {
        Command::new(env!("CARGO_BIN_EXE_poe2-pricer"))
            .args(&args)
            .env("POE2_PRICER_TRADE_URL", trade_url)
            .env("POE2_PRICER_NINJA_URL", ninja_url)
            .output()
            .unwrap()
    })
    .await
    .unwrap();

    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stdout}\n{stderr}");
    assert!(
        stdout.starts_with("Chaos Orb x4: poe.ninja (Early Access, Currency, just fetched)"),
        "{stdout}"
    );
    assert!(
        stdout.contains("each     179 ex") && stdout.contains("stack    716 ex"),
        "{stdout}"
    );
    assert_eq!(stdout.matches("Chaos Orb x4").count(), 2);
    let counts: Vec<&str> = stderr.lines().filter(|l| l.ends_with("sent)")).collect();
    assert_eq!(
        counts,
        ["(2 requests sent)", "(0 requests sent)"],
        "{stderr}"
    );
}

/// Two `check` runs in a row share the trade site's limits through the
/// cache (`trade/rate_limits.json`): after the first is told to wait (a
/// 429 with Retry-After), the second refuses without sending anything.
#[tokio::test(flavor = "multi_thread")]
async fn a_second_check_run_keeps_the_first_runs_penalty() {
    use wiremock::matchers::{method, path, path_regex};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let trade = MockServer::start().await;
    let limits = |r: ResponseTemplate, policy: &str, state: &str| {
        r.insert_header("X-Rate-Limit-Policy", policy)
            .insert_header("X-Rate-Limit-Rules", "Ip")
            .insert_header("X-Rate-Limit-Ip", "100:10:60")
            .insert_header("X-Rate-Limit-Ip-State", state)
    };
    let body = |name: &str| std::fs::read_to_string(fixture(name)).unwrap();
    for (list, policy) in [
        ("stats", "trade-data"),
        ("static", "trade-data"),
        ("leagues", "trade-data"),
    ] {
        Mock::given(method("GET"))
            .and(path(format!("/api/trade2/data/{list}")))
            .respond_with(limits(
                ResponseTemplate::new(200)
                    .set_body_raw(body(&format!("http/trade/{list}.json")), "application/json"),
                policy,
                "1:10:0",
            ))
            .mount(&trade)
            .await;
    }
    Mock::given(method("POST"))
        .and(path_regex("^/api/trade2/search/"))
        .respond_with(
            limits(
                ResponseTemplate::new(429),
                "trade-search-request-limit",
                "101:10:60",
            )
            .insert_header("Retry-After", "60"),
        )
        .expect(1)
        .mount(&trade)
        .await;

    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    let no_game = dir.path().join("no-game");
    std::fs::create_dir(&no_game).unwrap();
    std::fs::write(
        &config,
        format!(
            "contact_email = \"tester@example.com\"\ngame_dir = {:?}\n",
            no_game.to_str().unwrap()
        ),
    )
    .unwrap();
    let item = dir.path().join("bow.txt");
    std::fs::write(
        &item,
        "Item Class: Bows\nRarity: Normal\nRecurve Bow\n--------\nItem Level: 80\n",
    )
    .unwrap();
    let args: Vec<String> = [
        "check",
        "--config",
        config.to_str().unwrap(),
        "--cache-dir",
        dir.path().join("cache").to_str().unwrap(),
        "--league",
        "Standard",
        "--file",
        item.to_str().unwrap(),
    ]
    .map(String::from)
    .to_vec();
    let mut said = Vec::new();
    for _ in 0..2 {
        let (args, url) = (args.clone(), trade.uri());
        let out = tokio::task::spawn_blocking(move || {
            Command::new(env!("CARGO_BIN_EXE_poe2-pricer"))
                .args(&args)
                .env("POE2_PRICER_TRADE_URL", &url)
                .env("POE2_PRICER_NINJA_URL", &url)
                .output()
                .unwrap()
        })
        .await
        .unwrap();
        said.push(format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    let searches = trade
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.method.as_str() == "POST")
        .count();
    assert_eq!(searches, 1, "the second run searched again:\n{said:#?}");
    assert!(said[0].contains("blocked"), "{}", said[0]);
    assert!(
        said[1].contains("blocked") || said[1].contains("Rate limited"),
        "the second run doesn't say it waits: {}",
        said[1]
    );
}

/// A rotation written on the command line for someone else: `--copy` prints
/// its code alone (no build, no Path of Building), and `--paste` says what's
/// wrong with a bad one before it looks for either.
#[test]
fn a_rotation_is_copied_as_a_code() {
    use pricer_core::rotation::Rotation;

    let out = pricer(&[
        "rotation",
        "--step",
        "Engage",
        "--step",
        "Cyclone+x3",
        "--enemy",
        "boss",
        "--name",
        "Bossing",
        "--copy",
    ]);
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(out.status.success(), "{stdout}");
    assert_eq!(stdout.lines().count(), 1, "{stdout}");
    let r = Rotation::from_code(&stdout).unwrap();
    assert_eq!(r.name, "Bossing");
    assert_eq!(r.steps[1].skill, "Cyclone");
    assert_eq!(r.steps[1].times, 3);
    assert_eq!(r.enemy, Some(pricer_core::rotation::Enemy::Boss));

    let out = pricer(&["rotation", "--paste", "poe2rotation1-abcd"]);
    assert!(!out.status.success());
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.contains("missing or changed"), "{stderr}");
}

/// How a long search that Windows itself started has a log (long_start.rs):
/// what the program prints goes to the file it's given.
#[cfg(windows)]
#[test]
fn a_long_search_prints_to_its_log() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("the log.txt");
    let out = Command::new(env!("CARGO_BIN_EXE_poe2-pricer"))
        .arg("--cache-dir")
        .arg(dir.path())
        .args(["optimize", "--long", "--status", "--log"])
        .arg(&log)
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(out.stdout.is_empty());
    let said = std::fs::read_to_string(&log).unwrap();
    assert!(said.contains("no long search yet"), "{said}");
}

/// `ask` without a key says what is missing before anything is sent.
#[test]
fn asking_claude_takes_a_key() {
    let out = Command::new(env!("CARGO_BIN_EXE_poe2-pricer"))
        .args(["ask", "Why do I keep dying?"])
        .env_remove("ANTHROPIC_API_KEY")
        .output()
        .unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.contains("ANTHROPIC_API_KEY"), "{stderr}");
}
