//! The trade site's JSON: the search request the query builder makes, and the
//! `/api/trade2/data/stats` list used to choose between a stat's trade ids.
//! These follow what the trade website itself sends (EE2's `TradeRequest` in
//! `pathofexile-trade.ts`). The endpoints are unofficial and may change, so
//! every type the API sees is in this one module.

use std::collections::HashMap;

use serde::{Deserialize, Serialize, Serializer};

/// A number as the trade site takes it: whole numbers without a `.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Num(pub f64);

impl Serialize for Num {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        if self.0.fract() == 0.0 && self.0.abs() < 9.0e15 {
            s.serialize_i64(self.0 as i64)
        } else {
            s.serialize_f64(self.0)
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Range {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<Num>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<Num>,
}

impl Range {
    pub fn new(min: Option<f64>, max: Option<f64>) -> Self {
        Self {
            min: min.map(Num),
            max: max.map(Num),
        }
    }

    pub fn at_least(min: f64) -> Self {
        Self::new(Some(min), None)
    }

    pub fn exactly(value: f64) -> Self {
        Self::new(Some(value), Some(value))
    }

    pub fn is_empty(&self) -> bool {
        self.min.is_none() && self.max.is_none()
    }
}

/// `{ "option": "..." }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Choice {
    pub option: String,
}

impl Choice {
    pub fn new(option: impl Into<String>) -> Self {
        Self {
            option: option.into(),
        }
    }

