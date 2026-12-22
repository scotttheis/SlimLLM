//! One look for every dialog: a card on a soft dimmed backdrop, a semibold title, and a
//! right-aligned button row with the main action filled in blue (or red when it removes
//! something) on the far right.

use eframe::egui::{self, Button, Id, Margin, Response, Stroke};

use crate::theme;

/// A modal with the app's frame and backdrop.
pub fn modal(ctx: &egui::Context, id: Id) -> egui::Modal {
    let dark = ctx.theme() == egui::Theme::Dark;
    let p = theme::palette(dark);
    let frame = egui::Frame::new()
        .fill(p.surface)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(theme::RADIUS_WINDOW)
        .shadow(theme::shadow(&p, 48))
        .inner_margin(Margin::same(theme::SP6 as i8));
    let backdrop = if dark {
        egui::Color32::from_black_alpha(140)
    } else {
        egui::Color32::from_black_alpha(60)
    };
    egui::Modal::new(id).frame(frame).backdrop_color(backdrop)
}

/// A floating tool window with the app's header: the title on the left in semibold and a
/// round close button on the right, instead of egui's centered title bar and collapse arrow.
/// `configure` sets size and position; `open` becomes false when the close button is used.
pub fn window<R>(
    ctx: &egui::Context,
    title: &str,
    open: &mut bool,
    configure: impl FnOnce(egui::Window<'_>) -> egui::Window<'_>,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    let mut close = false;
    // Centered when it first opens (a window can still set its own position in `configure`).
    let window = egui::Window::new(title)
        .title_bar(false)
        .collapsible(false)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
        .open(open);
    let shown = configure(window).show(ctx, |ui| {
        ui.horizontal(|ui| {
            ui.label(theme::title(title));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if close_button(ui).clicked() {
                    close = true;
                }
            });
        });
        ui.add_space(theme::SP2);
        contents(ui)
    });
    if close {
        *open = false;
    }
    shown.and_then(|inner| inner.inner)
}

/// A round "x" button that fills on hover.
pub fn close_button(ui: &mut egui::Ui) -> Response {
    let size = egui::vec2(26.0, 26.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let colors = theme::colors(ui);
    let painter = ui.painter();
    if response.hovered() {
        painter.circle_filled(rect.center(), 13.0, colors.pressed);
    }
    let ink = if response.hovered() {
        colors.text
    } else {
        colors.muted
    };
    let r = 4.5;
    let c = rect.center();
    let stroke = Stroke::new(1.6, ink);
    painter.line_segment([c + egui::vec2(-r, -r), c + egui::vec2(r, r)], stroke);
    painter.line_segment([c + egui::vec2(-r, r), c + egui::vec2(r, -r)], stroke);
    response
        .on_hover_text("Close")
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The dialog title.
pub fn heading(ui: &mut egui::Ui, text: &str) -> Response {
    let response = ui.label(theme::title(text).size(theme::TEXT_TITLE + 1.0));
    ui.add_space(theme::SP1);
    response
}

/// What kind of button a dialog action is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The main action: filled accent.
    Primary,
    /// Removes or discards something: filled red.
    Danger,
    /// Everything else (Cancel, secondary choices).
    Plain,
}

/// A row of buttons aligned to the right edge. `buttons` is given left to right; the
/// returned responses are in the same order.
pub fn buttons(ui: &mut egui::Ui, buttons: &[(&str, Kind)]) -> Vec<Response> {
    ui.add_space(theme::SP3);
    let mut responses = Vec::with_capacity(buttons.len());
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = theme::SP2;
        for (label, kind) in buttons.iter().rev() {
            let button = match kind {
                Kind::Primary => theme::primary_button(ui, *label),
                Kind::Danger => theme::danger_button(ui, *label),
                Kind::Plain => Button::new(*label),
            };
            responses.push(ui.add(button.min_size(egui::vec2(84.0, theme::CONTROL_HEIGHT + 2.0))));
        }
    });
    responses.reverse();
    responses
}
