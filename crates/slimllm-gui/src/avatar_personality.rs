//! The Assistant tab's personalities: the picker in the right pane, and the second pane
//! that opens beside it to write one (`slimllm_core::personalities`).

use std::path::{Path, PathBuf};

use eframe::egui::{self, Button, ComboBox, TextEdit};
use slimllm_core::chat_tools::MAX_NAME_CHARS;
use slimllm_core::personalities::{DEFAULT, MAX_WORDS_CHARS, Personalities};

use crate::state::{GuiState, Tool};
use crate::theme;
use crate::voice_state::{VoiceCommand, VoiceGui};

#[derive(Debug, Default)]
pub struct Personas {
    pub book: Personalities,
    data_dir: Option<PathBuf>,
    /// The second pane is open.
    pub open: bool,
    /// The name while it is being typed: whose, and the text.
    name: Option<(String, String)>,
    /// Delete was pressed once, for this one.
    delete: Option<String>,
    /// The file could not be read; nothing is written over it.
    unreadable: bool,
    error: Option<String>,
}

impl Personas {
    pub fn open_in(&mut self, data_dir: &Path) {
        self.data_dir = Some(data_dir.to_path_buf());
        self.reload();
    }

    pub fn reload(&mut self) {
        let Some(dir) = &self.data_dir else { return };
        match Personalities::load(dir) {
            Ok(book) => {
                self.book = book;
                self.unreadable = false;
                self.error = None;
            }
            Err(error) => {
                self.unreadable = true;
                self.error = Some(error.to_string());
            }
        }
    }

    fn save(&mut self) {
        let Some(dir) = &self.data_dir else { return };
        if !self.unreadable {
            self.error = self.book.save(dir).err().map(|error| error.to_string());
        }
    }
}

impl VoiceGui {
    /// What is spoken with now. An avatar's voice that is gone falls back to the picker's.
    #[must_use]
    pub fn speaking_voice(&self) -> &str {
        let own = self.avatar_voice.as_ref();
        own.filter(|name| self.voices.contains(name))
            .unwrap_or(&self.prefs.voice)
    }

    /// Called every frame with the avatar's voice, if it has one.
    pub(crate) fn use_avatar_voice(&mut self, voice: Option<String>) {
        if self.avatar_voice == voice {
            return;
        }
        self.avatar_voice = voice;
        if self.running() {
            let now = self.speaking_voice().to_string();
            self.commands.push(VoiceCommand::SetVoice(now));
        }
    }
}

impl GuiState {
    /// In the Assistant tab the avatar speaks with its own voice, when it has one. Going to
    /// another tab does not change the voice in the middle of an answer.
    pub(crate) fn sync_avatar_voice(&mut self) {
        let answering = self.voice.is_speaking() || self.streaming.is_some();
        if self.tool != Tool::Assistant && answering && self.voice.avatar_voice.is_some() {
            return;
        }
        let own = (self.tool == Tool::Assistant)
            .then(|| {
                self.avatar
                    .personas
                    .book
                    .voice(self.avatar.chosen.as_deref())
            })
            .flatten()
            .map(str::to_owned);
        self.voice.use_avatar_voice(own);
    }

    /// Puts the current avatar's personality in charge of the gestures.
    pub(crate) fn use_personality(&mut self) {
        let gestures = &mut self.avatar_view.gestures;
        gestures.chosen.clone_from(&self.avatar.chosen);
        let now = self.avatar.personas.book.of(self.avatar.chosen.as_deref());
        gestures.own = now.map(|p| {
            let own = p.gestures_off.as_ref();
            own.unwrap_or_else(|| gestures.avatars_own()).clone()
        });
    }

    /// Keeps a ticked or unticked gesture with the personality it belongs to.
    fn keep_gestures(&mut self) {
        let Some(off) = &self.avatar_view.gestures.own else {
            return;
        };
        // The same as the avatar's own is no override.
        let new = (off != self.avatar_view.gestures.avatars_own()).then(|| off.clone());
        let avatar = self.avatar.chosen.clone();
        let book = &mut self.avatar.personas.book;
        let Some(name) = book.of(avatar.as_deref()).map(|p| p.name.clone()) else {
            return;
        };
        if let Some(found) = book.get_mut(&name)
            && found.gestures_off != new
        {
            found.gestures_off = new;
            self.avatar.personas.save();
        }
    }

