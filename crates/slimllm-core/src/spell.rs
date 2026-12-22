//! Spell checking for chat text (user request 2026-12-01): the checker that comes with Windows
//! (`spell_system.rs`, user request 2026-12-13), plus the user's own words in
//! `<data_dir>/spelling_words.txt`. Where Windows has no checker, the bundled US English
//! Hunspell dictionary from SCOWL (`dict/`, see `dict/README_en_US.txt` for its copyright
//! notice) is used instead.
//!
//! What is not checked, so chat about code and models stays quiet: anything inside backticks;
//! whitespace-separated pieces with digits, `@`, slashes, `_` or symbols (paths, links,
//! emails, file names, numbers); words with a capital after the first letter (GPU, SlimLLM,
//! iPhone); single letters.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, RwLock};

use crate::spell_affix;

#[path = "spell_words.rs"]
mod words;
use words::checkable_words;

#[path = "spell_slips.rs"]
mod slips;
use slips::{capitalize, edits, slip, without_accents};

#[path = "spell_system.rs"]
mod system;
use system::SystemSpelling;

/// Words remembered from the system checker, which the boxes ask about on every frame.
const CACHE_LIMIT: usize = 20_000;

const AFF: &str = include_str!("../dict/en_US.aff");
const DIC: &str = include_str!("../dict/en_US.dic");
/// The user's own words, one per line, in the data folder.
pub const USER_WORDS_FILE: &str = "spelling_words.txt";

/// A misspelled word: byte range in the checked text and the word itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Misspelling {
    pub start: usize,
    pub end: usize,
    pub word: String,
}

pub struct Speller {
    words: HashSet<String>,
    no_suggest: HashSet<String>,
    user: RwLock<HashSet<String>>,
    user_file: Option<PathBuf>,
    system: Option<SystemSpelling>,
    system_cache: Mutex<HashMap<String, bool>>,
}

impl std::fmt::Debug for Speller {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Speller")
            .field("words", &self.words.len())
            .field("system", &self.system_language())
            .field("user_file", &self.user_file)
            .finish_non_exhaustive()
    }
}

impl Speller {
    /// The Windows spelling checker plus the words in `user_file`; the bundled dictionary
    /// where Windows has none.
    #[must_use]
    pub fn system(user_file: Option<&Path>) -> Self {
        match SystemSpelling::start() {
            Some(system) => Self::new(HashSet::new(), HashSet::new(), user_file, Some(system)),
            None => Self::load(user_file),
        }
    }

    /// The language of the Windows checker in use, `None` with the bundled dictionary.
    #[must_use]
    pub fn system_language(&self) -> Option<&str> {
        self.system.as_ref().map(SystemSpelling::language)
    }

    /// The bundled dictionary plus the words in `user_file` (missing file = none yet).
    #[must_use]
    pub fn load(user_file: Option<&Path>) -> Self {
        let rules = spell_affix::parse_aff(AFF);
        let mut words = HashSet::with_capacity(160_000);
        let mut no_suggest = HashSet::new();
        spell_affix::expand(&rules, DIC, |form, suggest| {
            if !suggest {
                no_suggest.insert(form.clone());
            }
            words.insert(form);
        });
        Self::new(words, no_suggest, user_file, None)
    }

    fn new(
        words: HashSet<String>,
        no_suggest: HashSet<String>,
        user_file: Option<&Path>,
        system: Option<SystemSpelling>,
    ) -> Self {
        let user = user_file
            .and_then(|path| std::fs::read_to_string(path).ok())
            .map(|text| parse_user_words(&text))
            .unwrap_or_default();
        Self {
            words,
            no_suggest,
            user: RwLock::new(user),
            user_file: user_file.map(Path::to_path_buf),
            system,
            system_cache: Mutex::default(),
        }
    }

