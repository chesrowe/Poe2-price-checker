//! What a chat costs, in dollars: the API says how many tokens each answer
//! took, and Anthropic's price list says what those cost.
//!
//! The player pays Anthropic with their own key, so the window always shows
//! the running total. It is "about": the list below is as published on
//! 2026-12-26, and the player's bill is Anthropic's to say.

use serde::{Deserialize, Serialize};

/// The models to choose from. Two and no more: a player shouldn't have to
/// know model names, only that one thinks harder and one costs less.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Brain {
    /// The default: picking the right tools and judging a build is what
    /// this chat is for, and the stronger model is better at it.
    #[default]
    Best,
    Cheaper,
}

impl Brain {
    pub const ALL: [Brain; 2] = [Brain::Best, Brain::Cheaper];

    /// The API's name for the model.
    pub fn model(self) -> &'static str {
        match self {
            Brain::Best => "claude-opus-5-6",
            Brain::Cheaper => "claude-sonnet-5-6",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Brain::Best => "Best answers",
            Brain::Cheaper => "Cheaper (half the price)",
        }
    }
}

/// Dollars per million tokens.
struct Prices {
    input: f64,
    output: f64,
    /// Read back from the API's cache.
    cached: f64,
}

/// By the start of the model's name, the first that fits. The older two are
/// there because the API may hand a refused question to another model
/// (server-side fallback) and says which one answered.
const LIST: [(&str, Prices); 4] = [
    ("claude-opus-5-", OPUS),
    (
        "claude-sonnet-5",
        Prices {
            input: 2.0,
            output: 10.0,
            cached: 0.10,
        },
    ),
    ("claude-opus-5", OLDER_OPUS),
    ("claude-opus-4", OLDER_OPUS),
];

const OPUS: Prices = Prices {
    input: 4.0,
    output: 20.0,
    cached: 0.20,
};

/// Also what an unknown model is counted as: the dearest on the list, so
/// that the total shown is never flattering.
const OLDER_OPUS: Prices = Prices {
    input: 5.0,
    output: 25.0,
    cached: 0.50,
};

/// Writing to the cache (for five minutes) costs this much of the input
/// price.
const CACHE_WRITE: f64 = 1.25;

/// What one model took for one answer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Usage {
    pub model: String,
    /// Read fresh (neither from the cache nor into it).
    pub input: u64,
    pub cache_write: u64,
    pub cache_read: u64,
    pub output: u64,
}

impl Usage {
    pub fn dollars(&self) -> f64 {
        let p = LIST
            .iter()
            .find(|(start, _)| self.model.starts_with(start))
            .map_or(&OLDER_OPUS, |(_, p)| p);
        (self.input as f64 * p.input
            + self.cache_write as f64 * p.input * CACHE_WRITE
            + self.cache_read as f64 * p.cached
            + self.output as f64 * p.output)
            / 1e6
    }

    /// Everything the model had to read: how long the chat has grown.
    pub fn read(&self) -> u64 {
        self.input + self.cache_write + self.cache_read
    }
}

/// From here on, a chat costs noticeably more per question than a new one
/// would, and the window suggests starting one.
pub const LONG_CHAT: u64 = 120_000;

/// "about $0.07". Below a cent it says so rather than showing $0.00.
pub fn dollars_text(dollars: f64) -> String {
    if dollars <= 0.0 {
        "$0.00".into()
    } else if dollars < 0.01 {
        "less than $0.01".into()
    } else {
        format!("about ${dollars:.2}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usage(model: &str) -> Usage {
        Usage {
            model: model.into(),
            input: 1_000_000,
            cache_write: 1_000_000,
            cache_read: 1_000_000,
            output: 1_000_000,
        }
    }

    #[test]
    fn each_model_costs_what_the_list_says() {
        let close = |a: f64, b: f64| assert!((a - b).abs() < 1e-9, "{a} is not {b}");
        close(usage("claude-opus-5-6").dollars(), 4.0 + 5.0 + 0.2 + 20.0);
        close(usage("claude-sonnet-5-6").dollars(), 2.0 + 2.5 + 0.1 + 10.0);
        close(usage("claude-opus-5").dollars(), 5.0 + 6.25 + 0.5 + 25.0);
        // One nobody knows yet is never counted cheap.
        close(usage("something-new").dollars(), 36.75);
    }

    #[test]
    fn both_choices_are_on_the_list() {
        for brain in Brain::ALL {
            assert!(LIST.iter().any(|(s, _)| brain.model().starts_with(s)));
        }
    }

    #[test]
    fn small_change_is_said_in_words() {
        assert_eq!(dollars_text(0.0), "$0.00");
        assert_eq!(dollars_text(0.004), "less than $0.01");
        assert_eq!(dollars_text(0.0719), "about $0.07");
    }
}
