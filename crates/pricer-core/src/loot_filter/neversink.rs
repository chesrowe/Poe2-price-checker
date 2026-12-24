//! What the loot filter reads from NeverSink's filter file, and where our
//! rules go in it. Ported from MrW Overlay's `internal/neversink` and
//! `filter/injector.go` (MIT; see `mod.rs`).
//!
//! NeverSink's file is the game's filter language: blocks that start with
//! `Show`, `Hide` or `Minimal`, each followed by indented conditions and
//! looks. A stricter level switches rules off by commenting them out (`#`),
//! so the names in commented rules are still real items, and are read too.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;

/// A quoted value: `"Divine Orb"`.
static QUOTED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""([^"]+)""#).unwrap());

/// NeverSink's first real section's header, e.g.
/// ```text
/// #=====
/// # [[0100]] Gold
/// #=====
/// ```
/// The table of contents above it has the same `# [[0100]]` lines without
/// the `#===` frame, so the frame is what tells them apart.
static FIRST_SECTION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^#=+\r?\n# \[\[\d{4}\]\][^\n]*\r?\n#=+").unwrap());

/// Our block's first and last lines: how a file we wrote before is found,
/// to take the old block out before the new one goes in.
pub const BLOCK_START: &str = "# [[POE2-PRICER LOOT FILTER]]";
pub const BLOCK_END: &str = "# [[END POE2-PRICER LOOT FILTER]]";

/// What the rules need to know from NeverSink's file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Known {
    /// Every base type its exact lists (`BaseType ==`) name: lower case ->
    /// as written. These are names the game accepts, so our rules use only
    /// them: a name the game doesn't know makes it refuse the whole file.
    pub bases: HashMap<String, String>,
    /// Its loose `BaseType "..."` values (part of a name: "Uncut Skill
    /// Gem"), lower case. Not items, but the game accepts them.
    pub loose: Vec<String>,
    /// Every item class it names, lower case.
    pub classes: HashSet<String>,
    /// The bases it tiers by stack size: those that really drop in stacks
    /// (splinters, Verisium, gold). Others drop one at a time, so a stack
    /// rule for them would never fire.
    pub stacked: HashSet<String>,
    /// Its exotic gear rules verbatim (see [`exotic_blocks`]).
    pub exotics: Vec<String>,
    /// Its rules for rares worth a look whatever their tier (see
    /// [`special_rare_blocks`]).
    pub special_rares: Vec<String>,
}

impl Known {
    pub fn read(content: &str) -> Self {
        Self {
            bases: base_types(content),
            loose: loose_base_types(content),
            classes: classes(content),
            stacked: stacked_bases(content),
            exotics: exotic_blocks(content),
            special_rares: special_rare_blocks(content),
        }
    }

    /// The name as the game writes it, if NeverSink names that base.
    pub fn canon(&self, name: &str) -> Option<&str> {
        self.bases
            .get(&name.trim().to_lowercase())
            .map(String::as_str)
    }
}

/// A line with its comment mark and indent taken off, so an active rule and
/// one a strictness switched off read alike.
fn uncomment(line: &str) -> &str {
    line.trim().trim_start_matches('#').trim()
}

fn is_block_start(line: &str) -> bool {
    line.starts_with("Show") || line.starts_with("Hide") || line.starts_with("Minimal")
}

fn quoted(line: &str) -> impl Iterator<Item = &str> {
    QUOTED
        .captures_iter(line)
        .filter_map(|c| c.get(1).map(|m| m.as_str()))
}

/// Every base type named in an exact list, active or switched off.
///
/// Only exact lists name real items: a loose `BaseType "Catalyst"` is part
/// of many names, and written back with `==` it matches nothing and the
/// game refuses the file. Commented rules count, or a strict filter would
/// know 128 fewer bases than a soft one (MrW's count at Uber Plus Strict),
/// and those would fall through our price rules.
pub fn base_types(content: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for line in content.lines().map(uncomment) {
        if !line.starts_with("BaseType ==") {
            continue;
        }
        for name in quoted(line) {
            out.insert(name.to_lowercase(), name.to_owned());
        }
    }
    out
}

/// The loose `BaseType` lists' values, lower case, each once.
pub fn loose_base_types(content: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    for line in content.lines().map(uncomment) {
        if !line.starts_with("BaseType ") || line.starts_with("BaseType ==") {
            continue;
        }
        seen.extend(quoted(line).map(str::to_lowercase));
    }
    seen.into_iter().collect()
}

/// Every item class named, lower case.
pub fn classes(content: &str) -> HashSet<String> {
    content
        .lines()
        .map(uncomment)
        .filter(|l| l.starts_with("Class "))
        .flat_map(|l| quoted(l).map(str::to_lowercase).collect::<Vec<_>>())
        .collect()
}

/// The bases of every block with a `StackSize` condition.
pub fn stacked_bases(content: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    let mut block: Vec<&str> = Vec::new();
    let mut flush = |block: &mut Vec<&str>| {
        if block.iter().any(|l| l.starts_with("StackSize")) {
            for l in block.iter().filter(|l| l.starts_with("BaseType")) {
                out.extend(quoted(l).map(str::to_owned));
            }
        }
        block.clear();
    };
    for line in content.lines().map(uncomment) {
        if is_block_start(line) || line.is_empty() {
            flush(&mut block);
        }
        if !line.is_empty() {
            block.push(line);
        }
    }
    flush(&mut block);
    out
}

/// NeverSink's exotic gear rules, verbatim: valuable bases
/// (`$type->exoticbases`, e.g. Lament Amulet) and identified items with a
/// valuable mod (`$type->exoticmods`). Our block comes first and may hide
/// leftover gear, so these are repeated ahead of it.
///
/// Active rules come as they are. The exotic bases are taken even when this
/// strictness switches them off (they are always worth picking up), except
/// the common ones (`$tier->commonexotic`: plain Breach Rings).
pub fn exotic_blocks(content: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur: Vec<String> = Vec::new();
    let mut keep = false;
    for raw in content.lines() {
        let raw = raw.trim_end_matches([' ', '\t', '\r']);
        let line = uncomment(raw);
        if is_block_start(line) {
            if keep && !cur.is_empty() {
                out.push(cur.join("\n"));
            }
            cur.clear();
            let active = !raw.trim_start().starts_with('#');
            let bases = line.contains("$type->exoticbases");
            let mods = line.contains("$type->exoticmods");
            keep = line.starts_with("Show")
                && ((bases && (active || !line.contains("$tier->commonexotic")))
                    || (mods && active));
            if keep {
                cur.push(line.to_owned());
            }
            continue;
        }
        if !keep {
            continue;
        }
        if line.is_empty() {
            out.push(cur.join("\n"));
            cur.clear();
            keep = false;
            continue;
        }
        cur.push(format!("\t{line}"));
    }
    if keep && !cur.is_empty() {
        out.push(cur.join("\n"));
    }
    out
}

/// NeverSink's rules for rares worth a look for something other than their
/// tier: extra sockets or 21%+ quality (`$type->exotic->exceptional`),
/// corrupted twice (`$type->exotic->state`), and what the game itself marks
/// `AlwaysShow` (`$type->special->alwaysshow`). The rare tier's hide would
/// swallow them, so they are repeated just ahead of it.
///
/// Repeated from the file rather than written as rules of our own: the
/// conditions are then ones the game is known to accept (one it doesn't
/// makes it refuse the whole file), and they keep NeverSink's looks and
/// strictness (a rule switched off there isn't taken). Narrowed to rares,
/// because normal and magic ones have hides of their own further down (the
/// cheap exceptional bases) that these must not overrule.
pub fn special_rare_blocks(content: &str) -> Vec<String> {
    const KINDS: [&str; 3] = [
        "$type->exotic->exceptional ",
        "$type->exotic->state ",
        "$type->special->alwaysshow ",
    ];
    let mut out = Vec::new();
    let mut lines = content.lines().map(str::trim).peekable();
    while let Some(head) = lines.next() {
        // A commented (switched off) rule starts with `#`, not `Show`.
        if !head.starts_with("Show") || !KINDS.iter().any(|k| head.contains(k)) {
            continue;
        }
        let mut block = vec![head.to_owned()];
        // Without a `Rarity` line a rule matches every rarity, so it would
        // need one added; NeverSink always writes it, and a block without
        // one is left alone rather than guessed at.
        let mut rares = false;
        while let Some(line) = lines.next_if(|l| !l.is_empty() && !is_block_start(l)) {
            if line.starts_with("Rarity ") {
                rares = line.split(' ').any(|r| r == "Rare");
                block.push("\tRarity Rare".to_owned());
            } else {
                block.push(format!("\t{line}"));
            }
        }
        if rares {
            out.push(block.join("\n"));
        }
    }
    out
}

/// NeverSink's file with our block in it: just before its first section
/// (after its header and credits, ahead of all its rules), or at the top of
/// a file without NeverSink's sections. A block of ours already in the file
/// (it was written over a file of ours) is taken out first.
pub fn inject(base: &str, block: &str) -> String {
    let base = remove_block(base);
    let wrapped = format!("{BLOCK_START}\n{block}\n{BLOCK_END}\n\n");
    match FIRST_SECTION.find(&base) {
        // Plain concatenation: the block holds NeverSink's `$` tags, which
        // a regex replacement would read as group references.
        Some(m) => format!("{}{wrapped}{}", &base[..m.start()], &base[m.start()..]),
        None => format!("{wrapped}{base}"),
    }
}

/// `text` without a block of ours (start and end lines included).
fn remove_block(text: &str) -> String {
    let (Some(start), Some(end)) = (text.find(BLOCK_START), text.find(BLOCK_END)) else {
        return text.to_owned();
    };
    if end < start {
        return text.to_owned();
    }
    let mut after = end + BLOCK_END.len();
    // The line break(s) after the end line go too, so writing again doesn't
    // add blank lines each time.
    while text[after..].starts_with('\n') || text[after..].starts_with("\r\n") {
        after += if text[after..].starts_with('\n') {
            1
        } else {
            2
        };
    }
    format!("{}{}", &text[..start], &text[after..])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A few lines in NeverSink's shapes (hand-written).
    const SAMPLE: &str = "\
#===============
# [[0100]] Gold
# [[0200]] Exotic Bases
#===============

#===============
# [[0100]] Gold
#===============
Show # $type->gold $tier->t1
\tStackSize >= 500
\tBaseType == \"Gold\"
\tSetFontSize 40

Show # $type->exoticbases $tier->t1 !exotic_a
\tClass == \"Amulets\"
\tBaseType == \"Lament Amulet\" \"Absent Amulet\"
\tSetFontSize 45

#Show # $type->exoticbases $tier->commonexotic !exotic_c
#\tBaseType == \"Breach Ring\"

#Show # $type->exoticbases $tier->t2 !exotic_b
#\tBaseType == \"Portent Amulet\"

Show # $type->exoticmods $tier->t1
\tHasExplicitMod >= 1 \"of the Underground\"
\tClass == \"Rings\"

Show # $type->currency $tier->t1
\tBaseType == \"Divine Orb\"
\tBaseType \"Uncut Skill Gem\"
";

    #[test]
    fn bases_are_read_from_active_and_switched_off_rules() {
        let k = Known::read(SAMPLE);
        assert_eq!(k.canon("breach ring"), Some("Breach Ring"));
        assert_eq!(k.canon(" DIVINE ORB "), Some("Divine Orb"));
        // A loose value is no base.
        assert_eq!(k.canon("Uncut Skill Gem"), None);
        assert_eq!(k.loose, ["uncut skill gem"]);
        assert!(k.classes.contains("amulets") && k.classes.contains("rings"));
        assert_eq!(k.stacked, HashSet::from(["Gold".to_owned()]));
    }

    #[test]
    fn exotic_rules_are_kept_but_not_the_common_switched_off_ones() {
        let ex = exotic_blocks(SAMPLE);
        assert_eq!(ex.len(), 3, "{ex:#?}");
        assert!(ex[0].starts_with("Show # $type->exoticbases $tier->t1"));
        assert!(ex[0].contains("\tBaseType == \"Lament Amulet\""));
        // Switched off at this strictness but not common: taken, active.
        assert!(ex[1].starts_with("Show # $type->exoticbases $tier->t2"));
        assert!(ex[2].contains("HasExplicitMod"));
        assert!(!ex.iter().any(|b| b.contains("Breach Ring")));
    }

    #[test]
    fn our_block_goes_before_the_first_section_and_replaces_an_old_one() {
        let once = inject(SAMPLE, "Show\n\tBaseType == \"Divine Orb\"");
        let at = once.find(BLOCK_START).unwrap();
        // After the table of contents, before the framed Gold section.
        assert!(at > once.find("# [[0200]] Exotic Bases").unwrap());
        assert!(at < once.find("Show # $type->gold").unwrap());
        let twice = inject(&once, "Hide\n\tBaseType == \"Gold\"");
        assert_eq!(twice.matches(BLOCK_START).count(), 1);
        assert!(!twice.contains("Divine Orb\"\n# [[END"));
        assert_eq!(
            twice.len(),
            once.len() - "Show\n\tBaseType == \"Divine Orb\"".len()
                + "Hide\n\tBaseType == \"Gold\"".len()
        );
        // A `$` in the block stays as it is.
        assert!(inject(SAMPLE, "# $type").contains("# $type\n# [[END"));
        // No sections: the block goes on top.
        assert!(inject("Show\n", "X").starts_with(BLOCK_START));
    }

    #[test]
    fn the_recorded_strict_filter_reads() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fixtures/neversink/NeverSink's filter 2 - 3-STRICT.filter"
        );
        let text = std::fs::read_to_string(path).unwrap();
        let k = Known::read(&text);
        assert!(k.bases.len() > 1000, "{} bases", k.bases.len());
        assert!(k.classes.len() > 30, "{} classes", k.classes.len());
        assert!(k.canon("Divine Orb").is_some());
        assert!(k.stacked.contains("Gold"));
        assert!(!k.exotics.is_empty());
        // Six exceptional rules, the twice corrupted rares and "always
        // show"; not the chance bases' (normal) or the magic ones.
        assert_eq!(k.special_rares.len(), 8, "{:#?}", k.special_rares);
        for b in &k.special_rares {
            assert!(b.contains("\n\tRarity Rare\n"), "{b}");
        }
        assert!(FIRST_SECTION.is_match(&text));
    }
}
