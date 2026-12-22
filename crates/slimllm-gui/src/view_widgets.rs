//! Small shared widgets drawn with the painter so they look the same everywhere: the
//! segmented Chat | Audio switch, the top-bar tabs, and the notice banner.

use eframe::egui::{self, Align2, Rect, Response, Sense, Stroke, vec2};

use crate::theme;

const SEGMENT_HEIGHT: f32 = 30.0;

/// Id of the top bar's right sidebar button, the same on every tab.
pub(crate) fn side_toggle_id() -> egui::Id {
    egui::Id::unique("side-toggle")
}

/// The open / close sidebar icon at the right end of the top bar: a window whose right part
/// is filled while the right bar is shown. A click flips `shown`.
pub(crate) fn side_toggle(ui: &mut egui::Ui, shown: &mut bool) -> Response {
    let colors = theme::colors(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(32.0, SEGMENT_HEIGHT), Sense::hover());
    let response = ui.interact(rect, side_toggle_id(), Sense::click());
    let hint = if *shown {
        "Hide right bar"
    } else {
        "Show right bar"
    };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, hint));
    let painter = ui.painter();
    if response.hovered() {
        painter.rect_filled(rect, theme::RADIUS_CONTROL, colors.hover);
    }
    let ink = if response.hovered() {
        colors.text
    } else {
        colors.muted
    };
    let frame = Rect::from_center_size(rect.center(), vec2(18.0, 14.0));
    let split = frame.right() - 6.0;
    if *shown {
        let pane = Rect::from_min_max(egui::pos2(split, frame.top()), frame.max);
        painter.rect_filled(pane, 2.0, ink);
    }
    let stroke = Stroke::new(1.5, ink);
    painter.rect_stroke(frame, 3.0, stroke, egui::StrokeKind::Inside);
    painter.vline(split, frame.y_range(), stroke);
    if response.clicked() {
        *shown = !*shown;
    }
    response
        .on_hover_text(hint)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A segmented control: one rounded track with the chosen segment raised on it. Returns one
/// response per option, in order.
pub fn segmented(ui: &mut egui::Ui, options: &[(&str, bool)]) -> Vec<Response> {
    segmented_padded(ui, options, theme::SP4)
}

/// [`segmented`] with `side` points left and right of each label.
fn segmented_padded(ui: &mut egui::Ui, options: &[(&str, bool)], side: f32) -> Vec<Response> {
    let colors = theme::colors(ui);
    let font = theme::medium(theme::TEXT_BODY - 1.0);
    let widths: Vec<f32> = options
        .iter()
        .map(|(label, _)| {
            let galley =
                ui.painter()
                    .layout_no_wrap((*label).to_owned(), font.clone(), colors.text);
            galley.size().x + 2.0 * side
        })
        .collect();
    let pad = 3.0;
    let total = widths.iter().sum::<f32>() + 2.0 * pad;
    let (track, _) = ui.allocate_exact_size(vec2(total, SEGMENT_HEIGHT), Sense::hover());
    let radius = f32::from(theme::RADIUS_CONTROL) + 1.0;
    ui.painter().rect_filled(track, radius, colors.pressed);
    let mut x = track.left() + pad;
    let mut responses = Vec::with_capacity(options.len());
    for (at, ((label, chosen), width)) in options.iter().zip(widths).enumerate() {
        let rect = Rect::from_min_size(
            egui::pos2(x, track.top() + pad),
            vec2(width, SEGMENT_HEIGHT - 2.0 * pad),
        );
        x += width;
        let response = ui.interact(
            rect,
            ui.scope_id().with(("segment", at, *label)),
            Sense::click(),
        );
        let painter = ui.painter();
        let (fill, ink) = segment_colors(*chosen, response.hovered(), &colors);
        if *chosen {
            painter.add(theme::accent_glow(&colors, 0.35).as_shape(rect, radius - 2.0));
        }
        if let Some(fill) = fill {
            painter.rect_filled(rect, radius - 2.0, fill);
        }
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            *label,
            font.clone(),
            ink,
        );
        responses.push(response.on_hover_cursor(egui::CursorIcon::PointingHand));
    }
    responses
}

/// Fill (none when plain) and label color of one segment: the chosen one is the app's blue.
pub(crate) fn segment_colors(
    chosen: bool,
    hovered: bool,
    colors: &theme::Palette,
) -> (Option<egui::Color32>, egui::Color32) {
    if chosen {
        (Some(colors.accent), colors.accent_text)
    } else if hovered {
        (Some(colors.hover.gamma_multiply(0.6)), colors.text)
    } else {
        (None, colors.muted)
    }
}

#[cfg(test)]
mod segment_tests {
    use super::*;

    #[test]
    fn chosen_segment_paints_accent() {
        for p in [theme::palette(true), theme::palette(false)] {
            let (fill, ink) = segment_colors(true, false, &p);
            assert_eq!(fill, Some(p.accent));
            assert_eq!(ink, p.accent_text);
            assert_eq!(segment_colors(false, false, &p), (None, p.muted));
        }
    }
}

