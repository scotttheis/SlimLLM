//! The input box under the feed, with Send / Stop.

use eframe::egui::{
    self, Button, Frame, Key, KeyboardShortcut, Margin, Modifiers, ScrollArea, Stroke,
};

use crate::state::{Action, GuiState};
use crate::theme;

/// The input box, so Enter can be told apart from Enter elsewhere (and tests can focus it).
pub(crate) fn input_id() -> egui::Id {
    egui::Id::unique("slimllm-input")
}

/// The rounded box around the text field and the Send button.
pub(crate) fn input_frame_id() -> egui::Id {
    egui::Id::unique("slimllm-input-frame")
}

/// Most lines the box grows to before it scrolls.
const MAX_ROWS: usize = 10;
/// Rows the empty box shows (twice the old height).
const MIN_ROWS: usize = 4;
const BUTTON_WIDTH: f32 = 64.0;
const BUTTON_HEIGHT: f32 = 32.0;
/// The Anonymous button, under Compact.
pub(crate) fn anonymous_id() -> egui::Id {
    egui::Id::unique("slimllm-anonymous")
}

const DRAW_WIDTH: f32 = 88.0;
/// How solid the message box is where it lies over the character.
const BOX_OVER_AVATAR: f32 = 0.82;

pub(crate) fn draw_this_id() -> egui::Id {
    egui::Id::unique("slimllm-draw-this")
}

pub fn input_area(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    #[cfg(feature = "voice")]
    crate::view_voice::mic_indicator(ui, state);
    if side_inset(ui.available_width()) == 0.0 {
        // No room beside the box: the gauge goes above it, the buttons under the text.
        ui.horizontal(|ui| {
            context_gauge(ui, state, actions);
            anonymous_button(ui, state, actions);
        });
        // The column has no margin of its own on the right.
        let room = egui::vec2((ui.available_width() - theme::SP4).max(1.0), 0.0);
        let down = egui::Layout::top_down(egui::Align::Min);
        ui.allocate_ui_with_layout(room, down, |ui| input_box(ui, state, actions, true));
        return;
    }
    ui.horizontal_top(|ui| {
        let column = egui::vec2(GAUGE_WIDTH, 0.0);
        ui.allocate_ui_with_layout(column, egui::Layout::top_down(egui::Align::Min), |ui| {
            context_gauge(ui, state, actions);
            anonymous_button(ui, state, actions);
        });
        // Room of the same size on the right, so the box stays centered.
        let left = ui.available_width();
        let column = left + GAUGE_WIDTH + ui.spacing().item_spacing.x;
        let room = column - 2.0 * side_inset(column);
        ui.allocate_ui_with_layout(
            egui::vec2(room.max(1.0), 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| input_box(ui, state, actions, false),
        );
    });
}

/// Width of the gauge column left of the box.
const GAUGE_WIDTH: f32 = 128.0;

/// Room kept free on each side of the box (and the feed above it), so that both line up and
/// the gauge fits in the left margin. A narrow column keeps all its room instead.
pub(crate) fn side_inset(column_width: f32) -> f32 {
    let inset = GAUGE_WIDTH + theme::SP2;
    if column_width - 2.0 * inset >= 320.0 {
        inset
    } else {
        0.0
    }
}

/// How full the model's context is (counted by the engine), and the Compact button.
fn context_gauge(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let colors = theme::colors(ui);
    ui.allocate_ui_with_layout(
        egui::vec2(GAUGE_WIDTH, BUTTON_HEIGHT + 2.0 * theme::SP2),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_width(GAUGE_WIDTH);
            let (text, color, tip) = match (state.context.compacting, state.context.measured) {
                (Some(_), _) => (
                    "...".to_owned(),
                    colors.warn,
                    "Writing the summary...".to_owned(),
                ),
                (None, Some(c)) => {
                    let percent = c.percent();
                    let color = match percent {
                        0..=69 => colors.ok,
                        70..=89 => colors.warn,
                        _ => colors.danger,
                    };
                    (
                        format!("{percent}%"),
                        color,
                        format!(
                            "Context: {} of {} tokens used. Counted by the engine, so it follows                              compaction, edits and removed messages.",
                            c.used, c.size
                        ),
                    )
                }
                (None, None) => (
                    "-".to_owned(),
                    colors.muted,
                    "Context use shows once the model is loaded.".to_owned(),
                ),
            };
            ui.label(egui::RichText::new(text).color(color).strong())
                .on_hover_text(tip);
            let blocked = state.compact_blocked();
            let button = ui
                .add_enabled(
                    blocked.is_none(),
                    Button::new("Compact")
                        .min_size(egui::vec2(0.0, 26.0))
                        .wrap_mode(egui::TextWrapMode::Extend),
                )
                .on_hover_text(
                    "Have the model summarize this chat to free up context. The full chat stays                      saved, and a new chat continues from the summary.",
                )
                .on_disabled_hover_text(blocked.unwrap_or_default());
            if button.clicked() {
                actions.extend(state.start_compact());
            }
        },
    );
}

