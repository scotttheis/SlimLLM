//! What is behind the Assistant tab's character: nothing, one picture, or a slideshow from
//! folders, which may differ by the time of day. Saved in `background.json` in the data folder.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const FILE: &str = "background.json";

/// The files that can be a background: pictures (GIF and WebP ones may move) and videos.
pub const EXTENSIONS: [&str; 11] = [
    "png", "jpg", "jpeg", "webp", "gif", "mp4", "webm", "mkv", "mov", "m4v", "avi",
];
/// Those of `EXTENSIONS` that are videos; showing them needs FFmpeg.
const VIDEOS: [&str; 6] = ["mp4", "webm", "mkv", "mov", "m4v", "avi"];
/// The parts of a day, each of which may have its own folder.
pub const TIMES: [&str; 4] = ["morning", "day", "evening", "night"];
/// The kinds of background, as `Kind` is written.
pub const KINDS: [&str; 3] = ["none", "picture", "slideshow"];
/// Seconds a slideshow shows one picture: the least and the most.
pub const EVERY: std::ops::RangeInclusive<u32> = 5..=86_400;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    None,
    Picture,
    Slideshow,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Background {
    pub show: Kind,
    /// The one of `Kind::Picture`.
    pub picture: Option<PathBuf>,
    /// Where a slideshow takes its pictures from.
    pub folders: Vec<PathBuf>,
    /// A part of the day with a folder of its own shows that one instead.
    pub by_time: bool,
    /// Folders by the names in `TIMES`.
    pub times: BTreeMap<String, PathBuf>,
    /// Seconds a slideshow shows one picture.
    pub every: u32,
    /// Still pictures are shown zoomed in and drift slowly.
    pub drift: bool,
}

impl Default for Background {
    fn default() -> Self {
        Self {
            show: Kind::None,
            picture: None,
            folders: Vec::new(),
            by_time: false,
            times: BTreeMap::new(),
            every: 60,
            drift: false,
        }
    }
}

/// The part of the day at this hour: its place in `TIMES`. Morning is from 5, day from 11,
/// evening from 17 and night from 21.
#[must_use]
pub fn part_of_day(hour: u8) -> usize {
    match hour {
        5..11 => 0,
        11..17 => 1,
        17..21 => 2,
        _ => 3,
    }
}

/// The part of the day it is here now.
#[must_use]
pub fn part_now() -> usize {
    let offset = time::UtcOffset::current_local_offset().unwrap_or(time::UtcOffset::UTC);
    part_of_day(time::OffsetDateTime::now_utc().to_offset(offset).hour())
}

fn ends_like(file: &Path, endings: &[&str]) -> bool {
    let ending = file
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    endings.iter().any(|e| ending.eq_ignore_ascii_case(e))
}

/// Whether the name ends like a picture or video that can be shown.
#[must_use]
pub fn is_picture(file: &Path) -> bool {
    ends_like(file, &EXTENSIONS)
}

#[must_use]
pub fn is_video(file: &Path) -> bool {
    ends_like(file, &VIDEOS)
}

fn pictures_in(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| is_picture(path) && path.is_file())
        .collect();
    found.sort();
    found
}

impl Background {
    /// The pictures to show in this part of the day, in the order they are shown.
    #[must_use]
    pub fn files(&self, part: usize) -> Vec<PathBuf> {
        match self.show {
            Kind::None => Vec::new(),
            Kind::Picture => self.picture.iter().cloned().collect(),
            Kind::Slideshow => {
                let own = self.by_time.then(|| self.times.get(TIMES[part])).flatten();
                let own = own.map(|folder| pictures_in(folder)).unwrap_or_default();
                if own.is_empty() {
                    self.folders.iter().flat_map(|f| pictures_in(f)).collect()
                } else {
                    own
                }
            }
        }
    }

    /// # Errors
    /// The file is there but cannot be read or understood.
    pub fn load(data_dir: &Path) -> Result<Self, String> {
        let file = data_dir.join(FILE);
        match std::fs::read_to_string(&file) {
            Ok(text) => {
                serde_json::from_str(&text).map_err(|error| format!("cannot read {FILE}: {error}"))
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(format!("cannot read {FILE}: {error}")),
        }
    }

    /// # Errors
    /// The file cannot be written.
    pub fn save(&self, data_dir: &Path) -> std::io::Result<()> {
        let temporary = data_dir.join(format!("{FILE}.tmp"));
        std::fs::write(&temporary, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(temporary, data_dir.join(FILE))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_day_has_four_parts() {
        let parts: Vec<usize> = [4, 5, 10, 11, 16, 17, 20, 21, 0].map(part_of_day).into();
        assert_eq!(parts, [3, 0, 0, 1, 1, 2, 2, 3, 3]);
    }

    #[test]
    fn a_part_with_pictures_of_its_own_shows_those() {
        let dir = tempfile::tempdir().unwrap();
        let (all, night) = (dir.path().join("all"), dir.path().join("night"));
        for folder in [&all, &night] {
            std::fs::create_dir(folder).unwrap();
        }
        std::fs::write(all.join("b.PNG"), "").unwrap();
        std::fs::write(all.join("a.jpg"), "").unwrap();
        std::fs::write(all.join("notes.txt"), "").unwrap();
        std::fs::write(night.join("moon.gif"), "").unwrap();
        let mut set = Background {
            show: Kind::Slideshow,
            folders: vec![all.clone()],
            times: [("night".to_owned(), night.clone())].into(),
            ..Background::default()
        };
        let usual = vec![all.join("a.jpg"), all.join("b.PNG")];
        assert_eq!(set.files(3), usual, "not by time");
        set.by_time = true;
        assert_eq!(set.files(3), [night.join("moon.gif")]);
        assert_eq!(set.files(0), usual, "no morning folder");
        set.save(dir.path()).unwrap();
        assert_eq!(Background::load(dir.path()).unwrap(), set);
    }
}
