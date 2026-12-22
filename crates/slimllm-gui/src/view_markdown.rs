//! Draws a chat answer's Markdown (see [`crate::markdown`]) inside a bubble: real bold and
//! italics, inline code chips, headings, hanging-indent lists and quotes.

use eframe::egui::{self, Color32, FontFamily, FontId, Stroke, text::LayoutJob};

use crate::markdown::{Block, Style, blocks, spans};
use crate::theme;

/// Draws `text` (no fenced code; the feed handles those) in the current text color.
pub fn show(ui: &mut egui::Ui, text: &str) {
    let ink = ui
        .visuals()
        .override_text_color
        .unwrap_or_else(|| theme::colors(ui).text);
    let code_fill = if ink.r() > 200 && ink.g() > 200 && !ui.visuals().dark_mode {
        // White text on the blue bubble.
        Color32::from_black_alpha(40)
    } else if ui.visuals().dark_mode {
        Color32::from_white_alpha(18)
    } else {
        Color32::from_black_alpha(14)
    };
    let paint = Paint { ink, code_fill };
    ui.spacing_mut().item_spacing.y = 3.0;
    let mut previous_blank = true;
    for block in blocks(text) {
        match block {
            Block::Blank => {
                if !previous_blank {
                    ui.add_space(theme::SP1 + 2.0);
                }
                previous_blank = true;
                continue;
            }
            Block::Heading { level, text } => {
                if !previous_blank {
                    ui.add_space(theme::SP1);
                }
                let size = match level {
                    1 => theme::TEXT_TITLE + 1.0,
                    2 => theme::TEXT_TITLE - 1.0,
                    _ => theme::TEXT_BODY + 0.5,
                };
                line(ui, text, &paint, size, true);
            }
            Block::Text(text) => line(ui, text, &paint, theme::TEXT_BODY, false),
            Block::Bullet { depth, text } => item(ui, depth, "•", text, &paint),
            Block::Numbered {
                depth,
                number,
                text,
            } => item(ui, depth, &format!("{number}."), text, &paint),
            Block::Quote(text) => quote(ui, text, &paint),
            Block::Rule => {
                ui.add_space(theme::SP1);
                let width = ui.available_width();
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(width, 1.0), egui::Sense::hover());
                ui.painter().rect_filled(rect, 0.0, ink.gamma_multiply(0.2));
                ui.add_space(theme::SP1);
            }
        }
        previous_blank = false;
    }
}

struct Paint {
    ink: Color32,
    code_fill: Color32,
}

/// One wrapped line of styled text; `heading` draws it in semibold.
fn line(ui: &mut egui::Ui, text: &str, paint: &Paint, size: f32, heading: bool) {
    let job = layout(text, paint, size, heading, ui.available_width());
    ui.add(egui::Label::new(job).wrap());
}

/// A list item with a hanging indent: the marker in its own column, the text wrapping beside it.
fn item(ui: &mut egui::Ui, depth: u8, marker: &str, text: &str, paint: &Paint) {
    let indent = f32::from(depth) * theme::SP4;
    let marker_width = if marker == "•" { 14.0 } else { 22.0 };
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(indent + 2.0);
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(marker_width, theme::TEXT_BODY * 1.3),
            egui::Sense::hover(),
        );
        let font = if marker == "•" {
            FontId::proportional(theme::TEXT_BODY)
        } else {
            theme::medium(theme::TEXT_BODY)
        };
        ui.painter().text(
            rect.left_center(),
            egui::Align2::LEFT_CENTER,
            marker,
            font,
            paint.ink.gamma_multiply(0.75),
        );
        let width = ui.available_width();
        let job = layout(text, paint, theme::TEXT_BODY, false, width);
        ui.add(egui::Label::new(job).wrap());
    });
}

/// A quote: muted text after a thin vertical bar.
fn quote(ui: &mut egui::Ui, text: &str, paint: &Paint) {
    let muted = Paint {
        ink: paint.ink.gamma_multiply(0.75),
        code_fill: paint.code_fill,
    };
    let response = ui.horizontal_top(|ui| {
        ui.add_space(theme::SP3);
        let width = ui.available_width();
        let job = layout(text, &muted, theme::TEXT_BODY, false, width);
        ui.add(egui::Label::new(job).wrap());
    });
    let rect = response.response.rect;
    ui.painter().line_segment(
        [
            rect.left_top() + egui::vec2(3.0, 2.0),
            rect.left_bottom() + egui::vec2(3.0, -2.0),
        ],
        Stroke::new(2.5, paint.ink.gamma_multiply(0.3)),
    );
}

fn layout(text: &str, paint: &Paint, size: f32, heading: bool, width: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = width;
    for (run, style) in spans(text) {
        job.append(&run, 0.0, format(style, paint, size, heading));
    }
    job
}

fn format(style: Style, paint: &Paint, size: f32, heading: bool) -> egui::TextFormat {
    let family = if style.code {
        FontFamily::Monospace
    } else if heading || style.bold {
        crate::theme_fonts::semibold_family()
    } else {
        FontFamily::Proportional
    };
    let size = if style.code { size - 1.0 } else { size };
    egui::TextFormat {
        font_id: FontId::new(size, family),
        color: paint.ink,
        background: if style.code {
            paint.code_fill
        } else {
            Color32::TRANSPARENT
        },
        italics: style.italic,
        strikethrough: if style.strike {
            Stroke::new(1.0, paint.ink)
        } else {
            Stroke::NONE
        },
        ..Default::default()
    }
}
