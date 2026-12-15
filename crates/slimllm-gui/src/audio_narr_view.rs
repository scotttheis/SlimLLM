//! Narrator list and Manage Narrators window.

use crate::audio_guard::{GuardedOperation, blocked_reason};
use crate::audio_narr::{AudioNarratorState, NarratorAction};
use crate::audio_narr_list::{accent_name, gender_name};
pub(crate) use crate::audio_narr_list::{has_narrator_options, narrators_section};
use crate::audio_narr_view_ids::{
    add_clip_id, add_preset_id, add_prompt_id, apply_id, delete_id, likeness_id,
    manage_narrator_entry_id, new_name_id,
};
use crate::state::{Action, GuiState};
use crate::theme;
use eframe::egui::{self, Button, Color32, RichText, Sense, TextEdit};
use slimllm_audio::narrators::{
    AccentTag, ClipCloneMode, GenderTag, Narrator, clip_transcript_for_mode,
};
use slimllm_audio::traits::VoiceRef;

/// Draws a normal egui window. File pickers are emitted as actions for the background backend.
pub(crate) fn manage_window(ctx: &egui::Context, state: &mut GuiState, actions: &mut Vec<Action>) {
    if !state.audio.narrators.manager_open {
        return;
    }
    let delete_block = blocked_reason(&state.audio, GuardedOperation::DeleteNarrator);
    let voice_block = blocked_reason(&state.audio, GuardedOperation::ChangeNarratorVoice);
    let busy = state.audio.busy;
    let mut open = true;
    let mut requested = None;
    let screen = ctx.content_rect();
    let width = (screen.width() - 300.0).clamp(180.0, 720.0);
    let position = egui::pos2(
        (screen.right() - width).max(screen.left() + 300.0),
        screen.top() + 96.0,
    );
    crate::view_dialog::window(
        ctx,
        "Manage Narrators",
        &mut open,
        |window| {
            window
                .resizable(true)
                .pivot(egui::Align2::LEFT_TOP)
                .default_pos(position)
                .default_width(width)
        },
        |ui| {
            requested = manager_content(
                ui,
                &mut state.audio.narrators,
                delete_block,
                voice_block,
                busy,
            );
        },
    );
    state.audio.narrators.manager_open = open;
    if let Some(request) = requested
        && let Some(action) = state.audio.request_narrator_action(request)
    {
        actions.push(action);
    }
}

fn manager_content(
    ui: &mut egui::Ui,
    state: &mut AudioNarratorState,
    delete_block: Option<&'static str>,
    voice_block: Option<&'static str>,
    busy: bool,
) -> Option<NarratorAction> {
    let mut request = None;
    ui.columns(2, |columns| {
        columns[0].heading("Narrators");
        let entries: Vec<Narrator> = state.usable().into_iter().cloned().collect();
        if entries.is_empty() {
            columns[0].label(theme::muted(
                &columns[0],
                "No narrators for this model yet.",
            ));
        }
        egui::ScrollArea::vertical()
            .max_height(230.0)
            .show(&mut columns[0], |ui| {
                for narrator in &entries {
                    let selected = state.selected.as_deref() == Some(narrator.name.as_str());
                    let needs = narrator.needs_engine(state.loaded_engine.as_deref());
                    let label = needs.as_ref().map_or_else(
                        || narrator.name.clone(),
                        |message| format!("{}  {message}", narrator.name),
                    );
                    let color = if needs.is_some() {
                        theme::colors(ui).muted
                    } else {
                        Color32::from_rgb(narrator.color[0], narrator.color[1], narrator.color[2])
                    };
                    let response = ui.add(
                        Button::selectable(selected, RichText::new(label).color(color))
                            .min_size(egui::vec2(ui.available_width(), 26.0)),
                    );
                    ui.interact(
                        response.rect,
                        manage_narrator_entry_id(&narrator.name),
                        Sense::hover(),
                    );
                    if response.clicked() {
                        state.select(Some(&narrator.name));
                    }
                }
            });
        columns[1].heading("Settings");
        if state.draft.is_some() {
            let (apply, delete) =
                edit_form(&mut columns[1], state, delete_block, voice_block, busy);
            if apply {
                request = state.request_update();
            } else if delete {
                request = state.request_delete();
            }
        } else {
            columns[1].label("Select a narrator to edit its settings.");
        }
    });
    ui.separator();
    add_form(ui, state, busy, &mut request);
    if let Some(message) = state.message.as_deref() {
        ui.label(RichText::new(message).color(theme::colors(ui).danger));
    }
    request
}