    pub fn flag(on: bool) -> Self {
        Self::new(if on { "true" } else { "false" })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TradeRequest {
    pub query: Query,
    pub sort: Sort,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Sort {
    pub price: &'static str,
}

impl Default for Sort {
    fn default() -> Self {
        Self { price: "asc" }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Query {
    pub status: Choice,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub type_: Option<String>,
    pub stats: Vec<StatGroup>,
    pub filters: Filters,
}

/// A bulk exchange search (`POST /api/trade2/exchange/poe2/{league}`):
/// sellers offering `want` for any of `have`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExchangeRequest {
    pub engine: &'static str,
    pub query: ExchangeQuery,
    pub sort: ExchangeSort,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExchangeQuery {
    pub status: Choice,
    /// What the buyer pays with: currency ids, e.g. `divine`.
    pub have: Vec<String>,
    /// What the buyer gets: the item's id, e.g. `chaos`.
    pub want: Vec<String>,
    /// The least stock an offer may have.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExchangeSort {
    pub have: &'static str,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StatGroup {
    #[serde(rename = "type")]
    pub kind: StatGroupKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<Range>,
    pub filters: Vec<StatFilterJson>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum StatGroupKind {
    And,
    /// At least `value.min` of the filters must match.
    Count,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StatFilterJson {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<Range>,
}

/// A filter group: `{ "filters": { ... } }`.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Group<T> {
    pub filters: T,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Filters {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub type_filters: Option<Group<TypeFilters>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub equipment_filters: Option<Group<EquipmentFilters>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub req_filters: Option<Group<ReqFilters>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub map_filters: Option<Group<MapFilters>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub misc_filters: Option<Group<MiscFilters>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trade_filters: Option<Group<TradeFilters>>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct TypeFilters {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rarity: Option<Choice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<Choice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ilvl: Option<Range>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quality: Option<Range>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct EquipmentFilters {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pdps: Option<Range>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edps: Option<Range>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dps: Option<Range>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ar: Option<Range>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ev: Option<Range>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub es: Option<Range>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spirit: Option<Range>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rune_sockets: Option<Range>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ReqFilters {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lvl: Option<Range>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub str: Option<Range>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dex: Option<Range>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub int: Option<Range>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct MapFilters {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub map_tier: Option<Range>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct MiscFilters {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corrupted: Option<Choice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identified: Option<Choice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mirrored: Option<Choice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sanctified: Option<Choice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gem_level: Option<Range>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub area_level: Option<Range>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct TradeFilters {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collapse: Option<Choice>,
    /// Listed within: `1day`, `3days`, `1week`, `2weeks`, `1month`, `2months`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub indexed: Option<Choice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price: Option<PriceFilter>,
}

/// The price filter: bounds, and which currency the price must be in
/// (`exalted`, `chaos`, `divine`, or `exalted_divine` for either of those two).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct PriceFilter {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub option: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<Num>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<Num>,
}

// ---------------------------------------------------------------- /data/stats

/// Local stats the site lists without `(Local)`, under the same text as
/// their global twin: a weapon's `#% increased Critical Hit Chance`
/// (`local_critical_strike_chance_+%`; the global one is `stat_587431675`).
const UNMARKED_LOCAL: &[&str] = &["stat_2375316951"];

/// The live list of trade stats (`GET /api/trade2/data/stats`): which ids
/// exist, and which are local (`+# to Accuracy Rating (Local)`).
#[derive(Debug, Clone, Default)]
pub struct TradeStatList {
    text_by_id: HashMap<String, String>,
}

#[derive(Deserialize)]
struct StatsResponse {
    #[serde(default)]
    result: Vec<StatsCategory>,
}

#[derive(Deserialize)]
struct StatsCategory {
    #[serde(default)]
    entries: Vec<StatsEntry>,
}

#[derive(Deserialize)]
struct StatsEntry {
    id: String,
    #[serde(default)]
    text: String,
}

impl TradeStatList {
    /// Reads the endpoint's JSON. Unknown fields are ignored.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        let response: StatsResponse = serde_json::from_str(json)?;
        let text_by_id = response
            .result
            .into_iter()
            .flat_map(|c| c.entries)
            .map(|e| (e.id, e.text))
            .collect();
        Ok(Self { text_by_id })
    }

    pub fn has(&self, id: &str) -> bool {
        self.text_by_id.contains_key(id)
    }

    pub fn is_local(&self, id: &str) -> bool {
        self.text_by_id.get(id).is_some_and(|t| {
            t.ends_with("(Local)")
                || id
                    .split_once('.')
                    .is_some_and(|(_, stat)| UNMARKED_LOCAL.contains(&stat))
        })
    }

    /// Whether `id` is a local stat that armour has as its own: its
    /// defences, Runic Ward among them, and block (`# to Armour (Local)`).
    /// Armour's other local ids (accuracy, attack speed) are only on weapons;
    /// on armour those mods are global.
    pub fn is_armour_local(&self, id: &str) -> bool {
        self.is_local(id)
            && self.text_by_id.get(id).is_some_and(|t| {
                ["Armour", "Evasion", "Energy Shield", "Runic Ward", "Block"]
                    .iter()
                    .any(|d| t.contains(d))
            })
    }

    pub fn len(&self) -> usize {
        self.text_by_id.len()
    }

    /// Every stat (id, text), by text, then id: what can be searched for.
    pub fn entries(&self) -> Vec<(String, String)> {
        let mut all: Vec<(String, String)> = self
            .text_by_id
            .iter()
            .filter(|(_, text)| !text.is_empty())
            .map(|(id, text)| (id.clone(), text.clone()))
            .collect();
        all.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
        all
    }

    pub fn is_empty(&self) -> bool {
        self.text_by_id.is_empty()
    }
}

// ---------------------------------------------------------------- /data/static

/// The trade site's currency list (`GET /api/trade2/data/static`, category
/// `Currency`): each id prices are listed in, its name, and the game art its
/// icon is made from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CurrencyList {
    pub entries: Vec<CurrencyEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurrencyEntry {
    /// As in listings' prices, e.g. `exalted`.
    pub id: String,
    pub name: String,
    /// The icon in the game's files, e.g.
    /// `Art/2DItems/Currency/CurrencyAddModToRare.dds`, when the image link
    /// names it.
    pub art: Option<String>,
}

#[derive(Deserialize)]
struct StaticResponse {
    #[serde(default)]
    result: Vec<StaticCategory>,
}

#[derive(Deserialize)]
struct StaticCategory {
    #[serde(default)]
    entries: Vec<StaticEntry>,
}

#[derive(Deserialize)]
struct StaticEntry {
    id: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    image: Option<String>,
}

impl CurrencyList {
    /// Reads the endpoint's JSON: every category (currency, omens, soul
    /// cores, runes...), since "Market at a glance" shows them all. Entries
    /// without an image are left out.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        let response: StaticResponse = serde_json::from_str(json)?;
        let entries = response
            .result
            .into_iter()
            .flat_map(|c| c.entries)
            .filter_map(|e| {
                let image = e.image?;
                Some(CurrencyEntry {
                    art: art_path(&image),
                    id: e.id,
                    name: e.text,
                })
            })
            .collect();
        Ok(Self { entries })
    }
}

/// Every id the trade site's static list has (currency, runes, essences,
/// fragments...), by name: what a bulk exchange `want`s.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TradeTags {
    by_name: HashMap<String, String>,
}

impl TradeTags {
    /// Reads `GET /api/trade2/data/static`.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        let response: StaticResponse = serde_json::from_str(json)?;
        let by_name = response
            .result
            .into_iter()
            .flat_map(|c| c.entries)
            .filter(|e| !e.text.is_empty())
            .map(|e| (e.text.to_lowercase(), e.id))
            .collect();
        Ok(Self { by_name })
    }

    /// The id for an item's name, e.g. `Chaos Orb` -> `chaos`.
    pub fn id_for(&self, name: &str) -> Option<&str> {
        self.by_name
            .get(&name.trim().to_lowercase())
            .map(String::as_str)
    }
}

/// The game file an image link is rendered from (a full link or the path
/// from `/gen/image/` on). The link's middle segment is base64url JSON like `[25,14,{"f":"2DItems/Currency/CurrencyAddModToRare",
/// "scale":1,"realm":"poe2"}]`, whose `f` is the art path without `Art/` and
/// `.dds`.
pub fn art_path(image: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct Art {
        f: String,
    }
    const GEN: &str = "/gen/image/";
    let at = image.find(GEN)?;
    let segment = image[at + GEN.len()..].split('/').next()?;
    let json = String::from_utf8(base64url(segment)?).ok()?;
    let parts: Vec<serde_json::Value> = serde_json::from_str(&json).ok()?;
    let art: Art = parts
        .into_iter()
        .find_map(|p| serde_json::from_value(p).ok())?;
    (!art.f.is_empty()).then(|| format!("Art/{}.dds", art.f))
}

/// Decodes unpadded base64url (padding, if any, is ignored).
fn base64url(text: &str) -> Option<Vec<u8>> {
    let value = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => return None,
        } as u32)
    };
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut bits, mut n) = (0u32, 0u32);
    for c in text.trim_end_matches('=').bytes() {
        bits = (bits << 6) | value(c)?;
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
            bits &= (1 << n) - 1;
        }
    }
    Some(out)
}

// ---------------------------------------------------------------- responses
//
// Read leniently: unknown fields are ignored and missing ones take defaults,
// so a change on the site degrades what is shown rather than breaking it.

/// `{ "error": { "code", "message" } }`, which the site may send even with HTTP 200.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ErrorBody {
    pub error: Option<ApiError>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct ApiError {
    #[serde(default)]
    pub code: i64,
    #[serde(default)]
    pub message: String,
}

/// `GET /api/trade2/data/leagues`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct LeaguesResponse {
    #[serde(default)]
    pub result: Vec<League>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct League {
    pub id: String,
    #[serde(default)]
    pub text: String,
}

/// `POST /api/trade2/search/...`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct SearchResult {
    pub id: String,
    #[serde(default)]
    pub result: Vec<String>,
    #[serde(default)]
    pub total: u64,
    #[serde(default)]
    pub inexact: bool,
}

/// The answer to an [`ExchangeRequest`]. The site sends `result` as an
/// object keyed by id, in its sort order; it is read as a list, in that
/// order, and an array is accepted too.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct ExchangeResponse {
    #[serde(default)]
    pub id: String,
    #[serde(default, deserialize_with = "results_in_order")]
    pub result: Vec<ExchangeResult>,
    #[serde(default)]
    pub total: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct ExchangeResult {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub listing: ExchangeListing,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct ExchangeListing {
    /// When the offer was indexed, ISO 8601.
    #[serde(default)]
    pub indexed: Option<String>,
    #[serde(default)]
    pub account: Account,
    #[serde(default)]
    pub offers: Vec<Offer>,
}

/// One trade a seller offers: `exchange` is what the buyer pays, `item`
/// what they get (with the seller's stock of it).
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct Offer {
    #[serde(default)]
    pub exchange: OfferSide,
    #[serde(default)]
    pub item: OfferSide,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct OfferSide {
    #[serde(default)]
    pub currency: String,
    #[serde(default)]
    pub amount: f64,
    #[serde(default)]
    pub stock: Option<f64>,
}

/// An object's values in the order written (or an array's items); `null`s
/// and entries that don't read are left out.
fn results_in_order<'de, D>(d: D) -> Result<Vec<ExchangeResult>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct InOrder;
    impl<'de> serde::de::Visitor<'de> for InOrder {
        type Value = Vec<ExchangeResult>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("an object or array of exchange results")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> Result<Self::Value, A::Error> {
            let mut out = Vec::new();
            while let Some((_, value)) =
                map.next_entry::<serde::de::IgnoredAny, serde_json::Value>()?
            {
                if let Ok(r) = serde_json::from_value(value) {
                    out.push(r);
                }
            }
            Ok(out)
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> Result<Self::Value, A::Error> {
            let mut out = Vec::new();
            while let Some(value) = seq.next_element::<serde_json::Value>()? {
                if let Ok(r) = serde_json::from_value(value) {
                    out.push(r);
                }
            }
            Ok(out)
        }
        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }
    }
    d.deserialize_any(InOrder)
}

/// `GET /api/trade2/fetch/{ids}?query={id}`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct FetchResponse {
    /// One listing that can't be read is `None`, like one the site left
    /// out: the rest of the fetch is kept.
    #[serde(default, deserialize_with = "each_or_none")]
    pub result: Vec<Option<FetchResult>>,
}

/// A list read item by item: one that doesn't fit is `None`, not the
/// whole list's failure.
fn each_or_none<'de, D, T>(d: D) -> Result<Vec<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let values: Vec<serde_json::Value> = Vec::deserialize(d)?;
    Ok(values
        .into_iter()
        .map(|v| serde_json::from_value(v).ok())
        .collect())
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct FetchResult {
    pub id: String,
    #[serde(default)]
    pub listing: Listing,
    #[serde(default)]
    pub item: FetchedItem,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct Listing {
    /// When the listing was indexed, ISO 8601.
    #[serde(default)]
    pub indexed: Option<String>,
    #[serde(default)]
    pub account: Account,
    #[serde(default)]
    pub price: Option<Price>,
    /// The stash tab it is in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stash: Option<Stash>,
    /// The gold fee of an instant buyout: present only on listings that can
    /// be bought from the seller's hideout without them (EE2's rule).
    #[serde(default)]
    pub fee: Option<f64>,
    /// The token the trade site's "Travel to Hideout" takes
    /// ([`crate::hideout`]): only in a fetch made with the user's session,
    /// and only on an instant buyout. It acts for the user's account for
    /// five minutes, so it is read but never written out (state dumps,
    /// saved optimizer results, logs).
    #[serde(default, skip_serializing)]
    pub hideout_token: Option<String>,
}

/// The stash tab a listing is in, by the seller's name for it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Stash {
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Account {
    #[serde(default)]
    pub name: String,
    /// Present (`{"league": ...}`) while the seller is online; the site
    /// sends `false` (or nothing) for one who's offline.
    #[serde(default, deserialize_with = "online_or_not")]
    pub online: Option<Online>,
}

/// `{"league": ...}` online, `false` or `null` offline (`true`, never seen,
/// as online with nothing known).
fn online_or_not<'de, D>(d: D) -> Result<Option<Online>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Either {
        Flag(bool),
        State(Online),
    }
    Ok(match Option::<Either>::deserialize(d)? {
        None | Some(Either::Flag(false)) => None,
        Some(Either::Flag(true)) => Some(Online::default()),
        Some(Either::State(online)) => Some(online),
    })
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Online {
    #[serde(default)]
    pub league: Option<String>,
    /// `afk` while the seller is away.
    #[serde(default)]
    pub status: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct Price {
    pub amount: f64,
    /// A short id: `exalted`, `divine`, `chaos`...
    pub currency: String,
    #[serde(rename = "type", default)]
    pub kind: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FetchedItem {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub type_line: String,
    #[serde(default)]
    pub base_type: String,
    #[serde(default)]
    pub ilvl: Option<u32>,
    #[serde(default)]
    pub corrupted: bool,
    /// `Rare`, `Magic`, `Unique`, `Normal`.
    #[serde(default)]
    pub rarity: Option<String>,
    /// The name frame's kind: `Rare`, `Currency`, `Gem`. What a stackable
    /// or a gem, which has no `rarity`, is told by.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_type_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identified: Option<bool>,
    #[serde(default)]
    pub mirrored: bool,
    #[serde(default)]
    pub sanctified: bool,
    #[serde(default)]
    pub double_corrupted: bool,
    /// The item's sockets, one entry each (what's in them isn't read).
    #[serde(default)]
    pub sockets: Vec<serde_json::Value>,
    /// `Level`, `Str`... with their values, as properties are given.
    #[serde(default)]
    pub requirements: Vec<Property>,
    /// The pseudo lines a search adds: a weighted search's `Sum: 41.2`.
    #[serde(default)]
    pub pseudo_mods: Vec<ModText>,
    #[serde(default)]
    pub properties: Vec<Property>,
    #[serde(default)]
    pub enchant_mods: Vec<ModText>,
    #[serde(default)]
    pub rune_mods: Vec<ModText>,
    #[serde(default)]
    pub implicit_mods: Vec<ModText>,
    #[serde(default)]
    pub fractured_mods: Vec<ModText>,
    #[serde(default)]
    pub explicit_mods: Vec<ModText>,
    #[serde(default)]
    pub desecrated_mods: Vec<ModText>,
    #[serde(default)]
    pub crafted_mods: Vec<ModText>,
    #[serde(default)]
    pub note: Option<String>,
    /// The item's picture on GGG's image server.
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub extended: Option<Extended>,
}

/// What the trade site works out about an item: a weapon's damage per
/// second, an armour piece's defences.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct Extended {
    #[serde(default)]
    pub pdps: Option<f64>,
    #[serde(default)]
    pub edps: Option<f64>,
    #[serde(default)]
    pub ar: Option<f64>,
    #[serde(default)]
    pub ev: Option<f64>,
    #[serde(default)]
    pub es: Option<f64>,
}

/// An item property: `name` with its `values` (`[text, display type]`).
/// `display_mode` 3 means `name` holds `{0}`-style places for the values.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Property {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub values: Vec<(String, serde_json::Value)>,
    #[serde(default)]
    pub display_mode: u32,
}

impl Property {
    /// As the game shows it, markup removed: `Physical Damage: 9-18`, or
    /// just `Dagger` for a property without values.
    pub fn text(&self) -> String {
        let name = plain_text(&self.name);
        let values: Vec<&str> = self.values.iter().map(|(v, _)| v.as_str()).collect();
        if values.is_empty() {
            return name;
        }
        if self.display_mode == 3 {
            let mut out = name;
            for (i, v) in values.iter().enumerate() {
                out = out.replace(&format!("{{{i}}}"), v);
            }
            return out;
        }
        format!("{name}: {}", values.join(", "))
    }
}

/// A mod as the fetch endpoint lists it: a plain line, or an object with one
/// and the mods behind it (each with its tier, e.g. `P8`, `S3`).
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum ModText {
    Text(String),
    Rich {
        description: String,
        #[serde(default)]
        mods: Vec<ModInfo>,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct ModInfo {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub tier: Option<String>,
}

impl ModText {
    /// The line as sent, markup included (`Adds 5 to 11 [Physical|Physical] Damage`).
    pub fn text(&self) -> &str {
        match self {
            Self::Text(t) | Self::Rich { description: t, .. } => t,
        }
    }

    /// The tier of the mod behind the line (`P8`), when there is one.
    pub fn tier(&self) -> Option<&str> {
        match self {
            Self::Text(_) => None,
            Self::Rich { mods, .. } => mods.iter().find_map(|m| m.tier.as_deref()),
        }
    }
}

/// What a listed item is, ready to show: its name, properties and mods,
/// markup removed.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ItemDetails {
    /// `Grim Sever, Glass Shank`, or the base alone.
    pub title: String,
    /// The unique's name, or empty.
    pub name: String,
    pub base_type: String,
    /// Its picture in the game's files, e.g. `Art/2DItems/Rings/Basetypes/SapphireRing.dds`.
    pub art: Option<String>,
    /// A weapon's physical and elemental damage per second, as the site works them out.
    pub pdps: Option<f64>,
    pub edps: Option<f64>,
    /// An armour piece's armour, evasion and energy shield, as the site
    /// compares them.
    pub ar: Option<f64>,
    pub ev: Option<f64>,
    pub es: Option<f64>,
    pub properties: Vec<String>,
    /// In the game's order: enchants and runes, implicits, then the rest.
    pub mods: Vec<ModLine>,
    pub corrupted: bool,
    /// The seller's price note, e.g. `~price 1 alch`.
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModLine {
    pub text: String,
    pub kind: ModGroup,
    /// `P8` (prefix, tier 8), `S3` (suffix)...
    pub tier: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ModGroup {
    Enchant,
    Rune,
    Implicit,
    Fractured,
    Explicit,
    Desecrated,
    Crafted,
}

impl FetchedItem {
    pub fn details(&self) -> ItemDetails {
        let title = match (self.name.trim(), self.type_line.trim()) {
            ("", base) => base.to_owned(),
            (name, base) => format!("{name}, {base}"),
        };
        let groups = [
            (ModGroup::Enchant, &self.enchant_mods),
            (ModGroup::Rune, &self.rune_mods),
            (ModGroup::Implicit, &self.implicit_mods),
            (ModGroup::Fractured, &self.fractured_mods),
            (ModGroup::Explicit, &self.explicit_mods),
            (ModGroup::Desecrated, &self.desecrated_mods),
            (ModGroup::Crafted, &self.crafted_mods),
        ];
        let mods = groups
            .into_iter()
            .flat_map(|(kind, lines)| {
                lines.iter().map(move |m| ModLine {
                    text: plain_text(m.text()),
                    kind,
                    tier: m.tier().map(str::to_owned),
                })
            })
            .collect();
        ItemDetails {
            title,
            name: self.name.trim().to_owned(),
            base_type: self.base_type.trim().to_owned(),
            art: self.icon.as_deref().and_then(art_path),
            pdps: self.extended.as_ref().and_then(|e| e.pdps),
            edps: self.extended.as_ref().and_then(|e| e.edps),
            ar: self.extended.as_ref().and_then(|e| e.ar),
            ev: self.extended.as_ref().and_then(|e| e.ev),
            es: self.extended.as_ref().and_then(|e| e.es),
            properties: self.properties.iter().map(Property::text).collect(),
            mods,
            corrupted: self.corrupted,
            note: self.note.clone().filter(|n| !n.trim().is_empty()),
        }
    }
}

/// The site's text without its markup: `[Physical|Physical] Damage` and
/// `[Physical] Damage` both read `Physical Damage` (the part after `|` is
/// what the game shows).
pub fn plain_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let Some(close) = rest[open..].find(']').map(|c| open + c) else {
            break;
        };
        out.push_str(&rest[..open]);
        let inner = &rest[open + 1..close];
        out.push_str(inner.rsplit('|').next().unwrap_or(inner));
        rest = &rest[close + 1..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recorded_fetch_reads_with_properties_tiers_and_online_state() {
        let json = include_str!("../../../fixtures/http/trade/fetch_recorded.json");
        let r: FetchResponse = serde_json::from_str(json).unwrap();
        let first = r.result[0].as_ref().unwrap();
        assert!(first.listing.account.online.is_some());
        let item = &first.item;
        assert_eq!(
            item.properties
                .iter()
                .map(Property::text)
                .collect::<Vec<_>>(),
            [
                "Dagger",
                "Physical Damage: 9-18",
                "Cold Damage: 2-3",
                "Critical Hit Chance: 15.00%",
                "Attacks per Second: 1.85"
            ]
        );
        let first_mod = &item.explicit_mods[0];
        assert_eq!(plain_text(first_mod.text()), "Adds 5 to 11 Physical Damage");
        assert_eq!(first_mod.tier(), Some("P8"));

        let details = item.details();
        assert_eq!(details.title, "Grim Sever, Glass Shank");
        assert_eq!(
            details
                .mods
                .iter()
                .map(|m| (m.text.as_str(), m.kind, m.tier.as_deref()))
                .collect::<Vec<_>>(),
            [
                (
                    "Adds 5 to 11 Physical Damage",
                    ModGroup::Explicit,
                    Some("P8")
                ),
                ("Adds 2 to 3 Cold Damage", ModGroup::Explicit, Some("P10")),
                ("+21 to Accuracy Rating", ModGroup::Explicit, Some("P9")),
                ("+7 to Intelligence", ModGroup::Explicit, Some("S8")),
            ]
        );
        assert_eq!(details.note, None, "an empty note is no note");
        let second = r.result[1].as_ref().unwrap().item.details();
        assert_eq!(second.note.as_deref(), Some("~price 1 alch"));
    }

    #[test]
    fn markup_is_removed_and_placeholders_filled() {
        assert_eq!(
            plain_text("[Critical|Critical Hit] Chance"),
            "Critical Hit Chance"
        );
        assert_eq!(plain_text("no markup"), "no markup");
        assert_eq!(plain_text("[unclosed"), "[unclosed");
        let stack = Property {
            name: "Stack Size: {0}".into(),
            values: vec![("3/10".into(), serde_json::Value::from(0))],
            display_mode: 3,
        };
        assert_eq!(stack.text(), "Stack Size: 3/10");
    }

    #[test]
    fn trade_tags_name_every_category_s_ids() {
        let json = include_str!("../../../fixtures/http/trade/static.json");
        let tags = TradeTags::from_json(json).unwrap();
        assert_eq!(tags.id_for("Chaos Orb"), Some("chaos"));
        assert_eq!(tags.id_for(" exalted orb "), Some("exalted"));
        assert_eq!(tags.id_for("Runic Splinter"), Some("runic-splinter"));
        assert_eq!(tags.id_for("Mirror of Kalandra Shard"), None);
    }

    #[test]
    fn the_currency_list_names_each_icon_s_game_file() {
        let json = include_str!("../../../fixtures/http/trade/static.json");
        let list = CurrencyList::from_json(json).unwrap();
        assert_eq!(
            list.entries.len(),
            40,
            "42 entries in two categories, two without an image"
        );
        let find = |id: &str| list.entries.iter().find(|e| e.id == id).unwrap();
        let exalted = find("exalted");
        assert_eq!(exalted.name, "Exalted Orb");
        assert_eq!(
            exalted.art.as_deref(),
            Some("Art/2DItems/Currency/CurrencyAddModToRare.dds")
        );
        assert_eq!(
            find("chaos").art.as_deref(),
            Some("Art/2DItems/Currency/CurrencyRerollRare.dds")
        );
        assert!(
            list.entries.iter().all(|e| e.art.is_some()),
            "every recorded image link names its art"
        );
        assert_eq!(
            find("runic-splinter").art.as_deref(),
            Some("Art/2DItems/Currency/Expedition/ExpeditionSplinter.dds"),
            "every category, for Market at a glance"
        );
    }

    #[test]
    fn odd_image_links_name_no_art() {
        assert_eq!(art_path("https://example.com/x.png"), None);
        assert_eq!(art_path("/gen/image/!!!/x.png"), None);
        assert_eq!(art_path("/gen/image/W10/x.png"), None, "[] has no f");
        assert_eq!(base64url("SGk").as_deref(), Some(&b"Hi"[..]));
        assert_eq!(base64url("SGk=").as_deref(), Some(&b"Hi"[..]));
    }

    #[test]
    fn fetch_results_read_leniently() {
        let json = r#"{"result":[null,{"id":"a","listing":{"indexed":"2026-12-11T10:00:00Z","account":{"name":"x"},
            "price":{"type":"~price","amount":3,"currency":"exalted"},"whisper":"hi"},
            "item":{"ilvl":80,"corrupted":true,"explicitMods":["+5 to Strength",{"description":"+6 to Dexterity","hash":"h"}],
            "typeLine":"Rider Bow","somethingNew":1}},
            {"id":"b","listing":{},"item":{}},
            {"id":"c","listing":{"price":"oops"},"item":{"ilvl":"high"}}]}"#;
        let r: FetchResponse = serde_json::from_str(json).unwrap();
        assert!(r.result[0].is_none());
        let a = r.result[1].as_ref().unwrap();
        assert_eq!(
            a.listing
                .price
                .as_ref()
                .map(|p| (p.amount, p.currency.as_str())),
            Some((3.0, "exalted"))
        );
        assert_eq!(
            a.item
                .explicit_mods
                .iter()
                .map(ModText::text)
                .collect::<Vec<_>>(),
            ["+5 to Strength", "+6 to Dexterity"]
        );
        assert!(r.result[2].as_ref().unwrap().listing.price.is_none());
        assert!(r.result[3].is_none(), "one garbled listing, not the fetch");
    }

    #[test]
    fn an_offline_seller_is_online_false() {
        // The site's own shape for a seller who's offline (seen live on
        // 2026-12-14, with status "any"): `false`, not an object or null.
        let json = r#"{"result":[{"id":"a","listing":{"account":{"name":"x","online":false},
            "price":{"type":"~price","amount":3,"currency":"exalted"}},"item":{}}]}"#;
        let r: FetchResponse = serde_json::from_str(json).unwrap();
        let a = r.result[0]
            .as_ref()
            .expect("an offline seller's listing reads");
        assert_eq!(a.listing.account.online, None);
        assert_eq!(a.listing.account.name, "x");
    }

    #[test]
    fn whole_numbers_have_no_decimal_point() {
        let json = serde_json::to_string(&Range::new(Some(52.0), Some(3.45))).unwrap();
        assert_eq!(json, r#"{"min":52,"max":3.45}"#);
    }

    #[test]
    fn the_live_stat_list_says_which_ids_exist_and_which_are_local() {
        let list = TradeStatList::from_json(
            r#"{"result":[{"id":"explicit","label":"Explicit","entries":[
                {"id":"explicit.stat_691932474","text":"+# to Accuracy Rating (Local)","type":"explicit"},
                {"id":"explicit.stat_803737631","text":"+# to Accuracy Rating","type":"explicit","extra":1}]}]}"#,
        )
        .unwrap();
        assert_eq!(list.len(), 2);
        assert!(list.is_local("explicit.stat_691932474"));
        assert!(!list.is_local("explicit.stat_803737631"));
        assert!(!list.has("explicit.stat_1"));
    }

    #[test]
    fn runic_ward_is_a_defence_armour_has_as_its_own() {
        // EE2 gives `# to maximum Runic Ward` a local id (`local_ward`) and a
        // global one; on armour the local one is the item's own, as with
        // its other defences.
        let list = TradeStatList::from_json(
            r#"{"result":[{"id":"explicit","label":"Explicit","entries":[
                {"id":"explicit.stat_3336230913","text":"+# to maximum Runic Ward (Local)","type":"explicit"},
                {"id":"explicit.stat_774059442","text":"+# to maximum Runic Ward","type":"explicit"},
                {"id":"explicit.stat_691932474","text":"+# to Accuracy Rating (Local)","type":"explicit"}]}]}"#,
        )
        .unwrap();
        assert!(list.is_armour_local("explicit.stat_3336230913"));
        assert!(!list.is_armour_local("explicit.stat_774059442"));
        assert!(!list.is_armour_local("explicit.stat_691932474"));
    }
}
