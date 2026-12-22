//! Reads a Hunspell `.aff`/`.dic` pair and lists every word form it allows (the stems plus
//! their prefix and suffix forms). Only what the bundled en_US dictionary uses is supported:
//! one-letter flags, `PFX`/`SFX` with simple conditions, cross products, `NOSUGGEST` and
//! `ONLYINCOMPOUND`. Compound rules (ordinals such as "21st") are skipped on purpose: words
//! with digits are never checked (`spell.rs`).

use std::collections::HashMap;

/// One position of an affix condition.
#[derive(Debug, Clone, PartialEq)]
enum Cond {
    Char(char),
    /// `[abc]`, or `[^abc]` when `negated`.
    Set(Vec<char>, bool),
}

impl Cond {
    fn matches(&self, c: char) -> bool {
        match self {
            Self::Char(want) => *want == c,
            Self::Set(set, negated) => set.contains(&c) != *negated,
        }
    }
}

#[derive(Debug, Clone)]
struct Affix {
    strip: String,
    add: String,
    /// Empty means "any word" (`.`).
    cond: Vec<Cond>,
}

#[derive(Debug, Default)]
struct Class {
    cross: bool,
    rules: Vec<Affix>,
}

#[derive(Debug, Default)]
pub(crate) struct Rules {
    prefixes: HashMap<char, Class>,
    suffixes: HashMap<char, Class>,
    no_suggest: Option<char>,
    only_in_compound: Option<char>,
}

fn parse_cond(text: &str) -> Vec<Cond> {
    if text == "." {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '[' {
            out.push(Cond::Char(c));
            continue;
        }
        let mut set = Vec::new();
        let mut negated = false;
        for inner in chars.by_ref() {
            match inner {
                ']' => break,
                '^' if set.is_empty() && !negated => negated = true,
                other => set.push(other),
            }
        }
        out.push(Cond::Set(set, negated));
    }
    out
}

/// Reads the affix file.
pub(crate) fn parse_aff(text: &str) -> Rules {
    let mut rules = Rules::default();
    for line in text.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        match fields.as_slice() {
            ["NOSUGGEST", flag, ..] => rules.no_suggest = flag.chars().next(),
            ["ONLYINCOMPOUND", flag, ..] => rules.only_in_compound = flag.chars().next(),
            [kind @ ("PFX" | "SFX"), flag, cross, count]
                if count.parse::<usize>().is_ok() && (*cross == "Y" || *cross == "N") =>
            {
                let map = if *kind == "PFX" {
                    &mut rules.prefixes
                } else {
                    &mut rules.suffixes
                };
                if let Some(flag) = flag.chars().next() {
                    map.entry(flag).or_default().cross = *cross == "Y";
                }
            }
            [kind @ ("PFX" | "SFX"), flag, strip, add, cond, ..] => {
                let map = if *kind == "PFX" {
                    &mut rules.prefixes
                } else {
                    &mut rules.suffixes
                };
                let Some(flag) = flag.chars().next() else {
                    continue;
                };
                let zero = |s: &str| {
                    if s == "0" {
                        String::new()
                    } else {
                        s.to_owned()
                    }
                };
                // Continuation flags (`add/XY`) are not used by en_US; ignore them.
                let add = add.split('/').next().unwrap_or_default();
                map.entry(flag).or_default().rules.push(Affix {
                    strip: zero(strip),
                    add: zero(add),
                    cond: parse_cond(cond),
                });
            }
            _ => {}
        }
    }
    rules
}

fn suffixed(word: &str, rule: &Affix) -> Option<String> {
    let chars: Vec<char> = word.chars().collect();
    if chars.len() < rule.cond.len() || !word.ends_with(&rule.strip) {
        return None;
    }
    let tail = &chars[chars.len() - rule.cond.len()..];
    if !rule.cond.iter().zip(tail).all(|(cond, c)| cond.matches(*c)) {
        return None;
    }
    let stem = &word[..word.len() - rule.strip.len()];
    (!stem.is_empty()).then(|| format!("{stem}{}", rule.add))
}

fn prefixed(word: &str, rule: &Affix) -> Option<String> {
    if !word.starts_with(&rule.strip) {
        return None;
    }
    let mut chars = word.chars();
    if !rule
        .cond
        .iter()
        .all(|cond| chars.next().is_some_and(|c| cond.matches(c)))
    {
        return None;
    }
    let rest = &word[rule.strip.len()..];
    (!rest.is_empty()).then(|| format!("{}{rest}", rule.add))
}

/// Calls `found(form, suggestable)` for every word form of the `.dic` file.
pub(crate) fn expand(rules: &Rules, dic: &str, mut found: impl FnMut(String, bool)) {
    // The first line is the entry count.
    for line in dic.lines().skip(1) {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let (stem, flags) = line.split_once('/').unwrap_or((line, ""));
        let flags: Vec<char> = flags.chars().collect();
        if rules.only_in_compound.is_some_and(|f| flags.contains(&f)) {
            continue;
        }
        let suggest = !rules.no_suggest.is_some_and(|f| flags.contains(&f));
        found(stem.to_owned(), suggest);
        let mut cross_suffixed = Vec::new();
        for flag in &flags {
            let Some(class) = rules.suffixes.get(flag) else {
                continue;
            };
            for rule in &class.rules {
                if let Some(form) = suffixed(stem, rule) {
                    if class.cross {
                        cross_suffixed.push(form.clone());
                    }
                    found(form, suggest);
                }
            }
        }
        for flag in &flags {
            let Some(class) = rules.prefixes.get(flag) else {
                continue;
            };
            for rule in &class.rules {
                if let Some(form) = prefixed(stem, rule) {
                    found(form, suggest);
                }
                if class.cross {
                    for base in &cross_suffixed {
                        if let Some(form) = prefixed(base, rule) {
                            found(form, suggest);
                        }
                    }
                }
            }
        }
    }
}
