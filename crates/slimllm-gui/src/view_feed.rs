//! The message feed, drawn like a phone chat: your messages on the right in a blue bubble,
//! answers on the left in a gray bubble with a hint of blue, notes as small centered text.
//! The feed stays pinned to the bottom while an answer streams, unless the user scrolls up.

use eframe::egui::{self, Align, Color32, Frame, Layout, Margin, RichText, ScrollArea, Sense};

use crate::state::{Action, ChatLine, GuiState, Role, WELCOME};
use crate::theme::{self, Palette};
use crate::view_answer_actions::{AnswerAction, icon_button};

#[path = "view_feed_edit.rs"]
mod edit;
use edit::{edit_in_place, line_context_menu, line_menu, message_menu};

/// Id of the feed's area, so tests can find it.
pub(crate) fn feed_id() -> egui::Id {
    egui::Id::unique("slimllm-feed")
}

/// Id of the bubble drawn for chat line `index`, so tests can find it.
pub(crate) fn bubble_id(index: usize) -> egui::Id {
    egui::Id::unique(("slimllm-bubble", index))
}

pub(crate) fn resume_button_id() -> egui::Id {
    egui::Id::unique("slimllm-feed-resume")
}

/// Id of the Draw this icon under answer `index`, so tests can find it.
pub(crate) fn draw_answer_id(index: usize) -> egui::Id {
    egui::Id::unique(("slimllm-draw-answer", index))
}

fn resume_button(ui: &mut egui::Ui) -> bool {
    let response = icon_button(ui, AnswerAction::Resume, None);
    ui.interact(response.rect, resume_button_id(), Sense::hover());
    response.clicked()
}

pub fn feed(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let only_welcome = state
        .lines
        .iter()
        .all(|l| l.role == Role::Info && (l.text == WELCOME || l.text == "New chat."));
    if only_welcome {
        let area = ui.available_rect_before_wrap();
        empty_state(ui, state);
        ui.interact(area, feed_id(), Sense::hover());
        return;
    }
    let last_answer = state.lines.iter().rposition(|l| l.role == Role::Assistant);
    // Edit clicks are applied after the loop, which borrows the lines.
    let mut begin_edit = None;
    let mut finish_edit = None;
    let mut redo = None;
    let mut remove = None;
    let mut draw = None;
    let draw_blocked = state.picture_ready().then(|| state.draw_line_blocked());
    let mut resume = false;
    #[cfg(feature = "voice")]
    let (transport, mut voice_key) = (state.transport(), None);
    let can_edit = state.edit_blocked_for_buttons();
    let redo_reasons: Vec<Option<&'static str>> = (0..state.lines.len())
        .map(|i| state.redo_line_blocked(i))
        .collect();
    let open_picture = state.open_picture().filter(|_| state.streaming.is_none());
    let mut picked = None;
    // An open proposal waits for an answer, not for the model to carry on.
    let can_resume = state.resume_blocked().is_none() && open_picture.is_none();
    let resume_under_answer = last_answer.filter(|&i| state.continue_line_blocked(i).is_none());
    let user_name = match state.export.user_name.trim() {
        "" => crate::export::DEFAULT_USER_NAME.to_owned(),
        name => name.to_owned(),
    };
    let model_name = state.settings.model.clone();
    let tools_open = state.ribbon.tools_open;
    let output = ScrollArea::vertical()
        .auto_shrink([false; 2])
        .stick_to_bottom(true)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add_space(theme::SP3);
            let mut previous: Option<Role> = None;
            for (i, line) in state.lines.iter().enumerate() {
                // A turn that only called tools shows as its tool blocks.
                if line.role == Role::Assistant
                    && line.text.is_empty()
                    && !line.tool_calls.is_empty()
                {
                    continue;
                }
                // Closer together inside a run of one speaker, more air between speakers.
                let same = previous == Some(line.role) || (previous.is_some() && is_ai_side(line));
                ui.add_space(if same { theme::SP1 } else { theme::SP3 });
                let model = (last_answer == Some(i))
                    .then_some(model_name.as_deref())
                    .flatten();
                let mut edit = EditUi {
                    editing: &mut state.editing,
                    can_edit,
                    begin: &mut begin_edit,
                    finish: &mut finish_edit,
                    redo: &mut redo,
                    remove: &mut remove,
                    draw: &mut draw,
                    draw_blocked: draw_blocked.as_ref().map(Option::as_deref),
                    resume: &mut resume,
                    redo_blocked: redo_reasons[i],
                    can_resume_answer: resume_under_answer == Some(i),
                    user_name: &user_name,
                    tools_open,
                    spelling: &state.spelling,
                    open_picture: open_picture.as_ref().map(|(at, _)| *at),
                    picked: &mut picked,
                    #[cfg(feature = "voice")]
                    transport: transport.filter(|keys| keys.line == i),
                    #[cfg(feature = "voice")]
                    voice_key: &mut voice_key,
                };
                chat_line(ui, line, i, model, &mut edit);
                previous = Some(if is_ai_side(line) {
                    Role::Assistant
                } else {
                    line.role
                });
            }
            if can_resume && resume_under_answer.is_none() {
                ui.add_space(theme::SP1);
                resume = resume_button(ui);
            }
            ui.add_space(theme::SP3);
        });
    ui.interact(output.inner_rect, feed_id(), Sense::hover());
    if let Some((choice, (at, prompt))) = picked.zip(open_picture) {
        crate::view_picture::apply(ui, state, actions, choice, at, prompt);
    }
    #[cfg(feature = "voice")]
    if let Some(key) = voice_key {
        state.press_voice_key(key);
    }
    if let Some(index) = begin_edit {
        state.begin_edit_line(index);
    }
    if let Some(save) = finish_edit {
        state.finish_edit_answer(save);
    }
    if let Some(index) = remove {
        state.remove_line(index);
    }
    if let Some(index) = draw {
        actions.extend(state.draw_line(index, None));
    }
    if let Some(index) = redo {
        actions.extend(state.redo_line(index));
    }
    if resume {
        actions.extend(state.resume_chat());
    }
}

