//! Live checks against the real servers: `#[ignore]`, so they run only by hand.
//!
//! ```text
//! POE2_PRICER_CONTACT=you@example.com cargo test -p pricer-net --test live -- --ignored --nocapture
//! ```
//!
//! Each sends a handful of requests at most, inside both sites' limits.

use pricer_core::Config;
use pricer_core::query::{QueryOptions, build};
use pricer_net::cache::DiskCache;
use pricer_net::ninja::{self, NinjaClient};
use pricer_net::trade::{self, HttpTradeClient, TradeClient};

fn contact() -> String {
    std::env::var("POE2_PRICER_CONTACT")
        .expect("set POE2_PRICER_CONTACT to the email to send in the User-Agent")
}

fn league() -> String {
    std::env::var("POE2_PRICER_LEAGUE").unwrap_or_else(|_| "Standard".into())
}

#[tokio::test]
#[ignore = "talks to poe.ninja"]
async fn poe_ninja_answers() {
    let dir = tempfile::tempdir().unwrap();
    let ninja = NinjaClient::new(&contact(), ninja::BASE_URL, DiskCache::new(dir.path())).unwrap();
    let leagues = ninja.leagues().await.unwrap();
    println!(
        "poe.ninja leagues: {:?}",
        leagues.value.iter().map(|l| &l.name).collect::<Vec<_>>()
    );
    let currency = ninja.exchange(&league(), "Currency").await.unwrap();
    println!(
        "{} currency lines in {}",
        currency.value.lines.len(),
        league()
    );
}

#[tokio::test]
#[ignore = "talks to the trade site"]
async fn the_trade_site_searches_and_fetches() {
    let trade = HttpTradeClient::new(&contact(), trade::BASE_URL, None).unwrap();
    let leagues = trade.leagues().await.unwrap();
    println!(
        "trade leagues: {:?}",
        leagues.iter().map(|l| &l.id).collect::<Vec<_>>()
    );
    let stats = trade.stat_list().await.unwrap();
    println!("{} trade stats", stats.len());

    let item = pricer_core::parse(
        "Item Class: Bows\nRarity: Normal\nRecurve Bow\n--------\nItem Level: 80\n",
    )
    .unwrap();
    let request = build(
        &item,
        &QueryOptions::from_config(&Config::default(), Some(&stats)),
    )
    .to_request();
    let found = trade.search(&league(), &request).await.unwrap();
    println!("search {}: {} results", found.id, found.total);
    println!("{}", trade::search_page_url(&league(), &found.id));
    let listings = trade.fetch(&found.id, &found.result).await.unwrap();
    for l in &listings {
        println!("  {:?} from {}", l.listing.price, l.listing.account.name);
    }
}

/// Posts `body` to `<base>/<path>/<league>` for each of `paths`, one each
/// 6 s (the starting rule is one per 5 s), printing what came back. Stops
/// at the first success when `until_success`, and always at a 429: the
/// server's penalty covers every path (rule 4). The statuses, in order.
async fn probe_paths(
    base: &str,
    paths: &[&str],
    body: &str,
    until_success: bool,
) -> Vec<(reqwest::StatusCode, String)> {
    let http = pricer_net::http::client(&contact_or_test()).unwrap();
    let mut seen = Vec::new();
    for (i, path) in paths.iter().enumerate() {
        if i > 0 {
            tokio::time::sleep(std::time::Duration::from_secs(6)).await;
        }
        let url = format!("{base}/{path}/{}", league().replace(' ', "%20"));
        let response = http
            .post(&url)
            .header("content-type", "application/json")
            .body(body.to_owned())
            .send()
            .await
            .unwrap();
        let status = response.status();
        for (name, value) in response.headers() {
            if name.as_str().starts_with("x-rate-limit") || name == "retry-after" {
                println!("  {name}: {}", value.to_str().unwrap_or("?"));
            }
        }
        let text = response.text().await.unwrap_or_default();
        println!(
            "{path}: HTTP {status}: {} bytes, {}",
            text.len(),
            text.chars().take(160).collect::<String>()
        );
        seen.push((status, text));
        if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            println!("rate limited: no more paths until the Retry-After above ends");
            break;
        }
        if until_success && status.is_success() {
            break;
        }
    }
    seen
}

/// The contact for a live probe; a stand-in's tests make do without one.
fn contact_or_test() -> String {
    std::env::var("POE2_PRICER_CONTACT").unwrap_or_else(|_| "tester@example.com".into())
}

