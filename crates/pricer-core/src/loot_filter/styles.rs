//! How the loot filter's rules make a drop look and sound: MrW Overlay's
//! built-in looks (`filter/rules.go`'s styles with `themes.go`'s default
//! palettes applied, and `constants.go`'s category themes), MIT; see
//! `mod.rs`.
//!
//! Colours are the filter language's "R G B A"; a beam is a `PlayEffect`
//! colour; an icon is `MinimapIcon <size> <colour> <shape>`; a sound is a
//! `PlayAlertSound` id ("1".."16", or a named one such as "ShDivine").

/// The filter language's limits on a label's size.
pub const MIN_FONT: u8 = 18;
pub const MAX_FONT: u8 = 45;
/// The loudest `PlayAlertSound` volume; every built-in look plays at it.
pub const MAX_VOLUME: u16 = 300;

/// One look.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Style {
    pub font: u8,
    pub text: &'static str,
    pub border: &'static str,
    pub bg: &'static str,
    pub beam: &'static str,
    pub icon: &'static str,
    pub sound: &'static str,
}

impl Style {
    /// Its filter lines, without indent, in the order NeverSink writes them.
    pub fn lines(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.font > 0 {
            out.push(format!(
                "SetFontSize {}",
                self.font.clamp(MIN_FONT, MAX_FONT)
            ));
        }
        if !self.text.is_empty() {
            out.push(format!("SetTextColor {}", self.text));
        }
        if !self.border.is_empty() {
            out.push(format!("SetBorderColor {}", self.border));
        }
        if !self.bg.is_empty() {
            out.push(format!("SetBackgroundColor {}", self.bg));
        }
        if !self.beam.is_empty() {
            out.push(format!("PlayEffect {}", self.beam));
        }
        if !self.icon.is_empty() {
            out.push(format!("MinimapIcon {}", self.icon));
        }
        if !self.sound.is_empty() {
            out.push(format!("PlayAlertSound {} {MAX_VOLUME}", self.sound));
        }
        out
    }
}

/// Divine Orbs: their own spotlight (MrW's "neon cyan" palette).
pub const DIVINE: Style = Style {
    font: 45,
    text: "0 0 0 255",
    border: "255 255 255 255",
    bg: "0 200 230 255",
    beam: "Cyan",
    icon: "0 Cyan Star",
    sound: "6",
};
/// The player's groups (and value tiers): the medium highlight, kept
/// weaker than the price looks on purpose.
pub const GROUP: Style = Style {
    font: 40,
    text: "240 220 255 255",
    border: "180 120 255 255",
    bg: "70 20 100 230",
    beam: "",
    icon: "1 Purple Diamond",
    sound: "2",
};
/// Uniques whose base is worth the threshold.
pub const UNIQUE: Style = Style {
    font: 44,
    text: "255 255 255 255",
    border: "255 100 0 255",
    bg: "175 40 0 255",
    beam: "Red",
    icon: "0 Red Star",
    sound: "6",
};
/// Normal bases worth an Orb of Chance.
pub const CHANCE: Style = Style {
    font: 38,
    text: "0 240 255 255",
    border: "0 200 255 255",
    bg: "10 30 50 240",
    beam: "",
    icon: "2 Cyan Circle",
    sound: "",
};
pub const RARE: Style = Style {
    font: 40,
    text: "255 215 0 255",
    border: "255 180 0 255",
    bg: "40 25 0 255",
    beam: "",
    icon: "2 Yellow Diamond",
    sound: "",
};
pub const WAYSTONE: Style = Style {
    font: 42,
    text: "255 255 255 255",
    border: "255 0 0 255",
    bg: "120 0 0 240",
    beam: "Red",
    icon: "1 Red Square",
    sound: "2",
};
/// The top tier of rare jewels gets the loud look; lower tiers keep the
/// colours without the beam and the sound.
pub const RARE_JEWEL: Style = Style {
    font: 42,
    text: "255 215 0 255",
    border: "255 180 0 255",
    bg: "40 25 0 255",
    beam: "Yellow",
    icon: "1 Yellow Diamond",
    sound: "2",
};
pub const RARE_JEWEL_QUIET: Style = Style {
    font: 40,
    beam: "",
    icon: "2 Yellow Diamond",
    sound: "",
    ..RARE_JEWEL
};
pub const QUALITY: Style = Style {
    font: 40,
    text: "255 255 255 255",
    border: "255 215 0 255",
    bg: "40 30 0 240",
    beam: "",
    icon: "1 Yellow Diamond",
    sound: "",
};
pub const UNCUT_GEM: Style = Style {
    font: 42,
    text: "80 255 160 255",
    border: "0 255 130 255",
    bg: "5 50 20 255",
    beam: "Green",
    icon: "1 Green Triangle",
    sound: "2",
};
pub const PINNACLE: Style = Style {
    font: 45,
    text: "255 255 255 255",
    border: "255 215 0 255",
    bg: "140 0 170 255",
    beam: "Red",
    icon: "0 Red Star",
    sound: "6",
};
/// Below the threshold, with "Dim": small and grey, still there.
pub const DIM: Style = Style {
    font: 18,
    text: "120 120 120 180",
    border: "0 0 0 0",
    bg: "0 0 0 150",
    beam: "",
    icon: "",
    sound: "",
};
/// "Always show": never hidden, but plain, so a cheap entry doesn't look
/// like a valuable drop (a valuable one was styled by its price earlier).
pub const KEEP: Style = Style {
    font: 38,
    text: "235 235 235 255",
    border: "150 150 160 255",
    bg: "30 30 34 230",
    beam: "",
    icon: "",
    sound: "",
};

