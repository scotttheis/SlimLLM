//! `background` in `avatar_set`, and in what `avatar_get` reports (Rule 17).

use std::path::{Path, PathBuf};

use rmcp::schemars::{self, JsonSchema};
use serde::Deserialize;
use serde_json::{Value, json};
use slimllm_core::background::{self, Background, EVERY, KINDS, Kind, TIMES};

/// What is behind the character; what is left out stays as it is.
#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct BackgroundParams {
    /// `none`, `picture` or `slideshow`. Left out, giving `picture` or `folders` chooses it.
    pub show: Option<String>,
    /// The one picture: the full path of a png, jpg, webp or gif (webp and gif may move), or of a video (mp4, webm, mkv, mov, m4v, avi; shown with FFmpeg).
    /// Empty text takes it away.
    pub picture: Option<String>,
    /// The slideshow's folders, replacing the list before: full paths.
    pub folders: Option<Vec<String>>,
    /// True: a part of the day with a folder of its own shows that one.
    pub by_time: Option<bool>,
    /// The folder for 5 to 11 o'clock; empty text takes it away. The same for the others.
    pub morning: Option<String>,
    /// 11 to 17 o'clock.
    pub day: Option<String>,
    /// 17 to 21 o'clock.
    pub evening: Option<String>,
    /// 21 to 5 o'clock.
    pub night: Option<String>,
    /// How long a slideshow shows one picture, 5 to 86400.
    pub every_seconds: Option<u32>,
    /// True: still pictures are zoomed in and drift slowly.
    pub drift: Option<bool>,
}

fn folder(path: &str) -> Result<PathBuf, String> {
    let folder = PathBuf::from(path);
    if folder.is_absolute() && folder.is_dir() {
        Ok(folder)
    } else {
        Err(format!(
            "Nothing was changed: no folder at '{path}' (give a full path)."
        ))
    }
}

impl BackgroundParams {
    /// The saved choice with this change in it, not yet saved.
    pub(crate) fn applied(&self, data_dir: &Path) -> Result<Background, String> {
        let mut set = Background::load(data_dir)?;
        if let Some(path) = &self.picture {
            set.picture = None;
            if !path.is_empty() {
                let file = PathBuf::from(path);
                if !(file.is_absolute() && file.is_file() && background::is_picture(&file)) {
                    return Err(format!(
                        "Nothing was changed: no picture at '{path}' (a full path to a {}).",
                        background::EXTENSIONS.join(", ")
                    ));
                }
                set.picture = Some(file);
                set.show = Kind::Picture;
            }
        }
        if let Some(folders) = &self.folders {
            set.folders = folders
                .iter()
                .map(|f| folder(f))
                .collect::<Result<_, _>>()?;
            if !folders.is_empty() {
                set.show = Kind::Slideshow;
            }
        }
        let own = [&self.morning, &self.day, &self.evening, &self.night];
        for (part, path) in TIMES.iter().zip(own) {
            match path.as_deref() {
                None => {}
                Some("") => drop(set.times.remove(*part)),
                Some(path) => drop(set.times.insert((*part).to_owned(), folder(path)?)),
            }
        }
        if let Some(show) = &self.show {
            set.show = match show.as_str() {
                "none" => Kind::None,
                "picture" => Kind::Picture,
                "slideshow" => Kind::Slideshow,
                _ => {
                    return Err(format!(
                        "Nothing was changed: background show must be {}.",
                        KINDS.join(", ")
                    ));
                }
            };
        }
        if let Some(seconds) = self.every_seconds {
            if !EVERY.contains(&seconds) {
                return Err("Nothing was changed: every_seconds must be 5 to 86400.".into());
            }
            set.every = seconds;
        }
        set.by_time = self.by_time.unwrap_or(set.by_time);
        set.drift = self.drift.unwrap_or(set.drift);
        Ok(set)
    }
}

/// For `avatar_get`. Paths hold the user's name, so a network caller is not told them.
pub(crate) fn report(data_dir: &Path, remote: bool) -> Value {
    match Background::load(data_dir) {
        Ok(set) if remote => json!({
            "show": set.show, "by_time": set.by_time, "every": set.every, "drift": set.drift,
        }),
        Ok(set) => json!(set),
        Err(error) => json!({ "error": error }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_is_checked_and_chooses_its_kind() {
        let dir = tempfile::tempdir().unwrap();
        let here = dir.path().to_string_lossy().into_owned();
        let change = BackgroundParams {
            folders: Some(vec![here.clone()]),
            night: Some(here),
            every_seconds: Some(30),
            drift: Some(true),
            ..BackgroundParams::default()
        };
        let set = change.applied(dir.path()).unwrap();
        assert_eq!(set.show, Kind::Slideshow);
        assert_eq!((set.every, set.drift, set.times.len()), (30, true, 1));
        for bad in [
            BackgroundParams {
                picture: Some("nowhere.png".into()),
                ..BackgroundParams::default()
            },
            BackgroundParams {
                show: Some("video".into()),
                ..BackgroundParams::default()
            },
            BackgroundParams {
                every_seconds: Some(1),
                ..BackgroundParams::default()
            },
        ] {
            assert!(bad.applied(dir.path()).is_err(), "{bad:?}");
        }
    }
}
