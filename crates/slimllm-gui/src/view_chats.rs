//! The saved chats panel on the left: title, "+ New chat", the chats grouped by day (Today,
//! Yesterday, then one heading per date), one row per chat with a "..." menu (Open, Rename, Delete with
//! confirmation), also on right-click, then "Clear history" and the Export / Import card
//! at the bottom.

use eframe::egui::{self, Button, Label, Popup, RichText, ScrollArea, Sense, UiBuilder, vec2};
use slimllm_core::chats::ChatSummary;

use crate::chats::ChatMenu;
use crate::state::{Action, GuiState};
use crate::theme::{self, Palette};
use crate::view_dialog::{self, Kind};

const ROW_HEIGHT: f32 = 34.0;
/// Space between two rows.
const ROW_GAP: f32 = 2.0;
pub(crate) const DOTS_SIZE: f32 = 24.0;

/// Id of the "..." button of a chat, so tests can find it.
pub(crate) fn dots_id(chat_id: &str) -> egui::Id {
    egui::Id::unique(("chat-dots", chat_id))
}

pub fn chats_panel(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    // The bottom card (export) is laid out first so the list takes what is left.
    egui::Panel::bottom("chats-tools")
        .frame(egui::Frame::NONE.inner_margin(egui::Margin {
            top: theme::SP2 as i8,
            bottom: theme::SP1 as i8,
            ..Default::default()
        }))
        .resizable(false)
        .show_separator_line(false)
        .show(ui, |ui| {
            clear_button(ui, state);
            ui.add_space(theme::SP2);
            theme::card_frame(ui)
                .inner_margin(egui::Margin::same(theme::SP2 as i8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    crate::view_export::export_area(ui, state, actions);
                });
        });
    clear_dialog(ui.ctx(), state, actions);
    title_row(ui, state);
    ui.add_space(theme::SP2);
    let new = theme::primary_button(ui, "+   New chat")
        .min_size(vec2(ui.available_width(), theme::CONTROL_HEIGHT + 2.0));
    // A centered layout also centers the label inside the full-width button.
    let new = ui.vertical_centered(|ui| ui.add(new)).inner;
    if new.on_hover_text("Start a new chat").clicked() {
        actions.extend(state.new_chat());
    }
    if let Some(error) = &state.chats.error {
        let color = theme::colors(ui).danger;
        ui.label(RichText::new(error).size(theme::TEXT_SMALL).color(color));
    }
    ui.add_space(theme::SP3);
    let summaries = state.chats.list.chats.clone();
    if summaries.is_empty() && state.chats.list.problems.is_empty() {
        empty_state(ui);
    }
    let groups: Vec<Group> = summaries
        .iter()
        .map(|c| Group::of(slimllm_core::chats::days_ago(&c.updated)))
        .collect();
    // Headings only help when there is more than one group.
    let headed = groups.windows(2).any(|w| w[0] != w[1]);
    ScrollArea::vertical()
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = ROW_GAP;
            for (i, chat) in summaries.iter().enumerate() {
                if headed && (i == 0 || groups[i] != groups[i - 1]) {
                    group_heading(ui, &groups[i].label(), i == 0);
                }
                if state
                    .chats
                    .renaming
                    .as_ref()
                    .is_some_and(|(id, _)| id == &chat.id)
                {
                    rename_row(ui, state, actions);
                } else if state.chats.confirm_delete.as_deref() == Some(chat.id.as_str()) {
                    confirm_row(ui, state, actions, chat);
                } else {
                    chat_row(ui, state, actions, chat);
                }
            }
            for problem in &state.chats.list.problems {
                ui.label(theme::muted(ui, problem.as_str()));
            }
        });
}

/// Id of the "Clear history" button, so tests can find it.
pub(crate) fn clear_id() -> egui::Id {
    egui::Id::unique("chat-clear-history")
}

fn clear_button(ui: &mut egui::Ui, state: &mut GuiState) {
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let blocked = state.chat_menu_blocked();
            let enabled = blocked.is_none() && !state.chats.list.chats.is_empty();
            let response = ui
                .add_enabled(enabled, Button::new("Clear history"))
                .on_disabled_hover_text(blocked.unwrap_or("Nothing to clear"));
            ui.interact(response.rect, clear_id(), Sense::hover());
            if response.clicked() {
                state.chats.confirm_clear = true;
            }
        });
    });
}

fn clear_dialog(ctx: &egui::Context, state: &mut GuiState, actions: &mut Vec<Action>) {
    if !state.chats.confirm_clear {
        return;
    }
    let body = match state.chats.list.chats.len() {
        1 => "Clear 1 chat? It is deleted for good.".to_owned(),
        count => format!("Clear all {count} chats? They are deleted for good."),
    };
    let modal = view_dialog::modal(ctx, egui::Id::unique("chat-clear-window")).show(ctx, |ui| {
        ui.set_width(360.0);
        view_dialog::heading(ui, "Are you sure?");
        ui.label(body);
        let buttons = view_dialog::buttons(ui, &[("Cancel", Kind::Plain), ("Clear", Kind::Danger)]);
        (buttons[0].clicked(), buttons[1].clicked())
    });
    let (cancel, clear) = modal.inner;
    if clear {
        state.chats.confirm_clear = false;
        actions.extend(state.clear_history());
    } else if cancel || modal.should_close() {
        state.chats.confirm_clear = false;
    }
}