/// A price category's colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CategoryTheme {
    pub name: &'static str,
    pub text: &'static str,
    pub border: &'static str,
    pub bg: &'static str,
    pub beam: &'static str,
    pub icon_color: &'static str,
    pub icon_shape: &'static str,
    /// The minimap icons of its two looks, spelled out (a look's parts are
    /// `'static`, so they are written here rather than put together).
    pub apex_icon: &'static str,
    pub high_icon: &'static str,
}

/// MrW's category themes, by its category key (`prices::CATEGORY_OF`).
#[rustfmt::skip]
pub const CATEGORY_THEMES: &[(&str, CategoryTheme)] = &[
    ("currency", CategoryTheme { name: "Currency", text: "255 215 0 255", border: "255 225 0 255", bg: "60 45 5 255", beam: "Yellow", icon_color: "Yellow", icon_shape: "Star", apex_icon: "0 Yellow Star", high_icon: "1 Yellow Star" }),
    ("runes", CategoryTheme { name: "Runes & Augments", text: "50 230 255 255", border: "0 240 255 255", bg: "0 40 60 255", beam: "Cyan", icon_color: "Cyan", icon_shape: "Diamond", apex_icon: "0 Cyan Star", high_icon: "1 Cyan Diamond" }),
    ("ritual", CategoryTheme { name: "Ritual Omens", text: "255 80 80 255", border: "255 30 70 255", bg: "60 5 15 255", beam: "Red", icon_color: "Red", icon_shape: "Hexagon", apex_icon: "0 Red Star", high_icon: "1 Red Hexagon" }),
    ("essences", CategoryTheme { name: "Essences", text: "225 120 255 255", border: "230 60 255 255", bg: "45 5 60 255", beam: "Purple", icon_color: "Purple", icon_shape: "Circle", apex_icon: "0 Purple Star", high_icon: "1 Purple Circle" }),
    ("ultimatum", CategoryTheme { name: "Soul Cores (Ultimatum)", text: "255 140 0 255", border: "255 120 0 255", bg: "60 20 0 255", beam: "Orange", icon_color: "Orange", icon_shape: "Pentagon", apex_icon: "0 Orange Star", high_icon: "1 Orange Pentagon" }),
    ("uncutgems", CategoryTheme { name: "Uncut Skill & Support Gems", text: "80 255 160 255", border: "0 255 130 255", bg: "5 50 20 255", beam: "Green", icon_color: "Green", icon_shape: "Triangle", apex_icon: "0 Green Star", high_icon: "1 Green Triangle" }),
    ("lineagesupportgems", CategoryTheme { name: "Lineage Support Gems", text: "120 255 200 255", border: "50 255 190 255", bg: "5 50 30 255", beam: "Green", icon_color: "Green", icon_shape: "Triangle", apex_icon: "0 Green Star", high_icon: "1 Green Triangle" }),
    ("breach", CategoryTheme { name: "Breach & Catalysts", text: "255 110 190 255", border: "255 60 190 255", bg: "60 0 45 255", beam: "Pink", icon_color: "Pink", icon_shape: "Square", apex_icon: "0 Pink Star", high_icon: "1 Pink Square" }),
    ("delirium", CategoryTheme { name: "Delirium Distillates", text: "190 190 240 255", border: "150 150 220 255", bg: "30 30 50 255", beam: "White", icon_color: "White", icon_shape: "Kite", apex_icon: "0 White Star", high_icon: "1 White Kite" }),
    ("expedition", CategoryTheme { name: "Expedition Sagas & Artifacts", text: "240 220 150 255", border: "220 190 90 255", bg: "50 40 10 255", beam: "Brown", icon_color: "Brown", icon_shape: "Cross", apex_icon: "0 Brown Star", high_icon: "1 Brown Cross" }),
    ("abyss", CategoryTheme { name: "Abyssal Bones & Jawbones", text: "130 240 160 255", border: "70 200 110 255", bg: "10 40 20 255", beam: "Green", icon_color: "Green", icon_shape: "Diamond", apex_icon: "0 Green Star", high_icon: "1 Green Diamond" }),
    ("idol", CategoryTheme { name: "Idols", text: "180 230 180 255", border: "120 200 120 255", bg: "20 45 20 255", beam: "Green", icon_color: "Green", icon_shape: "Circle", apex_icon: "0 Green Star", high_icon: "1 Green Circle" }),
    ("verisium", CategoryTheme { name: "Verisium Ores", text: "200 210 255 255", border: "160 180 240 255", bg: "25 30 55 255", beam: "White", icon_color: "White", icon_shape: "Diamond", apex_icon: "0 White Star", high_icon: "1 White Diamond" }),
    ("fragments", CategoryTheme { name: "Fragments & Breachstones", text: "230 170 255 255", border: "190 100 255 255", bg: "40 10 60 255", beam: "Purple", icon_color: "Purple", icon_shape: "Pentagon", apex_icon: "0 Purple Star", high_icon: "1 Purple Pentagon" }),
];

