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
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct TradeFilters {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collapse: Option<Choice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price: Option<Range>,
}

// ---------------------------------------------------------------- /data/stats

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
        self.text_by_id
            .get(id)
            .is_some_and(|t| t.ends_with("(Local)"))
    }

    pub fn len(&self) -> usize {
        self.text_by_id.len()
    }

    pub fn is_empty(&self) -> bool {
        self.text_by_id.is_empty()
    }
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

/// `GET /api/trade2/fetch/{ids}?query={id}`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct FetchResponse {
    #[serde(default)]
    pub result: Vec<Option<FetchResult>>,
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
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Account {
    #[serde(default)]
    pub name: String,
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
    #[serde(default)]
    pub implicit_mods: Vec<ModText>,
    #[serde(default)]
    pub explicit_mods: Vec<ModText>,
    #[serde(default)]
    pub note: Option<String>,
}

/// A mod as the fetch endpoint lists it: a plain line, or an object with one.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum ModText {
    Text(String),
    Rich { description: String },
}

impl ModText {
    pub fn text(&self) -> &str {
        match self {
            Self::Text(t) | Self::Rich { description: t } => t,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fetch_results_read_leniently() {
        let json = r#"{"result":[null,{"id":"a","listing":{"indexed":"2026-12-11T10:00:00Z","account":{"name":"x"},
            "price":{"type":"~price","amount":3,"currency":"exalted"},"whisper":"hi"},
            "item":{"ilvl":80,"corrupted":true,"explicitMods":["+5 to Strength",{"description":"+6 to Dexterity","hash":"h"}],
            "typeLine":"Rider Bow","somethingNew":1}},
            {"id":"b","listing":{},"item":{}}]}"#;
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
}
