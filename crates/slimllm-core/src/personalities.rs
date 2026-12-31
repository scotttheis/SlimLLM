//! The Assistant tab's personalities: a name, the personality in words and the gestures
//! switched off, shared by the desktop app and MCP. Any personality goes on any avatar, and
//! each avatar remembers its own. Saved in `<data_dir>/personalities.json`.
//!
//! "Default" is not in the file: it is the app as it acts without a personality.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::chat_tools::MAX_NAME_CHARS;
use crate::chats::write_atomic;
use crate::{Error, Result};

/// The built-in entry's name; no other personality may take it.
pub const DEFAULT: &str = "Default";
/// Longest personality in words.
pub const MAX_WORDS_CHARS: usize = 20_000;

const FILE: &str = "personalities.json";
const FORMAT_VERSION: u32 = 1;
const NEW_NAME: &str = "New personality";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Personality {
    pub name: String,
    /// The personality in words.
    pub words: String,
    /// Gestures that replies do not set off (`crate::gestures::IDS`), in place of the
    /// avatar's own; `None` leaves the avatar's.
    pub gestures_off: Option<BTreeSet<String>>,
    /// The voice it speaks with, in place of the avatar's own; `None` leaves the avatar's.
    pub voice: Option<String>,
}

impl Personality {
    /// What the model is told; nothing while there are no words.
    #[must_use]
    pub fn system_message(&self) -> Option<String> {
        let words = self.words.trim();
        (!words.is_empty()).then(|| words.to_owned())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Personalities {
    pub format_version: u32,
    pub list: Vec<Personality>,
    /// Which one each avatar has; Default when not here. No avatar is the empty name.
    pub by_avatar: BTreeMap<String, String>,
    /// Default's voice on each avatar; Voice's own choice when not here.
    pub voices: BTreeMap<String, String>,
}

impl Default for Personalities {
    fn default() -> Self {
        Self {
            format_version: FORMAT_VERSION,
            list: Vec::new(),
            by_avatar: BTreeMap::new(),
            voices: BTreeMap::new(),
        }
    }
}

#[must_use]
pub fn file(data_dir: &Path) -> PathBuf {
    data_dir.join(FILE)
}

/// The personality that comes with an avatar of the download. One the person has by that name,
/// or has given that avatar, stays.
pub(crate) fn add_packaged(data_dir: &Path, avatar: &str, words: &str) -> Result<()> {
    let mut all = Personalities::load(data_dir)?;
    if all.get(avatar).is_some() || all.by_avatar.contains_key(avatar) {
        return Ok(());
    }
    all.list.push(Personality {
        name: avatar.to_owned(),
        words: words.trim().to_owned(),
        ..Personality::default()
    });
    all.choose(Some(avatar), avatar);
    all.save(data_dir)
}

/// A typed name as it is kept: one line, trimmed, not too long.
fn tidy(name: &str) -> String {
    let name: String = name.chars().filter(|c| !c.is_control()).collect();
    let name: String = name.trim().chars().take(MAX_NAME_CHARS).collect();
    name.trim_end().to_owned()
}

impl Personalities {
    /// A missing file gives none. A broken one is an error, so that it is not written over.
    pub fn load(data_dir: &Path) -> Result<Self> {
        let path = file(data_dir);
        let bad = |why: String| Error::Message(format!("cannot read '{}': {why}", path.display()));
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(error) => return Err(bad(error.to_string())),
        };
        let all: Self = serde_json::from_str(&text).map_err(|error| bad(error.to_string()))?;
        if all.format_version > FORMAT_VERSION {
            return Err(bad("a newer SlimLLM wrote it".into()));
        }
        Ok(all)
    }

    pub fn save(&self, data_dir: &Path) -> Result<()> {
        std::fs::create_dir_all(data_dir)
            .map_err(|error| Error::Message(format!("cannot create the data folder: {error}")))?;
        let text = serde_json::to_string_pretty(self)
            .map_err(|error| Error::Message(format!("cannot encode personalities: {error}")))?;
        write_atomic(&file(data_dir), &text)
    }

    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Personality> {
        self.list.iter().find(|p| p.name == name)
    }

    pub fn get_mut(&mut self, name: &str) -> Option<&mut Personality> {
        self.list.iter_mut().find(|p| p.name == name)
    }

    /// The one this avatar has; `None` is Default.
    #[must_use]
    pub fn of(&self, avatar: Option<&str>) -> Option<&Personality> {
        self.get(self.by_avatar.get(avatar.unwrap_or_default())?)
    }

    /// Gives the avatar a personality; false when there is none by that name.
    pub fn choose(&mut self, avatar: Option<&str>, name: &str) -> bool {
        let avatar = avatar.unwrap_or_default().to_owned();
        if name == DEFAULT {
            self.by_avatar.remove(&avatar);
        } else if self.get(name).is_some() {
            self.by_avatar.insert(avatar, name.to_owned());
        } else {
            return false;
        }
        true
    }

    /// The voice this avatar speaks with; `None` is Voice's own choice.
    #[must_use]
    pub fn voice(&self, avatar: Option<&str>) -> Option<&str> {
        let own = self.of(avatar).and_then(|p| p.voice.as_deref());
        own.or_else(|| {
            let avatars = self.voices.get(avatar.unwrap_or_default());
            avatars.map(String::as_str)
        })
    }

    /// Gives a voice to the avatar's personality, or with Default to the avatar; `None`
    /// takes it away.
    pub fn set_voice(&mut self, avatar: Option<&str>, voice: Option<String>) {
        let name = self.of(avatar).map(|p| p.name.clone());
        if let Some(found) = name.and_then(|name| self.get_mut(&name)) {
            found.voice = voice;
            return;
        }
        let avatar = avatar.unwrap_or_default().to_owned();
        match voice {
            Some(voice) => self.voices.insert(avatar, voice),
            None => self.voices.remove(&avatar),
        };
    }

    /// A new empty one under a free name, which is returned.
    pub fn add(&mut self) -> String {
        let mut name = NEW_NAME.to_owned();
        let mut number = 2;
        while self.get(&name).is_some() {
            name = format!("{NEW_NAME} {number}");
            number += 1;
        }
        self.list.push(Personality {
            name: name.clone(),
            ..Personality::default()
        });
        name
    }

    /// Renames, keeping it on its avatars. Returns the name as kept.
    pub fn rename(&mut self, old: &str, new: &str) -> std::result::Result<String, String> {
        let new = tidy(new);
        if new.is_empty() {
            return Err("A personality needs a name.".into());
        }
        if new.eq_ignore_ascii_case(DEFAULT) || (new != old && self.get(&new).is_some()) {
            return Err(format!("There is already a personality named {new}."));
        }
        let found = self.get_mut(old).ok_or("No such personality.")?;
        found.name.clone_from(&new);
        for name in self.by_avatar.values_mut() {
            if name == old {
                name.clone_from(&new);
            }
        }
        Ok(new)
    }

    /// Takes it away; its avatars go back to Default.
    pub fn remove(&mut self, name: &str) -> bool {
        let before = self.list.len();
        self.list.retain(|p| p.name != name);
        self.by_avatar.retain(|_, chosen| chosen != name);
        before != self.list.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_avatar_keeps_its_own_through_renaming_and_removing() {
        let dir = tempfile::tempdir().unwrap();
        let mut all = Personalities::load(dir.path()).unwrap();
        let (first, second) = (all.add(), all.add());
        assert_eq!(second, "New personality 2");
        assert!(all.choose(Some("Kyle"), &first));
        assert!(all.choose(Some("Ann"), &second));
        assert!(!all.choose(Some("Ann"), "nobody"));
        assert!(all.rename(&first, "default").is_err());
        assert!(all.rename(&first, &second).is_err());
        assert!(all.rename(&first, "  ").is_err());
        assert_eq!(all.rename(&first, " Pirate ").unwrap(), "Pirate");
        all.save(dir.path()).unwrap();
        let mut all = Personalities::load(dir.path()).unwrap();
        assert_eq!(all.of(Some("Kyle")).unwrap().name, "Pirate");
        assert!(all.remove("Pirate"));
        assert!(all.of(Some("Kyle")).is_none());
        assert!(all.choose(Some("Ann"), DEFAULT));
        assert!(all.by_avatar.is_empty());
    }

    #[test]
    fn a_packaged_personality_never_replaces_an_own_one() {
        let dir = tempfile::tempdir().unwrap();
        add_packaged(dir.path(), "Kiana", " Kind. \n").unwrap();
        add_packaged(dir.path(), "Kiana", "Other.").unwrap();
        let all = Personalities::load(dir.path()).unwrap();
        assert_eq!(all.list.len(), 1);
        assert_eq!(all.of(Some("Kiana")).unwrap().words, "Kind.");
        std::fs::write(file(dir.path()), "not json").unwrap();
        assert!(add_packaged(dir.path(), "Kiana", "Kind.").is_err());
        let text = std::fs::read_to_string(file(dir.path())).unwrap();
        assert_eq!(text, "not json");
    }

    #[test]
    fn a_personalitys_voice_goes_before_the_avatars() {
        let mut all = Personalities::default();
        all.set_voice(Some("Ann"), Some("alba".into()));
        let name = all.add();
        assert!(all.choose(Some("Ann"), &name));
        assert_eq!(all.voice(Some("Ann")), Some("alba"));
        all.set_voice(Some("Ann"), Some("marius".into()));
        assert_eq!(all.voice(Some("Ann")), Some("marius"));
        all.set_voice(Some("Ann"), None);
        assert_eq!(all.voice(Some("Ann")), Some("alba"));
        assert!(all.remove(&name));
        all.set_voice(Some("Ann"), None);
        assert_eq!(all.voice(Some("Ann")), None);
    }

    #[test]
    fn only_words_are_told_and_a_broken_file_is_an_error() {
        let mut one = Personality {
            name: "Pirate".into(),
            ..Personality::default()
        };
        assert_eq!(one.system_message(), None);
        one.words = " Talk like one. ".into();
        assert_eq!(one.system_message().unwrap(), "Talk like one.");
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(file(dir.path()), "not json").unwrap();
        assert!(Personalities::load(dir.path()).is_err());
    }
}