/// A category's theme; the plain currency one for a category not known.
pub fn category_theme(category: &str) -> &'static CategoryTheme {
    CATEGORY_THEMES
        .iter()
        .find(|(k, _)| *k == category)
        .map_or(&CATEGORY_THEMES[0].1, |(_, t)| t)
}

/// The two looks of valuable stackables of a category: `apex` for one
/// worth a divine or more (gold border, star, the loud sound), `high` for
/// the rest above the threshold.
pub fn currency_looks(category: &str) -> (Style, Style) {
    let th = category_theme(category);
    let apex = Style {
        font: 45,
        text: "255 255 255 255",
        border: "255 215 0 255",
        bg: th.bg,
        beam: th.beam,
        icon: th.apex_icon,
        sound: "6",
    };
    let high = Style {
        font: 42,
        text: th.text,
        border: th.border,
        bg: th.bg,
        beam: th.beam,
        icon: th.high_icon,
        sound: "1",
    };
    (apex, high)
}

/// The look of a cheap currency the player chose to show: its category's
/// colours, so it reads as that kind at a glance, but without the beam,
/// minimap icon and sound the valuable looks have (it's shown because the
/// player wants to see it, not because it's worth stopping for).
pub fn shown_currency_look(category: &str) -> Style {
    let th = category_theme(category);
    Style {
        font: 36,
        text: th.text,
        border: th.border,
        bg: th.bg,
        beam: "",
        icon: "",
        sound: "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_look_writes_its_lines_in_order() {
        assert_eq!(
            DIVINE.lines(),
            [
                "SetFontSize 45",
                "SetTextColor 0 0 0 255",
                "SetBorderColor 255 255 255 255",
                "SetBackgroundColor 0 200 230 255",
                "PlayEffect Cyan",
                "MinimapIcon 0 Cyan Star",
                "PlayAlertSound 6 300",
            ]
        );
        assert_eq!(KEEP.lines().len(), 4);
    }

    #[test]
    fn currency_looks_follow_the_category() {
        let (apex, high) = currency_looks("essences");
        assert_eq!(apex.icon, "0 Purple Star");
        assert_eq!(high.icon, "1 Purple Circle");
        assert_eq!(high.text, "225 120 255 255");
        // Unknown: the currency theme.
        assert_eq!(currency_looks("nope").1.icon, "1 Yellow Star");
        for (_, th) in CATEGORY_THEMES {
            assert_eq!(th.apex_icon, format!("0 {} Star", th.icon_color));
            assert_eq!(
                th.high_icon,
                format!("1 {} {}", th.icon_color, th.icon_shape)
            );
        }
    }
}
