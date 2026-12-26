//! The boss timer started and stopped by itself: what a look at the screen
//! says of the boss's own health bar, and of the "Map Completed" notice.
//!
//! The game's log tells neither end of a fight ([`crate::boss_times`] says
//! why), but the screen shows both. A boss (any unique enemy) has a bar of
//! its own at the top of the screen, unlike the small ones over the rest:
//!
//! - It comes up while the boss still talks and can't be hurt, so the fight
//!   starts when the bar first *drops*, not when it appears (Ches,
//!   2026-12-26).
//! - It goes from the screen at the kill, all at once.
//! - Other uniques have the same bar. The map's own boss is the one whose
//!   death completes the map, so a fight counts only if the notice follows
//!   it (Ches's rule, 2026-12-26). A pinnacle boss's arena is a map too and
//!   shows the notice as well (the Arbiter of Ash's does).
//!
//! Where the two are was measured on paused videos of 3840x2160, 2560x1440
//! and 3440x1440 screens (2026-12-26): the game sizes its interface by the
//! screen's *height* and keeps these in the middle, so no table of
//! resolutions is needed.
//!
//! The pictures are taken by the app (`boss_watch.rs` there), a few a
//! second; here is only what they mean.

use std::time::{Duration, Instant};

/// A part of the screen, in pixels from its top left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spot {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Half the bar's inside, as a part of the screen's height.
const BAR_HALF: f64 = 0.3385;
/// The bar's inside from top to bottom, its shaded edges left out.
const BAR_ROWS: (f64, f64) = (0.044, 0.065);

/// Half the width the notice is looked for in. Wider than its words, which
/// are all that's read.
const NOTICE_HALF: f64 = 0.30;
/// From top to bottom: it sits at 0.78 of the height, and at 0.70 with a
/// controller, whose skill bar is in the middle.
const NOTICE_ROWS: (f64, f64) = (0.64, 0.86);

fn spot(width: i32, height: i32, half: f64, rows: (f64, f64)) -> Spot {
    let h = f64::from(height);
    // Not past the sides of a screen narrower than the interface expects.
    let half = (half * h).min(f64::from(width) / 2.0);
    let left = (f64::from(width) / 2.0 - half).round() as i32;
    let top = (rows.0 * h).round() as i32;
    Spot {
        x: left,
        y: top,
        width: (2.0 * half).round() as i32,
        height: (rows.1 * h).round() as i32 - top,
    }
}

/// Where the inside of a boss's bar is on a screen of this size.
pub fn bar_spot(width: i32, height: i32) -> Spot {
    spot(width, height, BAR_HALF, BAR_ROWS)
}

/// Where the "Map Completed" notice comes up.
pub fn notice_spot(width: i32, height: i32) -> Spot {
    spot(width, height, NOTICE_HALF, NOTICE_ROWS)
}

/// The bar is looked at in this many columns: each is a little under 1% of
/// the boss's life.
const COLUMNS: usize = 120;

/// The bar's middle third holds the boss's name, over the life. So whether
/// it's a bar at all is judged by the columns outside it.
const NAME: std::ops::Range<usize> = COLUMNS / 3..COLUMNS * 2 / 3;

/// How many of those columns have to look like a bar's. Not all: a mark or
/// the mouse can cover a few.
const SURE: f64 = 0.9;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Column {
    /// Life left: dark red.
    Life,
    /// Life gone: nearly black.
    Gone,
    Other,
}

fn column(rgb: [f32; 3]) -> Column {
    let [r, g, b] = rgb;
    // The red is far from grey: a brown or orange scene seen where the bar
    // would be has a good deal of green in it.
    if r > 50.0 && r > 2.0 * g && r > 2.0 * b {
        Column::Life
    } else if r < 40.0 && g < 40.0 && b < 40.0 {
        Column::Gone
    } else {
        Column::Other
    }
}

