//! An avatar's other clothes: `<name>.closet` beside its `.vrm`, with a `.glb` and a `.json`
//! for each outfit. Only finds and reads them; wearing them is the window's part.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::Deserialize;

/// The character's own clothes; no outfit may be called this.
pub const EVERYDAY: &str = "Everyday";

const MAX_OUTFITS: usize = 32;
const MAX_HINTS: usize = 12;
/// Letters in a name or a hint; longer ones are cut.
const MAX_TEXT: usize = 40;
const MAX_JSON: u64 = 64 * 1024;
const MAX_CLOTHES: u64 = 60 * 1024 * 1024;

/// How the cloth on one chain of `sway_` bones swings; what is left out stays as usual. The
/// words are those of `VRMC_springBone`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Sway {
    pub stiffness: Option<f32>,
    pub gravity_power: Option<f32>,
    pub drag_force: Option<f32>,
    pub hit_radius: Option<f32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outfit {
    pub name: String,
    /// Words that call for it.
    pub hints: Vec<String>,
    /// The character's own parts that are not drawn while it is worn.
    pub hide: Vec<String>,
    /// Its shoes are flat: the feet are tipped level while it is worn.
    pub flat: bool,
    /// By the name of a chain's first bone.
    pub sway: BTreeMap<String, Sway>,
    /// The clothes: a `.glb` file.
    pub file: PathBuf,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Closet {
    /// By name.
    pub outfits: Vec<Outfit>,
    /// A sentence for each outfit that cannot be used.
    pub problems: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Card {
    name: Option<String>,
    hints: Vec<String>,
    hide: Vec<String>,
    /// `"flat"` for flat shoes on a character made for heels.
    feet: Option<String>,
    sway: BTreeMap<String, Sway>,
}

/// One line without control characters: these texts go into the chat model's instructions.
#[must_use]
pub fn one_line(text: &str) -> String {
    let text = text.replace(char::is_control, " ");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn short(text: &str) -> String {
    let text: String = one_line(text).chars().take(MAX_TEXT).collect();
    text.trim_end().to_owned()
}

/// Whether two names are the same without upper and lower case.
#[must_use]
pub fn same(one: &str, two: &str) -> bool {
    one.to_lowercase() == two.to_lowercase()
}

/// What `file` is skipped for, as a sentence.
#[must_use]
pub fn skipped(file: &Path, why: &str) -> String {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let why = one_line(why);
    let why = why.trim_end_matches('.');
    format!("{} was skipped: {why}.", one_line(&name))
}

fn has_kind(path: &Path, kind: &str) -> bool {
    path.extension()
        .is_some_and(|own| own.eq_ignore_ascii_case(kind))
}

fn entries(folder: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten();
    entries
        .filter_map(|entry| Some(entry.ok()?.path()))
        .collect()
}

/// The closet of the avatar in this file: its own, or else the one with the longest name that
/// the avatar's name begins with, so that `Kora` and `Kora skin` share `Kora.closet`.
#[must_use]
pub fn folder(vrm: &Path) -> Option<PathBuf> {
    let avatar = vrm.file_stem()?.to_str()?.to_lowercase();
    let closets = entries(vrm.parent()?).into_iter().filter_map(|path| {
        let name = path.file_stem()?.to_str()?.to_lowercase();
        let rest = avatar.strip_prefix(&name)?;
        let fits = rest.is_empty() || rest.starts_with(' ');
        (fits && has_kind(&path, "closet") && path.is_dir()).then_some((name.len(), path))
    });
    closets.max().map(|(_, path)| path)
}

/// The latest change of the avatar's file, its closet and the files in there.
#[must_use]
pub fn newest(vrm: &Path) -> Option<SystemTime> {
    let mut all = vec![vrm.to_path_buf()];
    if let Some(closet) = folder(vrm) {
        all.extend(entries(&closet));
        all.push(closet);
    }
    let written = |path: PathBuf| std::fs::metadata(path).and_then(|m| m.modified()).ok();
    all.into_iter().filter_map(written).max()
}

/// The outfits in a closet. A bad one never stops the others.
#[must_use]
pub fn read(folder: &Path) -> Closet {
    // The clothes and the card of each outfit, by file name.
    let mut pairs: BTreeMap<String, [Option<PathBuf>; 2]> = BTreeMap::new();
    for path in entries(folder).into_iter().filter(|path| path.is_file()) {
        let Some(kind) = ["glb", "json"].iter().position(|k| has_kind(&path, k)) else {
            continue;
        };
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let name = name.to_lowercase();
        pairs.entry(name).or_default()[kind] = Some(path);
    }
    let mut closet = Closet::default();
    for pair in pairs.into_values() {
        match outfit(pair) {
            Ok(new) => match closet.outfits.iter().find(|old| same(&old.name, &new.name)) {
                Some(old) => {
                    let why = format!("another outfit is called {} too", old.name);
                    closet.problems.push(skipped(&new.file, &why));
                }
                None => closet.outfits.push(new),
            },
            Err(problem) => closet.problems.push(problem),
        }
    }
    closet
        .outfits
        .sort_by_key(|outfit| outfit.name.to_lowercase());
    let many = closet.outfits.len().min(MAX_OUTFITS);
    for outfit in closet.outfits.drain(many..) {
        let why = format!("a closet holds at most {MAX_OUTFITS} outfits");
        closet.problems.push(skipped(&outfit.file, &why));
    }
    closet
}

fn outfit([clothes, card]: [Option<PathBuf>; 2]) -> Result<Outfit, String> {
    let (clothes, card) = match (clothes, card) {
        (Some(clothes), Some(card)) => (clothes, card),
        (Some(alone), None) => return Err(skipped(&alone, &no_other(&alone, "json"))),
        (None, Some(alone)) => return Err(skipped(&alone, &no_other(&alone, "glb"))),
        (None, None) => return Err(String::new()),
    };
    let failed =
        |file: &Path, error: std::io::Error| skipped(file, &format!("cannot read it: {error}"));
    let size = |file: &Path| {
        std::fs::metadata(file)
            .map(|m| m.len())
            .map_err(|e| failed(file, e))
    };
    if size(&clothes)? > MAX_CLOTHES {
        return Err(skipped(&clothes, "it is bigger than 60 MB"));
    }
    if size(&card)? > MAX_JSON {
        return Err(skipped(&card, "it is bigger than 64 KB"));
    }
    let bytes = std::fs::read(&card).map_err(|error| failed(&card, error))?;
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    let read: Card = serde_json::from_slice(bytes)
        .map_err(|error| skipped(&card, &format!("cannot read it: {error}")))?;
    let mut name = short(&read.name.unwrap_or_default());
    if name.is_empty() {
        name = short(&clothes.file_stem().unwrap_or_default().to_string_lossy());
    }
    if same(&name, EVERYDAY) {
        let why = format!("{EVERYDAY} is the name of the usual clothes");
        return Err(skipped(&card, &why));
    }
    let filled = |text: &String| !text.is_empty();
    let hints = read.hints.iter().map(|hint| short(hint));
    let hide = read.hide.iter().map(|part| one_line(part));
    Ok(Outfit {
        name,
        hints: hints.filter(filled).take(MAX_HINTS).collect(),
        hide: hide.filter(filled).collect(),
        flat: read.feet.is_some_and(|feet| same(&one_line(&feet), "flat")),
        sway: read.sway,
        file: clothes,
    })
}

fn no_other(file: &Path, kind: &str) -> String {
    let other = file.with_extension(kind);
    let other = other.file_name().unwrap_or_default().to_string_lossy();
    format!("there is no {other} beside it")
}

#[cfg(test)]
#[path = "closet_tests.rs"]
mod tests;
