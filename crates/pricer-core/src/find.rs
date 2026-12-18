//! Finding a row in a list by typing: what the drop-down lists' search box
//! (`gui/dropdown.rs`) matches against each row's text.
//!
//! Kept here, not beside the widget, because the widget is Windows-only
//! and this is the part worth testing on any system.

/// Whether `text` is a match for what was typed in `search`: every word
/// typed appears somewhere in the text, in any order, ignoring case and
/// punctuation. An empty search matches everything.
///
/// Why words in any order: the lists hold names like "Perfect Chaos Orb"
/// and PoB's option labels, where a player remembers a word or two
/// ("chaos perf") rather than the start of the name, so a prefix match
/// would miss most of what's typed. Why punctuation is dropped:
/// "hinekoras lock" should find "Hinekora's Lock", and "+1" the label
/// "+1 to Level", without the player guessing which apostrophe or sign
/// the game used. Signs are dropped on both sides, so "+1" still finds
/// "1" and "+1" alike.
pub fn matches(search: &str, text: &str) -> bool {
    let text = fold(text);
    fold(search)
        .split_whitespace()
        .all(|word| text.contains(word))
}

/// Lower case, with everything but letters, digits and spaces taken out
/// (anything else becomes nothing, so "Hinekora's" reads "hinekoras",
/// not "hinekora s").
fn fold(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_search_matches_everything() {
        assert!(matches("", "Divine Orb"));
        assert!(matches("   ", "Divine Orb"));
    }

    #[test]
    fn words_match_in_any_order_and_case() {
        assert!(matches("chaos perf", "Perfect Chaos Orb"));
        assert!(matches("DIVINE", "Divine Orb"));
        assert!(!matches("chaos exalted", "Perfect Chaos Orb"));
    }

    #[test]
    fn punctuation_is_ignored_on_both_sides() {
        assert!(matches("hinekoras", "Hinekora's Lock"));
        assert!(matches("hinekora's", "Hinekora’s Lock"));
        assert!(matches("+1", "+1 to Level of all Skills"));
        assert!(matches("1 level", "+1 to Level of all Skills"));
    }

    #[test]
    fn a_word_can_be_part_of_a_word() {
        // Typing stops mid-word: "exal" should already find Exalted Orb.
        assert!(matches("exal", "Exalted Orb"));
    }
}