/// "Chats" and, on the right, how many there are.
fn title_row(ui: &mut egui::Ui, state: &GuiState) {
    ui.horizontal(|ui| {
        ui.label(theme::title("Chats"));
        let count = state.chats.list.chats.len();
        if count > 0 {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(theme::muted(ui, count.to_string()));
            });
        }
    });
}

/// A calm placeholder while there are no saved chats.
fn empty_state(ui: &mut egui::Ui) {
    let colors = theme::colors(ui);
    ui.add_space(theme::SP6);
    ui.vertical_centered(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(36.0, 28.0), Sense::hover());
        let bubble = rect.shrink2(vec2(2.0, 3.0));
        ui.painter().rect_stroke(
            bubble,
            theme::RADIUS_CONTROL,
            egui::Stroke::new(1.5, colors.muted.gamma_multiply(0.6)),
            egui::StrokeKind::Middle,
        );
        for dx in [-7.0, 0.0, 7.0] {
            let dot = bubble.center() + vec2(dx, 0.0);
            ui.painter()
                .circle_filled(dot, 1.6, colors.muted.gamma_multiply(0.8));
        }
        ui.add_space(theme::SP2);
        ui.label(RichText::new("No chats yet").font(theme::medium(theme::TEXT_BODY)));
        ui.label(theme::muted(ui, "Your conversations are saved here."));
    });
}

/// Which day group a chat falls in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Group {
    Today,
    Yesterday,
    /// An older day, by how many days ago it was.
    Day(i64),
    /// A chat whose date cannot be read.
    Earlier,
}

impl Group {
    pub(crate) fn of(days_ago: Option<i64>) -> Self {
        match days_ago {
            Some(d) if d <= 0 => Self::Today,
            Some(1) => Self::Yesterday,
            Some(d) => Self::Day(d),
            None => Self::Earlier,
        }
    }

    fn label(self) -> String {
        match self {
            Self::Today => "TODAY".into(),
            Self::Yesterday => "YESTERDAY".into(),
            Self::Day(d) => slimllm_core::chats::day_label(d),
            Self::Earlier => "EARLIER".into(),
        }
    }
}

fn group_heading(ui: &mut egui::Ui, label: &str, first: bool) {
    if !first {
        ui.add_space(theme::SP2);
    }
    let color = theme::colors(ui).muted.gamma_multiply(0.85);
    ui.horizontal(|ui| {
        ui.add_space(theme::SP3);
        ui.label(
            RichText::new(label)
                .font(theme::semibold(theme::TEXT_SMALL - 1.5))
                .extra_letter_spacing(0.6)
                .color(color),
        );
    });
    ui.add_space(theme::SP1 - ROW_GAP);
}

fn chat_row(
    ui: &mut egui::Ui,
    state: &mut GuiState,
    actions: &mut Vec<Action>,
    chat: &ChatSummary,
) {
    let colors = theme::colors(ui);
    let current = chat.id == state.chat.id;
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
    let dots_rect = egui::Rect::from_center_size(
        egui::pos2(rect.right() - theme::SP1 - DOTS_SIZE / 2.0, rect.center().y),
        vec2(DOTS_SIZE, DOTS_SIZE),
    );
    let dots = ui.interact(dots_rect, dots_id(&chat.id), Sense::click());
    let menu_open = Popup::is_id_open(ui.ctx(), Popup::default_response_id(&dots));
    let hovered = response.hovered() || dots.hovered() || menu_open;
    let pressed = response.is_pointer_button_down_on() && !dots.is_pointer_button_down_on();

    // Background: eased hover, a firmer pressed shade, and a soft accent tint for the open chat.
    let hover_amount =
        ui.ctx()
            .animate_bool_with_time(response.id.with("hover"), hovered, theme::ANIM);
    let fill = if current {
        theme::selected_fill(ui, hovered || pressed)
    } else if pressed {
        colors.pressed
    } else {
        colors.hover.gamma_multiply(hover_amount)
    };
    ui.painter().rect_filled(rect, theme::RADIUS_CONTROL, fill);
    if current {
        // A short accent bar marks the open chat.
        let marker = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 3.5, rect.center().y),
            vec2(3.0, ROW_HEIGHT * 0.45),
        );
        ui.painter().rect_filled(marker, 2.0, colors.accent);
    }

    let right_edge = if hovered || current {
        dots_rect.left() - theme::SP1
    } else {
        rect.right() - theme::SP2
    };
    let title_rect = egui::Rect::from_min_max(
        rect.min + vec2(theme::SP3, 0.0),
        egui::pos2(right_edge, rect.max.y),
    );
    ui.scope_builder(UiBuilder::new().max_rect(title_rect), |ui| {
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            let title = if current {
                RichText::new(&chat.title)
                    .font(theme::medium(theme::TEXT_BODY))
                    .color(colors.text)
            } else {
                RichText::new(&chat.title).color(colors.text.gamma_multiply(0.92))
            };
            ui.add(Label::new(title).truncate().selectable(false));
        });
    });
    // The "..." button shows on hover, on the open chat, and while its menu is open.
    if hovered || current {
        draw_dots(ui, dots_rect, &colors, dots.hovered() || menu_open);
    }
    let dots = dots.on_hover_text("Chat options");

    let tip = format!(
        "{} messages, {}",
        chat.message_count,
        chat.model.as_deref().unwrap_or("no model")
    );
    let response = response.on_hover_text(tip);
    if response.clicked() {
        actions.extend(state.chat_menu(&chat.id, &chat.title, ChatMenu::Open));
    }
    Popup::menu(&dots).show(|ui| menu_items(ui, state, actions, chat));
    response.context_menu(|ui| menu_items(ui, state, actions, chat));
}

