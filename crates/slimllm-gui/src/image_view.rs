//! The Images screen: top bar, conversation list, the turns and the prompt box. Draws only
//! from [`crate::image_state::ImageState`] and asks for work with `Action::Image(..)`.

use eframe::egui::{self, Button, Key, KeyboardShortcut, Modifiers, Rangef, Sense, vec2};
use slimllm_image::ops_types::State as ImageStatusState;

use crate::image_cards::{THUMB, button, sent_message, texture, turn_card};
use crate::image_menu;
use crate::image_state::{ImageAction, MAX_ATTACHED};
use crate::prefs::{PaneWidths, remember_width};
use crate::state::{Action, GuiState};
use crate::theme;

pub(crate) fn input_id() -> egui::Id {
    egui::Id::unique("image-input")
}

/// The Send button, which turns into Stop while a picture is being made.
pub(crate) fn send_id() -> egui::Id {
    egui::Id::unique("image-send")
}

pub(crate) fn attach_id() -> egui::Id {
    egui::Id::unique("image-attach")
}

/// Opens the folder of the created pictures.
pub(crate) fn folder_id() -> egui::Id {
    egui::Id::unique("image-folder")
}

/// Hides or shows the right bar, like View > Hide right bar in Chat and Audio.
pub(crate) fn side_id() -> egui::Id {
    egui::Id::unique("image-side-toggle")
}

/// The "Start from scratch" tick under the prompt box.
pub(crate) fn fresh_id() -> egui::Id {
    egui::Id::unique("image-fresh")
}

/// The note that the last picture could not be copied to the Output folder.
pub(crate) fn warning_id() -> egui::Id {
    egui::Id::unique("image-copy-warning")
}

/// Id of a waiting reference picture's thumbnail.
pub(crate) fn attached_id(index: usize) -> egui::Id {
    egui::Id::unique(("image-attached", index))
}

pub(crate) fn remove_id(index: usize) -> egui::Id {
    egui::Id::unique(("image-remove", index))
}

pub fn top_bar(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    if image_menu::just_shown(ui.ctx()) {
        actions.push(Action::Image(ImageAction::RetryCopies));
    }
    let indent = crate::view::center_indent(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::SP1;
        let start = ui.cursor().left();
        #[cfg(feature = "audio")]
        crate::audio_view::tool_selector(ui, state);
        // Where Audio's tabs start: over the center pane.
        ui.add_space((indent - (ui.cursor().left() - start)).max(theme::SP4));
        image_menu::tools_tab(ui, &mut state.image, actions);
        let tabs_end = ui.min_rect().right();
        ui.spacing_mut().item_spacing.x = theme::SP2;
        let p = theme::colors(ui);
        let image = &state.image;
        let (color, text) = match image.status.state {
            _ if !image.enabled => (p.muted, "Not set up"),
            ImageStatusState::Idle => (p.ok, "Ready"),
            ImageStatusState::Working => (p.accent, "Making a picture"),
            ImageStatusState::Releasing => (p.muted, "Freeing the graphics card"),
            ImageStatusState::Loading => (p.accent, "Loading the picture model"),
        };
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let side = if state.show_side {
                "Hide right bar"
            } else {
                "Show right bar"
            };
            if button(ui, Button::new(side), side_id(), true).clicked() {
                state.show_side = !state.show_side;
            }
            let picked = state.image.output.is_some();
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
            let at = folder.rect;
            image_menu::status(ui, color, text, tabs_end, at.left(), at.center().y);
        });
    });
}

/// The left panel with the saved conversations.
pub fn left_panel(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let (lo, hi) = (theme::SIDE_MIN, theme::SIDE_MAX);
    let saved = state.pane_widths.images_list;
    let shown = egui::Panel::left("images-list")
        .default_size(PaneWidths::open_width(saved, lo, hi, theme::LEFT_WIDTH))
        .size_range(lo..=hi)
        .frame(theme::panel_frame(ui))
        .show(ui, |ui| {
            crate::image_list::conversation_list(ui, &mut state.image, actions)
        });
    let slot = &mut state.pane_widths.images_list;
    remember_width(ui, slot, theme::LEFT_WIDTH, shown.response.rect.width());
}

pub fn central(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    // The Tools tab starts where the center pane does; the status ends where it does.
    let pane = ui.max_rect();
    crate::view::remember_center_left(ui.ctx(), pane.left() + theme::SP4);
    image_menu::remember_center_right(ui.ctx(), pane.right());
    crate::image_list::dialogs(ui.ctx(), &mut state.image, actions);
    crate::image_incoming::collect(ui, actions);
    if let Some(failed) = crate::image_preview::show(ui.ctx()) {
        state.image.error = Some(failed.to_owned());
    }
    egui::Panel::bottom("images-prompt")
        .frame(theme::canvas_frame(ui).inner_margin(egui::Margin::same(theme::SP3 as i8)))
        .resizable(false)
        .show_separator_line(false)
        .show(ui, |ui| prompt_box(ui, state, actions));
    egui::CentralPanel::default()
        .frame(theme::canvas_frame(ui))
        .show(ui, |ui| {
            crate::image_incoming::chat_menu(ui, input_id());
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .stick_to_bottom(true)
                .show(ui, |ui| turns(ui, state, actions));
        });
}

fn turns(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    ui.add_space(theme::SP4);
    let image = &mut state.image;
    let Some(conversation) = image.current.clone() else {
        ui.vertical_centered(|ui| {
            ui.add_space(theme::SP6);
            ui.label(theme::muted(ui, "Describe a picture below and press Send."));
        });
        return;
    };
    // The AI answers on the left half, the user writes on the right half.
    let (left, right) = halves(ui.available_width(), theme::SP6);
    for turn in &conversation.turns {
        side(ui, right, |ui| sent_message(ui, image, turn));
        side(ui, left, |ui| turn_card(ui, image, turn, actions));
    }
    ui.add_space(theme::SP4);
}