    /// What the model is told first: in the Assistant tab the avatar's personality, and
    /// otherwise, or with Default, what Chat's personality says.
    pub(crate) fn system_words(&self) -> Option<String> {
        let own = (self.tool == Tool::Assistant)
            .then(|| self.avatar.personas.book.of(self.avatar.chosen.as_deref()))
            .flatten()
            .and_then(|p| p.system_message());
        own.or_else(|| {
            self.chat
                .system_prompt
                .clone()
                .filter(|p| !p.trim().is_empty())
        })
    }
}

pub(crate) fn picker_id() -> egui::Id {
    egui::Id::unique("slimllm-personality-picker")
}

pub(crate) fn edit_id() -> egui::Id {
    egui::Id::unique("slimllm-personality-edit")
}

pub(crate) fn new_id() -> egui::Id {
    egui::Id::unique("slimllm-personality-new")
}

pub(crate) fn voice_id() -> egui::Id {
    egui::Id::unique("slimllm-personality-voice")
}

pub(crate) fn words_id() -> egui::Id {
    egui::Id::unique("slimllm-personality-words")
}

/// In the right pane: which personality the avatar has.
pub(crate) fn picker(ui: &mut egui::Ui, state: &mut GuiState) {
    state.use_personality();
    let avatar = state.avatar.chosen.clone();
    let personas = &mut state.avatar.personas;
    let current = personas
        .book
        .of(avatar.as_deref())
        .map_or_else(|| DEFAULT.to_owned(), |p| p.name.clone());
    ui.label("Personality");
    let mut picked = None;
    let combo = ComboBox::from_id_salt("personality-picker")
        .width(ui.available_width())
        .truncate()
        .selected_text(current.as_str())
        .show_ui(ui, |ui| {
            let names = personas.book.list.iter().map(|p| p.name.as_str());
            for name in std::iter::once(DEFAULT).chain(names) {
                if ui.selectable_label(current == name, name).clicked() {
                    picked = Some(name.to_owned());
                }
            }
        });
    ui.interact(combo.response.rect, picker_id(), egui::Sense::hover());
    ui.horizontal(|ui| {
        let width = (ui.available_width() - theme::SP2) / 2.0;
        let size = egui::vec2(width, theme::CONTROL_HEIGHT);
        let edit = ui
            .add(Button::new("Edit").selected(personas.open).min_size(size))
            .on_hover_text("Name, words and gestures of this personality");
        ui.interact(edit.rect, edit_id(), egui::Sense::hover());
        if edit.clicked() {
            personas.open = !personas.open;
        }
        let new = ui
            .add_enabled(!personas.unreadable, Button::new("New").min_size(size))
            .on_hover_text("Write a new personality for this avatar");
        ui.interact(new.rect, new_id(), egui::Sense::hover());
        if new.clicked() {
            picked = Some(personas.book.add());
            personas.open = true;
        }
    });
    if let Some(error) = &personas.error {
        ui.colored_label(theme::colors(ui).danger, error);
    }
    if let Some(name) = picked {
        personas.book.choose(avatar.as_deref(), &name);
        personas.name = None;
        personas.save();
        state.use_personality();
    }
}

/// The second pane: write the personality of the current avatar.
pub(crate) fn pane(ui: &mut egui::Ui, state: &mut GuiState) {
    ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
    egui::ScrollArea::vertical()
        .id_salt("personality-scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            egui::Frame::new()
                .inner_margin(egui::Margin {
                    right: theme::SP3 as i8,
                    ..Default::default()
                })
                .show(ui, |ui| contents(ui, state));
        });
}

fn contents(ui: &mut egui::Ui, state: &mut GuiState) {
    state.use_personality();
    ui.horizontal(|ui| {
        ui.label(theme::title("Personality"));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Close").clicked() {
                state.avatar.personas.open = false;
            }
        });
    });
    ui.add_space(theme::SP2);
    let avatar = state.avatar.chosen.clone();
    let current = state.avatar.personas.book.of(avatar.as_deref());
    match current.map(|p| p.name.clone()) {
        Some(name) => own(ui, state, &name),
        None => {
            crate::view_switches::assistant_name(ui, state);
            first_words(ui, state);
        }
    }
    ui.add_space(theme::SP2);
    voice(ui, state);
    ui.add_space(theme::SP2);
    crate::avatar_gestures::section(ui, state);
    state.keep_gestures();
}

