//! How the character looks as it was told to: hidden parts, other colours and pictures. The
//! file itself is never changed.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::model::{AlphaMode, Material, Model, Texture, TextureRef, Wrap};
use crate::{Error, Result};

/// Bigger pictures are made smaller, in pixels.
const PICTURE: u32 = 2048;
const MAX_PICTURE_BYTES: u64 = 50 * 1024 * 1024;

/// A change to one material. Colours are written `#rrggbb`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MaterialChange {
    /// As the file has it, before the rest.
    pub reset: bool,
    pub color: Option<String>,
    /// The colour alone, without the material's picture; false brings the picture back.
    pub plain: Option<bool>,
    /// 0 cannot be seen, 1 is solid.
    pub opacity: Option<f32>,
    /// Light it gives off itself.
    pub glow: Option<String>,
    /// The shadow's colour, of anime shading.
    pub shade: Option<String>,
    pub outline: Option<String>,
    /// Light on the edges, of anime shading.
    pub rim: Option<String>,
    /// A picture file to put on it.
    pub picture: Option<PathBuf>,
}

/// What [`Look`] has changed so far.
#[derive(Clone, Debug, Default)]
pub struct Look {
    /// What it was told to hide.
    told: BTreeSet<usize>,
    /// Not seen because of what is worn: other outfits, and own parts under the one that is on.
    dressed: BTreeSet<usize>,
    /// Both together.
    hidden: BTreeSet<usize>,
    /// The outfit that is on.
    outfit: Option<usize>,
    changed: BTreeMap<usize, Material>,
    /// Pictures from outside the file; their numbers go on after the file's own.
    extra: Vec<Arc<Texture>>,
}

/// A part's name: its mesh, and its material too when the mesh has several parts.
#[must_use]
pub fn part_name(model: &Model, at: usize) -> String {
    let part = &model.parts[at];
    let mesh = &model.nodes[part.node].name;
    if model.parts.iter().filter(|p| p.node == part.node).count() == 1 {
        return mesh.clone();
    }
    let same = model.parts.iter().take(at);
    let same = same.filter(|p| p.node == part.node && p.material == part.material);
    let number = same.count();
    let material = part.material.map(|m| material_name(model, m));
    let mut name = format!("{mesh}/{}", material.unwrap_or_default());
    if number > 0 {
        name += &format!(" {}", number + 1);
    }
    name
}

/// A material's name, or its number when it has none of its own.
#[must_use]
pub fn material_name(model: &Model, at: usize) -> String {
    let name = &model.materials[at].name;
    let first = model.materials.iter().position(|m| m.name == *name);
    if name.is_empty() {
        format!("material {at}")
    } else if first == Some(at) {
        name.clone()
    } else {
        format!("{name} #{at}")
    }
}

/// The parts called `name`: one part, or everything of a mesh or a material.
fn parts(model: &Model, name: &str) -> Result<Vec<usize>> {
    let all = 0..model.parts.len();
    if name.eq_ignore_ascii_case("all") {
        return Ok(all.collect());
    }
    let same = |own: &str| own.eq_ignore_ascii_case(name);
    let found: Vec<usize> = all
        .clone()
        .filter(|&at| {
            let part = &model.parts[at];
            same(&part_name(model, at))
                || same(&model.nodes[part.node].name)
                || part
                    .material
                    .is_some_and(|m| same(&material_name(model, m)))
        })
        .collect();
    if found.is_empty() {
        let names: Vec<String> = all.map(|at| part_name(model, at)).collect();
        return Err(Error::new(format!(
            "no part named '{name}'; there are: {}",
            names.join(", ")
        )));
    }
    Ok(found)
}

fn linear(part: u8) -> f32 {
    let part = f32::from(part) / 255.0;
    if part <= 0.04045 {
        part / 12.92
    } else {
        ((part + 0.055) / 1.055).powf(2.4)
    }
}