/// How much of the boss's life is left (0 to 1), read off a picture of
/// [`bar_spot`]: rows of `width` RGBA pixels. None when there's no such bar
/// in it.
///
/// Careful rather than keen: a dark scene is as black as an empty bar, and
/// something red can be anywhere. So a bar has red from its left end on,
/// then black to its right end, and nothing else but the name.
pub fn life_left(width: usize, rgba: &[u8]) -> Option<f64> {
    if width < COLUMNS || rgba.len() < width * 4 {
        return None;
    }
    let height = rgba.len() / (width * 4);
    let columns: Vec<Column> = (0..COLUMNS)
        .map(|c| {
            let (from, to) = (c * width / COLUMNS, (c + 1) * width / COLUMNS);
            let mut sum = [0u32; 3];
            for y in 0..height {
                let row = &rgba[(y * width + from) * 4..(y * width + to) * 4];
                for pixel in row.as_chunks::<4>().0 {
                    for (s, p) in sum.iter_mut().zip(pixel) {
                        *s += u32::from(*p);
                    }
                }
            }
            let pixels = ((to - from) * height) as f32;
            column(sum.map(|s| s as f32 / pixels))
        })
        .collect();

    // The first column can hold some of the frame.
    if !columns[..2].contains(&Column::Life) {
        return None;
    }
    let left = columns.iter().rposition(|c| *c == Column::Life)? + 1;
    let outside = || (0..COLUMNS).filter(|c| !NAME.contains(c));
    let fits = outside()
        .filter(|&c| {
            let want = if c < left { Column::Life } else { Column::Gone };
            columns[c] == want
        })
        .count();
    if (fits as f64) < SURE * outside().count() as f64 {
        return None;
    }
    // The end of the red has to be seen, not guessed: behind something, the
    // life would look lower than it is, and a full bar like the first hit.
    // (Under the name it can't always be; a few columns matter less there.)
    // One column in between can be neither: the red ends inside it.
    if !NAME.contains(&left)
        && columns.get(left) == Some(&Column::Other)
        && columns.get(left + 1) == Some(&Column::Other)
    {
        return None;
    }
    Some(left as f64 / COLUMNS as f64)
}

/// Whether a line of text read off [`notice_spot`] is the notice. The text
/// reading takes a letter for another now and then, so two may be wrong.
/// English only, as every text the app reads off the game.
pub fn says_completed(line: &str) -> bool {
    const WORDS: &[u8] = b"mapcompleted";
    let letters: Vec<u8> = line
        .bytes()
        .filter(u8::is_ascii_alphanumeric)
        .map(|b| b.to_ascii_lowercase())
        .collect();
    letters
        .windows(WORDS.len())
        .any(|w| w.iter().zip(WORDS).filter(|(a, b)| a != b).count() <= 2)
}

/// A bar this full hasn't been hit. Two columns short of whole, as the
/// frame's edge can hide one.
const FULL: f64 = (COLUMNS - 2) as f64 / COLUMNS as f64;

/// A bar unseen this long is another's when it's back full: bosses met one
/// after the other. Sooner, it's the same fight: the bar follows the enemy
/// aimed at, so two bosses at once take turns in it.
const ANOTHER: Duration = Duration::from_secs(2);

/// How long after the bar went the notice can still be its boss's (it came
/// within about 0.6 s in the videos).
const NOTICE_WITHIN: Duration = Duration::from_secs(5);

/// A bar gone this long with no notice: a unique that isn't the map's boss
/// is dead, or was left behind. Long enough for a boss that hides between
/// two phases of its fight.
const GIVEN_UP: Duration = Duration::from_secs(30);

/// What a look at the bar changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seen {
    /// The first hit landed, at this time.
    Start(Instant),
    /// The fight that ran counts for nothing.
    Over,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum State {
    #[default]
    Nothing,
    /// A bar not hit yet, last seen then.
    Full(Instant),
    /// A bar already hit when it was first seen, then. One look isn't
    /// believed: a red and black scene could pass for it once.
    Hurt(Instant),
    /// A fight that isn't this one's to time; its bar last seen then.
    Skipped(Instant),
    Fight {
        seen: Instant,
        /// When the bar went from the screen, if it has.
        gone: Option<Instant>,
    },
}

/// Follows the bar from look to look.
#[derive(Debug, Default)]
pub struct Watch {
    state: State,
}

