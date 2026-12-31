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
pub fn primary_button(ui: &egui::Ui, text: impl Into<String>) -> Filled {
    let p = colors(ui);
    filled(text.into(), p.accent_text, p.accent)
}

/// A button whose action removes or discards something.
pub fn danger_button(ui: &egui::Ui, text: impl Into<String>) -> Filled {
    let p = colors(ui);
    filled(text.into(), Color32::WHITE, p.danger)
}

fn filled(text: String, ink: Color32, fill: Color32) -> Filled {
    let text = egui::RichText::new(text).font(medium(TEXT_BODY)).color(ink);
    let button = egui::Button::new(text).fill(fill).stroke(Stroke::NONE);
    Filled { button, fill }
}

/// A button with a color of its own, which egui would otherwise leave without the outline
/// under the pointer.
pub struct Filled {
    button: egui::Button<'static>,
    fill: Color32,
}

impl Filled {
    /// A button the theme leaves plain, so that a list of choices has one type.
    pub fn plain(button: egui::Button<'static>) -> Self {
        let fill = Color32::TRANSPARENT;
        Filled { button, fill }
    }

    pub fn corner_radius(mut self, radius: f32) -> Self {
        self.button = self.button.corner_radius(radius);
        self
    }

    pub fn min_size(mut self, size: egui::Vec2) -> Self {
        self.button = self.button.min_size(size);
        self
    }
}

impl egui::Widget for Filled {
    fn ui(self, ui: &mut egui::Ui) -> egui::Response {
        let response = ui.add(self.button);
        hover_outline(ui, &response, response.rect, Some(self.fill));
        response
    }
}

/// The blue outline around the button under the pointer. `on` is the button's own color,
/// where it has one: blue on blue would not show, so it gets a paler blue.
pub fn hover_outline(
    ui: &egui::Ui,
    response: &egui::Response,
    rect: egui::Rect,
    on: Option<Color32>,
) {
    if !response.hovered() || !response.enabled() {
        return;
    }
    let p = colors(ui);
    let color = if on == Some(p.accent) {
        p.accent.lerp_to_gamma(Color32::WHITE, 0.55)
    } else {
        ui.visuals().widgets.hovered.bg_stroke.color
    };
    ui.painter().rect_stroke(
        rect,
        ui.visuals().widgets.hovered.corner_radius,
        Stroke::new(1.0, color),
        egui::StrokeKind::Inside,
    );
}
