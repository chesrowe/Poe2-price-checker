//! The Character window: Path of Building's sidebar for the build in use
//! (the character being played). PoB's own code lists the stats
//! (`BuildDisplayStats`, as its `RefreshStatList` draws them) in the
//! `pob-calc` helper; this reads its answer, and PoB's colour codes in
//! the text (`^7`, `^xE05030`), for the window to draw.

use serde::{Deserialize, Serialize};

use crate::pob::{CalcBuild, Edits};

/// The helper's answer to `stats`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SheetInfo {
    #[serde(flatten)]
    pub build: CalcBuild,
    /// The sidebar's lines, in PoB's order.
    #[serde(default)]
    pub lines: Vec<SheetLine>,
    /// PoB's warnings under the stats (requirements not met...).
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub level: Option<u32>,
    #[serde(default)]
    pub class: Option<String>,
    /// `None` (PoB's word) when the build has none.
    #[serde(default)]
    pub ascendancy: Option<String>,
    /// PoB's points line: passives, each weapon set's, ascendancy's (with
    /// its colour codes).
    #[serde(default)]
    pub points: Option<String>,
    /// PoB's "Required Level: 52\nEstimated Progress:\nAct: ...".
    #[serde(default)]
    pub progress: Option<String>,
    #[serde(default)]
    pub edits: Edits,
}

/// A line of the sidebar: a stat (`label`, `value`), a line of its own
/// (`label` alone, centred: a skill's note), or a gap between groups.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SheetLine {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub centred: bool,
    /// The breakdown behind the stat (PoB's Calcs tab), by its key.
    #[serde(default)]
    pub breakdown: Option<String>,
    /// `player` or `minion`.
    #[serde(default)]
    pub actor: Option<String>,
    #[serde(default)]
    pub gap: bool,
}

impl SheetInfo {
    /// `Level 36 Shadow (Assassin)`.
    pub fn title(&self) -> String {
        let mut s = String::new();
        if let Some(level) = self.level {
            s.push_str(&format!("Level {level} "));
        }
        s.push_str(self.class.as_deref().unwrap_or("character"));
        if let Some(asc) = self
            .ascendancy
            .as_deref()
            .filter(|a| *a != "None" && !a.is_empty())
        {
            s.push_str(&format!(" ({asc})"));
        }
        s
    }

    /// PoB's points line, read: `Passives 63 / 123, Weapon set 1 0 / 24,
    /// Ascendancy 4 / 8` (`None` when PoB gave none or it can't be read).
    pub fn points_text(&self) -> Option<String> {
        let plain = plain(self.points.as_deref()?);
        let pairs: Vec<(u32, u32)> = plain
            .split_whitespace()
            .collect::<Vec<_>>()
            .windows(3)
            .filter(|w| w[1] == "/")
            .filter_map(|w| Some((w[0].parse().ok()?, w[2].parse().ok()?)))
            .collect();
        let (first, rest) = pairs.split_first()?;
        let (asc, sets) = if rest.is_empty() {
            (None, rest)
        } else {
            (rest.last(), &rest[..rest.len() - 1])
        };
        let mut parts = vec![format!("Passives {} / {}", first.0, first.1)];
        for (i, (used, max)) in sets.iter().enumerate() {
            parts.push(format!("Weapon set {} {used} / {max}", i + 1));
        }
        if let Some((used, max)) = asc {
            parts.push(format!("Ascendancy {used} / {max}"));
        }
        Some(parts.join(", "))
    }
}

/// PoB's breakdown of a sidebar stat (what hovering it in PoB shows, from
/// its Calcs tab): the helper's answer to `breakdown`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Breakdown {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub actor: Option<String>,
    /// The stat's line, as the sidebar has it.
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub sections: Vec<Section>,
}

/// A part of a breakdown: lines of a formula, or a table (the modifiers
/// and where each comes from, gear slots, damage types).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Section {
    Text {
        #[serde(default)]
        lines: Vec<String>,
    },
    Table {
        #[serde(default)]
        label: Option<String>,
        #[serde(default)]
        footer: Option<String>,
        #[serde(default)]
        columns: Vec<Column>,
        /// Each row's cells, one per column.
        #[serde(default)]
        rows: Vec<Vec<String>>,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Column {
    pub label: String,
    /// Right-aligned (numbers).
    #[serde(default)]
    pub right: bool,
}

impl Breakdown {
    /// Its text without colours, a line per formula line and table row
    /// (cells joined by " | "): for the harness and the log.
    pub fn plain_lines(&self) -> Vec<String> {
        let mut out = Vec::new();
        for s in &self.sections {
            match s {
                Section::Text { lines } => out.extend(lines.iter().map(|l| plain(l))),
                Section::Table { label, rows, .. } => {
                    if let Some(label) = label {
                        out.push(format!("{}:", plain(label)));
                    }
                    for row in rows {
                        let cells: Vec<String> = row.iter().map(|c| plain(c)).collect();
                        out.push(cells.join(" | "));
                    }
                }
            }
        }
        out
    }
}

/// PoB's Calcs tab: the helper's answer to `calcs`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CalcsInfo {
    #[serde(flatten)]
    pub build: CalcBuild,
    /// The sections that apply to the skill, in PoB's order.
    #[serde(default)]
    pub sections: Vec<CalcSection>,
    #[serde(default)]
    pub edits: Edits,
}

