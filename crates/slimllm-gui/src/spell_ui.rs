//! Spell checking in the chat boxes (user requests 2026-12-01 and 2026-12-13): misspelled
//! words get a red wavy underline; right-click one for suggestions or "Add to dictionary"
//! (the menu itself is `edit_menu`).
//! The checker is `slimllm_core::spell`; it loads in the background when the app opens, and
//! until it is ready the boxes work as plain text boxes.

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use eframe::egui::{self, Pos2, Shape, Stroke, TextEdit, text::CCursor};
use slimllm_core::spell::{Misspelling, Speller};

use crate::edit_menu::Spell;
use crate::theme;

/// Suggestions shown in the right-click menu.
const MAX_SUGGESTIONS: usize = 6;

/// The shared checker; cheap to clone.
#[derive(Clone, Default)]
pub struct Spelling {
    speller: Arc<OnceLock<Speller>>,
}

impl Spelling {
    /// Starts loading the dictionary and the user's words on a background thread.
    pub fn load_in_background(user_file: PathBuf, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let spelling = Self::default();
        let slot = Arc::clone(&spelling.speller);
        let spawned = std::thread::Builder::new()
            .name("slimllm-spelling".into())
            .spawn(move || {
                let _ = slot.set(Speller::system(Some(&user_file)));
                wake();
            });
        if let Err(error) = spawned {
            tracing::error!(%error, "could not start the spell checker");
        }
        spelling
    }

    /// A checker that is ready at once (tests).
    #[cfg(test)]
    pub fn ready(speller: Speller) -> Self {
        let spelling = Self::default();
        let _ = spelling.speller.set(speller);
        spelling
    }

    pub fn get(&self) -> Option<&Speller> {
        self.speller.get()
    }
}

/// The word under the right-click and what to offer for it.
#[derive(Clone)]
struct Target {
    word: Misspelling,
    suggestions: Vec<String>,
}

/// Shows a multi-line text box built by `build` with spell checking on top.
pub(crate) fn text_edit(
    ui: &mut egui::Ui,
    text: &mut String,
    spelling: &Spelling,
    build: impl FnOnce(TextEdit<'_>) -> TextEdit<'_>,
) -> egui::Response {
    let output = build(TextEdit::multiline(text)).show(ui);
    let response = output.response.response.clone();
    scroll_with_drag(ui, &response);
    crate::edit_menu::keep_selection(ui, &output);
    let Some(speller) = spelling.get() else {
        crate::edit_menu::show(&response, text, None);
        return response;
    };
    let wrong = speller.check(text);
    let clip = output.text_clip_rect.intersect(ui.clip_rect());
    let painter = ui.painter().with_clip_rect(clip);
    let color = theme::colors(ui).danger;
    for word in &wrong {
        underline(
            &painter,
            &output.galley,
            output.galley_pos,
            text,
            word,
            color,
        );
    }

    let menu_id = response.id.with("spelling-menu");
    if response.secondary_clicked() {
        let target = response.interact_pointer_pos().and_then(|pos| {
            let at: usize = output
                .galley
                .cursor_from_pos(pos - output.galley_pos)
                .index
                .into();
            let byte = byte_of_char(text, at);
            wrong
                .iter()
                .find(|w| w.start <= byte && byte <= w.end)
                .map(|w| Target {
                    word: w.clone(),
                    suggestions: speller.suggest(&w.word, MAX_SUGGESTIONS),
                })
        });
        ui.data_mut(|d| match target {
            Some(target) => {
                d.insert_temp(menu_id, target);
            }
            None => d.remove::<Target>(menu_id),
        });
    }
    let target = ui.data(|d| d.get_temp::<Target>(menu_id));
    let suggestions = target.as_ref().map(|t| t.suggestions.as_slice());
    let (chosen, open) = crate::edit_menu::show(&response, text, suggestions);
    if let Some(target) = &target {
        match chosen {
            Some(Spell::Replace(new)) => {
                replace(text, &target.word, &new);
            }
            // Error-level lines go to errors.log (session 55).
            Some(Spell::Add) => {
                if let Err(error) = speller.add_word(&target.word.word) {
                    tracing::error!(%error, "could not add a word to the dictionary");
                }
            }
            None => {}
        }
        if !open && !response.secondary_clicked() {
            ui.data_mut(|d| d.remove::<Target>(menu_id));
        }
    }
    response
}

/// Dragging a selection past the top or bottom of the view scrolls the surrounding scroll
/// area, faster the further out the pointer is. egui alone stops once the pointer rests.
fn scroll_with_drag(ui: &egui::Ui, response: &egui::Response) {
    if !response.dragged_by(egui::PointerButton::Primary) {
        return;
    }
    let Some(pointer) = ui.ctx().pointer_interact_pos() else {
        return;
    };
    let view = ui.clip_rect();
    let past = (pointer.y - view.bottom()).max(0.0) + (pointer.y - view.top()).min(0.0);
    if past != 0.0 {
        let step = past.abs().clamp(6.0, 60.0) * 0.4;
        ui.scroll_with_delta(egui::vec2(0.0, -past.signum() * step));
        ui.ctx().request_repaint();
    }
}

/// Swaps the misspelled word for `new`, unless the text changed under the menu.
pub(crate) fn replace(text: &mut String, word: &Misspelling, new: &str) -> bool {
    if text.get(word.start..word.end) != Some(word.word.as_str()) {
        return false;
    }
    text.replace_range(word.start..word.end, new);
    true
}

fn byte_of_char(text: &str, chars: usize) -> usize {
    text.char_indices()
        .nth(chars)
        .map_or(text.len(), |(i, _)| i)
}

/// A red wave under one word, split per row if the word wraps.
fn underline(
    painter: &egui::Painter,
    galley: &egui::Galley,
    origin: Pos2,
    text: &str,
    word: &Misspelling,
    color: egui::Color32,
) {
    let first = text[..word.start].chars().count();
    let count = word.word.chars().count();
    let mut row: Option<(f32, f32, f32)> = None; // (y, x_from, x_to)
    for k in first..first + count {
        let here = galley.pos_from_cursor(CCursor::new(k));
        let next = galley.pos_from_cursor(CCursor::new(k + 1));
        let right = if (next.min.y - here.min.y).abs() < 0.5 {
            next.min.x
        } else {
            here.min.x + here.height() * 0.5
        };
        match &mut row {
            Some((y, _, to)) if (*y - here.max.y).abs() < 0.5 => *to = right,
            _ => {
                if let Some((y, from, to)) = row.take() {
                    wave(painter, origin, y, from, to, color);
                }
                row = Some((here.max.y, here.min.x, right));
            }
        }
    }
    if let Some((y, from, to)) = row {
        wave(painter, origin, y, from, to, color);
    }
}

fn wave(painter: &egui::Painter, origin: Pos2, y: f32, from: f32, to: f32, color: egui::Color32) {
    const STEP: f32 = 2.0;
    const HEIGHT: f32 = 2.0;
    let mut points = Vec::new();
    let mut x = from;
    let mut up = true;
    while x <= to {
        let dy = if up { -HEIGHT } else { 0.0 };
        points.push(origin + egui::vec2(x, y - 1.0 + dy));
        x += STEP;
        up = !up;
    }
    if points.len() >= 2 {
        painter.add(Shape::line(points, Stroke::new(1.0, color)));
    }
}

#[cfg(test)]
#[path = "spell_ui_tests.rs"]
mod tests;
