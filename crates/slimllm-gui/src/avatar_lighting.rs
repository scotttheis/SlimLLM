//! How the character is lit, and the round wheel of choices its key opens. To add a way of lighting: a name in [`Lighting`] and [`Lighting::ALL`], and its
//! number's branch in `avatar_shader_light`.

use eframe::egui::{self, Color32, Painter, Pos2, Rect, Sense, Shape, Stroke, pos2, vec2};
use serde::{Deserialize, Serialize};
use slimllm_avatar::glam::{
    Mat4, Vec3, camera::rh::proj::opengl::orthographic, camera::rh::view::look_at_mat4,
};

use crate::state::GuiState;
use crate::theme::{self, Palette};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lighting {
    /// SlimLLM's own soft light.
    #[default]
    None,
    Flat,
    Solid,
    Material,
    Rendered,
    Studio,
    Rembrandt,
    Rim,
    Sunset,
    Moonlight,
    Neon,
    Noir,
    Toon,
    Clay,
}

impl Lighting {
    /// From the top of the wheel, the way a clock goes.
    pub const ALL: [Self; 14] = [
        Self::None,
        Self::Flat,
        Self::Solid,
        Self::Material,
        Self::Rendered,
        Self::Studio,
        Self::Rembrandt,
        Self::Rim,
        Self::Sunset,
        Self::Moonlight,
        Self::Neon,
        Self::Noir,
        Self::Toon,
        Self::Clay,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Flat => "Flat",
            Self::Solid => "Solid",
            Self::Material => "Material Preview",
            Self::Rendered => "Rendered",
            Self::Studio => "Studio",
            Self::Rembrandt => "Rembrandt",
            Self::Rim => "Rim Light",
            Self::Sunset => "Sunset",
            Self::Moonlight => "Moonlight",
            Self::Neon => "Neon",
            Self::Noir => "Noir",
            Self::Toon => "Toon",
            Self::Clay => "Clay",
        }
    }

    fn about(self) -> &'static str {
        match self {
            Self::None => "SlimLLM's own soft light.",
            Self::Flat => "Only the paint, with no light or shade.",
            Self::Solid => "Blender's Solid view: studio lamps that go around with you.",
            Self::Material => "Blender's Material Preview: the light of a forest all around.",
            Self::Rendered => "Blender's Rendered view: one lamp that casts shadows.",
            Self::Studio => {
                "Three-point light, as for portraits: a main lamp, a soft one, and one behind."
            }
            Self::Rembrandt => "One warm lamp from high at the side; the far cheek is in shadow.",
            Self::Rim => "Lamps behind it draw a bright edge around a dark figure.",
            Self::Sunset => "A low golden sun, with a cool sky in the shadows.",
            Self::Moonlight => "Pale blue light from above, at night.",
            Self::Neon => "Pink from one side and blue from the other.",
            Self::Noir => "Black and white, with hard shadows, like an old film.",
            Self::Toon => "Flat steps of shade and a dark edge, like a cartoon.",
            Self::Clay => "All of one clay, to see the shape without its colours.",
        }
    }

    /// The number the shader knows it by.
    pub(crate) fn number(self) -> i32 {
        self as i32
    }

    /// Where its lamp is, when it has one that casts shadows. The lamp stays put when the
    /// viewer goes around.
    pub(crate) fn lamp(self) -> Option<Vec3> {
        match self {
            Self::Rendered => Some(LAMP),
            Self::Studio => Some(Vec3::new(0.5, 0.55, 0.8)),
            Self::Rembrandt => Some(Vec3::new(0.8, 0.7, 0.5)),
            Self::Sunset => Some(Vec3::new(0.9, 0.3, 0.45)),
            Self::Moonlight => Some(Vec3::new(-0.45, 0.8, 0.4)),
            Self::Noir => Some(Vec3::new(-0.85, 0.5, 0.35)),
            _ => None,
        }
    }

    /// From a name as written in the settings (screenshots).
    pub(crate) fn from_word(word: &str) -> Option<Self> {
        serde_json::from_value(word.trim().into()).ok()
    }
}

/// Where the lamp of [`Lighting::Rendered`] is: Blender's first lamp, brought round to the
/// front so that the face is not in shadow.
pub(crate) const LAMP: Vec3 = Vec3::new(0.55, 0.65, 0.52);