fn add_form(
    ui: &mut egui::Ui,
    state: &mut AudioNarratorState,
    busy: bool,
    request: &mut Option<NarratorAction>,
) {
    ui.heading("Add narrator");
    let name = ui.add(TextEdit::singleline(&mut state.new_name).hint_text("Narrator name"));
    ui.interact(name.rect, new_name_id(), Sense::hover());
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("audio-narrator-new-preset")
            .selected_text(
                state
                    .new_preset
                    .as_deref()
                    .map_or("No engine preset", |preset| preset),
            )
            .show_ui(ui, |ui| {
                for preset in &state.presets {
                    ui.selectable_value(&mut state.new_preset, Some(preset.clone()), preset);
                }
            });
        let enabled = !busy && state.loaded_engine.is_some() && state.new_preset.is_some();
        let add = ui.add_enabled(enabled, Button::new("Add preset"));
        ui.interact(add.rect, add_preset_id(), Sense::hover());
        if add.clicked() {
            *request = state.request_add_preset();
        }
        let clip = ui.add_enabled(
            !busy && state.loaded_engine.is_some(),
            Button::new("Add WAV clip…"),
        );
        ui.interact(clip.rect, add_clip_id(), Sense::hover());
        if clip.clicked() {
            *request = state.request_pick_clip();
        }
        let prompt = ui.add_enabled(
            !busy && state.loaded_engine.is_some(),
            Button::new("Add converted prompt…"),
        );
        ui.interact(prompt.rect, add_prompt_id(), Sense::hover());
        if prompt.clicked() {
            *request = state.request_pick_prompt();
        }
    });
}