/// A box of the Calcs tab (Skill Hit Damage, Life, Resists...).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CalcSection {
    #[serde(default)]
    pub id: String,
    /// PoB's column: 1 offence, 2 pools and attributes, 3 defences.
    #[serde(default)]
    pub group: u32,
    /// Its border's colour (a PoB colour code).
    #[serde(default)]
    pub colour: Option<String>,
    #[serde(default)]
    pub subsections: Vec<CalcSub>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CalcSub {
    #[serde(default)]
    pub label: String,
    /// The headline beside the label (`93.7 DPS`).
    #[serde(default)]
    pub extra: Option<String>,
    /// PoB shows it folded at first.
    #[serde(default)]
    pub collapsed: bool,
    #[serde(default)]
    pub rows: Vec<CalcRow>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CalcRow {
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub colour: Option<String>,
    #[serde(default)]
    pub cells: Vec<CalcCell>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CalcCell {
    #[serde(default)]
    pub text: String,
    /// Where it sits (section, subsection, row, cell), to ask for its
    /// breakdown; `None` for an empty cell.
    #[serde(default)]
    pub at: Option<[u32; 4]>,
    /// PoB has a breakdown for it.
    #[serde(default)]
    pub breakdown: bool,
}

impl CalcSection {
    /// `Skill Hit Damage`: its first subsection's label.
    pub fn title(&self) -> &str {
        self.subsections
            .first()
            .map_or(self.id.as_str(), |s| s.label.as_str())
    }
}

/// A run of text in one colour.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    /// `None`: the text's own colour (PoB's `^7`, white).
    pub colour: Option<[u8; 3]>,
}

/// PoB's numbered colours (SimpleGraphic's `^0` to `^9`); `^7` is the
/// ordinary text colour.
fn numbered(n: u8) -> Option<[u8; 3]> {
    match n {
        0 => Some([0, 0, 0]),
        1 => Some([234, 0, 0]),
        2 => Some([0, 255, 0]),
        3 => Some([0, 0, 255]),
        4 => Some([255, 255, 0]),
        5 => Some([255, 0, 255]),
        6 => Some([0, 255, 255]),
        8 => Some([179, 179, 179]),
        9 => Some([102, 102, 102]),
        _ => None,
    }
}

/// The text cut into runs by PoB's colour codes (`^7`, `^xRRGGBB`). Empty
/// runs are left out; text that isn't a code (a lone `^`) is kept.
pub fn spans(text: &str) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    let mut colour = None;
    let mut run = String::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    let mut start = 0;
    while i < bytes.len() {
        if bytes[i] == b'^' {
            let code = if bytes.get(i + 1).is_some_and(u8::is_ascii_digit) {
                Some((2, numbered(bytes[i + 1] - b'0')))
            } else if bytes.get(i + 1).is_some_and(|b| *b == b'x' || *b == b'X')
                && text
                    .get(i + 2..i + 8)
                    .is_some_and(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))
            {
                let h = &text[i + 2..i + 8];
                let byte = |k: usize| u8::from_str_radix(&h[k..k + 2], 16).unwrap_or(0);
                Some((8, Some([byte(0), byte(2), byte(4)])))
            } else {
                None
            };
            if let Some((len, c)) = code {
                run.push_str(&text[start..i]);
                if !run.is_empty() {
                    out.push(Span {
                        text: std::mem::take(&mut run),
                        colour,
                    });
                }
                colour = c;
                i += len;
                start = i;
                continue;
            }
        }
        i += 1;
    }
    run.push_str(&text[start..]);
    if !run.is_empty() {
        out.push(Span { text: run, colour });
    }
    out
}