/// What the feed needs to edit answers in place.
struct EditUi<'a> {
    /// Ribbon "Expand all" / "Collapse all" for tool blocks, this frame only.
    tools_open: Option<bool>,
    /// Spell checking for the edit box.
    spelling: &'a crate::spell_ui::Spelling,
    editing: &'a mut Option<(usize, String)>,
    /// Edit buttons are shown (nothing streams, no dialog is open).
    can_edit: bool,
    begin: &'a mut Option<usize>,
    finish: &'a mut Option<bool>,
    redo: &'a mut Option<usize>,
    remove: &'a mut Option<usize>,
    draw: &'a mut Option<usize>,
    /// `None` when Images is not set up; else why an answer cannot be drawn now, if so.
    draw_blocked: Option<Option<&'a str>>,
    resume: &'a mut bool,
    /// Why Redo is unavailable for this line, if it is.
    redo_blocked: Option<&'static str>,
    can_resume_answer: bool,
    user_name: &'a str,
    /// The line of the picture proposal whose buttons work.
    open_picture: Option<usize>,
    picked: &'a mut Option<crate::view_picture::Choice>,
    /// Play, Pause and Stop, if they belong under this line.
    #[cfg(feature = "voice")]
    transport: Option<crate::voice_transport::Transport>,
    #[cfg(feature = "voice")]
    voice_key: &'a mut Option<crate::voice_transport::Key>,
}

/// Answers and tool calls sit on the left.
fn is_ai_side(line: &ChatLine) -> bool {
    matches!(line.role, Role::Assistant | Role::Tool)
}

/// What the feed shows before the first message: a short welcome and what to do next.
fn empty_state(ui: &mut egui::Ui, state: &GuiState) {
    let colors = theme::colors(ui);
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.26).max(theme::SP6));
        app_mark(ui, 56.0);
        ui.add_space(theme::SP3);
        ui.label(theme::title("Start a conversation").size(theme::TEXT_TITLE + 5.0));
        ui.add_space(theme::SP1);
        ui.label(theme::muted(
            ui,
            "Type a message below. Enter sends, Shift+Enter adds a line.",
        ));
        ui.add_space(theme::SP3);
        // A list that could not be read says why on the right, if it needs saying.
        let hint = if state.model_list.error.is_some() {
            None
        } else if state.model_list.models.is_empty() && !state.model_list.fetch_shown() {
            Some((
                "No models found yet. Press Refresh on the right.",
                colors.muted,
            ))
        } else if state.model_status.as_deref() != Some("loaded") {
            Some((
                "No model is loaded. Press Load on the right, or just send a message.",
                colors.muted,
            ))
        } else {
            None
        };
        if let Some((text, color)) = hint {
            ui.label(RichText::new(text).size(theme::TEXT_SMALL).color(color));
        }
    });
}

