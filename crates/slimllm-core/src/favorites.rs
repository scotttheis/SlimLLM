//! Favorite models: the hearts in the Chat and Audio model pickers. A favorite shows at the
//! top of its list, newest favorite first. Kept in `<data_dir>/favorite_models.json` so the
//! desktop app and `slimllm mcp` share them.

use std::path::Path;

use serde::{Deserialize, Serialize};

pub const FAVORITES_FILE: &str = "favorite_models.json";

/// Which picker a favorite belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FavoriteKind {
    Chat,
    Audio,
    Image,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Favorites {
    #[serde(default)]
    pub chat: Vec<String>,
    #[serde(default)]
    pub audio: Vec<String>,
    #[serde(default)]
    pub image: Vec<String>,
}

impl Favorites {
    /// Reads the file; a missing or unreadable file means no favorites.
    #[must_use]
    pub fn load(data_dir: &Path) -> Self {
        std::fs::read_to_string(data_dir.join(FAVORITES_FILE))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, data_dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(data_dir)?;
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        std::fs::write(data_dir.join(FAVORITES_FILE), text)
    }

    #[must_use]
    pub fn list(&self, kind: FavoriteKind) -> &[String] {
        match kind {
            FavoriteKind::Chat => &self.chat,
            FavoriteKind::Audio => &self.audio,
            FavoriteKind::Image => &self.image,
        }
    }

    #[must_use]
    pub fn is_favorite(&self, kind: FavoriteKind, id: &str) -> bool {
        self.list(kind).iter().any(|f| f == id)
    }

    /// Makes `id` a favorite (at the top) or not. Returns true if anything changed.
    pub fn set(&mut self, kind: FavoriteKind, id: &str, favorite: bool) -> bool {
        let list = match kind {
            FavoriteKind::Chat => &mut self.chat,
            FavoriteKind::Audio => &mut self.audio,
            FavoriteKind::Image => &mut self.image,
        };
        let was = list.iter().any(|f| f == id);
        if was == favorite {
            return false;
        }
        if favorite {
            list.insert(0, id.to_owned());
        } else {
            list.retain(|f| f != id);
        }
        true
    }

    /// Flips `id`; returns whether it is a favorite now.
    pub fn toggle(&mut self, kind: FavoriteKind, id: &str) -> bool {
        let now = !self.is_favorite(kind, id);
        self.set(kind, id, now);
        now
    }

    /// Puts the favorites first (newest favorite first), the rest in their own order.
    pub fn sort<T>(&self, kind: FavoriteKind, items: &mut [T], id: impl Fn(&T) -> &str) {
        let list = self.list(kind);
        let rank = |item: &T| {
            list.iter()
                .position(|f| f == id(item))
                .unwrap_or(list.len())
        };
        items.sort_by_key(|item| rank(item));
    }
}

#[cfg(test)]
#[path = "favorites_tests.rs"]
mod tests;