/// `#rrggbb` as linear light.
pub fn color(text: &str) -> Result<[f32; 3]> {
    let digits = text.trim().trim_start_matches('#');
    let number = u32::from_str_radix(digits, 16).ok();
    let number = number.filter(|_| digits.len() == 6 && digits.is_ascii());
    let number =
        number.ok_or_else(|| Error::new(format!("'{text}' is not a colour like #rrggbb")))?;
    let [_, r, g, b] = number.to_be_bytes();
    Ok([r, g, b].map(linear))
}

/// Linear light as `#rrggbb`.
#[must_use]
pub fn color_text(color: &[f32]) -> String {
    let part = |linear: &f32| {
        let linear = linear.clamp(0.0, 1.0);
        let part = if linear <= 0.003_130_8 {
            linear * 12.92
        } else {
            1.055 * linear.powf(1.0 / 2.4) - 0.055
        };
        format!("{:02x}", (part * 255.0).round() as u8)
    };
    let parts: String = color.iter().take(3).map(part).collect();
    format!("#{parts}")
}

fn picture(path: &std::path::Path) -> Result<Texture> {
    let cannot = |why: String| Error::new(format!("cannot read the picture: {why}"));
    let size = std::fs::metadata(path).map_err(|e| cannot(e.to_string()))?;
    if size.len() > MAX_PICTURE_BYTES {
        return Err(cannot("it is bigger than 50 MB".into()));
    }
    let bytes = std::fs::read(path).map_err(|e| cannot(e.to_string()))?;
    let mut picture = image::load_from_memory(&bytes).map_err(|e| cannot(e.to_string()))?;
    if picture.width().max(picture.height()) > PICTURE {
        picture = picture.thumbnail(PICTURE, PICTURE);
    }
    let picture = picture.into_rgba8();
    Ok(Texture {
        width: picture.width(),
        height: picture.height(),
        rgba: picture.into_raw(),
        repeat: [Wrap::Repeat; 2],
        ..Texture::default()
    })
}

impl Look {
    /// Hides these parts, or shows them again. Names are checked before anything changes.
    pub fn show(&mut self, model: &Model, names: &[String], show: bool) -> Result<()> {
        let mut all = Vec::new();
        for name in names {
            all.extend(parts(model, name)?);
        }
        for at in all {
            if show {
                self.told.remove(&at);
            } else {
                self.told.insert(at);
            }
        }
        self.hidden = &self.told | &self.dressed;
        Ok(())
    }

    /// Puts on an outfit ([`crate::add_outfit`]), or with `None` the character's own clothes;
    /// `hide` are own parts that are not seen under it. Returns the names in `hide` that the
    /// character does not have. A character with outfits needs this once before it is drawn:
    /// until then all of them show.
    pub fn wear(&mut self, model: &Model, outfit: Option<usize>, hide: &[String]) -> Vec<String> {
        let all = 0..model.parts.len();
        let of = |at: &usize| model.parts[*at].outfit;
        let other = |at: &usize| of(at).is_some() && of(at) != outfit;
        self.dressed = all.filter(other).collect();
        self.outfit = outfit;
        let mut unknown = Vec::new();
        for name in hide {
            let mut found = parts(model, name).unwrap_or_default();
            found.retain(|at| of(at).is_none() && !model.parts[*at].prop);
            if found.is_empty() {
                unknown.push(name.clone());
            }
            self.dressed.extend(found);
        }
        self.hidden = &self.told | &self.dressed;
        unknown
    }

    /// As nobody told it anything, but with the same outfit on.
    #[must_use]
    pub fn fresh(&self) -> Self {
        Self {
            dressed: self.dressed.clone(),
            hidden: self.dressed.clone(),
            outfit: self.outfit,
            ..Self::default()
        }
    }

    #[must_use]
    pub fn outfit(&self) -> Option<usize> {
        self.outfit
    }

    #[must_use]
    pub fn is_hidden(&self, part: usize) -> bool {
        self.hidden.contains(&part)
    }