/// Outlined in blue; solid blue while the chat is anonymous.
fn anonymous_button(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let colors = theme::colors(ui);
    let (text, fill) = if state.anonymous {
        (colors.accent_text, colors.accent)
    } else {
        // Seen over the character as well.
        (colors.text, colors.surface.gamma_multiply(BOX_OVER_AVATAR))
    };
    let blocked = state.anonymous_blocked();
    let button = Button::new(egui::RichText::new("Anonymous").color(text))
        .fill(fill)
        .stroke(Stroke::new(1.5, colors.accent))
        .min_size(egui::vec2(0.0, 26.0))
        .wrap_mode(egui::TextWrapMode::Extend);
    let button = ui
        .add_enabled(blocked.is_none(), button)
        .on_hover_text(if state.anonymous {
            "This chat is anonymous: nothing in it is saved. Click to end it; everything in it \
             disappears."
        } else {
            "Start an anonymous chat. What is typed and said is never saved, and it all \
             disappears when the chat ends."
        })
        .on_disabled_hover_text(blocked.unwrap_or_default());
    ui.interact(button.rect, anonymous_id(), egui::Sense::hover());
    if button.clicked() {
        actions.extend(state.toggle_anonymous());
    }
}

fn input_box(
    ui: &mut egui::Ui,
    state: &mut GuiState,
    actions: &mut Vec<Action>,
    buttons_under: bool,
) {
    let colors = theme::colors(ui);
    // A floating card: the canvas shows around it, a soft shadow lifts it off the feed, and
    // its outline turns to the accent while you type.
    let focused = ui.memory(|m| m.has_focus(input_id()));
    let outline = if focused {
        colors.accent.gamma_multiply(0.7)
    } else {
        colors.border
    };
    let boxed = Frame::new()
        .fill(if state.tool == crate::state::Tool::Assistant {
            // Over the character: a little of the background shows through.
            colors.surface.gamma_multiply(BOX_OVER_AVATAR)
        } else {
            colors.surface
        })
        .stroke(Stroke::new(1.0, outline))
        .corner_radius(theme::RADIUS_BUBBLE)
        .shadow(if focused {
            theme::accent_glow(&colors, 0.30)
        } else {
            theme::shadow(&colors, 12)
        })
        .inner_margin(Margin::symmetric(
            theme::SP3 as i8 + 2,
            theme::SP2 as i8 + 2,
        ))
        .show(ui, |ui| {
            let pictures = state.picture_ready();
            let bar = ui.spacing().scroll.allocated_width();
            if buttons_under {
                let width = ui.available_width() - bar;
                let enter = text_field(ui, state, width);
                let row = egui::vec2(ui.available_width(), BUTTON_HEIGHT);
                let from_right = egui::Layout::right_to_left(egui::Align::Center);
                ui.allocate_ui_with_layout(row, from_right, |ui| {
                    send_button(ui, state, actions, enter);
                    if pictures {
                        draw_button(ui, state, actions);
                    }
                });
                return;
            }
            ui.horizontal(|ui| {
                // Leave room for the gaps before the buttons and the box's scroll bar, or
                // Send is pushed past the column's edge.
                let gap = ui.spacing().item_spacing.x;
                let draw_room = if pictures { DRAW_WIDTH + gap } else { 0.0 };
                let width = ui.available_width() - BUTTON_WIDTH - draw_room - gap - bar;
                let enter = text_field(ui, state, width);
                if pictures {
                    draw_button(ui, state, actions);
                }
                send_button(ui, state, actions, enter);
            });
        });
    ui.interact(boxed.response.rect, input_frame_id(), egui::Sense::hover());
    if state.tools.configured {}
}