fn edit_form(
    ui: &mut egui::Ui,
    state: &mut AudioNarratorState,
    delete_block: Option<&'static str>,
    voice_block: Option<&'static str>,
    busy: bool,
) -> (bool, bool) {
    let Some(before) = state
        .selected
        .as_deref()
        .and_then(|name| state.narrators.iter().find(|item| item.name == name))
        .cloned()
    else {
        return (false, false);
    };
    let presets = state.presets.clone();
    let engine = state.loaded_engine.clone();
    let Some(draft) = state.draft.as_mut() else {
        return (false, false);
    };
    ui.label("Name (type a new one to rename)");
    ui.text_edit_singleline(&mut draft.name);
    let mut selected_voice = match &draft.voice {
        VoiceRef::Preset(name) => Some(name.clone()),
        VoiceRef::Clip { .. } | VoiceRef::Prompt(_) => None,
    };
    let mut voice_picked = false;
    ui.horizontal(|ui| {
        ui.label("Voice");
        if engine.is_some() {
            egui::ComboBox::from_id_salt("audio-narrator-edit-voice")
                .selected_text(
                    selected_voice
                        .as_deref()
                        .map_or("Clip or prompt voice", |voice| voice),
                )
                .show_ui(ui, |ui| {
                    for preset in &presets {
                        if ui
                            .selectable_value(&mut selected_voice, Some(preset.clone()), preset)
                            .changed()
                        {
                            voice_picked = true;
                        }
                    }
                });
        } else {
            ui.label(theme::muted(ui, "Load an Audio model to change voice."));
        }
    });
    if voice_picked && let (Some(engine), Some(preset)) = (engine, selected_voice) {
        draft.engine = engine;
        draft.voice = VoiceRef::Preset(preset);
    }
    likeness_choice(ui, &mut draft.voice);
    ui.add(egui::Slider::new(&mut draft.speed, 0.5..=2.0).text("Speed"));
    ui.add(egui::Slider::new(&mut draft.pitch_semitones, -12.0..=12.0).text("Pitch"));
    let mut style = draft.style.as_ref().map_or(String::new(), String::clone);
    if ui
        .add(TextEdit::singleline(&mut style).hint_text("Style"))
        .changed()
    {
        draft.style = (!style.trim().is_empty()).then_some(style);
    }
    let mut color = Color32::from_rgba_unmultiplied(
        draft.color[0],
        draft.color[1],
        draft.color[2],
        draft.color[3],
    );
    if ui.color_edit_button_srgba(&mut color).changed() {
        draft.color = [color.r(), color.g(), color.b(), color.a()];
    }
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("audio-narrator-edit-accent")
            .selected_text(accent_name(Some(draft.accent)))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut draft.accent, AccentTag::Us, "US");
                ui.selectable_value(&mut draft.accent, AccentTag::Uk, "UK");
                ui.selectable_value(&mut draft.accent, AccentTag::Other, "Other accent");
            });
        egui::ComboBox::from_id_salt("audio-narrator-edit-gender")
            .selected_text(gender_name(Some(draft.gender)))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut draft.gender, GenderTag::Male, "M");
                ui.selectable_value(&mut draft.gender, GenderTag::Female, "F");
                ui.selectable_value(&mut draft.gender, GenderTag::Other, "Other gender");
            });
    });
    let changed_voice = before.name != draft.name
        || before.engine != draft.engine
        || before.voice != draft.voice
        || before.speed != draft.speed
        || before.pitch_semitones != draft.pitch_semitones
        || before.style != draft.style;
    let mut apply = false;
    let mut delete = false;
    ui.horizontal(|ui| {
        let voice_block = changed_voice.then_some(voice_block).flatten();
        let save = ui
            .add_enabled(!busy && voice_block.is_none(), Button::new("Apply changes"))
            .on_disabled_hover_text(
                voice_block.map_or("Wait for the current Audio operation", |reason| reason),
            );
        ui.interact(save.rect, apply_id(), Sense::hover());
        apply = save.clicked();
        let remove = ui
            .add_enabled(!busy && delete_block.is_none(), Button::new("Delete"))
            .on_disabled_hover_text(
                delete_block.map_or("Wait for the current Audio operation", |reason| reason),
            );
        ui.interact(remove.rect, delete_id(), Sense::hover());
        delete = remove.clicked();
    });
    if changed_voice && let Some(reason) = voice_block {
        ui.label(theme::muted(ui, reason));
    }
    if let Some(reason) = delete_block {
        ui.label(theme::muted(ui, reason));
    }
    (apply, delete)
}

/// "Likeness" for a clip narrator (same effect as MCP `clone_mode`): the voice alone, or the
/// voice plus the words the clip says. Shown only for clips that have a `.reference.txt`.
fn likeness_choice(ui: &mut egui::Ui, voice: &mut VoiceRef) {
    let VoiceRef::Clip { wav, transcript } = voice else {
        return;
    };
    let words = clip_transcript_for_mode(wav, ClipCloneMode::Auto)
        .ok()
        .flatten();
    let Some(words) = words else {
        ui.label(theme::muted(
            ui,
            "Likeness: voice only (no .reference.txt beside the clip)",
        ));
        return;
    };
    let mut with_words = transcript.is_some();
    ui.horizontal(|ui| {
        ui.label("Likeness");
        let combo = egui::ComboBox::from_id_salt(likeness_id())
            .selected_text(if with_words {
                "Voice and words"
            } else {
                "Voice only"
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut with_words, false, "Voice only");
                ui.selectable_value(&mut with_words, true, "Voice and words");
            });
        ui.interact(combo.response.rect, likeness_id(), Sense::hover());
    });
    *transcript = with_words.then_some(words);
}

#[cfg(test)]
#[path = "audio_narr_view_tests.rs"]
mod tests;
