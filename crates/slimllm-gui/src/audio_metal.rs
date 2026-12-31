//! Audio's control buttons: plain raised keys (soft vertical shade, light top edge, drop
//! shadow) with the icons carved into the face. A click, or a mode that is on (playing,
//! paused, generating), lights a soft colored edge around the carved icon; the icon itself
//! stays dark. Drawn with egui's painter: no image files or extra crates.

use eframe::egui::{
    self, Color32, FontId, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Vec2,
    epaint::{Mesh, Vertex, WHITE_UV},
    pos2, vec2,
};

use crate::theme::{Mode, Palette};

#[path = "audio_metal_icons.rs"]
mod icons;
#[cfg(test)]
use icons::icon_shapes;
use icons::{Pen, icon_scale, icon_width, paint_icon};

#[path = "audio_metal_face.rs"]
mod face_colors;
use face_colors::gradient;
pub(crate) use face_colors::{face, light_color, light_shadows, light_strength};

/// Which light a button shows when it lights up. Every button has the same neutral face;
/// the tone only picks the color of the light around its icon.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tone {
    Blue,
    Grey,
    Green,
    Gold,
    Red,
}

/// The picture drawn before the label (or alone, on transport buttons).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    None,
    Play,
    Pause,
    Stop,
    GenerateAll,
    GenerateLine,
    Regenerate,
    Export,
    Live,
    /// A computer mouse, seen from above.
    Mouse,
    /// A clothes hanger.
    Hanger,
}

/// The small keys outside Audio: reading aloud, and those on the character.
pub const KEY: Vec2 = vec2(30.0, 24.0);

/// One button: label, light color, icon and size. A zero width means "fill the row".
#[derive(Clone, Copy)]
pub struct Metal<'a> {
    pub label: &'a str,
    pub tone: Tone,
    pub icon: Icon,
    pub size: Vec2,
    /// 0..=1: a red light around the icon (a running Live Stream pulses).
    pub glow: f32,
    /// A mode that is on (playing, paused, generating) keeps the icon's edge lit.
    pub mode: Mode,
    /// The button to press next: a blue outline, as on Load.
    pub next: bool,
}

impl<'a> Metal<'a> {
    pub fn new(label: &'a str, tone: Tone, icon: Icon) -> Self {
        Self {
            label,
            tone,
            icon,
            size: vec2(0.0, 40.0),
            glow: 0.0,
            mode: Mode::Idle,
            next: false,
        }
    }

    pub fn next(mut self, next: bool) -> Self {
        self.next = next;
        self
    }

    pub fn mode(mut self, mode: Mode) -> Self {
        self.mode = mode;
        self
    }

    pub fn size(mut self, size: Vec2) -> Self {
        self.size = size;
        self
    }

    pub fn glow(mut self, glow: f32) -> Self {
        self.glow = glow;
        self
    }
}

/// A key with a white picture: dark, outlined in blue under the pointer, blue while `on`.
/// For keys that lie over a scene, not on a panel.
pub fn picture_key(ui: &mut egui::Ui, icon: Icon, on: bool) -> Response {
    sized_picture_key(ui, icon, on, KEY)
}

/// A [`picture_key`] of another size, to stand level with what is beside it.
pub fn sized_picture_key(ui: &mut egui::Ui, icon: Icon, on: bool, size: Vec2) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let colors = crate::theme::colors(ui);
    let mut fill = if on {
        colors.accent
    } else if ui.visuals().dark_mode {
        colors.pressed
    } else {
        // White needs something darker than a light page's own buttons.
        Color32::from_rgb(104, 110, 122)
    };
    if response.is_pointer_button_down_on() {
        fill = fill.lerp_to_gamma(Color32::BLACK, 0.12);
    }
    let edge = match (response.hovered(), on) {
        // Blue on blue would not show.
        (true, true) => Stroke::new(1.5, colors.accent.lerp_to_gamma(Color32::WHITE, 0.55)),
        (true, false) => Stroke::new(1.5, colors.accent),
        (false, _) => Stroke::new(1.0, fill.lerp_to_gamma(Color32::WHITE, 0.15)),
    };
    let painter = ui.painter();
    painter.rect(rect, 8.0, fill, edge, StrokeKind::Inside);
    let pen = Pen {
        color: Color32::WHITE,
        grow: 0.0,
    };
    paint_icon(painter, icon, rect, pen);
    response
}

