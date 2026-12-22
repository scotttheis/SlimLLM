//! The virtualized book table. Only the visible rows get widgets each frame.

use std::collections::HashSet;

use eframe::egui::{self, Align, Button, Layout, Rect, Sense, TextEdit, UiBuilder};
use slimllm_audio::narrators::Narrator;

use crate::audio_book::{AudioBookState, BookClick};
pub(crate) use crate::audio_book_table_ids::{
    clear_generated_id, clear_lines_id, clear_narrator_id, generating_spinner_id, line_number_id,
    narrator_dropdown_id, narrator_option_id, regen_id, row_surface_id, scroll_area_id,
    select_all_id, status_id, text_edit_id,
};
use crate::audio_book_table_paint::{paint_row, status_badge, status_display};
use crate::audio_guard::{GuardedOperation, blocked_reason};
use crate::state::{Action, GuiState};
use crate::theme;

pub const ROW_HEIGHT: f32 = 64.0;
const LINE_WIDTH: f32 = 60.0;
/// The words "Select All" and "Clear Lines" in the interface font.
const HEADER_LABELS: f32 = 136.0;
const NARRATOR_WIDTH: f32 = 164.0;
const STATUS_WIDTH: f32 = 120.0;
const REGEN_WIDTH: f32 = 88.0;
const CELL_GAP: f32 = 4.0;
const SPINNER_ROOM: f32 = 24.0;

struct RowActionContext<'a> {
    regen_enabled: bool,
    regen_blocked: &'static str,
    narrator_blocked: Option<&'static str>,
    default_voice_available: bool,
    changed_line_ids: &'a HashSet<String>,
    /// The line being generated now: its row shows a spinner.
    generating_line: Option<&'a str>,
    regenerate_line: &'a mut Option<String>,
}

/// Draws column controls and the virtualized list.
pub fn show(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    select_all_shortcut(ui, &mut state.audio.book);
    draw_header(ui, state);
    let mut hovered = None;
    let mut regenerate_line = None;
    let regen_blocked = regen_blocked_reason(state);
    let regen_enabled = regen_blocked.is_none();
    let narrator_blocked = blocked_reason(&state.audio, GuardedOperation::ChangeLineNarrator);
    let choices = state
        .audio
        .narrators
        .visible()
        .into_iter()
        .cloned()
        .collect::<Vec<_>>();
    let changed_line_ids = state.audio.words.changed_line_ids.clone();
    let generating_line = state.audio.generation.generating_line.as_deref();
    let book = &mut state.audio.book;
    let scroll_offset = book.scroll_offset_y;
    let line_count = book.rows.len();
    let output = egui::ScrollArea::vertical()
        .id_salt(scroll_area_id())
        .auto_shrink([false, false])
        .vertical_scroll_offset(scroll_offset)
        .show_rows(ui, ROW_HEIGHT, line_count, |ui, visible| {
            for index in visible.clone() {
                let line_id = book.rows[index].line_id.clone();
                let (row_rect, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), ROW_HEIGHT),
                    Sense::hover(),
                );
                let row_surface = ui.interact(row_rect, row_surface_id(&line_id), Sense::click());
                if row_surface.clicked() {
                    select_row_on_click(ui, book, &line_id);
                }
                let narrator = book.rows[index].narrator.as_deref();
                let is_hovered = ui
                    .input(|input| input.pointer.hover_pos())
                    .is_some_and(|position| row_rect.contains(position));
                paint_row(ui, row_rect, book, &line_id, narrator, &choices, is_hovered);
                if is_hovered {
                    hovered = Some(line_id.clone());
                }
                draw_row(
                    ui,
                    row_rect,
                    index,
                    &line_id,
                    book,
                    &choices,
                    RowActionContext {
                        regen_enabled,
                        regen_blocked: regen_blocked.map_or("", |reason| reason),
                        narrator_blocked,
                        default_voice_available: !state.audio.narrators.presets.is_empty(),
                        changed_line_ids: &changed_line_ids,
                        generating_line,
                        regenerate_line: &mut regenerate_line,
                    },
                );
            }
            visible
        });
    book.scroll_offset_y = output.state.unclamped_offset().y;
    book.last_visible_range = output.inner.clone();
    book.last_visible_rows = output.inner.len();
    book.set_hovered_row(hovered);
    ui.interact(output.inner_rect, scroll_area_id(), Sense::hover());
    if let Some(line_id) = regenerate_line
        && let Some(action) = state.audio.request_regenerate_line(&line_id)
    {
        actions.push(action);
    }
}