/// Halfway between two looks: what happened between them did so at any time
/// with the same chance, so this is wrong by half the gap at most, and by
/// nothing on average.
fn between(a: Instant, b: Instant) -> Instant {
    a + b.saturating_duration_since(a) / 2
}

impl Watch {
    /// A look at `at`, with the life left if a boss's bar was there.
    pub fn look(&mut self, at: Instant, life: Option<f64>) -> Option<Seen> {
        let full = life.is_some_and(|l| l >= FULL);
        let since = |then: Instant| at.saturating_duration_since(then);
        let fight = |start| {
            (
                State::Fight {
                    seen: at,
                    gone: None,
                },
                Some(Seen::Start(start)),
            )
        };
        let (state, seen) = match (self.state, life) {
            (State::Fight { gone: Some(g), .. }, Some(_)) if full && since(g) >= ANOTHER => {
                (State::Full(at), Some(Seen::Over))
            }
            (State::Fight { .. }, Some(_)) => (
                State::Fight {
                    seen: at,
                    gone: None,
                },
                None,
            ),
            (State::Fight { gone: Some(g), .. }, None) if since(g) >= GIVEN_UP => {
                (State::Nothing, Some(Seen::Over))
            }
            (State::Fight { seen, gone }, None) => {
                let gone = gone.or(Some(between(seen, at)));
                (State::Fight { seen, gone }, None)
            }
            (State::Skipped(_), Some(_)) => (State::Skipped(at), None),
            (State::Skipped(then), None) if since(then) < ANOTHER => (self.state, None),
            (_, Some(_)) if full => (State::Full(at), None),
            // Unseen for longer than this, when it was hit isn't known.
            (State::Full(then), Some(_)) if since(then) < ANOTHER => fight(between(then, at)),
            (State::Hurt(then), Some(_)) => fight(then),
            (_, Some(_)) => (State::Hurt(at), None),
            (State::Full(then), None) if since(then) < ANOTHER => (self.state, None),
            (_, None) => (State::Nothing, None),
        };
        self.state = state;
        seen
    }

    /// Whether the notice is to be looked for: only once a fight's bar has
    /// gone, as reading text is much dearer than looking at colours.
    pub fn wants_notice(&self, at: Instant) -> bool {
        matches!(self.state, State::Fight { gone: Some(g), .. }
            if at.saturating_duration_since(g) < NOTICE_WITHIN)
    }

    /// The notice showed at `at`: when the boss died. None if no fight had
    /// just ended.
    pub fn completed(&mut self, at: Instant) -> Option<Instant> {
        if !self.wants_notice(at) {
            return None;
        }
        let State::Fight { gone, .. } = std::mem::take(&mut self.state) else {
            return None;
        };
        gone
    }

    /// This fight is being timed by hand, or was: nothing until its bar has
    /// gone. Otherwise a kill noted a second early would start another
    /// clock on the same boss, and count it twice.
    pub fn skip(&mut self, at: Instant) {
        self.state = State::Skipped(at);
    }