/// Draws the button; the response clicks only when `enabled`.
pub fn metal_button(ui: &mut egui::Ui, spec: Metal<'_>, enabled: bool) -> Response {
    let width = if spec.size.x > 0.0 {
        spec.size.x
    } else {
        ui.available_width()
    };
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(width, spec.size.y), sense);
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let dark = ui.visuals().dark_mode;
    let palette = crate::theme::colors(ui);
    let mut f = face(dark);
    let hover = ui.ctx().animate_bool_with_time(
        response.id.with("hover"),
        enabled && response.hovered(),
        0.1,
    );
    let pressed = enabled && response.is_pointer_button_down_on();
    let flash = if enabled {
        crate::theme::click_flash(ui, &response)
    } else {
        0.0
    };
    let mut light = if spec.glow > 0.0 {
        palette.danger
    } else {
        light_color(&palette, spec.tone, spec.mode)
    };
    if flash > 0.0 && spec.mode == Mode::Idle && spec.glow <= 0.0 {
        light = light_color(&palette, spec.tone, Mode::Active);
    }
    let lit = light_strength(spec.mode, enabled, flash, spec.glow);

    // Hover lifts the face a touch; a press sinks it (the shade flips and darkens).
    let lift_by = if dark { 0.06 } else { 0.5 };
    f.top = f.top.lerp_to_gamma(Color32::WHITE, lift_by * hover);
    f.bottom = f
        .bottom
        .lerp_to_gamma(Color32::WHITE, lift_by * 0.6 * hover);
    if pressed {
        let sink = |c: Color32| c.lerp_to_gamma(Color32::BLACK, if dark { 0.12 } else { 0.08 });
        (f.top, f.bottom) = (sink(f.bottom), sink(f.top));
    }
    if !enabled {
        // Disabled: flat and quiet; the carving fades into the face.
        f.top = palette.hover;
        f.bottom = palette.hover;
        f.outline = palette.border;
        f.bevel = Color32::TRANSPARENT;
        f.ink = palette.muted.gamma_multiply(0.8);
        f.ink_edge = Color32::TRANSPARENT;
        // Off: the cut fades like the label, still readable in both themes.
        f.carve = palette.muted.gamma_multiply(if dark { 0.55 } else { 0.75 });
        f.carve_edge = f.carve_edge.gamma_multiply(0.4);
        f.carve_shadow = f.carve_shadow.gamma_multiply(0.35);
    }

    let painter = ui.painter();
    let radius = if rect.height() >= 38.0 { 10.0 } else { 8.0 };
    if enabled && !pressed {
        if dark {
            painter.add(crate::theme::card_shadow(&palette).as_shape(rect, radius));
        } else {
            // On a light page the faint card shadow vanishes, so a key gets two of its own:
            // a tight contact shade right under it and a soft drop a little further down.
            for shadow in light_shadows(hover) {
                painter.add(shadow.as_shape(rect, radius));
            }
        }
    }
    gradient(painter, rect, radius, f.top, f.bottom);
    if !pressed && f.bevel != Color32::TRANSPARENT {
        let y = rect.top() + 1.5;
        painter.line_segment(
            [
                pos2(rect.left() + radius * 0.8, y),
                pos2(rect.right() - radius * 0.8, y),
            ],
            Stroke::new(1.0, f.bevel),
        );
        if !dark {
            // A darker lip along the bottom edge: the side of the key in shade.
            let y = rect.bottom() - 1.5;
            painter.line_segment(
                [
                    pos2(rect.left() + radius * 0.8, y),
                    pos2(rect.right() - radius * 0.8, y),
                ],
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(16, 24, 40, 40)),
            );
        }
    }
    painter.rect_stroke(
        rect,
        radius,
        // Under the pointer the edge turns blue, as on the app's other buttons.
        Stroke::new(
            1.0,
            f.outline.lerp_to_gamma(
                palette.border_strong.lerp_to_gamma(palette.accent, 0.55),
                hover,
            ),
        ),
        StrokeKind::Inside,
    );
    let next = ui.ctx().animate_bool_with_time(
        response.id.with("next-step"),
        spec.next && enabled,
        crate::theme::ANIM,
    );
    if next > 0.0 {
        painter.rect_stroke(
            rect,
            radius,
            Stroke::new(2.0, palette.accent.gamma_multiply(next)),
            StrokeKind::Inside,
        );
    }

    // Layout: icon and label centered as one group; a press nudges them down a pixel.
    let font = |size: f32| FontId::new(size, crate::theme_fonts::medium_family());
    let mut size = if rect.height() >= 38.0 { 15.0 } else { 14.0 };
    let icon_width = icon_width(spec.icon, rect.height());
    let mut galley = painter.layout_no_wrap(spec.label.to_owned(), font(size), f.ink);
    let room = rect.width() - icon_width - 24.0;
    if galley.size().x > room && room > 20.0 {
        size = (size * room / galley.size().x).max(10.0);
        galley = painter.layout_no_wrap(spec.label.to_owned(), font(size), f.ink);
    }
    let gap = if spec.label.is_empty() || spec.icon == Icon::None {
        0.0
    } else {
        8.0
    };
    let label_width = if spec.label.is_empty() {
        0.0
    } else {
        galley.size().x
    };
    let nudge = if pressed { 1.0 } else { 0.0 };
    let group = icon_width + gap + label_width;
    let left = rect.center().x - group / 2.0;
    let icon_rect = Rect::from_min_size(
        pos2(left, rect.top() + nudge),
        vec2(icon_width, rect.height()),
    );

    // The icon, carved deep: a bright lip along its lower edges (the far wall of the cut
    // catching the light), a dark shadow along its upper edges (the near wall in shade),
    // then the cut itself. When lit, a soft light hugs the edges before the cut goes on,
    // so the cut stays dark and only the outline glows.
    // Export and Live Stream keep the shallow cut (just a fine lip below, none while lit):
    // their icons are wide and already read well that way.
    if spec.icon != Icon::None {
        let s = icon_scale(rect.height());
        let depth = (s * 0.12).clamp(1.3, 1.9);
        let shallow = matches!(spec.icon, Icon::Export | Icon::Live);
        if shallow {
            let (edge, cut) = if dark {
                (0.36, Color32::from_rgb(24, 25, 31))
            } else {
                (0.92, Color32::from_rgb(104, 110, 122))
            };
            f.carve_edge = f.carve_edge.gamma_multiply(edge);
            if enabled {
                f.carve = cut;
            }
        }
        // Soft shade first (wide, faint), then the crisp walls on top of it.
        let walls = if shallow {
            let lip = if lit > 0.0 {
                Color32::TRANSPARENT
            } else {
                f.carve_edge
            };
            vec![(lip, vec2(0.0, 1.0), 0.0)]
        } else {
            vec![
                (
                    f.carve_shadow.gamma_multiply(0.35),
                    vec2(0.0, -depth * 0.5),
                    2.2,
                ),
                (f.carve_edge, vec2(0.0, depth), 1.1),
                (f.carve_shadow, vec2(0.0, -depth * 0.75), 0.9),
            ]
        };
        for (color, offset, grow) in walls {
            if color != Color32::TRANSPARENT {
                paint_icon(
                    painter,
                    spec.icon,
                    icon_rect.translate(offset),
                    Pen { color, grow },
                );
            }
        }
        if lit > 0.0 {
            for (grow, alpha) in [(3.6, 0.08), (2.4, 0.18), (1.3, 0.6)] {
                let pen = Pen {
                    color: light.gamma_multiply(alpha * lit),
                    grow,
                };
                paint_icon(painter, spec.icon, icon_rect, pen);
            }
        }

        let cut = Pen {
            color: f.carve,
            grow: 0.0,
        };
        paint_icon(painter, spec.icon, icon_rect, cut);
    }

    if !spec.label.is_empty() {
        // A label-only button has no icon to light, so its text takes a little of the light.
        let ink = if spec.icon == Icon::None && lit > 0.0 {
            f.ink.lerp_to_gamma(light, 0.6 * lit)
        } else {
            f.ink
        };
        let at = pos2(
            left + icon_width + gap,
            rect.center().y - galley.size().y / 2.0 + nudge,
        );
        let edge = if dark { -1.0 } else { 1.0 };
        if f.ink_edge != Color32::TRANSPARENT {
            painter.galley(at + vec2(0.0, edge), galley.clone(), f.ink_edge);
        }
        painter.galley(at, galley, ink);
    }
    response
}

// The icons are one family. Every icon is drawn on the same grid (`s`, from the button's
// height), every line is the same weight, corners are softly rounded, and every arrow ends
// in the same solid arrowhead. Shapes are solid only where a solid shape is the symbol itself
// (play, pause, stop); everything else is drawn in line. The house touch is the folded page
// corner on the two Generate icons.

#[cfg(test)]
#[path = "audio_metal_tests.rs"]
mod tests;
