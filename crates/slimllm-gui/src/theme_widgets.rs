//! Ready-made frames, text styles and buttons in the theme.

use super::*;

/// Frame of a side panel: panel color and even padding (the panel draws its own hairline).
pub fn panel_frame(ui: &egui::Ui) -> egui::Frame {
    egui::Frame::new()
        .fill(colors(ui).panel)
        .inner_margin(Margin::same(SP3 as i8))
}

/// Frame of the main area behind the feed.
pub fn canvas_frame(ui: &egui::Ui) -> egui::Frame {
    egui::Frame::new().fill(colors(ui).canvas)
}

/// A raised card: surface fill, hairline, rounded corners and a faint shadow.
pub fn card_frame(ui: &egui::Ui) -> egui::Frame {
    let p = colors(ui);
    egui::Frame::new()
        .fill(p.surface)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(RADIUS_MENU)
        .shadow(card_shadow(&p))
        .inner_margin(Margin::same(SP3 as i8))
}

/// Small, quiet secondary text.
pub fn muted(ui: &egui::Ui, text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text.into())
        .size(TEXT_SMALL)
        .color(colors(ui).muted)
}

/// A section heading in a panel: small semibold capitals in the secondary color.
pub fn section(ui: &egui::Ui, text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text.into())
        .font(semibold(TEXT_SMALL - 1.0))
        .extra_letter_spacing(0.6)
        .color(accent_label(&colors(ui)))
}

/// Section headings lean toward the accent: a hint of color that still reads as secondary.
pub(super) fn accent_label(p: &Palette) -> Color32 {
    p.muted.lerp_to_gamma(p.accent, 0.55)
}

/// A panel or window title.
pub fn title(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text.into()).font(semibold(TEXT_TITLE))
}

/// Text in the medium weight (emphasis without shouting).
pub fn strong(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text.into()).font(medium(TEXT_BODY))
}

/// The filled accent button for the one main action of a place (Send, Load, Save...).
pub fn primary_button(ui: &egui::Ui, text: impl Into<String>) -> egui::Button<'static> {
    let p = colors(ui);
    egui::Button::new(
        egui::RichText::new(text.into())
            .font(medium(TEXT_BODY))
            .color(p.accent_text),
    )
    .fill(p.accent)
    .stroke(Stroke::NONE)
}

/// A button whose action removes or discards something.
pub fn danger_button(ui: &egui::Ui, text: impl Into<String>) -> egui::Button<'static> {
    let p = colors(ui);
    egui::Button::new(
        egui::RichText::new(text.into())
            .font(medium(TEXT_BODY))
            .color(Color32::WHITE),
    )
    .fill(p.danger)
    .stroke(Stroke::NONE)
}