    /// Forgets what was seen: another area, or a death.
    pub fn reset(&mut self) {
        self.state = State::Nothing;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [u8; 3] = [120, 24, 26];
    const BLACK: [u8; 3] = [6, 5, 7];
    const NAME_GOLD: [u8; 3] = [214, 150, 80];

    /// A bar as the game draws one, `width` by 45, `life` of it left: drawn
    /// here, as the videos the places were measured on are other people's.
    fn bar(width: usize, life: f64) -> Vec<u8> {
        picture(width, |x| {
            let at = x as f64 / width as f64;
            // The letters of a name, with gaps between them.
            if (0.38..0.62).contains(&at) && x % 23 < 9 {
                NAME_GOLD
            } else if at < life {
                RED
            } else {
                BLACK
            }
        })
    }

    fn picture(width: usize, at: impl Fn(usize) -> [u8; 3]) -> Vec<u8> {
        (0..45 * width)
            .flat_map(|i| {
                let [r, g, b] = at(i % width);
                [r, g, b, 255]
            })
            .collect()
    }

    #[test]
    fn the_spots_follow_the_height_and_the_middle() {
        let wide = bar_spot(3840, 2160);
        // Measured on a 4K picture: 1189 to 2651, rows 88 to 145.
        assert!((wide.x - 1189).abs() <= 2 && (wide.x + wide.width - 2651).abs() <= 2);
        assert!(wide.y >= 88 && wide.y + wide.height <= 145);
        // An ultrawide screen of the same height: only moved aside.
        let ultra = bar_spot(3440, 1440);
        let plain = bar_spot(2560, 1440);
        assert_eq!((ultra.width, ultra.y), (plain.width, plain.y));
        assert_eq!(ultra.x - plain.x, (3440 - 2560) / 2);
        // A narrow one: never off the screen.
        let narrow = bar_spot(900, 1600);
        assert!(narrow.x >= 0 && narrow.x + narrow.width <= 900);
        let notice = notice_spot(3440, 1440);
        assert!(notice.y < 1440 * 7 / 10 && notice.y + notice.height > 1440 * 8 / 10);
    }

    #[test]
    fn the_life_left_is_read_at_every_size() {
        // The bar's width at 1080p, 1440p and 4K.
        for width in [731, 975, 1462] {
            for life in [1.0, 0.97, 0.7, 0.31, 0.08, 0.02] {
                let read = life_left(width, &bar(width, life)).expect("a bar");
                assert!((read - life).abs() < 0.015, "{width}: {life} read {read}");
            }
            // Under the name, to a letter or so.
            let read = life_left(width, &bar(width, 0.5)).unwrap();
            assert!((read - 0.5).abs() < 0.03, "{read}");
        }
    }

    #[test]
    fn a_scene_is_no_bar() {
        let none = |at: &dyn Fn(usize) -> [u8; 3]| life_left(975, &picture(975, at)).is_none();
        assert!(none(&|_| BLACK), "a dark scene, or an empty bar");
        assert!(none(&|_| [96, 84, 80]), "a grey one");
        assert!(none(&|_| [150, 90, 50]), "a fire's orange");
        assert!(
            none(&|x| if x > 700 { RED } else { BLACK }),
            "red elsewhere"
        );
        assert!(none(&|x| if x / 100 % 2 == 0 { RED } else { BLACK }));
        assert!(life_left(10, &bar(10, 1.0)).is_none(), "too small to tell");
        assert!(life_left(975, &[]).is_none());
    }

    /// Something over the bar's right end isn't the first hit.
    #[test]
    fn a_covered_end_is_not_a_hit() {
        let covered = picture(975, |x| if x < 930 { RED } else { [200, 200, 220] });
        assert_eq!(life_left(975, &covered), None);
    }

    #[test]
    fn the_notice_is_told_by_its_words() {
        assert!(says_completed("MAP COMPLETED"));
        assert!(says_completed("Map C0mpleted"));
        assert!(says_completed(". MAP COMPLETEO -"));
        assert!(!says_completed("Channel"));
        assert!(!says_completed("Waystone (Tier 15)"));
        assert!(!says_completed("Map"));
        assert!(!says_completed(""));
    }

    /// Looks a quarter of a second apart, from the first on.
    struct Looks {
        watch: Watch,
        from: Instant,
        n: u32,
    }

    impl Looks {
        fn new() -> Looks {
            Looks {
                watch: Watch::default(),
                from: Instant::now(),
                n: 0,
            }
        }

        fn now(&self) -> Instant {
            self.from + Duration::from_millis(250) * self.n
        }

        /// The seconds from the first look to `at`.
        fn s(&self, at: Instant) -> f64 {
            at.duration_since(self.from).as_secs_f64()
        }

        /// `times` looks at `life`; what the last that said anything said.
        fn see(&mut self, times: u32, life: Option<f64>) -> Option<Seen> {
            let mut said = None;
            for _ in 0..times {
                said = self.watch.look(self.now(), life).or(said);
                self.n += 1;
            }
            said
        }
    }

    #[test]
    fn a_fight_runs_from_the_first_hit_to_the_bar_going() {
        let mut l = Looks::new();
        // Ten seconds of talk at full life.
        assert_eq!(l.see(40, Some(1.0)), None);
        let Some(Seen::Start(start)) = l.see(1, Some(0.95)) else {
            panic!("the first hit");
        };
        // Between the look at 9.75 s and the one at 10 s.
        assert_eq!(l.s(start), 9.875);
        assert!(!l.watch.wants_notice(l.now()), "it's still up");
        assert_eq!(l.see(19, Some(0.4)), None);
        assert_eq!(l.see(2, None), None);
        assert!(l.watch.wants_notice(l.now()));
        let died = l.watch.completed(l.now()).unwrap();
        assert_eq!(died.duration_since(start), Duration::from_secs(5));
        assert_eq!(l.watch.completed(l.now()), None, "once");
    }

    #[test]
    fn a_unique_that_is_not_the_maps_boss_counts_for_nothing() {
        let mut l = Looks::new();
        l.see(4, Some(1.0));
        assert!(matches!(l.see(4, Some(0.5)), Some(Seen::Start(_))));
        // Dead, and no notice. The map's boss next, met full.
        l.see(12, None);
        assert_eq!(l.see(2, Some(1.0)), Some(Seen::Over));
        assert!(matches!(l.see(4, Some(0.5)), Some(Seen::Start(_))));
        l.see(1, None);
        assert!(l.watch.completed(l.now()).is_some());
        // Or none after it.
        l.see(4, Some(1.0));
        l.see(4, Some(0.5));
        assert_eq!(l.see(119, None), None);
        assert!(!l.watch.wants_notice(l.now()), "too late for a notice");
        assert_eq!(l.see(4, None), Some(Seen::Over));
    }

    #[test]
    fn a_bar_hidden_for_a_while_is_the_same_fight() {
        let mut l = Looks::new();
        l.see(2, Some(1.0));
        let Some(Seen::Start(start)) = l.see(2, Some(0.6)) else {
            panic!("the first hit");
        };
        // Hidden between two phases, then back as it was.
        assert_eq!(l.see(40, None), None);
        assert_eq!(l.see(8, Some(0.5)), None);
        // Two bosses taking turns: the other's still full.
        assert_eq!(l.see(1, Some(1.0)), None);
        assert_eq!(l.see(4, Some(0.1)), None);
        l.see(1, None);
        let died = l.watch.completed(l.now()).unwrap();
        // 4 looks, 40, 8, 1 and 4: the last at 14 s, gone by 14.25 s.
        assert_eq!(l.s(died), 14.125);
        assert_eq!(l.s(start), 0.375);
    }

    #[test]
    fn a_boss_already_hit_takes_two_looks() {
        let mut l = Looks::new();
        assert_eq!(l.see(1, Some(0.8)), None);
        assert_eq!(l.see(1, None), None, "one look could be anything");
        assert_eq!(l.see(1, Some(0.8)), None);
        let Some(Seen::Start(start)) = l.see(1, Some(0.7)) else {
            panic!("two in a row");
        };
        assert_eq!(l.s(start), 0.5);
        l.watch.reset();
        l.see(1, None);
        assert_eq!(l.watch.completed(l.now()), None);
    }

    #[test]
    fn a_fight_timed_by_hand_is_left_alone() {
        let mut l = Looks::new();
        l.see(2, Some(1.0));
        l.watch.skip(l.now());
        // Its bar is still up after the press at the kill, and flickers.
        assert_eq!(l.see(8, Some(0.2)), None);
        assert_eq!(l.see(3, None), None);
        assert_eq!(l.see(4, Some(0.1)), None);
        assert_eq!(l.see(12, None), None);
        assert_eq!(l.watch.completed(l.now()), None);
        // The next boss is its own again.
        l.see(2, Some(1.0));
        assert!(matches!(l.see(1, Some(0.9)), Some(Seen::Start(_))));
    }

    /// Only talked to and left: nothing ever ran.
    #[test]
    fn a_full_bar_that_goes_is_no_fight() {
        let mut l = Looks::new();
        assert_eq!(l.see(10, Some(1.0)), None);
        assert_eq!(l.see(20, None), None);
        assert_eq!(l.watch.completed(l.now()), None);
        // Out of sight for a moment, and hit by then.
        l.see(1, Some(1.0));
        l.see(2, None);
        assert!(matches!(l.see(1, Some(0.9)), Some(Seen::Start(_))));
    }
}
