//! A small least-recently-used list of the voices the speaking engine has loaded.
//! Pocket TTS keeps each registered voice (about 0.5 MB) in memory, so the engine only
//! registers a voice when it is first asked for and tracks the four most recent here.

use std::collections::VecDeque;

/// How many voices stay loaded (VOICE_PLAN §3).
pub const VOICE_CACHE_SIZE: usize = 4;

#[derive(Debug, Default)]
pub struct VoiceCache {
    /// Most recently used last.
    names: VecDeque<String>,
}

impl VoiceCache {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn contains(&self, name: &str) -> bool {
        self.names.iter().any(|n| n == name)
    }

    /// Marks `name` as just used. Returns the voice pushed out, if the list was full.
    pub fn touch(&mut self, name: &str) -> Option<String> {
        if let Some(position) = self.names.iter().position(|n| n == name) {
            let existing = self.names.remove(position);
            self.names.extend(existing);
            return None;
        }
        let evicted = if self.names.len() >= VOICE_CACHE_SIZE {
            self.names.pop_front()
        } else {
            None
        };
        self.names.push_back(name.to_string());
        evicted
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.names.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evicts_the_least_recently_used_voice() {
        let mut cache = VoiceCache::new();
        for name in ["a", "b", "c", "d"] {
            assert_eq!(cache.touch(name), None);
        }
        assert_eq!(cache.touch("a"), None, "touching keeps it and refreshes it");
        assert_eq!(cache.touch("e"), Some("b".to_string()));
        assert_eq!(cache.len(), VOICE_CACHE_SIZE);
        assert!(!cache.contains("b"));
        assert!(cache.contains("a"));
    }
}