/// The voice of the chosen personality, or with Default of the avatar.
fn voice(ui: &mut egui::Ui, state: &mut GuiState) {
    if !state.voice.available {
        return;
    }
    let avatar = state.avatar.chosen.clone();
    let book = &state.avatar.personas.book;
    let (current, none) = match book.of(avatar.as_deref()) {
        Some(found) => (found.voice.clone(), "The avatar's voice"),
        None => (
            book.voices
                .get(avatar.as_deref().unwrap_or_default())
                .cloned(),
            "The same as in Chat",
        ),
    };
    ui.label("Voice");
    let mut picked = None;
    let combo = ComboBox::from_id_salt("personality-voice")
        .width(ui.available_width())
        .truncate()
        .selected_text(current.as_deref().unwrap_or(none))
        .show_ui(ui, |ui| {
            if ui.selectable_label(current.is_none(), none).clicked() {
                picked = Some(None);
            }
            for name in &state.voice.voices {
                let selected = current.as_ref() == Some(name);
                if ui.selectable_label(selected, name).clicked() {
                    picked = Some(Some(name.clone()));
                }
            }
        });
    ui.interact(combo.response.rect, voice_id(), egui::Sense::hover());
    if let Some(voice) = picked {
        let personas = &mut state.avatar.personas;
        personas.book.set_voice(avatar.as_deref(), voice);
        personas.save();
        state.sync_avatar_voice();
    }
    let can_preview = state.voice.is_on() && state.voice.prefs.speak;
    if ui
        .add_enabled(can_preview, Button::new("Preview"))
        .on_hover_text("Hear this voice")
        .on_disabled_hover_text("Turn Voice and Speak on first.")
        .clicked()
    {
        state.voice_preview();
    }
}

/// The words box: the same one with and without a personality, so typing goes on in it.
fn words_box(ui: &mut egui::Ui, words: &mut String, hint: &str, may: bool) -> bool {
    ui.label("Personality in words");
    let field = TextEdit::multiline(words)
        .id(words_id())
        .char_limit(MAX_WORDS_CHARS)
        .desired_rows(8)
        .desired_width(f32::INFINITY)
        .hint_text(hint);
    ui.add_enabled(may, field).changed()
}

/// With Default: writing in the empty box makes a personality with the avatar's name.
fn first_words(ui: &mut egui::Ui, state: &mut GuiState) {
    let avatar = state.avatar.chosen.clone();
    let personas = &mut state.avatar.personas;
    let mut words = String::new();
    let hint = "How it talks and behaves. While this is empty, it uses the personality chosen in \
                Chat.";
    if !words_box(ui, &mut words, hint, !personas.unreadable) || words.is_empty() {
        return;
    }
    let book = &mut personas.book;
    let mut name = book.add();
    if let Some(avatar) = &avatar {
        let numbered = (2..100).map(|number| format!("{avatar} {number}"));
        let free = std::iter::once(avatar.clone())
            .chain(numbered)
            .find_map(|new| book.rename(&name, &new).ok());
        name = free.unwrap_or(name);
    }
    if let Some(new) = book.get_mut(&name) {
        new.words = words;
    }
    book.choose(avatar.as_deref(), &name);
    personas.save();
    state.use_personality();
}

/// Name, words and Delete of one that is not Default.
fn own(ui: &mut egui::Ui, state: &mut GuiState, name: &str) {
    let personas = &mut state.avatar.personas;
    ui.label("Name");
    // A half-typed name of another personality is dropped.
    personas.name.take_if(|(whose, _)| whose != name);
    let typed = personas.name.as_ref().map(|(_, text)| text.clone());
    let mut text = typed.unwrap_or_else(|| name.to_owned());
    let field = ui.add(
        TextEdit::singleline(&mut text)
            .char_limit(MAX_NAME_CHARS)
            .desired_width(f32::INFINITY),
    );
    if field.changed() {
        personas.name = Some((name.to_owned(), text));
    }
    if field.lost_focus()
        && let Some((_, typed)) = personas.name.take()
        && !ui.input(|i| i.key_pressed(egui::Key::Escape))
    {
        match personas.book.rename(name, &typed) {
            Ok(_) => personas.save(),
            Err(why) => personas.error = Some(why),
        }
        return;
    }
    let Some(found) = personas.book.get_mut(name) else {
        return;
    };
    if words_box(ui, &mut found.words, "How it talks and behaves", true) {
        personas.save();
    }
    let sure = personas.delete.as_deref() == Some(name);
    let delete = ui.button(if sure { "Really delete?" } else { "Delete" });
    if delete.clicked() {
        if sure {
            personas.book.remove(name);
            personas.delete = None;
            personas.save();
        } else {
            personas.delete = Some(name.to_owned());
        }
    }
}

#[cfg(test)]
#[path = "avatar_personality_tests.rs"]
mod tests;
