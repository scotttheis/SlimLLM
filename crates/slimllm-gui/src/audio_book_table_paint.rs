//! Drawing helpers of the book table: the row card and the status badge.

use eframe::egui::{self, Color32, Rect};
use slimllm_audio::book::LineStatus;
use slimllm_audio::narrators::Narrator;

use crate::audio_book::AudioBookState;
use crate::theme;

/// A row is a soft rounded card: a faint wash of its narrator's color with a solid stripe
/// of that color on the left; selection tints it with the accent, hover lifts it slightly.
pub(crate) fn paint_row(
    ui: &egui::Ui,
    rect: Rect,
    book: &AudioBookState,
    line_id: &str,
    narrator: Option<&str>,
    choices: &[Narrator],
    hovered: bool,
) {
    let painter = ui.painter();
    let colors = theme::colors(ui);
    let card = rect.shrink2(egui::vec2(0.0, 2.0));
    let radius = f32::from(theme::RADIUS_CONTROL);
    let tint = narrator
        .and_then(|name| choices.iter().find(|item| item.name == name))
        .map(|choice| Color32::from_rgb(choice.color[0], choice.color[1], choice.color[2]));
    let selected = book.selection.contains(line_id);
    let mut fill = colors.surface;
    if let Some(tint) = tint {
        fill = fill.lerp_to_gamma(tint, if ui.visuals().dark_mode { 0.1 } else { 0.07 });
    }
    if selected {
        fill = fill.lerp_to_gamma(colors.accent, 0.14);
    } else if hovered || book.hovered_row.as_deref() == Some(line_id) {
        fill = fill.lerp_to_gamma(colors.pressed, 0.6);
    }
    painter.rect_filled(card, radius, fill);
    let outline = if selected {
        colors.accent.gamma_multiply(0.6)
    } else {
        colors.border
    };
    painter.rect_stroke(
        card,
        radius,
        egui::Stroke::new(1.0, outline),
        egui::StrokeKind::Inside,
    );
    if let Some(tint) = tint {
        let stripe = Rect::from_min_size(
            card.left_top() + egui::vec2(3.0, 8.0),
            egui::vec2(3.0, card.height() - 16.0),
        );
        painter.rect_filled(stripe, 1.5, tint);
    }
}

/// A small pill with a dot: the status word in its color on a faint wash of it.
pub(crate) fn status_badge(ui: &egui::Ui, cell: Rect, text: &str, color: Color32) -> Rect {
    let painter = ui.painter();
    let font = theme::medium(theme::TEXT_SMALL);
    let galley = painter.layout_no_wrap(text.to_owned(), font, color);
    let size = egui::vec2(galley.size().x + 26.0, 22.0).min(cell.size());
    let rect = Rect::from_center_size(egui::pos2(cell.center().x, cell.center().y), size);
    painter.rect_filled(rect, size.y / 2.0, color.gamma_multiply(0.13));
    painter.circle_filled(egui::pos2(rect.left() + 10.0, rect.center().y), 3.0, color);
    painter.galley(
        egui::pos2(rect.left() + 18.0, rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
    rect
}

pub(crate) fn status_display(
    status: LineStatus,
    colors: theme::Palette,
) -> (&'static str, Color32) {
    match status {
        LineStatus::None => ("None", colors.muted),
        LineStatus::Done => ("Done", colors.ok),
        LineStatus::Stale => ("Stale", colors.warn),
        LineStatus::Failed => ("Failed", colors.danger),
    }
}