    #[must_use]
    pub fn hidden(&self) -> &BTreeSet<usize> {
        &self.hidden
    }

    /// The changed materials, as they look without a face.
    pub fn changed(&self) -> impl Iterator<Item = (usize, &Material)> {
        self.changed.iter().map(|(at, material)| (*at, material))
    }

    #[must_use]
    pub fn extra(&self) -> &[Arc<Texture>] {
        &self.extra
    }

    /// Changes the material called `name`.
    pub fn change(&mut self, model: &Model, name: &str, by: &MaterialChange) -> Result<()> {
        let mut all = 0..model.materials.len();
        let at = all.find(|&at| material_name(model, at).eq_ignore_ascii_case(name));
        let at = at.ok_or_else(|| {
            let names = 0..model.materials.len();
            let names: Vec<String> = names.map(|at| material_name(model, at)).collect();
            Error::new(format!(
                "no material named '{name}'; there are: {}",
                names.join(", ")
            ))
        })?;
        let own = &model.materials[at];
        let now = self.changed.get(&at).filter(|_| !by.reset);
        let mut now = now.unwrap_or(own).clone();
        if let Some(path) = &by.picture {
            // Only the last one can be seen, but others may be on another material.
            let number = model.textures.len() + self.extra.len();
            let used = own.color_texture;
            self.extra.push(Arc::new(picture(path)?));
            now.color_texture = Some(TextureRef {
                texture: number,
                offset: used.map_or([0.0; 2], |used| used.offset),
                scale: used.map_or([1.0; 2], |used| used.scale),
            });
            if let Some(toon) = now.toon_mut() {
                toon.shade_texture = now_shade(toon.shade_texture, number);
            }
        }
        if let Some(plain) = by.plain {
            now.color_texture = own.color_texture.filter(|_| !plain);
            let shade = own.toon().and_then(|toon| toon.shade_texture);
            if let Some(toon) = now.toon_mut() {
                toon.shade_texture = shade.filter(|_| !plain);
            }
        }
        if let Some(text) = &by.color {
            let new = color(text)?;
            // The shadow keeps its depth.
            let old = own.color;
            let shade = own.toon().map(|toon| toon.shade);
            if let (Some(toon), Some(shade)) = (now.toon_mut(), shade) {
                for i in 0..3 {
                    toon.shade[i] = new[i] * (shade[i] / old[i].max(0.05)).clamp(0.3, 1.0);
                }
            }
            now.color[..3].copy_from_slice(&new);
        }
        if let Some(opacity) = by.opacity {
            if !(0.0..=1.0).contains(&opacity) {
                return Err(Error::new("opacity must be from 0 to 1"));
            }
            now.color[3] = opacity;
            now.alpha = if opacity < 1.0 {
                AlphaMode::Blend
            } else {
                own.alpha
            };
        }
        if let Some(text) = &by.glow {
            now.glow = color(text)?;
        }
        let anime = [&by.shade, &by.outline, &by.rim];
        if anime.iter().any(|text| text.is_some()) {
            let toon = now.toon_mut().ok_or_else(|| {
                Error::new(format!(
                    "'{name}' has no anime shading, so no shade, outline or rim"
                ))
            })?;
            if let Some(text) = &by.shade {
                toon.shade = color(text)?;
            }
            if let Some(text) = &by.rim {
                toon.rim = color(text)?;
            }
            if let Some(text) = &by.outline {
                let outline = toon.outline.as_mut();
                outline
                    .ok_or_else(|| Error::new(format!("'{name}' has no outline")))?
                    .color = color(text)?;
            }
        }
        if now == *own {
            self.changed.remove(&at);
        } else {
            self.changed.insert(at, now);
        }
        Ok(())
    }
}

/// The shadow shows the new picture too, where it had one.
fn now_shade(old: Option<TextureRef>, number: usize) -> Option<TextureRef> {
    old.map(|old| TextureRef {
        texture: number,
        ..old
    })
}