/// The app's mark (the same rounded square and three bars as the window icon), centered.
fn app_mark(ui: &mut egui::Ui, size: f32) {
    let colors = theme::colors(ui);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), Sense::hover());
    let painter = ui.painter();
    let radius = size * 0.25;
    painter.add(theme::shadow(&colors, 14).as_shape(rect, radius));
    painter.rect_filled(rect, radius, colors.accent);
    for (x, half) in [(0.3_f32, 0.16_f32), (0.5, 0.27), (0.7, 0.2)] {
        let bar = egui::Rect::from_center_size(
            egui::pos2(rect.left() + x * size, rect.center().y),
            egui::vec2(size * 0.12, half * 2.0 * size),
        );
        painter.rect_filled(bar, size * 0.06, Color32::WHITE);
    }
}

fn chat_line(
    ui: &mut egui::Ui,
    line: &ChatLine,
    index: usize,
    model: Option<&str>,
    edit: &mut EditUi,
) {
    let colors = theme::colors(ui);
    match line.role {
        Role::Info => {
            ui.vertical_centered(|ui| {
                ui.label(theme::muted(ui, line.text.as_str()));
            });
        }
        Role::User => {
            ui.with_layout(Layout::top_down(Align::Max), |ui| {
                let editing_this = edit.editing.as_ref().is_some_and(|(i, _)| *i == index);
                ui.label(theme::muted(ui, edit.user_name));
                if editing_this {
                    // The edit box needs a light background, so not the blue bubble.
                    bubble(ui, index, &colors, false, |ui| {
                        edit_in_place(ui, edit, "The model sees the edit from the next message.");
                    });
                } else {
                    let response = bubble(ui, index, &colors, true, |ui| {
                        text_with_code(ui, &line.text, true);
                    });
                    message_menu(ui, &response, |ui| line_context_menu(ui, line, edit, index));
                }
                if edit.can_edit && !editing_this {
                    line_menu(ui, edit, index);
                }
            });
        }
        Role::Tool => {
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                let _ = bubble(ui, index, &colors, false, |ui| {
                    let Some(block) = &line.tool else { return };
                    if let Some(prompt) = crate::state::proposed_prompt(block) {
                        let open = edit.open_picture == Some(index);
                        if let Some(choice) = crate::view_picture::card(ui, index, &prompt, open) {
                            *edit.picked = Some(choice);
                        }
                    } else {
                        crate::view_tools::tool_block(ui, block, index, edit.tools_open);
                    }
                });
            });
        }
        Role::Assistant => {
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                let editing_this = edit.editing.as_ref().is_some_and(|(i, _)| *i == index);
                let response = bubble(ui, index, &colors, false, |ui| {
                    if editing_this {
                        edit_in_place(ui, edit, "Save your changes before continuing the answer.");
                    } else if line.text.is_empty() {
                        ui.add(egui::Spinner::new().color(theme::colors(ui).accent));
                    } else {
                        text_with_code(ui, &line.text, false);
                    }
                });
                if !editing_this && !line.text.is_empty() {
                    message_menu(ui, &response, |ui| line_context_menu(ui, line, edit, index));
                }
                #[cfg(feature = "voice")]
                let bubble_end = response.rect.right();
                #[cfg(feature = "voice")]
                let keys_shown = edit.transport.is_some();
                #[cfg(not(feature = "voice"))]
                let keys_shown = false;
                let can_continue = edit.can_edit && edit.can_resume_answer && !line.text.is_empty();
                ui.horizontal_wrapped(|ui| {
                    if let Some(model) = model {
                        ui.label(theme::muted(ui, model));
                    }
                    if edit.can_edit && !line.text.is_empty() {
                        ui.push_id(("answer-actions", index), |ui| {
                            for (action, blocked, target) in [
                                (AnswerAction::Edit, None, &mut *edit.begin),
                                (AnswerAction::Redo, edit.redo_blocked, &mut *edit.redo),
                                (AnswerAction::Remove, None, &mut *edit.remove),
                            ] {
                                if icon_button(ui, action, blocked).clicked() {
                                    *target = Some(index);
                                }
                            }
                            if let Some(blocked) = edit.draw_blocked {
                                let button = icon_button(ui, AnswerAction::Draw, blocked);
                                ui.interact(button.rect, draw_answer_id(index), Sense::hover());
                                if button.clicked() {
                                    *edit.draw = Some(index);
                                }
                            }
                            if can_continue && !keys_shown && resume_button(ui) {
                                *edit.resume = true;
                            }
                        });
                    }
                    #[cfg(feature = "voice")]
                    if let Some(now) = edit.transport
                        && let Some(key) = crate::voice_transport::keys(ui, now, bubble_end)
                    {
                        *edit.voice_key = Some(key);
                    }
                });
                // Voice's keys keep their place at the bubble's end; Continue goes below them.
                if can_continue && keys_shown && resume_button(ui) {
                    *edit.resume = true;
                }
            });
        }
    }
}

