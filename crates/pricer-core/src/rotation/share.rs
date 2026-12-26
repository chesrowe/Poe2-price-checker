//! A rotation as text to send to someone else, and back: the Skill
//! rotation window's "Copy rotation" and "Paste rotation" (Ches,
//! 2026-12-24, to send a friend a rotation in one go rather than have them
//! add its steps by hand from a list).
//!
//! The code is `poe2rotation1-` and then letters and digits: the
//! rotation's JSON, as it is kept ([`Rotation`]), zlib-compressed and
//! written in base 32. Each choice is there for a reason:
//!
//! * **Base 32, not base 64.** The code goes through chat apps. Base 64's
//!   `_` (or `+` and `/`) can be taken for formatting (Discord and
//!   WhatsApp put `_words_` in italics and drop the marks), and its
//!   letters' case matters. Small letters and digits alone survive all of
//!   that, for a code a fifth longer.
//! * **zlib, not plain deflate.** It ends with a checksum, so a code cut
//!   short or with a letter lost is refused rather than read as some other
//!   rotation; and it says itself where it ends, so words after the code
//!   in the same message do no harm.
//! * **The JSON the app keeps, not a format of its own.** A setting added
//!   to [`Rotation`] or [`Step`] is then sent without anyone having to
//!   remember this file.
//!
//! A code comes from someone else, so nothing in it is trusted: its length
//! and what it unpacks to are limited, and every value is checked
//! ([`check`]) against what the window itself could have set. The same
//! check runs before a code is made, so the app never makes one it would
//! refuse.

use std::io::{Read, Write};

use super::*;
use crate::pack_layout::SPACING_RANGE;

/// What a code starts with; its format's number and a `-` follow.
const MARK: &str = "poe2rotation";

/// The format's number. Raise it only for a change that an older app would
/// misread. A setting merely added needs no new number: an app without it
/// notices by itself ([`all_known`]).
const FORMAT: u32 = 1;

/// The most text looked at. A rotation's code is a few hundred letters;
/// this leaves room for the whole chat message round it, and stops a huge
/// clipboard (a file's text) before any work is done on it.
const TEXT_MAX: usize = 64 * 1024;

/// The most a code may unpack to. A few hundred letters can unpack to
/// gigabytes when made to, so unpacking stops here; a rotation of
/// [`STEPS_MAX`] steps with everything set comes well under it.
const JSON_MAX: u64 = 256 * 1024;

/// The most steps in a shared rotation. Far more than anyone plays: each
/// step is several of PoB's calculations, so a code with thousands would
/// hang the receiver's window.
pub const STEPS_MAX: usize = 50;

/// The most uses in one cycle (every step's times in a row, added up), for
/// the same reason: the play-out runs at least six cycles use by use.
pub const USES_MAX: u64 = 200;

/// The longest name kept. A longer one is cut rather than refused: a name
/// changes nothing about the rotation.
const NAME_MAX: usize = 60;

/// The longest skill name taken (PoB's longest is about 40 letters).
const SKILL_MAX: usize = 100;

/// The longest a condition a step leaves may last, in seconds.
const SECONDS_MAX: f64 = 3600.0;

/// The most life an enemy may be given: above any boss's, and small enough
/// to be worked with exactly.
const LIFE_MAX: f64 = 1e12;

/// Why a text gave no rotation. Each is a sentence for the window: what's
/// wrong, then what to do about it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CodeError {
    #[error(
        "There's no rotation code in the copied text. Copy the whole code (it starts with \
         \"poe2rotation\"), then press Paste rotation again."
    )]
    NoCode,
    #[error(
        "Part of the rotation code is missing or changed. Copy the whole code again, from \
         \"poe2rotation\" to its last letter."
    )]
    Damaged,
    #[error(
        "This rotation comes from a newer version of the app. Update yours (\"Check for \
         updates\" in the tray icon's menu), then paste it again."
    )]
    Newer,
    /// A value no window would set: what it is.
    #[error("This rotation can't be used: {0}.")]
    Refused(String),
}