/// Which search path the site takes: `SEARCH_PATH` should be the one that works.
#[tokio::test]
#[ignore = "talks to the trade site"]
async fn probe_search_paths() {
    contact();
    let body =
        r#"{"query":{"status":{"option":"online"},"type":"Recurve Bow"},"sort":{"price":"asc"}}"#;
    probe_paths(
        trade::BASE_URL,
        &["api/trade2/search/poe2", "api/trade2/search"],
        body,
        false,
    )
    .await;
    println!("SEARCH_PATH is {:?}", trade::SEARCH_PATH);
}

/// Which bulk exchange path the site takes, and its answer's shape. With
/// `POE2_PRICER_SAVE` set, the first good answer is written there.
#[tokio::test]
#[ignore = "talks to the trade site"]
async fn probe_exchange_paths() {
    contact();
    let body = r#"{"engine":"new","query":{"status":{"option":"online"},"have":["exalted","divine"],"want":["chaos"]},"sort":{"have":"asc"}}"#;
    let seen = probe_paths(
        trade::BASE_URL,
        &["api/trade2/exchange/poe2", "api/trade2/exchange"],
        body,
        true,
    )
    .await;
    if let Some((_, text)) = seen.iter().find(|(status, _)| status.is_success())
        && let Ok(file) = std::env::var("POE2_PRICER_SAVE")
    {
        std::fs::write(file, text).unwrap();
    }
}