/// Three dots, stacked vertically, in a round hover background.
pub(crate) fn draw_dots(ui: &egui::Ui, rect: egui::Rect, colors: &Palette, active: bool) {
    let painter = ui.painter();
    if active {
        painter.circle_filled(rect.center(), DOTS_SIZE / 2.0 - 1.0, colors.pressed);
    }
    let dot = if active { colors.text } else { colors.muted };
    for dy in [-theme::SP1 - 1.0, 0.0, theme::SP1 + 1.0] {
        painter.circle_filled(rect.center() + vec2(0.0, dy), 1.6, dot);
    }
}

/// The entries of a chat's menu (same for "..." and right-click).
fn menu_items(
    ui: &mut egui::Ui,
    state: &mut GuiState,
    actions: &mut Vec<Action>,
    chat: &ChatSummary,
) {
    let blocked = state.chat_menu_blocked();
    let danger = theme::colors(ui).danger;
    for (label, choice) in [
        ("Open", ChatMenu::Open),
        ("Rename", ChatMenu::Rename),
        ("Delete", ChatMenu::Delete),
    ] {
        let text = if choice == ChatMenu::Delete {
            RichText::new(label).color(danger)
        } else {
            RichText::new(label)
        };
        let item = ui
            .add_enabled(blocked.is_none(), Button::new(text).frame(false))
            .on_disabled_hover_text(blocked.unwrap_or_default());
        if item.clicked() {
            actions.extend(state.chat_menu(&chat.id, &chat.title, choice));
            ui.close();
        }
    }
}

/// A quiet box around an inline editor or question that replaces a row.
pub(crate) fn inline_frame(ui: &egui::Ui, tint: egui::Color32) -> egui::Frame {
    let colors = theme::colors(ui);
    egui::Frame::new()
        .fill(colors.surface)
        .stroke(egui::Stroke::new(1.0, tint))
        .corner_radius(theme::RADIUS_CONTROL)
        .inner_margin(egui::Margin::same(theme::SP2 as i8))
}

fn confirm_row(
    ui: &mut egui::Ui,
    state: &mut GuiState,
    actions: &mut Vec<Action>,
    chat: &ChatSummary,
) {
    let danger = theme::colors(ui).danger;
    inline_frame(ui, danger.gamma_multiply(0.6)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(Label::new(format!("Delete \"{}\"?", chat.title)).truncate());
        ui.horizontal(|ui| {
            if ui.add(theme::danger_button(ui, "Delete")).clicked() {
                state.chats.confirm_delete = None;
                actions.extend(state.delete(chat.id.clone()));
            }
            if ui.button("Keep").clicked() {
                state.chats.confirm_delete = None;
            }
        });
    });
}

fn rename_row(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let accent = theme::colors(ui).accent;
    let enter_pressed = ui.input(|i| i.key_pressed(egui::Key::Enter));
    let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
    let mut done = escape;
    inline_frame(ui, accent.gamma_multiply(0.7)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let Some((_, title)) = state.chats.renaming.as_mut() else {
            return;
        };
        let response = ui.add(egui::TextEdit::singleline(title).desired_width(f32::INFINITY));
        // Enter is read before the box takes the focus back, so that it saves.
        let enter = !escape && response.lost_focus() && enter_pressed;
        response.request_focus();
        ui.horizontal(|ui| {
            if ui.add(theme::primary_button(ui, "Save")).clicked() || enter {
                done = true;
                if let Some((id, title)) = state.chats.renaming.take() {
                    actions.extend(state.rename(id, title));
                }
            }
            if ui.button("Cancel").clicked() {
                done = true;
            }
        });
    });
    if done {
        state.chats.renaming = None;
    }
}

#[cfg(test)]
mod tests {
    use super::Group;

    #[test]
    fn chats_fall_into_today_yesterday_or_earlier() {
        assert_eq!(Group::of(Some(0)), Group::Today);
        // A clock a little behind the file's stamp still counts as today.
        assert_eq!(Group::of(Some(-1)), Group::Today);
        assert_eq!(Group::of(Some(1)), Group::Yesterday);
        assert_eq!(Group::of(Some(9)), Group::Day(9));
        assert_eq!(Group::of(None), Group::Earlier);
    }
}
