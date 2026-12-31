//! The character's clothes: loads its closet with it, changes what it wears at once and
//! remembers that for each avatar.

use std::path::Path;
use std::sync::Arc;

use serde_json::{Value, json};
use slimllm_avatar::{FlatFeet, Limb, Model, Pose, Style, Sway, add_outfit};
use slimllm_core::closet::{self, EVERYDAY, Outfit, one_line, same, skipped};

use super::order::{Done, Light, said};
use super::{AvatarView, Now, Shown};
use crate::avatar_alive::Alive;

const NOT_THERE: &str = "The character is not there yet, so it cannot change its clothes.";

/// The outfits that were loaded with a character.
#[derive(Default)]
pub struct Closet {
    /// An outfit's place here is its number in the model.
    outfits: Vec<Outfit>,
    problems: Vec<String>,
    /// The one that is on; `None` is the usual clothes.
    on: Option<usize>,
}

impl Closet {
    /// Puts the clothes of every good outfit on the model; `wear` says which of them are seen.
    fn load(vrm: &Path, model: &mut Model) -> Self {
        let Some(folder) = closet::folder(vrm) else {
            return Self::default();
        };
        let closet::Closet {
            outfits,
            mut problems,
        } = closet::read(&folder);
        let mut good = Vec::new();
        for outfit in outfits {
            match add(model, &outfit) {
                Ok(wrong) => {
                    let card = card(&outfit);
                    let wrong = wrong
                        .iter()
                        .map(|why| format!("{card}: {}.", one_line(why)));
                    problems.extend(wrong);
                    good.push(outfit);
                }
                Err(why) => problems.push(skipped(&outfit.file, &why)),
            }
        }
        for problem in &problems {
            tracing::warn!("closet: {problem}");
        }
        Self {
            outfits: good,
            problems,
            on: None,
        }
    }

    fn find(&self, name: &str) -> Option<Option<usize>> {
        let name = one_line(name);
        if name.is_empty() || same(&name, EVERYDAY) {
            return Some(None);
        }
        if let Some(at) = self.outfits.iter().position(|o| same(&o.name, &name)) {
            return Some(Some(at));
        }
        let called = |outfit: &Outfit| outfit.hints.iter().any(|hint| same(hint, &name));
        let mut all = (0..self.outfits.len()).filter(|at| called(&self.outfits[*at]));
        // A word of two outfits does not say which.
        all.next().filter(|_| all.next().is_none()).map(Some)
    }

    fn name(&self) -> &str {
        let on = self.on.and_then(|at| self.outfits.get(at));
        on.map_or(EVERYDAY, |outfit| &outfit.name)
    }
}

/// The name of its `.json` file.
fn card(outfit: &Outfit) -> String {
    let card = outfit.file.with_extension("json");
    let card = card.file_name().unwrap_or_default();
    card.to_string_lossy().into_owned()
}

/// Puts it on the model; returns what is wrong with how its cloth sways.
fn add(model: &mut Model, outfit: &Outfit) -> Result<Vec<String>, String> {
    let bytes = std::fs::read(&outfit.file).map_err(|error| format!("cannot read it: {error}"))?;
    if !bytes.starts_with(b"glTF") {
        return Err("it is not a .glb file".into());
    }
    let number = add_outfit(model, &outfit.name, &bytes).map_err(|error| error.to_string())?;
    let usual = Sway::default();
    let told = outfit.sway.iter().map(|(start, told)| {
        let how = Sway {
            stiffness: told.stiffness.unwrap_or(usual.stiffness),
            gravity: told.gravity_power.unwrap_or(usual.gravity),
            drag: told.drag_force.unwrap_or(usual.drag),
            radius: told.hit_radius.unwrap_or(usual.radius),
        };
        (start.clone(), how)
    });
    Ok(slimllm_avatar::sway(model, number, &told.collect()))
}

pub(super) fn load(path: &Path, face: Option<String>, style: Style) -> Result<Shown, String> {
    let mut model = slimllm_avatar::load(path).map_err(|error| error.to_string())?;
    slimllm_avatar::add_hammer(&mut model);
    let reds = Arc::new(slimllm_avatar::add_blush(&mut model));
    let mut closet = Closet::load(path, &mut model);
    let pose = Pose::standing(&model, style);
    let alive = Alive::new(&model, pose.clone(), face);
    for (at, outfit) in closet.outfits.iter().enumerate() {
        let unknown = alive.look.clone().wear(&model, Some(at), &outfit.hide);
        closet.problems.extend(unknown.iter().map(|part| {
            format!(
                "{} hides '{part}', but this character has no such part.",
                card(outfit)
            )
        }));
    }
    let mut shown = Shown {
        bounds: pose.bounds(&model),
        moves: model.moves(),
        felt: None,
        light: Light::default(),
        eyes: None,
        alive,
        style,
        reds,
        model: Arc::new(model),
        closet,
    };
    shown.wear(None);
    Ok(shown)
}