/// Ctrl+A (Cmd+A on a Mac) selects every line, also while the cursor is in a line's text.
/// Other text boxes keep it for their own text.
fn select_all_shortcut(ui: &egui::Ui, book: &mut AudioBookState) {
    let focused = ui.memory(|memory| memory.focused());
    let line = focused.filter(|id| {
        book.rows
            .iter()
            .any(|row| text_edit_id(&row.line_id) == *id)
    });
    if focused.is_some() && line.is_none() {
        return;
    }
    if ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::A)) {
        if let Some(id) = line {
            ui.memory_mut(|memory| memory.surrender_focus(id));
        }
        book.select_all();
    }
}

fn regen_blocked_reason(state: &GuiState) -> Option<&'static str> {
    if state.audio.loaded_model.is_none() {
        Some("Load an Audio model first")
    } else if state.audio.book.session.is_none() {
        Some("Open a book first")
    } else if state.audio.busy {
        Some("Wait for the current Audio operation")
    } else if state.audio.generating {
        Some("Wait for generation to finish")
    } else if state.audio.generation.exporting() {
        Some("Wait for export to finish")
    } else {
        None
    }
}

fn draw_header(ui: &mut egui::Ui, state: &mut GuiState) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = CELL_GAP;
        // Two buttons over the line and text columns; the word "Text" gets what is left.
        let text_width = (ui.available_width()
            - LINE_WIDTH
            - NARRATOR_WIDTH
            - STATUS_WIDTH
            - REGEN_WIDTH
            - CELL_GAP * 4.0)
            .max(80.0);
        let room = LINE_WIDTH + CELL_GAP + text_width;
        // A button never gets narrower than its label, and one wider than its columns would
        // stretch the whole table past the pane, so a narrow window gets tighter buttons.
        let padding = ((room - CELL_GAP - HEADER_LABELS) / 4.0).clamp(1.0, 12.0);
        let start = ui.cursor().left();
        ui.spacing_mut().button_padding.x = padding;
        let select_all = ui.add(Button::new("Select All").min_size(egui::vec2(0.0, 30.0)));
        ui.interact(select_all.rect, select_all_id(), Sense::hover());
        if select_all.clicked() {
            state.audio.book.select_all();
        }
        let clear_lines = ui.add(Button::new("Clear Lines").min_size(egui::vec2(0.0, 30.0)));
        ui.interact(clear_lines.rect, clear_lines_id(), Sense::hover());
        if clear_lines.clicked() {
            state.audio.request_clear_lines();
        }

        ui.spacing_mut().button_padding.x = 4.0;
        let label = start + room - ui.cursor().left();
        if label >= 40.0 {
            ui.add_sized([label, 30.0], egui::Label::new("Text"));
        } else {
            ui.add_space(label.max(0.0));
        }

        let clear_narrator = ui.add_sized([NARRATOR_WIDTH, 30.0], Button::new("Clear Narrator"));
        ui.interact(clear_narrator.rect, clear_narrator_id(), Sense::hover());
        if clear_narrator.clicked()
            && let Err(error) = state.audio.clear_line_narrators()
        {
            state.audio.book.message = Some(error);
        }

        let clear_generated = ui.add_sized([STATUS_WIDTH, 30.0], Button::new("Clear Generated"));
        ui.interact(clear_generated.rect, clear_generated_id(), Sense::hover());
        if clear_generated.clicked()
            && let Err(error) = state.audio.clear_generated()
        {
            state.audio.book.message = Some(error);
        }
        ui.add_sized([REGEN_WIDTH, 30.0], egui::Label::new(""));
    });
}