impl Rotation {
    /// The rotation as a code to send ([`Rotation::from_code`] reads it).
    /// An error says what about it can't be sent.
    pub fn code(&self) -> Result<String, String> {
        let mut sent = self.clone();
        sent.name = clean_name(&self.shown_name());
        // The length goes along, not whose timer it's from: the receiver
        // sees the sender's numbers, and an app without the timer can read
        // the code.
        sent.fight_timed = false;
        check(&sent)?;
        let json = serde_json::to_vec(&sent).map_err(|e| e.to_string())?;
        let mut zlib = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
        let packed = zlib
            .write_all(&json)
            .and_then(|()| zlib.finish())
            .map_err(|e| e.to_string())?;
        Ok(format!("{MARK}{FORMAT}-{}", to_base32(&packed)))
    }

    /// The rotation in `text`: a code, alone or anywhere in a message, on
    /// one line or broken over several.
    pub fn from_code(text: &str) -> Result<Rotation, CodeError> {
        if text.len() > TEXT_MAX {
            return Err(CodeError::NoCode);
        }
        // Small letters throughout: a phone's keyboard may have made the
        // first one a capital. ASCII only, so places in the text stay the
        // same.
        let text = text.to_ascii_lowercase();
        let (format, rest) = marked(&text).ok_or(CodeError::NoCode)?;
        if format > FORMAT {
            return Err(CodeError::Newer);
        }
        // Reading stops at the packed text's own end; asking for one byte
        // over the limit tells a text at the limit from one beyond it.
        let mut json = Vec::new();
        flate2::read::ZlibDecoder::new(from_base32(rest).as_slice())
            .take(JSON_MAX + 1)
            .read_to_end(&mut json)
            .map_err(|_| CodeError::Damaged)?;
        if json.len() as u64 > JSON_MAX {
            return Err(CodeError::Refused("it's far too long".into()));
        }
        // Past the checksum, the text is what the sender's app wrote. If
        // it can't be read here, that app knows something this one doesn't
        // (a new kind of enemy, say), and so for a setting this one has no
        // place for: played without it, the rotation would quietly be
        // another one.
        let sent: serde_json::Value =
            serde_json::from_slice(&json).map_err(|_| CodeError::Damaged)?;
        let mut rotation: Rotation =
            serde_json::from_value(sent.clone()).map_err(|_| CodeError::Newer)?;
        let read = serde_json::to_value(&rotation).map_err(|_| CodeError::Damaged)?;
        if !all_known(&sent, &read) {
            return Err(CodeError::Newer);
        }
        check(&rotation).map_err(CodeError::Refused)?;
        rotation.name = clean_name(&rotation.name);
        Ok(rotation)
    }

    /// The skills its steps use that aren't among `skills` (the build's),
    /// each once, in order: a rotation from someone else's build may use
    /// skills this one doesn't have.
    pub fn missing_skills<S: AsRef<str>>(&self, skills: &[S]) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for step in &self.steps {
            let name = step.skill.as_str();
            if !skills.iter().any(|s| s.as_ref() == name) && !out.contains(&name) {
                out.push(name);
            }
        }
        out
    }
}

/// The format's number and what follows it, at the first [`MARK`] with a
/// number after it ("poe2rotation" may be in the message's own words too).
fn marked(text: &str) -> Option<(u32, &str)> {
    text.match_indices(MARK).find_map(|(at, _)| {
        let rest = &text[at + MARK.len()..];
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        // A number too long to read is no format of this app's.
        let format = rest[..digits].parse().ok()?;
        rest[digits..].strip_prefix('-').map(|code| (format, code))
    })
}

/// Whether everything in `sent` has its place in `read`, what this app made
/// of it. Only what's there is compared, not the values (a number may be
/// written another way), nor what only `read` has (settings newer than the
/// sender's app, at their defaults).
fn all_known(sent: &serde_json::Value, read: &serde_json::Value) -> bool {
    use serde_json::Value;
    match (sent, read) {
        (Value::Object(s), Value::Object(r)) => s
            .iter()
            .all(|(k, v)| r.get(k).is_some_and(|known| all_known(v, known))),
        (Value::Array(s), Value::Array(r)) => {
            s.len() == r.len() && s.iter().zip(r).all(|(s, r)| all_known(s, r))
        }
        _ => true,
    }
}