impl Shown {
    fn wear(&mut self, outfit: Option<usize>) {
        let hide = outfit.and_then(|at| self.closet.outfits.get(at));
        let hide = hide.map_or(&[][..], |outfit| &outfit.hide);
        let mut look = self.alive.look.clone();
        look.wear(&self.model, outfit, hide);
        self.alive.set_look(&self.model, look);
        let flat = outfit.and_then(|at| self.closet.outfits.get(at));
        let flat = flat.is_some_and(|outfit| outfit.flat);
        let feet = flat.then(|| FlatFeet::of(&self.model)).flatten();
        self.alive.set_feet(&self.model, feet);
        self.closet.on = outfit;
    }
}

impl AvatarView {
    /// The name the choice is kept under, and the character.
    fn shown_as(&mut self) -> Option<(String, &mut Shown)> {
        let Now::Shown((path, _), shown) = &mut self.now else {
            return None;
        };
        let name = path.file_stem()?.to_string_lossy().into_owned();
        Some((name, shown))
    }

    fn closet(&self) -> Option<&Closet> {
        match &self.now {
            Now::Shown(_, shown) => Some(&shown.closet),
            _ => None,
        }
    }

    /// Changes its clothes at once and remembers that: `Everyday` or nothing for its own, or an
    /// outfit's name or hint. Returns the name of what it wears now.
    pub fn wear(&mut self, name: &str) -> Result<String, String> {
        let (avatar, shown) = self.shown_as().ok_or(NOT_THERE)?;
        let Some(outfit) = shown.closet.find(name) else {
            let names = shown.closet.outfits.iter().map(|o| o.name.as_str());
            let names: Vec<&str> = std::iter::once(EVERYDAY).chain(names).collect();
            let names = names.join(", ");
            let name = one_line(name);
            return Err(format!("no outfit named '{name}'; there are: {names}"));
        };
        shown.wear(outfit);
        let on = shown.closet.name().to_owned();
        if outfit.is_some() {
            self.worn.insert(avatar, on.clone());
        } else {
            self.worn.remove(&avatar);
        }
        Ok(on)
    }

    /// Puts on what it wore last, if that is still there.
    pub(super) fn dress(&mut self) {
        let worn = std::mem::take(&mut self.worn);
        if let Some((avatar, shown)) = self.shown_as()
            && let Some(name) = worn.get(&avatar)
        {
            let outfits = &shown.closet.outfits;
            let at = outfits.iter().position(|outfit| same(&outfit.name, name));
            shown.wear(at);
        }
        self.worn = worn;
    }

    /// Its other clothes, by name, without the usual ones.
    pub fn outfits(&self) -> &[Outfit] {
        self.closet().map_or(&[], |closet| &closet.outfits)
    }

    /// The outfit's name, or `Everyday`; empty while there is no character.
    pub fn wearing(&self) -> &str {
        self.closet().map_or("", Closet::name)
    }

    /// The wings and tail it has on now.
    pub fn limbs(&self) -> Vec<Limb> {
        let Now::Shown(_, shown) = &self.now else {
            return Vec::new();
        };
        let shows = |limb: &Limb| limb.shows(&shown.model, shown.alive.look.hidden());
        Limb::ALL.into_iter().filter(shows).collect()
    }

    /// A sentence for each thing that is wrong in its closet.
    pub fn closet_problems(&self) -> &[String] {
        self.closet().map_or(&[], |closet| &closet.problems)
    }

    /// All names, the usual clothes first; none when it has no others.
    pub(super) fn outfit_names(&self) -> Vec<String> {
        let others = self.outfits().iter().map(|outfit| outfit.name.clone());
        let usual = (!self.outfits().is_empty()).then(|| EVERYDAY.to_owned());
        usual.into_iter().chain(others).collect()
    }

    /// What the chat model is told about its clothes, when it has others. Never what it wears
    /// now: the instructions must stay the same during a chat.
    pub fn closet_words(&self) -> Option<String> {
        if self.outfits().is_empty() {
            return None;
        }
        let mut list = format!("{EVERYDAY} (your usual clothes)");
        for outfit in self.outfits() {
            list += "; ";
            list += &outfit.name;
            if !outfit.hints.is_empty() {
                list += &format!(" ({})", outfit.hints.join(", "));
            }
        }
        Some(format!(
            "You have other clothes. Outfits: {list}. When the user asks you to change, or \
             suggests something that calls for one of them, call avatar_outfit with its name \
             first, then answer in a sentence or two. Do not change for any other reason. \
             Without a name it tells what you are wearing."
        ))
    }

    /// Answers `AvatarOrder::Outfit`; also while the character is paused.
    pub(super) fn outfit_order(&mut self, name: Option<&str>) -> Done {
        let text = match name {
            Some(name) => format!("Wearing {} now.", self.wear(name)?),
            None if self.outfits().is_empty() => "Wearing the usual clothes; no others.".into(),
            None => format!("Wearing {}.", self.wearing()),
        };
        let usual = (!self.outfits().is_empty()).then(|| json!({ "name": EVERYDAY, "hints": [] }));
        let others = self.outfits().iter();
        let others = others.map(|o| json!({ "name": o.name, "hints": o.hints }));
        let outfits: Vec<Value> = usual.into_iter().chain(others).collect();
        Ok(said(
            text,
            json!({
                "wearing": self.wearing(),
                "outfits": outfits,
                "problems": self.closet_problems(),
            }),
        ))
    }
}

#[cfg(test)]
#[path = "avatar_closet_tests.rs"]
pub(crate) mod tests;