/// The text itself, `width` wide; true when Enter was pressed in it.
fn text_field(ui: &mut egui::Ui, state: &mut GuiState, width: f32) -> bool {
    let dialog = state.tools.approval.is_some() || state.server_requests.active.is_some();
    let hint = if state.changing_picture() {
        "Say what to change"
    } else {
        "Message"
    };
    if std::mem::take(&mut state.forget_typing) {
        // Undo would bring the words back.
        ui.data_mut(|data| data.remove::<egui::text_edit::TextEditState>(input_id()));
    }
    let mut enter = false;
    let line_height = ui.text_style_height(&egui::TextStyle::Body);
    // A scroll area is never taller than the room it is given, and `horizontal` gives one
    // button's height: the box stayed at MIN_ROWS and cut longer messages. Give it room for
    // MAX_ROWS; it takes only what its lines need.
    let room = egui::vec2(
        (width + ui.spacing().scroll.allocated_width()).max(0.0),
        line_height * MAX_ROWS as f32,
    );
    ui.allocate_ui_with_layout(room, egui::Layout::top_down(egui::Align::Min), |ui| {
        ScrollArea::vertical()
            .max_height(line_height * MAX_ROWS as f32)
            .min_scrolled_height(line_height * MIN_ROWS as f32)
            .id_salt("input-scroll")
            .show(ui, |ui| {
                let response =
                    crate::spell_ui::text_edit(ui, &mut state.input, &state.spelling, |edit| {
                        edit.id(input_id())
                            .hint_text(hint)
                            .frame(Frame::NONE)
                            .desired_rows(MIN_ROWS)
                            .desired_width(width)
                            // Enter sends; Shift+Enter starts a new line.
                            .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter))
                    });
                // Typing goes to the input box unless another field has the focus.
                // While a dialog waits for an answer, keys belong to the dialog.
                if dialog {
                    if response.has_focus() {
                        response.surrender_focus();
                    }
                } else if ui.memory(|m| m.focused().is_none()) {
                    response.request_focus();
                }
                enter = response.has_focus()
                    && ui.input(|i| i.key_pressed(Key::Enter) && !i.modifiers.shift);
            });
    });
    enter
}

/// For chat models that do not use tools: asks for a picture prompt of the typed words.
fn draw_button(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let blocked = state.draw_this_blocked();
    let draw = Button::new("Draw this")
        .corner_radius(BUTTON_HEIGHT / 2.0)
        .min_size(egui::vec2(DRAW_WIDTH, BUTTON_HEIGHT));
    let response = ui
        .add_enabled(blocked.is_none(), draw)
        .on_hover_text("Turn this, or the last thing said, into a picture prompt")
        .on_disabled_hover_text(blocked.unwrap_or_default());
    ui.interact(response.rect, draw_this_id(), egui::Sense::hover());
    if response.clicked() {
        actions.extend(state.start_draw_this());
    }
}

fn send_button(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>, enter: bool) {
    let size = egui::vec2(BUTTON_WIDTH, BUTTON_HEIGHT);
    if state.streaming.is_some() {
        let stop = Button::new("Stop")
            .corner_radius(BUTTON_HEIGHT / 2.0)
            .min_size(size);
        if ui
            .add(stop)
            .on_hover_text("Stop the answer (Esc)")
            .clicked()
            && let Some(action) = state.stop()
        {
            actions.push(action);
        }
        return;
    }
    let empty = state.input.trim().is_empty();
    let blocked = state.chat_send_blocked();
    let send = theme::primary_button(ui, "Send")
        .corner_radius(BUTTON_HEIGHT / 2.0)
        .min_size(size);
    let response = ui
        .add_enabled(!empty && blocked.is_none(), send)
        .on_hover_text("Send (Enter)")
        .on_disabled_hover_text(blocked.as_deref().unwrap_or("Type a message first."));
    if (response.clicked() || (enter && !empty))
        && let Some(action) = state.submit()
    {
        actions.push(action);
    }
}

#[cfg(test)]
#[path = "view_input_tests.rs"]
mod tests;