/// A name with nothing in it that would draw oddly, no longer than
/// [`NAME_MAX`].
fn clean_name(name: &str) -> String {
    let shown: String = name.chars().filter(|c| drawable(*c)).collect();
    let cut: String = shown.trim().chars().take(NAME_MAX).collect();
    cut.trim_end().to_owned()
}

/// Not a control character, nor one of the invisible marks that turn or
/// hide the text round them (which could make one skill's name look like
/// another's).
fn drawable(c: char) -> bool {
    !c.is_control()
        && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
}

/// Whether the rotation is one the app itself could have made, within what
/// it can play out; an error says what isn't.
fn check(r: &Rotation) -> Result<(), String> {
    let within = |v: f64, least: f64, most: f64| v.is_finite() && (least..=most).contains(&v);
    let skill = |name: &str| {
        let ok = !name.trim().is_empty()
            && name.chars().count() <= SKILL_MAX
            && name.chars().all(drawable);
        ok.then_some(())
            .ok_or_else(|| "a skill's name in it can't be read".to_owned())
    };
    if r.steps.is_empty() {
        return Err("it has no steps".into());
    }
    if r.steps.len() > STEPS_MAX {
        return Err(format!("it has more than {STEPS_MAX} steps"));
    }
    let uses: u64 = r.steps.iter().map(|s| u64::from(s.times)).sum();
    if uses > USES_MAX {
        return Err(format!("it uses more than {USES_MAX} skills in one cycle"));
    }
    if r.pack > PACK_MAX || r.serpent_targets > PACK_MAX {
        return Err(format!("it has more than {PACK_MAX} enemies"));
    }
    if let Some(l) = r.layout {
        if matches!(l.preset, Preset::Stacked { count } if !(1..=PACK_MAX).contains(&count)) {
            return Err(format!("its pack isn't 1 to {PACK_MAX} enemies"));
        }
        if !within(l.spacing, SPACING_RANGE.0, SPACING_RANGE.1) {
            return Err("its enemies' spacing is out of range".into());
        }
    }
    if r.enemy_life.is_some_and(|l| !within(l, 1.0, LIFE_MAX)) {
        return Err("its enemies' life is out of range".into());
    }
    if r.tough.is_some_and(|t| !within(t, 1.0, 1000.0)) {
        return Err("its tougher enemy's life is out of range".into());
    }
    if r.fight
        .is_some_and(|s| !within(s, FIGHT_RANGE.0, FIGHT_RANGE.1))
    {
        return Err("its fight's length is out of range".into());
    }
    if let Some(o) = &r.opener {
        if o.traps.len() > OPENER_SKILLS_MAX {
            return Err("it sets too many kinds of trap before the fight".into());
        }
        for (i, trap) in o.traps.iter().enumerate() {
            if !THROWN_TRAPS.contains(&trap.skill.as_str())
                || !(1..=OPENER_MAX).contains(&trap.count)
                || o.traps[..i].iter().any(|t| t.skill == trap.skill)
            {
                return Err("the traps it sets before the fight can't be read".into());
            }
        }
    }
    for name in r.filler.iter().chain(&r.filler_unpoisoned) {
        skill(name)?;
    }
    for step in &r.steps {
        skill(&step.skill)?;
        if step.times == 0 {
            return Err(format!("{} is used no times", step.skill));
        }
        // Counted from 1: the window takes 1 off to find the part's name.
        // A number past the skill's last part is answered with nothing.
        if step.part == Some(0) {
            return Err(format!("{} has no part 0", step.skill));
        }
        if step.targets > PACK_MAX || step.spread.is_some_and(|n| n > PACK_MAX) {
            return Err(format!(
                "{} reaches more than {PACK_MAX} enemies",
                step.skill
            ));
        }
        if step
            .distance
            .is_some_and(|d| !within(d, DISTANCE_RANGE.0, DISTANCE_RANGE.1))
        {
            return Err(format!(
                "{} is used from a distance out of range",
                step.skill
            ));
        }
        // Path of Building settings of a step's own: nothing in the app
        // sets them, or shows them. One that came with a rotation (PoB's
        // Configuration has a box for any modifier) would change its
        // numbers with nothing on screen saying so.
        if !step.settings.is_empty() {
            return Err(format!(
                "{} has settings of its own that the app wouldn't show",
                step.skill
            ));
        }
        for (i, effect) in step.effects.iter().enumerate() {
            // Only the conditions the window offers: the name goes to PoB
            // as a setting to tick, and most of its settings aren't ticks.
            if !EFFECT_CHOICES.iter().any(|(s, _)| *s == effect.setting) {
                return Err(format!(
                    "{} leaves a condition the Skill rotation window doesn't have",
                    step.skill
                ));
            }
            // Each once, as the window has it.
            if step.effects[..i]
                .iter()
                .any(|e| e.setting == effect.setting)
            {
                return Err(format!("{} leaves the same condition twice", step.skill));
            }
            let lasts = match effect.lasts {
                Lasts::NextAttack => 0.0,
                Lasts::Seconds(s) | Lasts::AfterNextAttack(s) => s,
            };
            if !within(lasts, 0.0, SECONDS_MAX) {
                return Err(format!("what {} leaves lasts too long", step.skill));
            }
        }
    }
    Ok(())
}