/// The text without PoB's colour codes.
pub fn plain(text: &str) -> String {
    spans(text).into_iter().map(|s| s.text).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_codes_cut_the_text_into_runs() {
        assert_eq!(
            spans("^xE05030Total Life:"),
            vec![Span {
                text: "Total Life:".into(),
                colour: Some([0xE0, 0x50, 0x30])
            }]
        );
        assert_eq!(
            spans("^71,331^x808080 (+20%)"),
            vec![
                Span {
                    text: "1,331".into(),
                    colour: None
                },
                Span {
                    text: " (+20%)".into(),
                    colour: Some([0x80, 0x80, 0x80])
                },
            ]
        );
        assert_eq!(plain("^xDD0022-5%"), "-5%");
        // Not a code: kept.
        assert_eq!(plain("2^3 and ^x12"), "2 and ^x12");
        assert_eq!(plain("no codes"), "no codes");
        assert_eq!(spans("^7"), vec![]);
    }

    #[test]
    fn the_title_and_points_read_as_words() {
        let info = SheetInfo {
            level: Some(36),
            class: Some("Shadow".into()),
            ascendancy: Some("Assassin".into()),
            points: Some("^7 63 / 123 ^xDD0022 0 / 24 ^x33FF77 2 / 24   ^74 / 8".into()),
            ..SheetInfo::default()
        };
        assert_eq!(info.title(), "Level 36 Shadow (Assassin)");
        assert_eq!(
            info.points_text().as_deref(),
            Some("Passives 63 / 123, Weapon set 1 0 / 24, Weapon set 2 2 / 24, Ascendancy 4 / 8")
        );
        let none = SheetInfo {
            class: Some("Ranger".into()),
            ascendancy: Some("None".into()),
            ..SheetInfo::default()
        };
        assert_eq!(none.title(), "Ranger");
        assert_eq!(none.points_text(), None);
    }

    #[test]
    fn a_breakdown_is_read_and_told_plainly() {
        let v = serde_json::json!({
            "actor": "player", "key": "Life", "label": "^xE05030Total Life:", "ok": true,
            "sections": [
                {"kind": "text", "lines": ["1268 ^8(base)", "x 1.05 ^8(increased/reduced)", "= 1331"]},
                {"kind": "table", "label": "Total Base",
                 "columns": [{"label": "Value", "right": true}, {"label": "Source"}, {"label": "Source Name"}],
                 "rows": [["60", "Item", "^xFFFF77Grim Grasp, Cultist Gauntlets"]]}
            ],
            "value": "^71,331"
        });
        let b: Breakdown = serde_json::from_value(v).unwrap();
        assert_eq!(b.sections.len(), 2);
        assert!(matches!(&b.sections[1], Section::Table { columns, .. } if columns[0].right));
        assert_eq!(
            b.plain_lines(),
            vec![
                "1268 (base)",
                "x 1.05 (increased/reduced)",
                "= 1331",
                "Total Base:",
                "60 | Item | Grim Grasp, Cultist Gauntlets"
            ]
        );
    }

    #[test]
    fn the_calcs_tab_is_read() {
        let v = serde_json::json!({
            "ok": true, "skill": "Crossbow Shot",
            "sections": [{"id": "Life", "group": 2, "colour": "^xE05030", "subsections": [
                {"label": "Life", "extra": "1,331/1,331", "rows": [
                    {"label": "Total Base", "cells": [{"text": "1,268", "at": [19, 1, 3, 1], "breakdown": true}]},
                    {"label": "Added", "cells": [{"text": ""}]}
                ]}
            ]}]
        });
        let info: CalcsInfo = serde_json::from_value(v).unwrap();
        let s = &info.sections[0];
        assert_eq!(s.title(), "Life");
        assert_eq!(s.subsections[0].rows[0].cells[0].at, Some([19, 1, 3, 1]));
        assert!(s.subsections[0].rows[0].cells[0].breakdown);
        assert_eq!(s.subsections[0].rows[1].cells[0].at, None);
    }

    #[test]
    fn the_helpers_answer_is_read() {
        let v = serde_json::json!({
            "ok": true, "skill": "Viper Strike", "life": 556,
            "lines": [
                {"actor": "player", "breakdown": "Life", "label": "^xE05030Total Life:", "value": "^71,331"},
                {"gap": true},
                {"label": "^xFFFF77Poison note", "centred": true}
            ],
            "warnings": ["You do not meet the Strength requirement of Storm Core"],
            "level": 36, "class": "Shadow", "ascendancy": "Assassin",
            "edits": {"undo": 1, "redo": 0, "unsaved": true}
        });
        let info: SheetInfo = serde_json::from_value(v).unwrap();
        assert_eq!(info.build.skill.as_deref(), Some("Viper Strike"));
        assert_eq!(info.lines.len(), 3);
        assert_eq!(info.lines[0].breakdown.as_deref(), Some("Life"));
        assert!(info.lines[1].gap);
        assert!(info.lines[2].centred);
        assert!(info.edits.unsaved);
    }
}
