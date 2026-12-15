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

/// Which search path the site takes: `SEARCH_PATH` should be the one that works.
#[tokio::test]
#[ignore = "talks to the trade site"]
async fn probe_search_paths() {
    let http = pricer_net::http::client(&contact()).unwrap();
    let body =
        r#"{"query":{"status":{"option":"online"},"type":"Recurve Bow"},"sort":{"price":"asc"}}"#;
    for path in ["api/trade2/search/poe2", "api/trade2/search"] {
        let url = format!(
            "{}/{path}/{}",
            trade::BASE_URL,
            league().replace(' ', "%20")
        );
        let response = http
            .post(&url)
            .header("content-type", "application/json")
            .body(body)
            .send()
            .await
            .unwrap();
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        println!(
            "{path}: HTTP {status}: {}",
            text.chars().take(160).collect::<String>()
        );
        // One request per 5 s until the server says otherwise.
        tokio::time::sleep(std::time::Duration::from_secs(6)).await;
    }
    println!("SEARCH_PATH is {:?}", trade::SEARCH_PATH);
}

/// Which bulk exchange path the site takes, and its answer's shape. With
/// `POE2_PRICER_SAVE` set, the first good answer is written there.
#[tokio::test]
#[ignore = "talks to the trade site"]
async fn probe_exchange_paths() {
    let http = pricer_net::http::client(&contact()).unwrap();
    let body = r#"{"engine":"new","query":{"status":{"option":"online"},"have":["exalted","divine"],"want":["chaos"]},"sort":{"have":"asc"}}"#;
    for path in ["api/trade2/exchange/poe2", "api/trade2/exchange"] {
        let url = format!(
            "{}/{path}/{}",
            trade::BASE_URL,
            league().replace(' ', "%20")
        );
        let response = http
            .post(&url)
            .header("content-type", "application/json")
            .body(body)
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
            text.chars().take(120).collect::<String>()
        );
        if status.is_success() {
            if let Ok(file) = std::env::var("POE2_PRICER_SAVE") {
                std::fs::write(file, &text).unwrap();
            }
            break;
        }
        tokio::time::sleep(std::time::Duration::from_secs(6)).await;
    }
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
