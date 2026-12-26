//! The boss timer's file (`boss_times.json` in the cache), shared by the
//! overlay (`gui/boss_timer.rs`) and `poe2-pricer boss-times` (for agents).
//! What is in it is `pricer_core::boss_times`'s.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use pricer_core::boss_times::BossTimes;

fn file(cache_dir: &Path) -> PathBuf {
    cache_dir.join("boss_times.json")
}

/// The kills kept. A damaged file is set aside rather than written over:
/// nothing else has these times.
pub fn load(cache_dir: &Path) -> BossTimes {
    let path = file(cache_dir);
    let Ok(bytes) = std::fs::read(&path) else {
        return BossTimes::default();
    };
    serde_json::from_slice(&bytes).unwrap_or_else(|e| {
        tracing::warn!(error = %e, "the boss times are damaged; they start over");
        let _ = std::fs::rename(&path, path.with_extension("damaged.json"));
        BossTimes::default()
    })
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn save(cache_dir: &Path, times: &BossTimes) -> Result<()> {
    std::fs::create_dir_all(cache_dir)
        .with_context(|| format!("creating {}", cache_dir.display()))?;
    crate::icons::write_atomically(&file(cache_dir), &serde_json::to_vec_pretty(times)?)
}

/// `poe2-pricer boss-times`: the kills, newest first, and the averages, as
/// JSON. `character`: only theirs (the averages are then theirs too).
pub fn run(cache_dir: &Path, character: Option<&str>) -> Result<()> {
    let times = load(cache_dir);
    let kills: Vec<_> = times.of(character).map(|(_, k)| k).collect();
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "averages": times.averages(character),
            "kills": kills,
        }))?
    );
    Ok(())
}

/// `poe2-pricer boss-times --picture FILE`: what the timer sees in a picture
/// of the whole screen, for trying it on screenshots and recordings.
#[cfg(windows)]
pub fn read_picture(file: &Path) -> Result<()> {
    let bytes = std::fs::read(file).with_context(|| format!("reading {}", file.display()))?;
    let ([width, height], rgba) = crate::gui::png_rgba(&bytes).map_err(anyhow::Error::msg)?;
    let (life, completed) = crate::recap::boss_fight(&crate::recap::Picture {
        width,
        height,
        rgba,
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "life_left": life,
            "map_completed": completed,
        }))?
    );
    Ok(())
}

#[cfg(not(windows))]
pub fn read_picture(_file: &Path) -> Result<()> {
    anyhow::bail!("reading a picture needs Windows' own text reading")
}

#[cfg(test)]
mod tests {
    use pricer_core::boss_times::{Kill, Kind};

    use super::*;

    #[test]
    fn kills_are_kept_and_a_damaged_file_is_set_aside() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load(dir.path()).kills.is_empty());
        let mut times = BossTimes::default();
        times.add(Kill {
            at: 1,
            seconds: 9.4,
            kind: Kind::Pinnacle,
            area: Some("The Burning Monolith".into()),
            character: Some("Hero".into()),
        });
        save(dir.path(), &times).unwrap();
        assert_eq!(load(dir.path()), times);
        std::fs::write(file(dir.path()), "{").unwrap();
        assert!(load(dir.path()).kills.is_empty());
        assert!(dir.path().join("boss_times.damaged.json").exists());
    }
}
