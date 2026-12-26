//! A bug report from the chat: its text, and what is taken out of it.
//!
//! Reports go to the app's public issues page, so anyone can read them.
//! The player sees the exact text and can change it before it goes, but a
//! person skims, so what must never be in one is taken out here first: the
//! API key above all, then sign-ins, email addresses, the PC's user name,
//! accounts and characters, and whole build codes.

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub title: String,
    pub what_happened: String,
    #[serde(default)]
    pub tool_output: Option<String>,
}

/// The longest title and text sent: GitHub takes 256 and 65,536 characters,
/// and a report nobody can read to the end helps nobody. The relay refuses
/// anything longer, so the window cuts what the player adds to this too.
pub const LONGEST_TITLE: usize = 120;
pub const LONGEST_BODY: usize = 8_000;
const LONGEST_OUTPUT: usize = 3_000;
const LONGEST_STORY: usize = 4_500;

static SECRETS: LazyLock<Vec<(Regex, &str)>> = LazyLock::new(|| {
    [
        // Anthropic's keys, current and future kinds.
        (r"sk-ant-[A-Za-z0-9_\-]+", "[key removed]"),
        (
            r"(?i)\bbearer\s+[A-Za-z0-9._~+/=\-]{12,}",
            "[sign-in removed]",
        ),
        // GitHub's, in case the maker of the app is the one reporting.
        (
            r"\b(?:gh[a-z]_|github_pat_)[A-Za-z0-9_]{10,}",
            "[key removed]",
        ),
        // A POESESSID is 32 hex digits.
        (r"(?i)\b[0-9a-f]{32}\b", "[sign-in removed]"),
        (
            r"[A-Za-z0-9._%+\-]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,}",
            "[email removed]",
        ),
        // Whose PC it is, in any path: C:\Users\Name, /home/name.
        (
            r#"(?i)((?:[a-z]:)?[\\/]+(?:users|home)[\\/]+)[^\\/\r\n"':<>|]+"#,
            "${1}[you]",
        ),
        // GGG's account names: Name#1234.
        (r"[\p{L}\p{N}_\-]{2,}#\d{4}\b", "[account removed]"),
        // A build code (Path of Building's, or a rotation's): a player's
        // whole character, and pages of noise to a reader.
        (r"[A-Za-z0-9_\-+/]{120,}={0,2}", "[code removed]"),
    ]
    .into_iter()
    .map(|(r, with)| (Regex::new(r).expect("a fixed pattern"), with))
    .collect()
});

/// `text` without what a public page must not have. `names` are words only
/// the app knows are personal: the characters, the account, the PC's user.
pub fn redact(text: &str, names: &[String]) -> String {
    let mut out = text.to_owned();
    for (pattern, with) in SECRETS.iter() {
        out = pattern.replace_all(&out, *with).into_owned();
    }
    for name in names {
        // A one or two letter name would take pieces out of ordinary words.
        if name.chars().count() < 3 {
            continue;
        }
        let whole_word = Regex::new(&format!(
            r"(?i)(^|[^\p{{L}}\p{{N}}]){}($|[^\p{{L}}\p{{N}}])",
            regex::escape(name)
        ))
        .expect("an escaped name");
        // Twice: two of them side by side share the letter between, which
        // one pass can take only once.
        for _ in 0..2 {
            out = whole_word
                .replace_all(&out, "${1}[name removed]${2}")
                .into_owned();
        }
    }
    out
}

fn first(text: &str, most: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= most {
        return text.to_owned();
    }
    text.chars().take(most - 1).chain(['…']).collect()
}

impl Report {
    pub fn title(&self, names: &[String]) -> String {
        let one_line = self.title.split_whitespace().collect::<Vec<_>>().join(" ");
        first(&redact(&one_line, names), LONGEST_TITLE)
    }

    /// The page's text: what the player reads, may change, and what is
    /// sent, to the letter.
    pub fn body(&self, version: &str, names: &[String]) -> String {
        let mut out = first(&redact(self.what_happened.trim(), names), LONGEST_STORY);
        if let Some(output) = self.tool_output.as_deref().map(str::trim)
            && !output.is_empty()
        {
            // Fenced, so it reads as the app's words and its symbols stay
            // symbols; a fence inside it can't close this one.
            let output = first(&redact(output, names), LONGEST_OUTPUT).replace("```", "'''");
            out.push_str(&format!("\n\nWhat the app said:\n```\n{output}\n```"));
        }
        out.push_str(&format!("\n\nApp version {version}. Sent from the chat."));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_private_is_taken_out() {
        let code = "eNq".repeat(60);
        let text = format!(
            "key sk-ant-api03-AbC_d-9 mail someone.else@example.com \
             file C:\\Users\\Jane Doe\\AppData\\x.log and /home/jane/x \
             session 0123456789abcdef0123456789ABCDEF account Näme_x#1234 \
             code {code} Bearer abcdefghijklmnop"
        );
        let got = redact(&text, &[]);
        for gone in [
            "sk-ant",
            "someone.else",
            "Jane",
            "jane",
            "0123456789",
            "Näme",
            "eNqeNq",
            "abcdefgh",
        ] {
            assert!(!got.contains(gone), "{gone} is still in: {got}");
        }
        assert!(got.contains("\\AppData\\x.log"), "{got}");
    }

    #[test]
    fn names_the_app_knows_go_as_whole_words_only() {
        let names = ["Rook".to_owned(), "Al".to_owned()];
        assert_eq!(
            redact("Rook rook, Rookery (ROOK) Al", &names),
            "[name removed] [name removed], Rookery ([name removed]) Al"
        );
    }

    #[test]
    fn a_report_says_the_version_and_keeps_the_output_fenced() {
        let r = Report {
            title: "Wrong\n price  for rings".into(),
            what_happened: "It said 5.".into(),
            tool_output: Some("a ``` b".into()),
        };
        assert_eq!(r.title(&[]), "Wrong price for rings");
        assert_eq!(
            r.body("1.2.3", &[]),
            "It said 5.\n\nWhat the app said:\n```\na ''' b\n```\n\nApp version 1.2.3. Sent from the chat."
        );
    }

    #[test]
    fn a_long_report_is_cut() {
        let r = Report {
            title: "wrong ".repeat(100),
            what_happened: "y ".repeat(9_000),
            tool_output: None,
        };
        assert_eq!(r.title(&[]).chars().count(), LONGEST_TITLE);
        let body = r.body("1", &[]);
        assert!(body.chars().count() < LONGEST_BODY);
        // The version is what a fault is looked up by: never cut off.
        assert!(body.ends_with("App version 1. Sent from the chat."));
    }
}