/// An on/off switch with its label on the right, for settings that take effect at once.
pub struct Toggle<'a> {
    on: &'a mut bool,
    label: &'a str,
}

impl<'a> Toggle<'a> {
    pub fn new(on: &'a mut bool, label: &'a str) -> Self {
        Self { on, label }
    }
}

impl egui::Widget for Toggle<'_> {
    fn ui(self, ui: &mut egui::Ui) -> Response {
        let colors = theme::colors(ui);
        let font = egui::FontId::proportional(theme::TEXT_BODY);
        let track = vec2(34.0, 20.0);
        let gap = if self.label.is_empty() {
            0.0
        } else {
            theme::SP2
        };
        let label_width = (ui.available_width() - track.x - gap).max(1.0);
        let galley = ui
            .painter()
            .layout(self.label.to_owned(), font, colors.text, label_width);
        let size = vec2(
            track.x + gap + galley.size().x,
            track.y.max(galley.size().y) + 4.0,
        );
        let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
        if response.clicked() {
            *self.on = !*self.on;
            response.mark_changed();
        }
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Switch, ui.is_enabled(), *self.on, self.label)
        });
        let how_on =
            ui.ctx()
                .animate_bool_with_time(response.id.with("toggle"), *self.on, theme::ANIM);
        let enabled = ui.is_enabled();
        let track_rect = Rect::from_min_size(
            egui::pos2(rect.left(), rect.center().y - track.y / 2.0),
            track,
        );
        let off_fill = colors.border_strong;
        let mut fill = off_fill.lerp_to_gamma(colors.accent, how_on);
        if !enabled {
            fill = fill.gamma_multiply(0.45);
        }
        let painter = ui.painter();
        painter.rect_filled(track_rect, track.y / 2.0, fill);
        let knob_x = egui::lerp(
            (track_rect.left() + track.y / 2.0)..=(track_rect.right() - track.y / 2.0),
            how_on,
        );
        let knob = egui::pos2(knob_x, track_rect.center().y);
        painter.circle_filled(
            knob + vec2(0.0, 0.8),
            track.y / 2.0 - 1.5,
            colors.shadow.gamma_multiply(0.6),
        );
        painter.circle_filled(knob, track.y / 2.0 - 2.0, egui::Color32::WHITE);
        let ink = if enabled { colors.text } else { colors.muted };
        painter.galley(
            egui::pos2(
                track_rect.right() + gap,
                rect.center().y - galley.size().y / 2.0,
            ),
            galley,
            ink,
        );
        if enabled {
            response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
        response
    }
}

/// The bottom line of every right pane: the Light | Dark switch and, at the far right, the
/// "Default" button. True when that button was clicked. In a narrow pane both get less
/// padding, so they stay on one line.
pub fn theme_row(ui: &mut egui::Ui) -> bool {
    let text_width = |ui: &egui::Ui, text: &str| {
        let font = theme::medium(theme::TEXT_BODY);
        let color = ui.visuals().text_color();
        let galley = ui.painter().layout_no_wrap(text.to_owned(), font, color);
        galley.size().x
    };
    let text: f32 = ["Light", "Dark", DEFAULT_LABEL]
        .iter()
        .map(|label| text_width(ui, label))
        .sum();
    // Six sides of padding share what the text, the switch's track and the gap leave.
    let gap = theme::SP1;
    let side = ((ui.available_width() - text - 6.0 - gap) / 6.0).clamp(2.0, theme::SP3);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        // The switch keeps its roomier look while there is space for it.
        theme_switch(ui, if side < theme::SP3 { side } else { theme::SP4 });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().button_padding.x = side;
            default_button(ui).clicked()
        })
        .inner
    })
    .inner
}

const DEFAULT_LABEL: &str = "Default";

pub(crate) fn default_button_id() -> egui::Id {
    egui::Id::unique("pane-default")
}

/// Puts the open tab's panes back to their default widths.
pub fn default_button(ui: &mut egui::Ui) -> Response {
    let response = ui
        .add(egui::Button::new(DEFAULT_LABEL).min_size(vec2(0.0, SEGMENT_HEIGHT)))
        .on_hover_text("Put this tab's panes back to their default widths");
    ui.interact(response.rect, default_button_id(), Sense::hover());
    response
}

/// The Light | Dark switch.
fn theme_switch(ui: &mut egui::Ui, side: f32) {
    let dark = ui.visuals().dark_mode;
    let clicked = segmented_padded(ui, &[("Light", !dark), ("Dark", dark)], side);
    if clicked[0].clicked() {
        ui.ctx().set_theme(egui::ThemePreference::Light);
    }
    if clicked[1].clicked() {
        ui.ctx().set_theme(egui::ThemePreference::Dark);
    }
}