/// The probes stop at a 429 rather than send the next path into the
/// penalty (rule 4). Against wiremock, so not ignored. Sixth audit.
#[tokio::test]
async fn a_probe_stops_at_a_429() {
    use wiremock::matchers::method;
    use wiremock::{Mock, MockServer, ResponseTemplate};
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(429).insert_header("Retry-After", "60"))
        .mount(&server)
        .await;
    let seen = probe_paths(&server.uri(), &["a", "b"], "{}", false).await;
    assert_eq!(
        seen.len(),
        1,
        "{:?}",
        seen.iter().map(|s| s.0).collect::<Vec<_>>()
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

/// What `trade_filters.collapse` does: the same search with and without it,
/// and how many accounts the first ten listings come from.
#[tokio::test]
#[ignore = "talks to the trade site"]
async fn collapse_by_account() {
    let trade = HttpTradeClient::new(&contact(), trade::BASE_URL, None).unwrap();
    let item = pricer_core::parse(
        "Item Class: Rings\nRarity: Normal\nSapphire Ring\n--------\nItem Level: 1\n",
    )
    .unwrap();
    let mut request =
        build(&item, &QueryOptions::from_config(&Config::default(), None)).to_request();
    request.query.status = pricer_core::trade::Choice::new("online");
    let mut lists: Vec<pricer_core::trade::SearchResult> = Vec::new();
    for collapse in [false, true] {
        let trade_filters = request
            .query
            .filters
            .trade_filters
            .get_or_insert_with(Default::default);
        trade_filters.filters.collapse = collapse.then(|| pricer_core::trade::Choice::flag(true));
        println!("{}", serde_json::to_string(&request).unwrap());
        let found = trade.search(&league(), &request).await.unwrap();
        println!(
            "collapse {collapse}: total {}, {} ids",
            found.total,
            found.result.len()
        );
        lists.push(found);
    }
    let (plain, collapsed) = (&lists[0], &lists[1]);
    let same = plain
        .result
        .iter()
        .filter(|id| collapsed.result.contains(id))
        .count();
    println!("{same} of {} ids in both", plain.result.len());
    // Ten of the ids only the plain search has: whose are they, and does
    // the collapsed search have those accounts?
    let only: Vec<String> = plain
        .result
        .iter()
        .filter(|id| !collapsed.result.contains(id))
        .take(10)
        .cloned()
        .collect();
    if !only.is_empty() {
        let listings = trade.fetch(&plain.id, &only).await.unwrap();
        let mut accounts: Vec<&str> = listings
            .iter()
            .map(|l| l.listing.account.name.as_str())
            .collect();
        accounts.sort_unstable();
        accounts.dedup();
        println!(
            "{} listings only the plain search has, from {} accounts",
            listings.len(),
            accounts.len()
        );
    }
}

/// Whether the trade site compares armour pieces' energy shield at 20%
/// quality, as EE2 assumes: low-quality chests' shown energy shield next to
/// the site's own `extended.es`.
#[tokio::test]
#[ignore = "talks to the trade site"]
async fn defences_at_quality_20() {
    let trade = HttpTradeClient::new(&contact(), trade::BASE_URL, None).unwrap();
    let item = pricer_core::parse(
        "Item Class: Body Armours\nRarity: Rare\nX\nSilk Robe\n--------\nEnergy Shield: 120\n--------\nItem Level: 80\n--------\n{ Prefix Modifier \"a\" }\n+40 to maximum Life\n",
    )
    .unwrap();
    let mut plan = build(&item, &QueryOptions::from_config(&Config::default(), None));
    for s in &mut plan.stats {
        s.enabled = false;
    }
    let mut request = plan.to_request();
    request.query.status = pricer_core::trade::Choice::new("online");
    let types = request
        .query
        .filters
        .type_filters
        .get_or_insert_with(Default::default);
    types.filters.quality = Some(pricer_core::trade::Range::new(None, Some(10.0)));
    println!("{}", serde_json::to_string(&request).unwrap());
    let found = trade.search(&league(), &request).await.unwrap();
    println!("total {}", found.total);
    let ids: Vec<String> = found.result.iter().take(10).cloned().collect();
    for r in trade.fetch(&found.id, &ids).await.unwrap() {
        let d = r.item.details();
        let shown: Vec<&String> = d
            .properties
            .iter()
            .filter(|p| p.starts_with("Quality") || p.starts_with("Energy Shield"))
            .collect();
        // The item's own "increased Energy Shield" lines, and what each
        // formula predicts: quality alone (x1.2/(1+q)), or quality added to
        // the item's increased (EE2's propAt20Quality).
        let increased: Vec<String> = [
            &r.item.rune_mods,
            &r.item.implicit_mods,
            &r.item.explicit_mods,
        ]
        .into_iter()
        .flatten()
        .map(|m| m.text().to_owned())
        .filter(|t| t.contains("increased") && t.contains("Energy Shield"))
        .collect();
        let number = |p: &str| -> Option<f64> {
            p.split(|c: char| !c.is_ascii_digit())
                .find(|s| !s.is_empty())?
                .parse()
                .ok()
        };
        let q = shown
            .iter()
            .find(|p| p.starts_with("Quality"))
            .and_then(|p| number(p))
            .unwrap_or(0.0);
        let es = shown
            .iter()
            .find(|p| p.starts_with("Energy Shield"))
            .and_then(|p| number(p));
        let inc: f64 = increased.iter().filter_map(|t| number(t)).sum();
        let plain = es.map(|e| (e / (1.0 + q / 100.0) * 1.2).round());
        let with_inc =
            es.map(|e| (e / (1.0 + (inc + q) / 100.0) * (1.0 + (inc + 20.0) / 100.0)).round());
        println!(
            "{shown:?} {increased:?} -> extended es {:?}; quality alone {plain:?}, with increased {with_inc:?}",
            d.es
        );
    }
}

/// Which way round the trade site counts "reduced"/"less" stats that EE2's
/// data doesn't mark inverted: a search for each with `min 1` and with
/// `max -1`, and a few of the listings found. If "30% reduced" is stored as
/// +30, only `min 1` finds them, and the app's negative filter misses them.
#[tokio::test]
#[ignore = "talks to the trade site"]
async fn reduced_stats_are_counted_which_way_round() {
    use pricer_core::trade::{Choice, Range, StatFilterJson, StatGroup, StatGroupKind};
    let trade = HttpTradeClient::new(&contact(), trade::BASE_URL, None).unwrap();
    let item = pricer_core::parse(
        "Item Class: Rings\nRarity: Rare\nX\nRuby Ring\n--------\nItem Level: 80\n--------\n{ Prefix Modifier \"a\" }\n+40 to maximum Life\n",
    )
    .unwrap();
    let base = build(&item, &QueryOptions::from_config(&Config::default(), None)).to_request();
    for (id, what) in [
        ("explicit.stat_1478653032", "reduced Effect of Chill on you"),
        ("explicit.stat_1633735772", "less maximum Life"),
        (
            "explicit.stat_4181072906",
            "less Recovery Rate of Life and Energy Shield",
        ),
    ] {
        for (min, max) in [(Some(1.0), None), (None, Some(-1.0))] {
            let mut request = base.clone();
            request.query.status = Choice::new("any");
            request.query.type_ = None;
            request.query.filters = Default::default();
            request.query.stats = vec![StatGroup {
                kind: StatGroupKind::And,
                value: None,
                filters: vec![StatFilterJson {
                    id: id.to_owned(),
                    value: Some(Range::new(min, max)),
                }],
            }];
            let found = trade.search(&league(), &request).await.unwrap();
            println!("{what}: min {min:?} max {max:?} -> total {}", found.total);
            if found.total == 0 {
                continue;
            }
            let ids: Vec<String> = found.result.iter().take(3).cloned().collect();
            for r in trade.fetch(&found.id, &ids).await.unwrap() {
                let lines: Vec<String> = [&r.item.implicit_mods, &r.item.explicit_mods]
                    .into_iter()
                    .flatten()
                    .map(|m| m.text().to_owned())
                    .filter(|t| {
                        let t = t.to_lowercase();
                        t.contains("chill")
                            || t.contains("maximum life")
                            || t.contains("recovery rate")
                    })
                    .collect();
                println!("    {} {lines:?}", r.item.details().title);
            }
        }
    }
}

/// A unique whose mod is two lines ("#% increased Rarity of Items found" /
/// "Your other Modifiers to Rarity of Items found do not apply"): found by
/// its own stat id, rebuilt as a copy, and searched with every filter on.
/// The search must find the unique again.
#[tokio::test]
#[ignore = "talks to the trade site"]
async fn a_two_line_unique_stat_finds_its_unique() {
    use pricer_core::trade::{Choice, Range, StatFilterJson, StatGroup, StatGroupKind};
    let trade = HttpTradeClient::new(&contact(), trade::BASE_URL, None).unwrap();
    let ring = pricer_core::parse(
        "Item Class: Rings\nRarity: Rare\nX\nRuby Ring\n--------\nItem Level: 80\n--------\n{ Prefix Modifier \"a\" }\n+40 to maximum Life\n",
    )
    .unwrap();
    let mut request =
        build(&ring, &QueryOptions::from_config(&Config::default(), None)).to_request();
    request.query.status = Choice::new("any");
    request.query.type_ = None;
    request.query.filters = Default::default();
    request.query.stats = vec![StatGroup {
        kind: StatGroupKind::And,
        value: None,
        filters: vec![StatFilterJson {
            id: "explicit.stat_1602191394".into(),
            value: Some(Range::new(Some(1.0), None)),
        }],
    }];
    let found = trade.search(&league(), &request).await.unwrap();
    println!("by its own id: total {}", found.total);
    let ids: Vec<String> = found.result.iter().take(5).cloned().collect();
    let fetched = trade.fetch(&found.id, &ids).await.unwrap();
    println!("fetched {} of {}", fetched.len(), ids.len());
    // Any the site sent that didn't read: why (each read on its own).
    if fetched.len() < ids.len() {
        let raw: serde_json::Value = pricer_net::http::client(&contact())
            .unwrap()
            .get(format!(
                "{}/api/trade2/fetch/{}?query={}",
                trade::BASE_URL,
                ids.join(","),
                found.id
            ))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        for entry in raw["result"].as_array().into_iter().flatten() {
            match serde_json::from_value::<pricer_core::trade::FetchResult>(entry.clone()) {
                Ok(r) => println!("  read: {}", r.id),
                Err(e) if entry.is_null() => println!("  null from the site ({e})"),
                Err(e) => println!("  unreadable: {e}"),
            }
        }
    }
    let listing = fetched.into_iter().next().expect("a listing");
    let item = &listing.item;
    let lines: Vec<String> = item
        .explicit_mods
        .iter()
        .map(|m| m.text().to_owned())
        .collect();
    println!("{} {}: {lines:?}", item.name, item.type_line);
    // As the game copies it (the mod's bracket marks are the site's).
    let plain = |t: &str| {
        let mut out = String::new();
        let mut rest = t;
        while let Some(start) = rest.find('[') {
            out.push_str(&rest[..start]);
            let end = rest[start..].find(']').map_or(rest.len(), |e| start + e);
            let inner = &rest[start + 1..end];
            out.push_str(inner.rsplit('|').next().unwrap_or(inner));
            rest = rest.get(end + 1..).unwrap_or("");
        }
        out + rest
    };
    let text = format!(
        "Item Class: Gloves\nRarity: Unique\n{}\n{}\n--------\nItem Level: 80\n--------\n{{ Unique Modifier }}\n{}\n",
        item.name,
        item.type_line,
        lines
            .iter()
            .map(|l| plain(l))
            .collect::<Vec<_>>()
            .join("\n")
    );
    let parsed = pricer_core::parse(&text).unwrap();
    let mut plan = build(
        &parsed,
        &QueryOptions::from_config(&Config::default(), None),
    );
    for s in &mut plan.stats {
        s.enabled = true;
        println!("  filter {:?} {:?} on {:?}", s.text, s.min, s.trade_ids);
    }
    let mut request = plan.to_request();
    request.query.status = Choice::new("any");
    let again = trade.search(&league(), &request).await.unwrap();
    println!("the rebuilt unique, every filter on: total {}", again.total);
}

/// The app's own search for a sample item, with only its own stats (no
/// base, no item filters, any listing status), so it finds the most
/// listings: what the site makes of the stat filters the app builds.
fn stats_only_search(text: &str) -> pricer_core::trade::TradeRequest {
    use pricer_core::trade::Choice;
    let item = pricer_core::parse(text).unwrap();
    let mut request =
        build(&item, &QueryOptions::from_config(&Config::default(), None)).to_request();
    request.query.status = Choice::new("any");
    request.query.type_ = None;
    request.query.filters = Default::default();
    for group in &mut request.query.stats {
        group.filters.retain(|f| !f.id.starts_with("pseudo."));
    }
    request.query.stats.retain(|g| !g.filters.is_empty());
    request
}

/// The first number in a mod line ("30% reduced ...": 30).
fn first_number(line: &str) -> Option<f64> {
    let start = line.find(|c: char| c.is_ascii_digit())?;
    let digits: String = line[start..]
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    digits.parse().ok()
}

/// Fifth audit, finding 9: "reduced effect of Curses on you" is better the
/// more it is. A helmet with 30% (its filter starts at 27) must find
/// helmets with at least 27% reduced, never less.
#[tokio::test]
#[ignore = "talks to the trade site"]
async fn a_reduced_curse_effect_finds_as_much_or_more() {
    let trade = HttpTradeClient::new(&contact(), trade::BASE_URL, None).unwrap();
    let request = stats_only_search(
        "Item Class: Helmets\nRarity: Rare\nX\nHorned Crown\n--------\nItem Level: 80\n--------\n{ Suffix Modifier \"a\" }\n30(26-30)% reduced effect of Curses on you\n",
    );
    let filters: Vec<_> = request
        .query
        .stats
        .iter()
        .flat_map(|g| &g.filters)
        .collect();
    println!("filters: {filters:?}");
    assert_eq!(filters.len(), 1, "one stat filter: {filters:?}");
    let found = trade.search(&league(), &request).await.unwrap();
    println!("found {}", found.total);
    assert!(
        found.total > 0,
        "the filter the app builds finds nothing in {} (POE2_PRICER_LEAGUE)",
        league()
    );
    let ids: Vec<String> = found.result.iter().take(10).cloned().collect();
    let listings = trade.fetch(&found.id, &ids).await.unwrap();
    assert!(!listings.is_empty());
    for r in &listings {
        // In any of the item's mod groups: a desecrated mod counts too.
        let line = r
            .item
            .details()
            .mods
            .into_iter()
            .map(|m| m.text)
            .find(|t| t.to_lowercase().contains("effect of curses on you"))
            .unwrap_or_else(|| panic!("no curse line: {:?}", r.item.details()));
        println!("    {} | {line}", r.item.details().title);
        let value = first_number(&line).unwrap();
        assert!(
            line.contains("reduced") && value >= 27.0,
            "a listing with less than asked: {line}"
        );
    }
}

/// Fifth audit, finding 10: "+2 to Level of all Blink Skills" is the stat
/// with Blink as its option. The app's search must find items with Blink
/// levels, not some other skill's (a listing without a Blink line fails).
#[tokio::test]
#[ignore = "talks to the trade site"]
async fn a_blink_skill_level_finds_blink() {
    let trade = HttpTradeClient::new(&contact(), trade::BASE_URL, None).unwrap();
    let request = stats_only_search(
        "Item Class: Amulets\nRarity: Rare\nX\nGold Amulet\n--------\nItem Level: 80\n--------\n{ Prefix Modifier \"a\" }\n+2 to Level of all Blink Skills\n",
    );
    let filters: Vec<_> = request
        .query
        .stats
        .iter()
        .flat_map(|g| &g.filters)
        .collect();
    println!("filters: {filters:?}");
    assert!(
        filters.len() == 1 && filters[0].id.ends_with("|3"),
        "the Blink option: {filters:?}"
    );
    let found = trade.search(&league(), &request).await.unwrap();
    println!("found {}", found.total);
    assert!(
        found.total > 0,
        "the filter the app builds finds nothing in {} (POE2_PRICER_LEAGUE)",
        league()
    );
    let ids: Vec<String> = found.result.iter().take(10).cloned().collect();
    let listings = trade.fetch(&found.id, &ids).await.unwrap();
    assert!(!listings.is_empty());
    for r in &listings {
        let line = r
            .item
            .details()
            .mods
            .into_iter()
            .map(|m| m.text)
            .find(|t| t.contains("Blink Skills"))
            .unwrap_or_else(|| panic!("no Blink line: {:?}", r.item.details()));
        println!("    {} | {line}", r.item.details().title);
        // The option names the skill only: like EE2, no level is asked
        // for, so +1 is found too.
        assert!(first_number(&line).unwrap() >= 1.0, "{line}");
    }
}

/// GETs a page or API answer with the app's User-Agent: its status and body.
async fn get_text(url: &str) -> (u16, String) {
    let http = pricer_net::http::client(&contact()).unwrap();
    let response = http.get(url).send().await.unwrap();
    let status = response.status().as_u16();
    (status, response.text().await.unwrap_or_default())
}

/// The trade site's search with only these filters kept from the app's own
/// request: its category and stat filters, any seller.
fn category_and_stats(
    text: &str,
    stats: &pricer_core::trade::TradeStatList,
) -> pricer_core::trade::TradeRequest {
    use pricer_core::trade::{Choice, Filters, Group, TypeFilters};
    let item = pricer_core::parse(text).unwrap();
    let mut request = build(
        &item,
        &QueryOptions::from_config(&Config::default(), Some(stats)),
    )
    .to_request();
    let category = request
        .query
        .filters
        .type_filters
        .as_ref()
        .and_then(|t| t.filters.category.clone());
    request.query.status = Choice::new("any");
    request.query.type_ = None;
    request.query.filters = Filters {
        type_filters: Some(Group {
            filters: TypeFilters {
                category,
                ..Default::default()
            },
        }),
        ..Default::default()
    };
    for group in &mut request.query.stats {
        group.filters.retain(|f| !f.id.starts_with("pseudo."));
    }
    request.query.stats.retain(|g| !g.filters.is_empty());
    request
}

/// Gloves with accuracy and attack speed find gloves (they searched the
/// weapons-only "(Local)" stats until 2026-12-14). With the live stat list,
/// as the overlay has it.
#[tokio::test]
#[ignore = "talks to the trade site"]
async fn gloves_with_accuracy_and_attack_speed_find_gloves() {
    let trade = HttpTradeClient::new(&contact(), trade::BASE_URL, None).unwrap();
    let stats = trade.stat_list().await.unwrap();
    let request = category_and_stats(
        "Item Class: Gloves\nRarity: Rare\nX\nStocky Mitts\n--------\nItem Level: 80\n--------\n{ Prefix Modifier \"a\" }\n+60(51-80) to Accuracy Rating\n{ Suffix Modifier \"b\" }\n7(5-8)% increased Attack Speed\n",
        &stats,
    );
    let ids: Vec<&str> = request
        .query
        .stats
        .iter()
        .flat_map(|g| &g.filters)
        .map(|f| f.id.as_str())
        .collect();
    println!("filters: {ids:?}");
    assert_eq!(ids.len(), 2, "both lines matched: {ids:?}");
    for id in &ids {
        assert!(!stats.is_local(id), "{id} is a weapon's (Local) stat");
    }
    let found = trade.search(&league(), &request).await.unwrap();
    println!(
        "found {}: {}",
        found.total,
        trade::search_page_url(&league(), &found.id)
    );
    assert!(found.total > 0, "no gloves found in {}", league());
    let ids: Vec<String> = found.result.iter().take(5).cloned().collect();
    for r in trade.fetch(&found.id, &ids).await.unwrap() {
        let d = r.item.details();
        let lines: Vec<String> = d
            .mods
            .into_iter()
            .map(|m| m.text)
            .filter(|t| t.contains("Accuracy") || t.contains("Attack Speed"))
            .collect();
        println!("    {} | {lines:?}", d.title);
        assert_eq!(lines.len(), 2, "{}: {lines:?}", d.title);
    }
}

/// Fifth audit, finding 5's open half: the trade site's physical DPS
/// *filter* uses its 20%-quality number, as `extended.pdps` is. A weapon
/// under 20% quality is searched by its base with a minimum between its
/// raw physical DPS and the site's number: it is found only if the filter
/// uses the site's number.
#[tokio::test]
#[ignore = "talks to the trade site"]
async fn the_physical_dps_filter_is_at_20_quality() {
    use pricer_core::trade::{
        Choice, EquipmentFilters, Filters, Group, Range, TradeRequest, TypeFilters,
    };
    let trade = HttpTradeClient::new(&contact(), trade::BASE_URL, None).unwrap();
    let low_quality = |category: &str| {
        // Any request, emptied: the filters below are all it asks.
        let item = pricer_core::parse(
            "Item Class: One Hand Maces\nRarity: Normal\nWooden Club\n--------\nItem Level: 80\n",
        )
        .unwrap();
        let mut request: TradeRequest =
            build(&item, &QueryOptions::from_config(&Config::default(), None)).to_request();
        request.query.status = Choice::new("any");
        request.query.type_ = None;
        request.query.stats.clear();
        request.query.filters = Filters {
            type_filters: Some(Group {
                filters: TypeFilters {
                    category: Some(Choice::new(category)),
                    rarity: Some(Choice::new("nonunique")),
                    quality: Some(Range::new(None, Some(5.0))),
                    ..Default::default()
                },
            }),
            equipment_filters: Some(Group {
                filters: EquipmentFilters {
                    pdps: Some(Range::new(Some(30.0), None)),
                    ..Default::default()
                },
            }),
            ..Default::default()
        };
        request
    };
    let found = trade
        .search(&league(), &low_quality("weapon.onemace"))
        .await
        .unwrap();
    println!("weapons under 5% quality: {}", found.total);
    let ids: Vec<String> = found.result.iter().take(10).cloned().collect();
    let numbers = |text: &str| -> Vec<f64> {
        text.split(|c: char| !(c.is_ascii_digit() || c == '.'))
            .filter_map(|s| s.parse().ok())
            .collect()
    };
    let mut picked = None;
    for r in trade.fetch(&found.id, &ids).await.unwrap() {
        let d = r.item.details();
        let prop = |name: &str| {
            d.properties
                .iter()
                .find(|p| p.starts_with(name))
                .map(|p| numbers(p))
        };
        let (Some(phys), Some(aps), Some(site)) =
            (prop("Physical Damage"), prop("Attacks per Second"), d.pdps)
        else {
            continue;
        };
        let quality = prop("Quality")
            .and_then(|q| q.first().copied())
            .unwrap_or(0.0);
        let raw = (phys[0] + phys[1]) / 2.0 * aps[0];
        println!(
            "    {} q{quality}: raw {raw:.1}, site {site:.1} | {:?}",
            d.title, d.properties
        );
        if site - raw > 2.0 && picked.is_none() {
            picked = Some((r.id.clone(), d.base_type.clone(), raw, site, quality));
        }
    }
    let (id, base, raw, site, quality) =
        picked.expect("no weapon whose site pdps is above its raw");
    let mut request = low_quality("weapon.onemace");
    request.query.type_ = Some(base.clone());
    let filters = request.query.filters.type_filters.as_mut().unwrap();
    filters.filters.quality = Some(Range::new(Some(quality), Some(quality)));
    request.query.filters.equipment_filters = Some(Group {
        filters: EquipmentFilters {
            pdps: Some(Range::new(Some((raw + site) / 2.0), Some(site + 1.0))),
            ..Default::default()
        },
    });
    println!("{}", serde_json::to_string(&request).unwrap());
    let again = trade.search(&league(), &request).await.unwrap();
    println!(
        "{base} with pdps {:.1} to {:.1}: {} found",
        (raw + site) / 2.0,
        site + 1.0,
        again.total
    );
    assert!(
        again.result.contains(&id),
        "the listing (raw {raw:.1}, site {site:.1}) wasn't found: the filter isn't the site's number"
    );
}

/// The suspected Runic Ward item: an armour piece's "+# to maximum Runic
/// Ward" must take the site's "(Local)" id, if the site has one.
#[tokio::test]
#[ignore = "talks to the trade site"]
async fn runic_ward_on_armour_takes_its_local_id() {
    let trade = HttpTradeClient::new(&contact(), trade::BASE_URL, None).unwrap();
    let stats = trade.stat_list().await.unwrap();
    let (status, raw) = get_text(&format!("{}/api/trade2/data/stats", trade::BASE_URL)).await;
    assert_eq!(status, 200);
    let raw: serde_json::Value = serde_json::from_str(&raw).unwrap();
    let ward: Vec<(String, String)> = raw["result"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|g| g["entries"].as_array().cloned().unwrap_or_default())
        .filter_map(|e| {
            let text = e["text"].as_str()?;
            text.contains("Runic Ward").then(|| {
                (
                    e["id"].as_str().unwrap_or_default().to_owned(),
                    text.to_owned(),
                )
            })
        })
        .collect();
    println!("the site's Runic Ward stats: {ward:#?}");
    let item = pricer_core::parse(
        "Item Class: Body Armours\nRarity: Rare\nX\nSilk Robe\n--------\nEnergy Shield: 120\n--------\nItem Level: 80\n--------\n{ Prefix Modifier \"a\" }\n+50 to maximum Runic Ward\n",
    )
    .unwrap();
    let plan = build(
        &item,
        &QueryOptions::from_config(&Config::default(), Some(&stats)),
    );
    let picked: Vec<&String> = plan
        .stats
        .iter()
        .filter(|s| s.text.contains("Runic Ward"))
        .flat_map(|s| &s.trade_ids)
        .collect();
    println!("the app's ids: {picked:?}");
    assert!(!picked.is_empty(), "the line matched no stat");
    let local: Vec<&String> = ward
        .iter()
        .filter(|(id, text)| id.starts_with("explicit.") && text.contains("(Local)"))
        .map(|(id, _)| id)
        .collect();
    if local.is_empty() {
        println!("the site has no local Runic Ward stat: nothing to pick");
    } else {
        assert!(
            picked.iter().all(|p| local.contains(p)),
            "the app searches {picked:?}, not the local {local:?}"
        );
    }
}

/// The panel's links: poe2db and Craft of Exile pages load; the wiki is
/// shown as it answers (it may ask a bot to prove itself).
#[tokio::test]
#[ignore = "talks to poe2db, the wiki and Craft of Exile"]
async fn the_panels_links_load() {
    let wand = pricer_core::parse(
        "Item Class: Wands\nRarity: Rare\nDoom Bite\nWithered Wand\n--------\nItem Level: 82\n",
    )
    .unwrap();
    let unique = pricer_core::parse(
        "Item Class: Rings\nRarity: Unique\nAndvarius\nGold Ring\n--------\nItem Level: 80\n",
    )
    .unwrap();
    for item in [&wand, &unique] {
        for link in pricer_core::links::for_item(item) {
            let (status, body) = get_text(&link.url).await;
            let title = body
                .split("<title>")
                .nth(1)
                .and_then(|t| t.split("</title>").next())
                .unwrap_or("")
                .trim()
                .to_owned();
            println!("{} {}: HTTP {status} {title:?}", link.label, link.url);
            if link.label != "wiki" {
                assert_eq!(status, 200, "{}", link.url);
            }
            if link.label == "poe2db" {
                let subject = pricer_core::links::subject(item);
                assert!(
                    title.contains(subject),
                    "poe2db's page for {subject} is titled {title:?}"
                );
            }
        }
    }
}

/// The bulk exchange's stock minimum keeps to sellers with at least that
/// many in stock.
#[tokio::test]
#[ignore = "talks to the trade site"]
async fn a_bulk_minimum_keeps_to_bigger_sellers() {
    let dir = tempfile::tempdir().unwrap();
    let config = Config {
        contact_email: contact(),
        league: league(),
        ..Config::default()
    };
    let pricer =
        pricer_net::Pricer::new(&config, dir.path(), &pricer_net::Endpoints::default()).unwrap();
    let chaos = pricer_core::parse(
        "Item Class: Stackable Currency\nRarity: Currency\nChaos Orb\n--------\nStack Size: 1/20\n",
    )
    .unwrap();
    let minimum = 200;
    let quote = pricer.bulk(&chaos, Some(minimum)).await.unwrap();
    println!("{}", quote.url);
    let mut offers = 0;
    for g in &quote.book.groups {
        for o in &g.offers {
            println!(
                "    {} {:.0} in stock, {} for {}",
                g.currency, o.stock, o.pay, o.get
            );
            assert!(
                o.stock >= f64::from(minimum),
                "{} has {} in stock",
                o.account,
                o.stock
            );
            offers += 1;
        }
    }
    assert!(offers > 0, "no offers for chaos with {minimum} in stock");
}

/// An unidentified unique's "could be" list is the trade site's own list of
/// uniques on that base.
#[tokio::test]
#[ignore = "talks to the trade site"]
async fn an_unidentified_uniques_list_is_the_sites() {
    let (status, raw) = get_text(&format!("{}/api/trade2/data/items", trade::BASE_URL)).await;
    assert_eq!(status, 200);
    let raw: serde_json::Value = serde_json::from_str(&raw).unwrap();
    for base in [
        "Gold Ring",
        "Sapphire Ring",
        "Leather Belt",
        "Stellar Amulet",
    ] {
        let mut site: Vec<String> = raw["result"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|g| g["entries"].as_array().cloned().unwrap_or_default())
            .filter(|e| e["type"] == base && e["name"].is_string())
            .filter(|e| e["flags"]["unique"] == true)
            .map(|e| e["name"].as_str().unwrap().to_owned())
            .collect();
        site.sort();
        site.dedup();
        let ours: Vec<String> = pricer_core::items::index()
            .uniques_on(base)
            .into_iter()
            .map(str::to_owned)
            .collect();
        println!("{base}: the site {site:?}, the app {ours:?}");
        assert_eq!(ours, site, "{base}");
    }
}

/// "Check for updates": GitHub's newest release of the app is read, is a
/// version, has the release zip, and is newer than an old version and not
/// than itself.
#[tokio::test]
#[ignore = "talks to GitHub"]
async fn the_newest_release_is_read() {
    let release = pricer_net::update::latest(&contact(), pricer_net::update::API_URL)
        .await
        .unwrap()
        .expect("the repository has a published release");
    println!("{} {}", release.tag_name, release.html_url);
    assert!(release.tag_name.starts_with('v'), "{}", release.tag_name);
    assert!(pricer_core::update::is_newer(&release.tag_name, "0.0.1"));
    assert!(!pricer_core::update::is_newer(
        &release.tag_name,
        release.tag_name.trim_start_matches('v')
    ));
    assert!(release.html_url.contains("/releases/tag/"));
}
