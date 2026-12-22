//! The Images screen's left panel: the saved conversations (a "..." button and right-click
//! with Open, Rename and Delete, like Chat), Clear history, and the windows that ask before
//! anything is deleted.

use eframe::egui::{self, Button, Label, Popup, RichText, Sense, UiBuilder, vec2};

use crate::image_cards::button;
use crate::image_state::{Confirm, ConversationRow, Doomed, ImageAction, ImageState};
use crate::image_view::folder_id;
use crate::state::Action;
use crate::theme;
use crate::view_chats::{DOTS_SIZE, draw_dots, inline_frame};
use crate::view_dialog::{self, Kind};

const ROW_HEIGHT: f32 = 44.0;

pub(crate) fn conversation_id(id: &str) -> egui::Id {
    egui::Id::unique(("image-conversation", id))
}

pub(crate) fn list_new_id() -> egui::Id {
    egui::Id::unique("image-list-new")
}

pub(crate) fn dots_id(id: &str) -> egui::Id {
    egui::Id::unique(("image-row-dots", id))
}

/// An entry of a row's menu.
pub(crate) fn row_item_id(label: &str) -> egui::Id {
    egui::Id::unique(("image-row-item", label))
}

pub(crate) fn clear_id() -> egui::Id {
    egui::Id::unique("image-clear-history")
}

/// A button of the windows that ask before deleting.
pub(crate) fn confirm_id(label: &str) -> egui::Id {
    egui::Id::unique(("image-confirm", label))
}

/// The left panel: title and New, the saved conversations, Clear history at the bottom.
pub(crate) fn conversation_list(
    ui: &mut egui::Ui,
    image: &mut ImageState,
    actions: &mut Vec<Action>,
) {
    egui::Panel::bottom("images-list-tools")
        .frame(egui::Frame::NONE.inner_margin(egui::Margin {
            top: theme::SP2 as i8,
            bottom: theme::SP1 as i8,
            ..Default::default()
        }))
        .resizable(false)
        .show_separator_line(false)
        .show(ui, |ui| list_tools(ui, image, actions));
    ui.add_space(theme::SP2);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Pictures").strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if button(ui, Button::new("New"), list_new_id(), true).clicked() {
                actions.push(Action::Image(ImageAction::New));
            }
        });
    });
    ui.add_space(theme::SP2);
    if image.conversations.is_empty() {
        ui.label(theme::muted(ui, "No pictures yet."));
        return;
    }
    let rows = image.conversations.clone();
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for row in &rows {
                if image.renaming.as_ref().is_some_and(|(id, _)| id == &row.id) {
                    rename_row(ui, image, actions);
                } else {
                    conversation_row(ui, image, row, actions);
                }
            }
        });
}

/// Folder at the left, Clear history at the right, on one line.
fn list_tools(ui: &mut egui::Ui, image: &ImageState, actions: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        let picked = image.output.is_some();
        let folder =
            button(ui, Button::new("Folder"), folder_id(), true).on_hover_text(if picked {
                "Open the Output folder"
            } else {
                "Pick a folder where your pictures are copied"
            });
        if folder.clicked() {
            let action = if picked {
                ImageAction::OpenFolder
            } else {
                ImageAction::PickOutput
            };
            actions.push(Action::Image(action));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let enabled = !image.conversations.is_empty();
            let response = button(ui, Button::new("Clear history"), clear_id(), enabled)
                .on_disabled_hover_text("Nothing to clear");
            if response.clicked() {
                actions.push(Action::Image(ImageAction::AskClearAll));
            }
        });
    });
}

/// Chat's rename row for a picture conversation. Enter is read before the box takes the
/// focus back, so that it saves.
fn rename_row(ui: &mut egui::Ui, image: &mut ImageState, actions: &mut Vec<Action>) {
    let Some((id, title)) = image.renaming.as_mut() else {
        return;
    };
    let accent = theme::colors(ui).accent;
    let enter_pressed = ui.input(|i| i.key_pressed(egui::Key::Enter));
    let mut done = ui.input(|i| i.key_pressed(egui::Key::Escape));
    let mut save = false;
    inline_frame(ui, accent.gamma_multiply(0.7)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let response = ui.add(egui::TextEdit::singleline(title).desired_width(f32::INFINITY));
        save = !done && response.lost_focus() && enter_pressed;
        response.request_focus();
        ui.horizontal(|ui| {
            save |= ui.add(theme::primary_button(ui, "Save")).clicked();
            done |= ui.button("Cancel").clicked();
        });
    });
    if save {
        actions.push(Action::Image(ImageAction::Rename {
            id: id.clone(),
            title: title.clone(),
        }));
    }
    if save || done {
        image.renaming = None;
    }
}