/// A top-bar tab: medium-weight text, the open tab in the accent on a faint accent pill.
pub fn tab(ui: &mut egui::Ui, label: &str, open: bool) -> Response {
    let colors = theme::colors(ui);
    let font = theme::medium(theme::TEXT_BODY);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), colors.text);
    let size = vec2(
        (galley.size().x + 2.0 * theme::SP3).max(56.0),
        SEGMENT_HEIGHT,
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let hover =
        ui.ctx()
            .animate_bool_with_time(response.id.with("hover"), response.hovered(), theme::ANIM);
    let painter = ui.painter();
    let radius = f32::from(theme::RADIUS_CONTROL);
    let opened = ui
        .ctx()
        .animate_bool_with_time(response.id.with("open"), open, theme::ANIM);
    if opened > 0.0 {
        painter.rect_filled(
            rect,
            radius,
            theme::selected_fill(ui, false).gamma_multiply(opened),
        );
    }
    if !open && hover > 0.0 {
        painter.rect_filled(rect, radius, colors.hover.gamma_multiply(hover));
    }
    if opened > 0.0 {
        // The open tab's indicator: a short accent bar along its bottom edge.
        let width = (rect.width() - 2.0 * theme::SP3) * opened;
        let bar = Rect::from_center_size(
            egui::pos2(rect.center().x, rect.bottom() - 1.5),
            vec2(width.max(0.0), 3.0),
        );
        painter.rect_filled(bar, 1.5, colors.accent);
    }
    let ink = if open {
        colors.accent
    } else if response.hovered() {
        colors.text
    } else {
        colors.text.lerp_to_gamma(colors.muted, 0.35)
    };
    painter.text(rect.center(), Align2::CENTER_CENTER, label, font, ink);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A thin vertical divider between groups in a bar.
pub fn bar_divider(ui: &mut egui::Ui) {
    let colors = theme::colors(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(theme::SP3, SEGMENT_HEIGHT), Sense::hover());
    let x = rect.center().x;
    ui.painter().line_segment(
        [
            egui::pos2(x, rect.top() + 6.0),
            egui::pos2(x, rect.bottom() - 6.0),
        ],
        Stroke::new(1.0, colors.border),
    );
}

/// What a notice banner warns about.
#[derive(Clone, Copy)]
pub enum Tone {
    Warn,
    Danger,
}

/// A rounded notice card tinted by `tone`, with a colored stripe on its left edge.
pub fn notice(ui: &mut egui::Ui, tone: Tone, contents: impl FnOnce(&mut egui::Ui)) -> Response {
    let colors = theme::colors(ui);
    let color = match tone {
        Tone::Warn => colors.warn,
        Tone::Danger => colors.danger,
    };
    let inner = egui::Frame::new()
        .fill(colors.surface.lerp_to_gamma(color, 0.08))
        .stroke(Stroke::new(1.0, color.gamma_multiply(0.35)))
        .corner_radius(theme::RADIUS_MENU)
        .inner_margin(egui::Margin {
            left: (theme::SP4 + 2.0) as i8,
            right: theme::SP3 as i8,
            top: theme::SP2 as i8 + 2,
            bottom: theme::SP2 as i8 + 2,
        })
        .show(ui, contents);
    let rect = inner.response.rect;
    let stripe = Rect::from_min_size(
        rect.left_top() + vec2(6.0, 8.0),
        vec2(3.0, (rect.height() - 16.0).max(4.0)),
    );
    ui.painter().rect_filled(stripe, 1.5, color);
    inner.response
}

/// A button that is the next step: the message box's accent outline and soft glow, fading in
/// and out as `next` changes. Load and Unload in Chat and Audio use it.
pub fn next_step_button(
    ui: &mut egui::Ui,
    enabled: bool,
    next: bool,
    text: &str,
    size: egui::Vec2,
    id: egui::Id,
) -> Response {
    let colors = theme::colors(ui);
    let t = ui
        .ctx()
        .animate_bool_with_time(id.with("next-step"), next && enabled, theme::ANIM);
    // The glow goes under the button, so its place is kept before the button is drawn.
    let glow = ui.painter().add(egui::Shape::Noop);
    let mut button = egui::Button::new(text).min_size(size);
    if t > 0.0 {
        let outline = colors
            .border
            .lerp_to_gamma(colors.accent.gamma_multiply(0.85), t);
        button = button.stroke(Stroke::new(1.0 + 0.5 * t, outline));
    }
    let response = ui.add_enabled(enabled, button);
    if t > 0.0 {
        let shadow = egui::epaint::Shadow {
            offset: [0, 2],
            blur: 12,
            spread: 0,
            color: colors.accent.gamma_multiply(0.30 * t),
        };
        let radius = ui.visuals().widgets.inactive.corner_radius;
        ui.painter()
            .set(glow, shadow.as_shape(response.rect, radius));
    }
    response
}