/// What the lamp sees: everything inside a ball around the character.
pub(crate) fn lamp_view(lamp: Vec3, min: Vec3, max: Vec3) -> Mat4 {
    let middle = (min + max) * 0.5;
    let reach = ((max - min).length() * 0.55).max(0.1);
    let from = middle + lamp.normalize() * reach * 2.0;
    orthographic(-reach, reach, -reach, reach, reach * 0.5, reach * 4.0)
        * look_at_mat4(from, middle, Vec3::Y)
}

pub(crate) fn key_id() -> egui::Id {
    egui::Id::unique("slimllm-avatar-lighting")
}

pub(crate) fn choice_id(at: usize) -> egui::Id {
    egui::Id::unique(("slimllm-avatar-lighting-choice", at))
}

/// Sizes of the key and of the open wheel, from the middle.
const BUTTON: f32 = 18.0;
const HUB: f32 = 54.0;
const INNER: f32 = 59.0;
const OUTER: f32 = 160.0;
/// How much farther the chosen wedge, and the one under the pointer, reach.
const STICKS_OUT: f32 = 14.0;
/// Degrees of one wedge.
const EACH: f32 = 360.0 / Lighting::ALL.len() as f32;

/// The direction of the middle of a wedge, in degrees: 0 is to the right, 90 upwards.
fn middle_of(wedge: usize) -> f32 {
    90.0 - EACH * wedge as f32
}

/// The point `far` from `middle` in the direction `angle`, in degrees.
fn toward(middle: Pos2, angle: f32, far: f32) -> Pos2 {
    let (sin, cos) = angle.to_radians().sin_cos();
    middle + vec2(cos, -sin) * far
}

/// Which wedge lies under `offset` from the middle of a wheel of this `scale`.
fn wedge_at(offset: egui::Vec2, scale: f32) -> Option<usize> {
    let far = offset.length() / scale;
    if !(INNER..=OUTER + STICKS_OUT).contains(&far) {
        return None;
    }
    let angle = (-offset.y).atan2(offset.x).to_degrees();
    let turned = (90.0 + EACH * 0.5 - angle).rem_euclid(360.0);
    Some(((turned / EACH) as usize).min(Lighting::ALL.len() - 1))
}

/// The round key, outlined in blue: a ball, half of it in shadow.
fn hub(painter: &Painter, colors: Palette, middle: Pos2, size: f32, hovered: bool) {
    let edge = Stroke::new(if hovered { 2.5 } else { 1.5 }, colors.accent);
    painter.circle(middle, size, colors.surface, edge);
    let inner = Stroke::new(1.0, colors.border_strong);
    painter.circle_stroke(middle, size * 0.78, inner);
    let ball = size * 0.42;
    painter.circle_stroke(middle, ball, Stroke::new(1.5, colors.text));
    let half = (0..=16).map(|step| toward(middle, step as f32 * 11.25 - 90.0, ball));
    painter.add(Shape::convex_polygon(
        half.collect(),
        colors.text,
        Stroke::NONE,
    ));
}

/// One wedge of the ring, with its blue rim.
fn wedge(
    painter: &Painter,
    colors: Palette,
    middle: Pos2,
    [from, to]: [f32; 2],
    [inner, outer]: [f32; 2],
    fill: Color32,
) {
    const STEPS: u32 = 12;
    let mut mesh = egui::Mesh::default();
    let mut rim = Vec::new();
    for step in 0..=STEPS {
        let angle = from + (to - from) * step as f32 / STEPS as f32;
        mesh.colored_vertex(toward(middle, angle, inner), fill);
        mesh.colored_vertex(toward(middle, angle, outer), fill);
        rim.push(toward(middle, angle, outer));
        if step > 0 {
            let at = step * 2;
            mesh.add_triangle(at - 2, at - 1, at);
            mesh.add_triangle(at - 1, at + 1, at);
        }
    }
    painter.add(mesh);
    painter.add(Shape::line(rim, Stroke::new(2.5, colors.accent)));
    for angle in [from, to] {
        let ends = [toward(middle, angle, inner), toward(middle, angle, outer)];
        painter.line_segment(ends, Stroke::new(1.0, colors.border_strong));
    }
}

/// Where the key goes: beside the message box, level with its middle; where the box fills the
/// column, the lower right corner above it.
fn key_place(stage: Rect, column: Rect, message: Option<Rect>) -> Pos2 {
    let room = 2.0 * BUTTON + theme::SP3;
    match message.filter(|message| column.right() - message.right() >= room) {
        Some(message) => pos2((message.right() + column.right()) * 0.5, message.center().y),
        None => stage.right_bottom() - vec2(BUTTON + theme::SP3, BUTTON + theme::SP3),
    }
}