fn conversation_row(
    ui: &mut egui::Ui,
    image: &mut ImageState,
    row: &ConversationRow,
    actions: &mut Vec<Action>,
) {
    let colors = theme::colors(ui);
    let current = image.current.as_ref().is_some_and(|c| c.id == row.id);
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
    ui.interact(rect, conversation_id(&row.id), Sense::hover());
    let dots_rect = egui::Rect::from_center_size(
        egui::pos2(rect.right() - theme::SP1 - DOTS_SIZE / 2.0, rect.center().y),
        vec2(DOTS_SIZE, DOTS_SIZE),
    );
    let dots = ui.interact(dots_rect, dots_id(&row.id), Sense::click());
    let popup = Popup::default_response_id(&dots);
    if image.open_row_menu.as_deref() == Some(row.id.as_str()) {
        // A screenshot run asks for this menu to be open.
        image.open_row_menu = None;
        Popup::open_id(ui.ctx(), popup);
    }
    let menu_open = Popup::is_id_open(ui.ctx(), popup);
    let hovered = response.hovered() || dots.hovered() || menu_open;

    let fill = if current {
        theme::selected_fill(ui, hovered)
    } else if hovered {
        colors.hover
    } else {
        egui::Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, theme::RADIUS_CONTROL, fill);
    if current {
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
    let text_rect = egui::Rect::from_min_max(
        rect.min + vec2(theme::SP3, 4.0),
        egui::pos2(right_edge, rect.max.y - 4.0),
    );
    ui.scope_builder(UiBuilder::new().max_rect(text_rect), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.add(Label::new(&row.title).truncate().selectable(false));
        let count = match row.pictures {
            1 => "1 picture".to_owned(),
            n => format!("{n} pictures"),
        };
        ui.add(Label::new(theme::muted(ui, count)).selectable(false));
    });
    if hovered || current {
        draw_dots(ui, dots_rect, &colors, dots.hovered() || menu_open);
    }
    let dots = dots.on_hover_text("Conversation options");

    if response.clicked() && !current {
        actions.push(Action::Image(ImageAction::Open { id: row.id.clone() }));
    }
    Popup::menu(&dots).show(|ui| menu_items(ui, image, row, actions));
    response.context_menu(|ui| menu_items(ui, image, row, actions));
}

/// The entries of a conversation's menu (same for "..." and right-click).
fn menu_items(
    ui: &mut egui::Ui,
    image: &mut ImageState,
    row: &ConversationRow,
    actions: &mut Vec<Action>,
) {
    let busy = image
        .status
        .current
        .as_ref()
        .is_some_and(|c| c.conversation == row.id);
    let danger = theme::colors(ui).danger;
    for label in ["Open", "Rename", "Delete"] {
        let mut text = RichText::new(label);
        if label == "Delete" {
            text = text.color(danger);
        }
        let item = button(
            ui,
            Button::new(text).frame(false),
            row_item_id(label),
            label == "Open" || !busy,
        )
        .on_disabled_hover_text("A picture is being made here.");
        if !item.clicked() {
            continue;
        }
        match label {
            "Open" => actions.push(Action::Image(ImageAction::Open { id: row.id.clone() })),
            "Rename" => image.renaming = Some((row.id.clone(), row.title.clone())),
            _ => actions.push(Action::Image(ImageAction::AskDelete { id: row.id.clone() })),
        }
        ui.close();
    }
}

/// What the person chose in an asking window.
enum Answer {
    Go,
    Cancel,
}

/// "Pick an Output folder first" or "Are you sure?", when one is waiting. Cancel, Esc and a
/// click outside delete nothing.
pub(crate) fn dialogs(ctx: &egui::Context, image: &mut ImageState, actions: &mut Vec<Action>) {
    let Some(confirm) = image.confirm.clone() else {
        return;
    };
    let (heading, body, label, kind) = words(&confirm, image.conversations.len());
    let modal = view_dialog::modal(ctx, egui::Id::unique("image-confirm-window")).show(ctx, |ui| {
        ui.set_width(360.0);
        view_dialog::heading(ui, heading);
        ui.label(body);
        let buttons = view_dialog::buttons(ui, &[("Cancel", Kind::Plain), (label, kind)]);
        for (response, name) in buttons.iter().zip(["Cancel", label]) {
            ui.interact(response.rect, confirm_id(name), Sense::hover());
        }
        match (buttons[0].clicked(), buttons[1].clicked()) {
            (true, _) => Some(Answer::Cancel),
            (_, true) => Some(Answer::Go),
            _ => None,
        }
    });
    let close = modal.should_close();
    match modal.inner.or(close.then_some(Answer::Cancel)) {
        Some(Answer::Go) => {
            image.confirm = None;
            actions.push(Action::Image(if confirm.needs_folder {
                image.after_pick = Some(confirm.what);
                ImageAction::PickOutput
            } else {
                match confirm.what {
                    Doomed::One { id, .. } => ImageAction::Delete { id },
                    Doomed::All => ImageAction::ClearAll,
                }
            }));
        }
        Some(Answer::Cancel) => image.confirm = None,
        None => {}
    }
}

/// The heading, text and main button of the window.
fn words(confirm: &Confirm, count: usize) -> (&'static str, String, &'static str, Kind) {
    if confirm.needs_folder {
        let body = "Pick an Output folder first, so your pictures are kept.".to_owned();
        return ("Output folder", body, "Pick folder", Kind::Primary);
    }
    let (body, label) = match &confirm.what {
        Doomed::One { title, .. } => (
            format!(
                "Delete \"{title}\"? The conversation is deleted for good. Its pictures stay \
                 in your Output folder."
            ),
            "Delete",
        ),
        Doomed::All if count == 1 => (
            "Clear 1 conversation? It is deleted for good. Its pictures stay in your Output \
             folder."
                .to_owned(),
            "Clear",
        ),
        Doomed::All => (
            format!(
                "Clear all {count} conversations? They are deleted for good. Their pictures \
                 stay in your Output folder."
            ),
            "Clear",
        ),
    };
    ("Are you sure?", body, label, Kind::Danger)
}

#[cfg(test)]
#[path = "image_list_tests.rs"]
mod tests;