/// The left and right halves of a conversation `width` wide, as x offsets from its left edge,
/// with `margin` kept free at both edges. Neither crosses the centre or has a negative width.
fn halves(width: f32, margin: f32) -> (Rangef, Rangef) {
    let centre = (width * 0.5).max(0.0);
    let left = Rangef::new(margin.min(centre), centre);
    let right = Rangef::new(centre, (width - margin).max(centre));
    (left, right)
}

/// Draws `contents` in the column between the offsets of `range`.
fn side(ui: &mut egui::Ui, range: Rangef, contents: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal_top(|ui| {
        let spacing = ui.spacing().item_spacing.x;
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(range.min);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.x = spacing;
            ui.set_width(range.span());
            contents(ui);
        });
    });
}

fn prompt_box(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let width = ui.available_width().min(760.0);
    ui.vertical_centered(|ui| {
        ui.set_max_width(width);
        theme::card_frame(ui).show(ui, |ui| {
            ui.set_width(width - 2.0 * theme::SP3);
            let image = &mut state.image;
            for text in [image.error.as_deref(), image.notice.as_deref()]
                .into_iter()
                .flatten()
            {
                ui.label(theme::muted(ui, text));
            }
            if let Some(warning) = image.output_warning() {
                let note = ui.label(theme::muted(ui, warning));
                ui.interact(note.rect, warning_id(), Sense::hover());
            }
            crate::image_incoming::drop_hint(ui);
            attachments(ui, image);
            let response =
                crate::spell_ui::text_edit(ui, &mut image.input, &state.spelling, |edit| {
                    edit.id(input_id())
                        .hint_text("Describe the picture you want…")
                        .desired_rows(2)
                        .desired_width(f32::INFINITY)
                        // Enter sends; Shift+Enter starts a new line.
                        .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter))
                });
            let enter = response.has_focus()
                && ui.input(|i| i.key_pressed(Key::Enter) && !i.modifiers.shift);
            ui.add_space(theme::SP2);
            ui.horizontal(|ui| {
                let room = image.attached.len() < MAX_ATTACHED;
                let attach = button(ui, Button::new("Attach"), attach_id(), room)
                    .on_hover_text("Add a picture to start from (at most 3)")
                    .on_disabled_hover_text("At most 3 pictures.");
                if attach.clicked() {
                    actions.push(Action::Image(ImageAction::Attach));
                }
                fresh_tick(ui, image);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    send_or_stop(ui, image, actions, enter);
                });
            });
        });
    });
}

/// Shown only when the chat has a picture: without the tick, a message builds on it.
fn fresh_tick(ui: &mut egui::Ui, image: &mut crate::image_state::ImageState) {
    if !image.remembers() {
        return;
    }
    let tick = ui
        .checkbox(&mut image.start_fresh, "Start from scratch")
        .on_hover_text("Make a new picture for this one message, not a change of the last one");
    ui.interact(tick.rect, fresh_id(), Sense::hover());
}

/// Thumbnails of the added pictures, each with a remove button.
fn attachments(ui: &mut egui::Ui, image: &mut crate::image_state::ImageState) {
    if image.attached.is_empty() {
        return;
    }
    let mut remove = None;
    let mut failed = None;
    ui.horizontal(|ui| {
        for (index, path) in image.attached.iter().enumerate() {
            ui.vertical(|ui| {
                match texture(ui.ctx(), path) {
                    Some(texture) => {
                        let picture = egui::Image::from_texture(&texture)
                            .fit_to_exact_size(vec2(THUMB, THUMB));
                        let shown = ui.add(picture.sense(Sense::click()));
                        ui.interact(shown.rect, attached_id(index), Sense::hover());
                        let name = format!("attached-{index}");
                        failed = failed.or(crate::image_preview::clickable(shown, path, &name));
                    }
                    None => {
                        let (rect, _) = ui.allocate_exact_size(vec2(THUMB, THUMB), Sense::hover());
                        ui.painter().rect_filled(
                            rect,
                            theme::RADIUS_CONTROL,
                            theme::colors(ui).border,
                        );
                    }
                }
                let label = Button::new("×").small();
                if button(ui, label, remove_id(index), true)
                    .on_hover_text("Remove")
                    .clicked()
                {
                    remove = Some(index);
                }
            });
        }
        let count = image.attached.len();
        let text = if count == 1 {
            "1 reference picture".to_owned()
        } else {
            format!("{count} reference pictures")
        };
        ui.label(theme::muted(ui, text));
    });
    if let Some(message) = failed {
        image.error = Some(message.to_owned());
    }
    if let Some(index) = remove {
        image.remove_attached(index);
    }
    ui.add_space(theme::SP2);
}

fn send_or_stop(
    ui: &mut egui::Ui,
    image: &crate::image_state::ImageState,
    actions: &mut Vec<Action>,
    enter: bool,
) {
    if image.status.state == ImageStatusState::Working {
        if button(ui, theme::danger_button(ui, "Stop"), send_id(), true).clicked() {
            actions.push(Action::Image(ImageAction::Stop));
        }
        return;
    }
    let blocked = image.send_blocked();
    let send = button(
        ui,
        theme::primary_button(ui, "Send"),
        send_id(),
        blocked.is_none(),
    );
    let send = match blocked {
        Some(reason) => send.on_disabled_hover_text(reason),
        None => send,
    };
    if send.clicked() || (enter && blocked.is_none()) {
        actions.push(Action::Image(ImageAction::Send));
    }
}

#[cfg(test)]
#[path = "image_view_tests.rs"]
mod tests;