fn draw_row(
    ui: &mut egui::Ui,
    row_rect: Rect,
    row_index: usize,
    line_id: &str,
    book: &mut AudioBookState,
    choices: &[Narrator],
    row_actions: RowActionContext<'_>,
) {
    let mut row_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(row_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    row_ui.spacing_mut().item_spacing.x = CELL_GAP;

    let line_rect = cell_rect(row_rect, 0.0, LINE_WIDTH);
    let number_rect = content_rect(line_rect);
    let number_response = row_ui.interact(number_rect, line_number_id(line_id), Sense::click());
    row_ui.painter().text(
        number_rect.center(),
        egui::Align2::CENTER_CENTER,
        (row_index + 1).to_string(),
        egui::TextStyle::Body.resolve(row_ui.style()),
        theme::colors(&row_ui).muted,
    );
    if number_response.clicked() {
        select_row_on_click(&row_ui, book, line_id);
    }

    let text_width = (row_rect.width()
        - LINE_WIDTH
        - NARRATOR_WIDTH
        - STATUS_WIDTH
        - REGEN_WIDTH
        - CELL_GAP * 3.0)
        .max(80.0);
    let text_rect = content_rect(cell_rect(row_rect, LINE_WIDTH + CELL_GAP, text_width));
    let mut text = book.rows[row_index].text.clone();
    let editor = TextEdit::multiline(&mut text)
        .id(text_edit_id(line_id))
        .desired_rows(2);
    // A text click selects its line unless the user already selected multiple lines.
    // Rows have a fixed height, so a longer line scrolls inside its own cell.
    let mut text_ui = row_ui.new_child(UiBuilder::new().max_rect(text_rect));
    text_ui.shrink_clip_rect(text_rect);
    let response = egui::ScrollArea::vertical()
        .id_salt(("audio-book-text", line_id))
        .max_height(text_rect.height())
        .min_scrolled_height(text_rect.height())
        .auto_shrink([false, false])
        .show(&mut text_ui, |ui| {
            ui.add(
                editor
                    .desired_width(f32::INFINITY)
                    .min_size(egui::vec2(0.0, text_rect.height())),
            )
        })
        .inner;
    if response.clicked() && book.selection.len() <= 1 {
        select_row_on_click(&row_ui, book, line_id);
    }
    if response.changed()
        && let Err(error) = book.edit_line_text(line_id, &text)
    {
        book.message = Some(error);
    }

    let narrator_rect = content_rect(cell_rect(
        row_rect,
        LINE_WIDTH + CELL_GAP * 2.0 + text_width,
        NARRATOR_WIDTH,
    ));
    let current = book.rows[row_index].narrator.clone();
    let selected_text = match current.as_deref() {
        None if row_actions.default_voice_available => "Default".to_owned(),
        None => "Choose narrator".to_owned(),
        Some(name) => name.to_owned(),
    };
    let mut narrator_ui = row_ui.new_child(
        UiBuilder::new()
            .max_rect(narrator_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    let menu = egui::ComboBox::from_id_salt(("audio-book-narrator-menu", line_id))
        .selected_text(selected_text)
        // A long name ends in "…" inside the column; the spinner needs the space after it.
        .width(narrator_rect.width() - SPINNER_ROOM)
        .truncate()
        .show_ui(&mut narrator_ui, |ui| {
            let default_label = if row_actions.default_voice_available {
                "Default"
            } else {
                "No narrator"
            };
            let default = ui.add_enabled(
                row_actions.narrator_blocked.is_none() && row_actions.default_voice_available,
                Button::selectable(current.is_none(), default_label),
            );
            ui.interact(
                default.rect,
                narrator_option_id(line_id, default_label),
                Sense::hover(),
            );
            let mut picked = default.clicked().then_some(None);
            for choice in choices {
                let chosen = current.as_deref() == Some(choice.name.as_str());
                let option = ui.add_enabled(
                    row_actions.narrator_blocked.is_none(),
                    Button::selectable(chosen, &choice.name),
                );
                ui.interact(
                    option.rect,
                    narrator_option_id(line_id, &choice.name),
                    Sense::hover(),
                );
                if option.clicked() {
                    picked = Some(Some(choice.name.clone()));
                }
            }
            picked
        });
    narrator_ui.interact(
        menu.response.rect,
        narrator_dropdown_id(line_id),
        Sense::hover(),
    );
    if let Some(Some(narrator)) = menu.inner {
        if let Some(reason) = row_actions.narrator_blocked {
            book.message = Some(reason.into());
        } else if let Err(error) = book.pick_narrator(line_id, narrator) {
            book.message = Some(error);
        }
    }

    let status_rect = content_rect(cell_rect(
        row_rect,
        LINE_WIDTH + CELL_GAP * 2.0 + text_width + NARRATOR_WIDTH + CELL_GAP,
        STATUS_WIDTH,
    ));
    let status = book.rows[row_index].status;
    let (label, color) = status_display(status, theme::colors(&row_ui));
    let changed = row_actions.changed_line_ids.contains(line_id);
    let status_text = if changed {
        format!("{label} · Changed")
    } else {
        label.to_owned()
    };
    let color = if changed {
        theme::colors(&row_ui).accent
    } else {
        color
    };
    let badge = status_badge(&row_ui, status_rect, &status_text, color);
    row_ui.interact(badge, status_id(line_id), Sense::hover());
    if row_actions.generating_line == Some(line_id) {
        // Centered in the gap between the narrator dropdown and the status pill.
        let x = (menu.response.rect.right() + badge.left()) / 2.0;
        let spot = Rect::from_center_size(egui::pos2(x, badge.center().y), egui::vec2(16.0, 16.0));
        egui::Spinner::new()
            .size(16.0)
            .color(theme::colors(&row_ui).accent)
            .paint_at(&row_ui, spot);
        row_ui.interact(spot, generating_spinner_id(line_id), Sense::hover());
    }

    let regen_rect = content_rect(cell_rect(
        row_rect,
        row_rect.width() - REGEN_WIDTH,
        REGEN_WIDTH,
    ));
    let mut regen_ui = row_ui.new_child(
        UiBuilder::new()
            .max_rect(regen_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    let regen = regen_ui
        .add_enabled(row_actions.regen_enabled, Button::new("Regen"))
        .on_disabled_hover_text(row_actions.regen_blocked);
    regen_ui.interact(regen.rect, regen_id(line_id), Sense::hover());
    if regen.clicked() {
        *row_actions.regenerate_line = Some(line_id.to_owned());
    }
}

fn select_row_on_click(ui: &egui::Ui, book: &mut AudioBookState, line_id: &str) {
    let modifiers = ui.input(|input| {
        input
            .raw
            .events
            .iter()
            .rev()
            .find_map(|event| match event {
                egui::Event::PointerButton {
                    button: egui::PointerButton::Primary,
                    modifiers,
                    ..
                } => Some(*modifiers),
                _ => None,
            })
            .unwrap_or(input.modifiers)
    });
    book.click_row(
        line_id,
        BookClick {
            // Cmd on a Mac, where Ctrl+click is a right click.
            ctrl: modifiers.command || modifiers.ctrl,
            shift: modifiers.shift,
        },
    );
    ui.ctx().request_repaint();
}

fn cell_rect(row: Rect, offset: f32, width: f32) -> Rect {
    Rect::from_min_size(
        egui::pos2(row.left() + offset, row.top()),
        egui::vec2(width, row.height()),
    )
}

fn content_rect(cell: Rect) -> Rect {
    cell.shrink2(egui::vec2(CELL_GAP * 0.5, 5.0))
}

#[cfg(test)]
#[path = "audio_book_table_tests.rs"]
mod tests;