/// Base 32's letters (RFC 4648's, small): no 0, 1, 8 or 9, which look like
/// letters.
const LETTERS: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";

/// Five bits a letter, the last one's spare bits 0; no `=` padding, as the
/// packed text knows its own end.
fn to_base32(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 8 / 5 + 1);
    let (mut held, mut bits) = (0u32, 0);
    for b in bytes {
        held = (held << 8) | u32::from(*b);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(LETTERS[(held >> bits) as usize & 31] as char);
        }
        held &= (1 << bits) - 1;
    }
    if bits > 0 {
        out.push(LETTERS[(held << (5 - bits)) as usize & 31] as char);
    }
    out
}

/// The bytes of `text`'s letters. Anything else is passed over: a chat app
/// may break the code into lines, quote each with `>`, or put it in
/// backticks. If what was passed over mattered, or words after the code are
/// read along with it, the packed text's checksum and its own end sort that
/// out.
fn from_base32(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() * 5 / 8);
    let (mut held, mut bits) = (0u32, 0);
    for c in text.bytes() {
        let value = match c {
            b'a'..=b'z' => c - b'a',
            b'2'..=b'7' => c - b'2' + 26,
            _ => continue,
        };
        held = (held << 5) | u32::from(value);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
            held &= (1 << bits) - 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// A rotation with something set in every setting it has.
    fn full() -> Rotation {
        let mut shroud = Step::new("Shroud");
        shroud.part = Some(2);
        shroud.times = 3;
        shroud.free = true;
        let mut bite = Step::new("Viper's Bite");
        bite.ambush = true;
        bite.poisoned = Poisoned::Yes;
        bite.targets = 0;
        bite.spread = Some(4);
        bite.distance = Some(7.5);
        bite.effects = vec![Effect {
            setting: "conditionEnemyIntimidated".into(),
            lasts: Lasts::Seconds(4.0),
        }];
        Rotation {
            name: "Boss: öppning".into(),
            steps: vec![shroud, bite],
            filler: Some("Viper's Bite".into()),
            filler_unpoisoned: Some("Shroud".into()),
            wait: true,
            pack: 5,
            layout: Some(Layout {
                preset: Preset::BossAndAdds,
                spacing: 1.35,
            }),
            no_triggers: true,
            serpent_targets: 2,
            serpent_threshold: true,
            kills: true,
            enemy_life: Some(12345.0),
            tough: Some(7.3),
            enemy: Some(Enemy::Pinnacle),
            fight: Some(12.5),
            // Not sent, so not set (`fight_timed` says whose number it is here).
            fight_timed: false,
            opener: Some(Opener {
                off: true,
                traps: vec![OpenerTrap {
                    skill: "Weaver's Trap".into(),
                    count: 3,
                }],
            }),
        }
    }

    /// A code of any JSON, as a changed app (or someone's own script) could
    /// make it.
    fn code_of(v: &serde_json::Value) -> String {
        let mut zlib = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
        zlib.write_all(v.to_string().as_bytes()).unwrap();
        format!("{MARK}1-{}", to_base32(&zlib.finish().unwrap()))
    }

    /// [`full`]'s JSON with one value changed, read as a code.
    fn with(pointer: &str, value: serde_json::Value) -> Result<Rotation, CodeError> {
        let mut v = serde_json::to_value(full()).unwrap();
        *v.pointer_mut(pointer).expect(pointer) = value;
        Rotation::from_code(&code_of(&v))
    }

    #[test]
    fn a_rotation_comes_back_as_it_was_sent() {
        let code = full().code().unwrap();
        assert_eq!(Rotation::from_code(&code), Ok(full()));
        // Nothing in it that a chat app formats, and short enough for one
        // message (Discord's limit is 2,000 letters).
        let body = code.strip_prefix("poe2rotation1-").unwrap();
        assert!(body.bytes().all(|b| LETTERS.contains(&b)), "{code}");
        assert!(code.len() < 1000, "{}", code.len());
        // One without a name is sent under the name it's shown by.
        let plain = Rotation {
            steps: vec![Step::new("Cyclone")],
            ..Rotation::default()
        };
        let back = Rotation::from_code(&plain.code().unwrap()).unwrap();
        assert_eq!((back.name.as_str(), back.steps), (FIRST_NAME, plain.steps));
    }

    #[test]
    fn a_code_survives_a_chat_app() {
        let code = full().code().unwrap();
        let lines: Vec<String> = code
            .as_bytes()
            .chunks(40)
            .map(|c| format!("> {}", std::str::from_utf8(c).unwrap()))
            .collect();
        for sent in [
            format!("  {code}\r\n"),
            format!("```\n{code}\n```"),
            format!("Here's my poe2rotation, try it: {code} and tell me how it goes! 😀"),
            code.to_ascii_uppercase(),
            // Broken into quoted lines after the mark.
            lines.join("\r\n"),
            // Zero-width marks put in to let a long word wrap.
            code.replace("aa", "a\u{200b}a"),
        ] {
            assert_eq!(Rotation::from_code(&sent), Ok(full()), "{sent}");
        }
    }

    /// Codes already sent must keep reading: this one was made by the first
    /// version that had them. If this fails, a change to [`Rotation`] or
    /// [`Step`] has broken every code in people's chats: read the old shape
    /// too, don't replace the code. (A setting added since is at its default
    /// here: give [`full`] that default in this comparison.)
    #[test]
    fn the_first_versions_code_still_reads() {
        let code = concat!(
            "poe2rotation1-pdnjlewpjlbuaeggl5c6nyrfct5q6ijxbmplywxqeisuze2jwj",
            "2dwg3we5ucs6jnl7abo45wrfuuaqn4nu3n7thxzvx6odemi6bbinroqt2on45dnh",
            "mhabijasqsmqh2pkdhamgwvjsfw66xc35kwqjpsaxbeedtetksye6a4o7a2nneex",
            "nebktqey4kmqvlwak2onkmxf3wf4srkj5fex7rvwpehyyjkxgk3nijkbmveludg6",
            "e4ipbj4shawi6g6ejw7boqjkwv2lmgfdko534sueeomb7isjp4whrobh55t7srgz",
            "4g3pb3ca7vgtrm6z2g24igfscxynxnssxgm525w65tihgqxwmin7dnxdmrqiiyxh",
            "g27xd2byjwyjyvjsu7laq63jafbucxcrb5yxijv37mj56ioq6d3mkggacqufotle",
            "bekwiye7mktiyoid7ooch5pxlpejhtxaqg62dettuyeza5lvhk5fliunmtkwb4du",
            "gmpqv5fzpymxdelcuhwf6hyh6je6z6loxplg25e3pfifpzgdxaz6kgd4rrwkjmez",
            "33kowuzyln7yxybrrskricte22liu4f6lkx5kmagfgwk35q755s4qqncwmmmddny",
            "e3ulzkhulwy",
        );
        // Sent before fights had a length and steps a distance.
        let mut sent = full();
        sent.fight = None;
        sent.opener = None;
        sent.steps[1].distance = None;
        assert_eq!(Rotation::from_code(code), Ok(sent));
    }

    /// A rotation with no distance set is sent without the word, so an app
    /// from before steps had one still pastes it (it refuses a code with a
    /// setting it has no place for: [`all_known`]).
    #[test]
    fn a_step_without_a_distance_is_sent_as_before_there_was_one() {
        let mut r = full();
        assert!(serde_json::to_string(&r).unwrap().contains("distance"));
        for step in &mut r.steps {
            step.distance = None;
        }
        assert!(!serde_json::to_string(&r).unwrap().contains("distance"));
    }

    #[test]
    fn text_that_is_no_whole_code_says_so() {
        for none in [
            "",
            "hello",
            "poe2rotation",
            "poe2rotation-abc",
            "poe2rotationx1-abc",
        ] {
            assert_eq!(Rotation::from_code(none), Err(CodeError::NoCode), "{none}");
        }
        let huge = "a".repeat(TEXT_MAX + 1);
        assert_eq!(Rotation::from_code(&huge), Err(CodeError::NoCode));
        let code = full().code().unwrap();
        // Cut anywhere past the mark, or a letter changed anywhere.
        for at in "poe2rotation1-".len()..code.len() {
            // Its last letter's bits may all be spare; the last few cut
            // still leave no whole code.
            if at + 1 < code.len() {
                assert_eq!(
                    Rotation::from_code(&code[..at]),
                    Err(CodeError::Damaged),
                    "cut at {at}"
                );
            }
            let mut other = code.clone().into_bytes();
            other[at] = if other[at] == b'a' { b'q' } else { b'a' };
            let other = String::from_utf8(other).unwrap();
            let read = Rotation::from_code(&other);
            assert!(
                read == Err(CodeError::Damaged) || read == Ok(full()),
                "changed at {at}: {read:?}"
            );
        }
    }

    #[test]
    fn a_newer_apps_rotation_asks_for_an_update() {
        assert_eq!(
            Rotation::from_code("poe2rotation2-whatever"),
            Err(CodeError::Newer)
        );
        // A kind of enemy this app doesn't know.
        assert_eq!(with("/enemy", json!("uber")), Err(CodeError::Newer));
        // Settings it has no place for, on the rotation and on a step.
        let mut v = serde_json::to_value(full()).unwrap();
        v["flask"] = json!(true);
        assert_eq!(Rotation::from_code(&code_of(&v)), Err(CodeError::Newer));
        let mut v = serde_json::to_value(full()).unwrap();
        v["steps"][1]["charge"] = json!(2);
        assert_eq!(Rotation::from_code(&code_of(&v)), Err(CodeError::Newer));
    }

    #[test]
    fn values_the_window_would_not_set_are_refused() {
        for (at, value) in [
            ("/steps", json!([])),
            ("/steps/0/skill", json!("")),
            ("/steps/0/skill", json!("Shr\u{202e}oud")),
            ("/steps/0/skill", json!("x".repeat(SKILL_MAX + 1))),
            ("/steps/0/part", json!(0)),
            ("/steps/0/times", json!(0)),
            ("/steps/0/times", json!(4_000_000_000u32)),
            ("/steps/1/targets", json!(PACK_MAX + 1)),
            ("/steps/1/spread", json!(PACK_MAX + 1)),
            ("/steps/1/distance", json!(0.0)),
            ("/steps/1/distance", json!(1e300)),
            ("/steps/1/effects/0/setting", json!("customMods")),
            ("/steps/1/effects/0/lasts", json!({"seconds": -1.0})),
            ("/steps/1/effects/0/lasts", json!({"seconds": 1e300})),
            ("/filler", json!("\n")),
            ("/pack", json!(PACK_MAX + 1)),
            ("/serpent_targets", json!(PACK_MAX + 1)),
            ("/layout/spacing", json!(1e300)),
            ("/layout/preset", json!({"kind": "stacked", "count": 0})),
            (
                "/layout/preset",
                json!({"kind": "stacked", "count": 4_000_000_000u32}),
            ),
            ("/enemy_life", json!(-5.0)),
            ("/tough", json!(1e9)),
            ("/fight", json!(0.0)),
            ("/fight", json!(1e9)),
        ] {
            let read = with(at, value.clone());
            assert!(
                matches!(read, Err(CodeError::Refused(_))),
                "{at} = {value}: {read:?}"
            );
        }
        // Path of Building settings that nothing on screen would show.
        let mut v = serde_json::to_value(full()).unwrap();
        v["steps"][0]["settings"] = json!({"customMods": "500% more Damage"});
        assert!(matches!(
            Rotation::from_code(&code_of(&v)),
            Err(CodeError::Refused(_))
        ));
        // Too many steps.
        let mut v = serde_json::to_value(full()).unwrap();
        v["steps"] = json!(vec![v["steps"][0].clone(); STEPS_MAX + 1]);
        assert!(matches!(
            Rotation::from_code(&code_of(&v)),
            Err(CodeError::Refused(_))
        ));
    }

    /// A small code that unpacks to far more than any rotation: unpacking
    /// stops at the limit.
    #[test]
    fn a_code_that_unpacks_to_too_much_is_refused() {
        let code = code_of(&json!({"name": "a".repeat(4 * JSON_MAX as usize)}));
        assert!(code.len() < TEXT_MAX);
        assert_eq!(
            Rotation::from_code(&code),
            Err(CodeError::Refused("it's far too long".into()))
        );
    }

    /// What can't be read back isn't sent.
    #[test]
    fn no_code_is_made_that_would_be_refused() {
        assert!(Rotation::default().code().is_err());
        let mut r = full();
        r.steps[0].times = 1000;
        assert!(r.code().unwrap_err().contains("200"));
    }

    #[test]
    fn a_name_is_cleaned_not_refused() {
        let long = format!("Bossing\u{202e}\n{}", "x".repeat(200));
        let name = with("/name", json!(long)).unwrap().name;
        assert!(name.starts_with("Bossingx"));
        assert_eq!(name.chars().count(), NAME_MAX);
    }

    #[test]
    fn the_skills_a_build_lacks_are_named_once_each() {
        let r = Rotation {
            steps: ["Engage", "Cyclone", "Engage", "Shroud"]
                .map(Step::new)
                .to_vec(),
            ..Rotation::default()
        };
        assert_eq!(r.missing_skills(&["Shroud"]), ["Engage", "Cyclone"]);
        assert!(
            r.missing_skills(&["Shroud", "Cyclone", "Engage"])
                .is_empty()
        );
    }

    /// A pasted rotation goes beside the ones there, never over one.
    #[test]
    fn a_pasted_rotation_is_added_beside_the_others() {
        let key = "build";
        let named = |name: &str| Rotation {
            name: name.into(),
            ..full()
        };
        // Nothing kept, or only the empty one a build starts with.
        let mut kept = Kept::default();
        assert_eq!(kept.add_pasted(key, named("Rotation")), "Rotation");
        assert_eq!(kept.names(key), ["Rotation"]);
        // The same name again: both are there, the new one picked.
        assert_eq!(kept.add_pasted(key, named("Rotation")), "Rotation 2");
        assert_eq!(kept.names(key), ["Rotation 2", "Rotation"]);
        // One with no name left once cleaned gets one.
        assert_eq!(kept.add_pasted(key, named("")), "Rotation 3");
        assert_eq!(kept.others[key].len(), 2);
    }
}