    /// Number of word forms in the bundled dictionary.
    #[must_use]
    pub fn len(&self) -> usize {
        self.words.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    fn is_user_word(&self, word: &str) -> bool {
        self.user
            .read()
            .is_ok_and(|user| user.contains(&word.to_lowercase()))
    }

    /// Whether one word is spelled correctly (the dictionary's case rules: "Paris" must be
    /// capitalized, but "The" at the start of a sentence is fine).
    #[must_use]
    pub fn is_correct(&self, word: &str) -> bool {
        let word = word.replace('’', "'");
        let word = word.trim_matches('\'');
        if word.is_empty() || self.words.contains(word) || self.is_user_word(word) {
            return true;
        }
        if let Some(system) = &self.system {
            return self.system_accepts(system, word)
                || word
                    .strip_suffix("'s")
                    .is_some_and(|base| self.is_user_word(base));
        }
        let lower = word.to_lowercase();
        let capital_first = word.chars().next().is_some_and(char::is_uppercase);
        if capital_first && self.words.contains(&lower) {
            return true;
        }
        // Chat writes "ok" and "tv" in lowercase; the dictionary lists them as "OK", "TV".
        if word == lower && self.words.contains(&word.to_uppercase()) {
            return true;
        }
        // The US list spells "cafe", "naive" without accents; the accented forms are fine.
        let plain = without_accents(word);
        if plain != word {
            return self.is_correct(&plain);
        }
        // A possessive of a correct word ("model's" when only "model" is listed).
        if let Some(base) = word.strip_suffix("'s") {
            return !base.is_empty() && self.is_correct(base);
        }
        false
    }

    fn system_accepts(&self, system: &SystemSpelling, word: &str) -> bool {
        let Ok(mut cache) = self.system_cache.lock() else {
            return system.is_correct(word);
        };
        if let Some(&known) = cache.get(word) {
            return known;
        }
        let correct = system.is_correct(word);
        if cache.len() >= CACHE_LIMIT {
            cache.clear();
        }
        cache.insert(word.to_owned(), correct);
        correct
    }

    /// Every misspelled word in `text`, in order.
    #[must_use]
    pub fn check(&self, text: &str) -> Vec<Misspelling> {
        checkable_words(text)
            .into_iter()
            .filter(|&(start, end)| !self.is_correct(&text[start..end]))
            .map(|(start, end)| Misspelling {
                start,
                end,
                word: text[start..end].to_owned(),
            })
            .collect()
    }

    /// A known word for a lowercase candidate, in the dictionary's case.
    fn known(&self, candidate: &str) -> Option<String> {
        if self.words.contains(candidate) && !self.no_suggest.contains(candidate) {
            return Some(candidate.to_owned());
        }
        let capital = capitalize(candidate);
        if self.words.contains(&capital) && !self.no_suggest.contains(&capital) {
            return Some(capital);
        }
        self.is_user_word(candidate).then(|| candidate.to_owned())
    }

    /// Up to `max` corrections, best first (Windows orders its own). Bundled dictionary: "a" run into a word ("alot" -> "a lot"), then one
    /// change away (a letter added, removed, replaced or two swapped), then other two-word
    /// splits, then two changes away.
    #[must_use]
    pub fn suggest(&self, word: &str, max: usize) -> Vec<String> {
        if let Some(system) = &self.system {
            return system.suggest(word, max);
        }
        let lower = word.replace('’', "'").to_lowercase();
        let rank = |found: BTreeSet<String>| {
            let first = lower.chars().next();
            let mut list: Vec<String> = found.into_iter().collect();
            // By the kind of slip, most common first (see `slip`), then same first letter.
            list.sort_by_key(|s| {
                let folded = s.to_lowercase();
                let same_first = folded.chars().next() == first;
                (slip(&folded, &lower), !same_first, folded)
            });
            list
        };
        let near = edits(&lower);
        let one_change = rank(near.iter().filter_map(|c| self.known(c)).collect());
        // Run-together words: "a" plus a word ("alot", "abit") is what people mean, so it
        // goes first; other splits ("inthe" -> "in the") come after the one-change words,
        // so "mesage" offers "message" before "me sage".
        let mut out: Vec<String> = Vec::new();
        match self.split_in_two(&lower) {
            Some(split) if split.starts_with("a ") => {
                out.push(split);
                out.extend(one_change);
            }
            split => {
                out.extend(one_change);
                out.extend(split);
            }
        }
        if out.len() < max && lower.chars().count() <= 15 {
            let mut far = BTreeSet::new();
            for one in &near {
                for two in edits(one) {
                    if let Some(found) = self.known(&two) {
                        far.insert(found);
                    }
                }
            }
            out.extend(rank(far));
        }
        let mut seen = HashSet::new();
        out.retain(|s| s != &lower && seen.insert(s.clone()));
        out.truncate(max);
        if word.chars().next().is_some_and(char::is_uppercase) {
            out = out.iter().map(|s| capitalize(s)).collect();
        }
        out
    }

    fn split_in_two(&self, lower: &str) -> Option<String> {
        lower
            .char_indices()
            .skip(1)
            .map(|(i, _)| (&lower[..i], &lower[i..]))
            .find(|(a, b)| {
                (a.chars().count() > 1 || *a == "a")
                    && b.chars().count() > 2
                    && self.known(a).is_some()
                    && self.known(b).is_some()
            })
            .map(|(a, b)| format!("{a} {b}"))
    }

    /// Adds `word` to the user's list (and its file). Returns false when it was already known.
    pub fn add_word(&self, word: &str) -> crate::Result<bool> {
        let word = word.trim().replace('’', "'");
        let valid = !word.is_empty()
            && word.chars().count() <= 64
            && !word.chars().any(char::is_whitespace)
            && word.chars().any(char::is_alphabetic);
        if !valid {
            return Err(crate::Error::Message(format!(
                "'{word}' is not a single word (letters, at most 64 characters, no spaces)"
            )));
        }
        if self.is_correct(&word) {
            return Ok(false);
        }
        if let Some(path) = &self.user_file {
            if let Some(dir) = path.parent() {
                crate::paths::ensure_dir(dir)?;
            }
            let cannot = |error: std::io::Error| {
                crate::Error::Message(format!("cannot write '{}': {error}", path.display()))
            };
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .map_err(cannot)?;
            writeln!(file, "{word}").map_err(cannot)?;
        }
        if let Ok(mut user) = self.user.write() {
            user.insert(word.to_lowercase());
        }
        Ok(true)
    }
}

fn parse_user_words(text: &str) -> HashSet<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| line.replace('’', "'").to_lowercase())
        .collect()
}

#[cfg(test)]
#[path = "spell_tests.rs"]
mod tests;
