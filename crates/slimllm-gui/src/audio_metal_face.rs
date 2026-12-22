//! Colours of a metal button face and of its status light.

use super::*;

/// The neutral key face, the same for every button.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Face {
    pub top: Color32,
    pub bottom: Color32,
    pub outline: Color32,
    /// The thin light line just inside the top edge.
    pub bevel: Color32,
    /// Label text.
    pub ink: Color32,
    /// The label's carved edge: a light line under it (light) or a dark line over it (dark).
    pub ink_edge: Color32,
    /// The carved icon: darker than the face.
    pub carve: Color32,
    /// The light lip under the carved icon: the lower wall of the cut catching the light.
    pub carve_edge: Color32,
    /// The shadow over the carved icon: the upper wall of the cut, in shade.
    pub carve_shadow: Color32,
}

pub(crate) fn face(dark: bool) -> Face {
    let c = Color32::from_rgb;
    let a = Color32::from_rgba_unmultiplied;
    if dark {
        Face {
            top: c(56, 59, 68),
            bottom: c(41, 43, 51),
            outline: c(22, 23, 28),
            bevel: a(255, 255, 255, 26),
            ink: c(214, 217, 224),
            ink_edge: a(0, 0, 0, 150),
            carve: c(16, 17, 21),
            carve_edge: a(255, 255, 255, 105),
            carve_shadow: a(0, 0, 0, 255),
        }
    } else {
        // Light: a wider white-to-grey fall and a firmer outline than before, so the key
        // reads as raised off the page the way the dark one does.
        Face {
            top: c(255, 255, 255),
            bottom: c(212, 216, 225),
            outline: c(160, 167, 181),
            bevel: a(255, 255, 255, 255),
            ink: c(44, 47, 54),
            ink_edge: a(255, 255, 255, 220),
            carve: c(92, 98, 112),
            carve_edge: a(255, 255, 255, 255),
            carve_shadow: a(20, 26, 42, 215),
        }
    }
}

/// The color of the light for a button: the mode's own color when paused or stopping,
/// otherwise the tone's.
pub(crate) fn light_color(p: &Palette, tone: Tone, mode: Mode) -> Color32 {
    match mode {
        Mode::Paused | Mode::Danger => crate::theme::mode_color(p, mode).unwrap_or(p.accent),
        Mode::Active | Mode::Idle => match tone {
            Tone::Blue | Tone::Grey => p.accent,
            Tone::Green => Color32::from_rgb(52, 199, 89),
            Tone::Gold => p.warn,
            Tone::Red => p.danger,
        },
    }
}

/// How brightly the icon's edge is lit, 0..=1: the strongest of the mode, the click flash
/// and the Live Stream pulse. A disabled button shows its mode at half strength.
pub(crate) fn light_strength(mode: Mode, enabled: bool, flash: f32, glow: f32) -> f32 {
    let steady: f32 = match (mode, enabled) {
        (Mode::Idle, _) => 0.0,
        (_, true) => 1.0,
        (_, false) => 0.5,
    };
    steady.max(flash).max(glow).clamp(0.0, 1.0)
}

/// The light theme's key shadows; hover (0..=1) lifts the key, so the drop grows a little.
pub(crate) fn light_shadows(hover: f32) -> [egui::epaint::Shadow; 2] {
    let shade = |alpha: f32| Color32::from_rgba_unmultiplied(16, 24, 40, alpha as u8);
    [
        egui::epaint::Shadow {
            offset: [0, 1],
            blur: 2,
            spread: 0,
            color: shade(55.0),
        },
        egui::epaint::Shadow {
            offset: [0, (3.0 + 2.0 * hover) as i8],
            blur: (8.0 + 4.0 * hover) as u8,
            spread: 0,
            color: shade(50.0 + 15.0 * hover),
        },
    ]
}

/// A vertical gradient inside a rounded rectangle, as horizontal strips.
pub(super) fn gradient(painter: &Painter, rect: Rect, radius: f32, top: Color32, bottom: Color32) {
    const ROWS: usize = 24;
    let radius = radius.min(rect.height() / 2.0);
    let mut mesh = Mesh::default();
    for row in 0..=ROWS {
        let t = row as f32 / ROWS as f32;
        let y = rect.top() + t * rect.height();
        let near_edge = (y - rect.top()).min(rect.bottom() - y);
        let inset = if near_edge < radius {
            let dy = radius - near_edge;
            radius - (radius * radius - dy * dy).max(0.0).sqrt()
        } else {
            0.0
        };
        let color = top.lerp_to_gamma(bottom, t);
        for x in [rect.left() + inset, rect.right() - inset] {
            mesh.vertices.push(Vertex {
                pos: pos2(x, y),
                uv: WHITE_UV,
                color,
            });
        }
        if row > 0 {
            let b = (row * 2) as u32;
            mesh.indices.extend([b - 2, b - 1, b, b - 1, b + 1, b]);
        }
    }
    painter.add(Shape::mesh(mesh));
}