/// The middle of the open wheel, and its scale: as near to the `key` as the whole circle fits
/// in the column.
fn wheel_place(column: Rect, key: Pos2) -> (Pos2, f32) {
    let whole = 2.0 * (OUTER + STICKS_OUT + theme::SP1);
    let scale = (column.size().min_elem() / whole).clamp(0.1, 1.0);
    let room = column.shrink(whole * scale * 0.5 - 0.01);
    (room.clamp(key), scale)
}

/// The key, and while it is open the wheel of choices.
pub(crate) fn show(ui: &mut egui::Ui, state: &mut GuiState, stage: Rect, column: Rect) {
    let message = ui
        .ctx()
        .read_response(crate::view_input::input_frame_id())
        .map(|response| response.rect);
    let key_middle = key_place(stage, column, message);
    let open = state.avatar_view.lighting_open;
    let now = state.avatar_view.lighting;
    let place = Rect::from_center_size(key_middle, egui::Vec2::splat(2.0 * BUTTON));
    let mut over = ui.new_child(egui::UiBuilder::new().max_rect(place));
    let key = over
        .allocate_rect(place, Sense::click())
        .on_hover_text(format!("Lighting: {}", now.name()));
    ui.interact(place, key_id(), Sense::hover());
    let colors = theme::colors(&over);
    hub(over.painter(), colors, key_middle, BUTTON, key.hovered());
    if !open {
        state.avatar_view.lighting_open = key.clicked();
        return;
    }
    let (middle, scale) = wheel_place(column, key_middle);
    let [inner, outer, sticks_out] = [INNER, OUTER, STICKS_OUT].map(|size| size * scale);
    let whole = Rect::from_center_size(middle, egui::Vec2::splat(2.0 * (outer + sticks_out)));
    let wheel = egui::Area::new(egui::Id::unique("slimllm-avatar-lighting-wheel"))
        .order(egui::Order::Foreground)
        .fixed_pos(whole.min)
        .constrain(false)
        .show(ui.ctx(), |ui| {
            let (_, response) = ui.allocate_exact_size(whole.size(), Sense::click_and_drag());
            let painter = ui.painter();
            let under = response
                .hover_pos()
                .and_then(|at| wedge_at(at - middle, scale));
            for (at, choice) in Lighting::ALL.into_iter().enumerate() {
                let turn = middle_of(at);
                let out = choice == now || under == Some(at);
                let far = outer + if out { sticks_out } else { 0.0 };
                let (fill, text) = if choice == now {
                    (colors.accent, colors.accent_text)
                } else if under == Some(at) {
                    (colors.pressed, colors.text)
                } else {
                    (colors.surface, colors.text)
                };
                let sides = [turn - EACH * 0.5, turn + EACH * 0.5];
                wedge(painter, colors, middle, sides, [inner, far], fill);
                let mut words = egui::text::LayoutJob::simple(
                    choice.name().replace(' ', "\n"),
                    egui::FontId::proportional(11.5 * scale),
                    text,
                    f32::INFINITY,
                );
                words.halign = egui::Align::Center;
                let words = painter.layout_job(words);
                let centre = toward(middle, turn, inner + (outer - inner) * 0.64);
                let top = centre - vec2(0.0, words.size().y * 0.5);
                painter.galley(top, words, text);
                let spot = Rect::from_center_size(centre, vec2(16.0, 16.0));
                ui.interact(spot, choice_id(at), Sense::hover());
            }
            let on_hub = response
                .hover_pos()
                .is_some_and(|at| at.distance(middle) <= HUB * scale);
            hub(painter, colors, middle, HUB * scale, on_hub);
            if let Some(at) = under {
                response
                    .clone()
                    .on_hover_text_at_pointer(Lighting::ALL[at].about());
            }
            response
        })
        .inner;
    // It lies over the character, which can still be turned.
    state.avatar_view.dragged(&wheel, column);
    if wheel.clicked()
        && let Some(at) = wheel.interact_pointer_pos()
        && let Some(at) = wedge_at(at - middle, scale)
    {
        state.avatar_view.lighting = Lighting::ALL[at];
    }
    if crate::avatar_menus::clicked_beside(ui, &[]) {
        state.avatar_view.lighting_open = false;
    }
}

#[cfg(test)]
#[path = "avatar_lighting_tests.rs"]
mod tests;
