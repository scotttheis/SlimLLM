//! How the character is told to look: parts, materials, light, eyes and what it does by itself.

use std::collections::BTreeMap;

use serde::Deserialize;
use slimllm_avatar::glam::{Quat, Vec3};
use slimllm_avatar::look::{MaterialChange, color};

use super::{Done, Shown, said};

/// Pictures put on materials, until the look is reset.
const MAX_PICTURES: usize = 32;

/// The one light, when it is not where it always is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    /// Where it comes from, for the viewer.
    pub from: Option<Vec3>,
    /// Linear, times its strength.
    pub color: [f32; 3],
}

impl Default for Light {
    fn default() -> Self {
        Self {
            from: None,
            color: [1.0; 3],
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LookOrder {
    reset: bool,
    show: Vec<String>,
    hide: Vec<String>,
    materials: BTreeMap<String, MaterialChange>,
    light: Option<LightOrder>,
    /// Where the eyes look: from -1 to 1 across the picture and from bottom to top.
    eyes: Option<[f32; 2]>,
    /// Back to the mouse or the viewer.
    eyes_free: bool,
    switches: BTreeMap<String, bool>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct LightOrder {
    turn: f32,
    tilt: f32,
    color: Option<String>,
    strength: Option<f32>,
}

impl Shown {
    pub(super) fn look(&mut self, order: LookOrder) -> Done {
        // On copies, so that a wrong name changes nothing.
        let mut look = self.alive.look.clone();
        let mut switches = self.alive.idle.switches;
        let mut light = self.light;
        if order.reset {
            look = look.fresh();
            switches = Default::default();
            light = Light::default();
            self.eyes = None;
        }
        let failed = |error: slimllm_avatar::Error| error.to_string();
        look.show(&self.model, &order.hide, false).map_err(failed)?;
        look.show(&self.model, &order.show, true).map_err(failed)?;
        for (name, change) in &order.materials {
            look.change(&self.model, name, change).map_err(failed)?;
        }
        if look.extra().len() > MAX_PICTURES {
            return Err("too many pictures were put on it; send reset first".into());
        }
        for (name, on) in &order.switches {
            switches.set(name, *on).map_err(failed)?;
        }
        if let Some(new) = order.light {
            let strength = new.strength.unwrap_or(1.0);
            if !(0.0..=3.0).contains(&strength) || !(new.turn + new.tilt).is_finite() {
                return Err("the light's strength must be from 0 to 3".into());
            }
            let white = new.color.as_deref().unwrap_or("#ffffff");
            let from = Quat::from_rotation_y(new.turn.to_radians())
                * Quat::from_rotation_x(-new.tilt.to_radians())
                * Vec3::Z;
            light = Light {
                from: Some(from),
                color: color(white).map_err(failed)?.map(|part| part * strength),
            };
        }
        if let Some(eyes) = order.eyes {
            if eyes.iter().any(|part| !(-5.0..=5.0).contains(part)) {
                return Err("eyes must be two numbers from -5 to 5".into());
            }
            self.eyes = Some(eyes);
        }
        if order.eyes_free {
            self.eyes = None;
        }
        self.light = light;
        self.alive.idle.switches = switches;
        self.alive.set_look(&self.model, look);
        Ok(said("Changed.", self.state()))
    }
}