/// A rounded bubble at most [`theme::BUBBLE_SHARE`] of the feed wide.
fn bubble(
    ui: &mut egui::Ui,
    index: usize,
    colors: &Palette,
    mine: bool,
    contents: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    let (fill, text) = if mine {
        (colors.accent, colors.accent_text)
    } else {
        (colors.ai_bubble, colors.ai_text)
    };
    let margin = Margin::symmetric(theme::SP3 as i8, theme::SP2 as i8 + 2);
    let max = ui.available_width() * theme::BUBBLE_SHARE;
    let response = Frame::new()
        .fill(fill)
        .stroke(if mine {
            egui::Stroke::NONE
        } else {
            egui::Stroke::new(1.0, colors.border)
        })
        .shadow(if mine {
            theme::accent_glow(colors, 0.28)
        } else {
            theme::card_shadow(colors)
        })
        .corner_radius(theme::RADIUS_BUBBLE)
        .inner_margin(margin)
        .show(ui, |ui| {
            // A narrow window with both side panels leaves almost no feed; never ask for a
            // negative width (egui rejects it).
            ui.set_max_width((max - 2.0 * theme::SP3).max(1.0));
            ui.visuals_mut().override_text_color = Some(text);
            if mine {
                // Selected text must stay visible on the blue.
                ui.visuals_mut().selection.bg_fill = Color32::from_white_alpha(80);
                ui.visuals_mut().selection.stroke.color = Color32::WHITE;
            }
            // Text starts at the left edge inside the bubble, even when the bubble itself
            // sits at the right of the feed.
            ui.with_layout(Layout::top_down(Align::Min), contents);
        });
    // Hover only: a click-sensitive layer over the bubble would take the clicks of the
    // buttons and the spell-checked edit box inside it.
    ui.interact(response.response.rect, bubble_id(index), Sense::hover())
}

/// Plain text, with fenced code blocks (```) in a monospace frame inside the bubble.
fn text_with_code(ui: &mut egui::Ui, text: &str, mine: bool) {
    let colors = theme::colors(ui);
    for (i, part) in text.split("```").enumerate() {
        if i % 2 == 0 {
            let part = part.trim_matches('\n');
            if !part.is_empty() {
                crate::view_markdown::show(ui, part);
            }
        } else {
            // The first line of a fence names the language; it is not code.
            let code = part.split_once('\n').map_or(part, |(_, rest)| rest);
            let (fill, edge) = if mine {
                (Color32::from_black_alpha(46), Color32::from_white_alpha(40))
            } else {
                (colors.canvas, colors.border)
            };
            Frame::new()
                .fill(fill)
                .stroke(egui::Stroke::new(1.0, edge))
                .corner_radius(theme::RADIUS_CONTROL)
                .inner_margin(Margin::symmetric(theme::SP3 as i8, theme::SP2 as i8 + 2))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(RichText::new(code.trim_end_matches('\n')).monospace());
                });
        }
    }
}
