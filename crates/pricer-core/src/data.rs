//! The data vendored from Exiled Exchange 2 (MIT; see `data/LICENSE-EE2` and
//! `data/SOURCE.md`), embedded in the binary so the app needs no data files.

/// One stat a line, EE2's `stats.ndjson`: templates, trade ids, `better`.
pub const STATS_NDJSON: &str = include_str!("../../../data/en/stats.ndjson");

/// One item a line, EE2's `items.ndjson`: unique names and base types.
pub const ITEMS_NDJSON: &str = include_str!("../../../data/en/items.ndjson");

/// The non-blank lines of an ndjson text.
pub fn lines(ndjson: &str) -> impl Iterator<Item = &str> {
    ndjson.lines().map(str::trim).filter(|l| !l.is_empty())
}

/// The socketables the game limits per character ("Limited to: 1"), from
/// Path of Building's data (see `data/SOURCE.md`): name -> its limit, and
/// the group it shares the limit with, if any.
pub const AUGMENT_LIMITS_JSON: &str = include_str!("../../../data/pob/augment_limits.json");

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn objects(ndjson: &str) -> Vec<Value> {
        lines(ndjson)
            .enumerate()
            .map(|(i, l)| serde_json::from_str(l).unwrap_or_else(|e| panic!("line {}: {e}", i + 1)))
            .collect()
    }

    #[test]
    fn every_stat_line_is_an_object_with_a_ref_and_matchers() {
        let stats = objects(STATS_NDJSON);
        assert!(stats.len() > 2000, "only {} stats", stats.len());
        for s in &stats {
            assert!(s["ref"].is_string(), "no ref: {s}");
            assert!(
                s["matchers"].as_array().is_some_and(|m| !m.is_empty()),
                "no matchers: {s}"
            );
        }
    }

    #[test]
    fn every_item_line_has_a_namespace_and_almost_all_a_name() {
        let items = objects(ITEMS_NDJSON);
        assert!(items.len() > 3000, "only {} items", items.len());
        for i in &items {
            assert!(i["namespace"].is_string(), "no namespace: {i}");
        }
        // EE2 keeps a few nameless placeholders (a unique known only by its
        // base); the item index skips them.
        let nameless = items.iter().filter(|i| !i["name"].is_string()).count();
        assert!(nameless < 20, "{nameless} items have no name");
    }
}
