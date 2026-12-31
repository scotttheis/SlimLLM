//! Faces that change colours or shift pictures instead of points (`materialColorBinds` and
//! `textureTransformBinds` of VRM 1.0, `materialValues` of 0.x): eyes drawn on a flat picture,
//! a blush that fades in.

use serde_json::Value;

use crate::json::Root;
use crate::look::Look;
use crate::model::{Material, Model, Paint, Tone};

fn numbers<const N: usize>(from: &Value) -> Option<[f32; N]> {
    let mut found = [0.0; N];
    for (i, part) in found.iter_mut().enumerate() {
        *part = from.get(i)?.as_f64()? as f32;
    }
    found.iter().all(|n| n.is_finite()).then_some(found)
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn material(value: &Value) -> Option<usize> {
    usize::try_from(value["material"].as_u64()?).ok()
}

/// What a face of a 1.0 file paints.
pub(crate) fn read(face: &Value) -> Vec<Paint> {
    let colors = list(&face["materialColorBinds"]).iter().filter_map(|bind| {
        let tone = match bind["type"].as_str()? {
            "color" => Tone::Color,
            "emissionColor" => Tone::Glow,
            "shadeColor" => Tone::Shade,
            "matcapColor" => Tone::Matcap,
            "rimColor" => Tone::Rim,
            "outlineColor" => Tone::Outline,
            _ => return None,
        };
        let to = &bind["targetValue"];
        let to = numbers::<4>(to).or_else(|| numbers(to).map(|[r, g, b]| [r, g, b, 1.0]))?;
        Some(Paint::Tint(material(bind)?, tone, to))
    });
    let places = list(&face["textureTransformBinds"]).iter();
    let places = places.filter_map(|bind| {
        let offset = numbers(&bind["offset"]).unwrap_or([0.0; 2]);
        let scale = numbers(&bind["scale"]).unwrap_or([1.0; 2]);
        Some(Paint::Place(material(bind)?, offset, scale))
    });
    colors.chain(places).collect()
}

/// The same for a face of a 0.x file, which names materials and measures pictures from the
/// bottom. Its colours are written as they look.
pub(crate) fn read_old(root: &Root, group: &Value) -> Vec<Paint> {
    let mut found = Vec::new();
    for bind in list(&group["materialValues"]) {
        let (Some(name), Some(property)) =
            (bind["materialName"].as_str(), bind["propertyName"].as_str())
        else {
            continue;
        };
        let Some(to) = numbers::<4>(&bind["targetValue"]) else {
            continue;
        };
        let look = |part: f32| part.max(0.0).powf(2.2);
        let color = [look(to[0]), look(to[1]), look(to[2]), to[3]];
        let named = root.materials.iter().enumerate();
        for (at, _) in named.filter(|(_, material)| material.name == name) {
            found.push(match property {
                "_MainTex_ST" => Paint::Place(at, [to[2], 1.0 - to[1] - to[3]], [to[0], to[1]]),
                "_Color" => Paint::Tint(at, Tone::Color, color),
                "_EmissionColor" => Paint::Tint(at, Tone::Glow, color),
                "_ShadeColor" => Paint::Tint(at, Tone::Shade, color),
                "_RimColor" => Paint::Tint(at, Tone::Rim, color),
                "_OutlineColor" => Paint::Tint(at, Tone::Outline, color),
                _ => continue,
            });
        }
    }
    found
}

/// The materials that `look` or `faces` change, as they look now; empty when none does.
#[must_use]
pub fn painted(model: &Model, look: &Look, faces: &[(String, f32)]) -> Vec<(usize, Material)> {
    let changed = look.changed();
    let mut changed: Vec<(usize, Material)> = changed.map(|(at, now)| (at, now.clone())).collect();
    let own = changed.clone();
    for (name, strength) in faces {
        let Some(face) = model.expression(name) else {
            continue;
        };
        let strength = face.shown(*strength);
        if strength == 0.0 {
            continue;
        }
        for paint in &face.paints {
            let at = paint.material();
            let mine = own.iter().find(|(m, _)| *m == at).map(|(_, now)| now);
            let Some(plain) = mine.or_else(|| model.materials.get(at)) else {
                continue;
            };
            let slot = changed.iter().position(|(m, _)| *m == at);
            let slot = slot.unwrap_or_else(|| {
                changed.push((at, plain.clone()));
                changed.len() - 1
            });
            paint.add(plain, &mut changed[slot].1, strength);
        }
    }
    for (_, material) in &mut changed {
        // Two faces together may go too far.
        material.color = material.color.map(|part| part.max(0.0));
        material.color[3] = material.color[3].min(1.0);
        material.glow = material.glow.map(|part| part.max(0.0));
    }
    changed
}

/// Adds the way from `base` to `to`.
fn towards(now: &mut [f32], base: &[f32], to: &[f32], strength: f32) {
    for ((now, base), to) in now.iter_mut().zip(base).zip(to) {
        *now += (to - base) * strength;
    }
}

impl Paint {
    fn material(&self) -> usize {
        match self {
            Self::Tint(at, ..) | Self::Place(at, ..) => *at,
        }
    }

    /// Several faces add up, each from the `plain` material.
    fn add(&self, plain: &Material, now: &mut Material, strength: f32) {
        match self {
            Self::Tint(_, Tone::Color, to) => towards(&mut now.color, &plain.color, to, strength),
            Self::Tint(_, Tone::Glow, to) => towards(&mut now.glow, &plain.glow, to, strength),
            Self::Tint(_, tone, to) => {
                let (Some(plain), Some(now)) = (plain.toon(), now.toon_mut()) else {
                    return;
                };
                let (now, plain) = match tone {
                    Tone::Shade => (&mut now.shade, &plain.shade),
                    Tone::Matcap => (&mut now.matcap, &plain.matcap),
                    Tone::Rim => (&mut now.rim, &plain.rim),
                    _ => match (&mut now.outline, &plain.outline) {
                        (Some(now), Some(plain)) => (&mut now.color, &plain.color),
                        _ => return,
                    },
                };
                towards(now, plain, to, strength);
            }
            Self::Place(_, offset, scale) => {
                let mut plain = plain.clone();
                for (now, plain) in now.placed().zip(plain.placed()) {
                    towards(&mut now.offset, &plain.offset, offset, strength);
                    towards(&mut now.scale, &plain.scale, scale, strength);
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "tests_paint.rs"]
mod tests;
