//! The Folder button: the user's own voice samples folder. The choice is saved in the
//! configuration file; ready-made voice files in it are copied in, and every new recording
//! becomes a voice. The folder is only read.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, TryRecvError};

use slimllm_core::models::places::Places;
use slimllm_voice::prepare::{self, Outcome};

use super::VoiceBackend;
use crate::state::GuiState;

impl VoiceBackend {
    pub(super) fn choose_folder(&mut self, state: &mut GuiState) {
        let start = self.options.config.clips_dir.clone();
        let start = start.unwrap_or_else(|| self.options.data_dir.clone());
        if let Some(folder) = crate::folder_dialog::pick_voice_folder(&start) {
            self.use_folder(state, folder);
        }
    }

    /// Saves the folder, then makes its voices on a thread of their own.
    pub(super) fn use_folder(&mut self, state: &mut GuiState, folder: PathBuf) {
        if let Some(path) = &self.options.config_path
            && let Err(error) = slimllm_core::voice_config::remember_clips_dir(path, &folder)
        {
            state.voice.folder_note = format!("The folder could not be saved: {error}");
            return;
        }
        self.options.config.clips_dir = Some(folder.clone());
        let data_dir = &self.options.data_dir;
        let models = self
            .options
            .config
            .resolve_models_dir(&self.options.install_dir);
        let voices = self.options.config.resolve_voices_dir(data_dir);
        let cloning = slimllm_voice::manifest::model_folder(
            "pocket-tts-cloning",
            &models,
            &Places::load(data_dir),
        );
        let encoder = self.options.encoder.clone();
        let wake = self.wake.clone();
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("slimllm-voice-folder".into())
            .spawn(move || {
                let mut found = Found::default();
                let mut problem = copy_ready(&folder, &voices, &mut found).err();
                // The cloning model is only needed for a recording that has no voice yet.
                if has_new_recording(&folder, &voices) {
                    match encoder(&models) {
                        Ok(mut encoder) => {
                            let made = make_voices(&folder, &voices, encoder.as_mut(), &mut found);
                            problem = problem.or(made.err());
                        }
                        Err(error) => {
                            problem = Some(format!(
                                "Making voices from recordings needs the voice-cloning model \
                                 in {}: {error}",
                                cloning.display()
                            ));
                        }
                    }
                } else {
                    note_recordings(&folder, &mut found);
                }
                let _ = tx.send(found.note(problem));
                wake();
            });
        match spawned {
            Ok(_) => {
                self.adding = Some(rx);
                state.voice.adding = true;
                state.voice.folder_note = "Adding your voices...".into();
            }
            Err(error) => state.voice.folder_note = format!("Could not add voices: {error}"),
        }
    }

    pub(super) fn poll_folder(&mut self, state: &mut GuiState) {
        let Some(adding) = &self.adding else {
            return;
        };
        let note = match adding.try_recv() {
            Ok(note) => note,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => "Adding voices stopped unexpectedly.".into(),
        };
        self.adding = None;
        self.setup_state(state);
        state.voice.adding = false;
        state.voice.folder_note = note;
    }
}

/// What one Folder choice found, by voice name.
#[derive(Default)]
struct Found {
    added: BTreeSet<String>,
    kept: BTreeSet<String>,
    skipped: Vec<String>,
}

impl Found {
    fn note(&self, problem: Option<String>) -> String {
        let added = self.added.len();
        let kept = self.kept.difference(&self.added).count();
        if added + kept == 0 && self.skipped.is_empty() {
            return problem
                .unwrap_or_else(|| "No voices or .wav recordings were found there.".into());
        }
        let plural = if added == 1 { "" } else { "s" };
        let mut note = format!("{added} voice{plural} added, {kept} already there.");
        if let Some(first) = self.skipped.first() {
            note.push_str(&format!(" {} skipped ({first}).", self.skipped.len()));
        }
        if let Some(problem) = problem {
            note.push(' ');
            note.push_str(&problem);
        }
        note
    }
}

fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(extension))
}

fn files(folder: &Path) -> impl Iterator<Item = PathBuf> {
    std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.is_file())
}

/// A voice file is a few hundred KB; anything this big is a model that happens to be there.
const LARGEST_VOICE: u64 = 20 * 1024 * 1024;

fn copy_ready(folder: &Path, voices_dir: &Path, found: &mut Found) -> Result<(), String> {
    for file in files(folder).filter(|p| has_extension(p, "safetensors")) {
        let small = file.metadata().is_ok_and(|m| m.len() <= LARGEST_VOICE);
        let Some(name) = prepare::voice_name(&file).filter(|_| small) else {
            continue;
        };
        let target = voices_dir.join(format!("{name}.safetensors"));
        if target.exists() {
            found.kept.insert(name);
            continue;
        }
        std::fs::create_dir_all(voices_dir)
            .and_then(|()| std::fs::copy(&file, &target))
            .map_err(|error| format!("Could not copy {name}: {error}"))?;
        found.added.insert(name);
    }
    Ok(())
}

fn has_new_recording(folder: &Path, voices_dir: &Path) -> bool {
    files(folder)
        .filter(|p| has_extension(p, "wav"))
        .any(|file| match prepare::voice_name(&file) {
            Some(name) => !voices_dir.join(format!("{name}.safetensors")).exists(),
            None => true,
        })
}

/// With nothing new to make, the recordings already there are still worth counting.
fn note_recordings(folder: &Path, found: &mut Found) {
    let names = files(folder)
        .filter(|p| has_extension(p, "wav"))
        .filter_map(|p| prepare::voice_name(&p));
    found.kept.extend(names);
}

fn make_voices(
    folder: &Path,
    voices_dir: &Path,
    encoder: &mut dyn prepare::VoiceEncoder,
    found: &mut Found,
) -> Result<(), String> {
    let options = prepare::Options {
        name: None,
        force: false,
        model_revision: slimllm_voice::encoder::cloning_revision(),
    };
    let outcomes = prepare::prepare(&[folder.to_path_buf()], voices_dir, encoder, &options)
        .map_err(|error| format!("Could not add voices: {error}"))?;
    for outcome in outcomes {
        match outcome {
            Outcome::Prepared { name } => {
                found.added.insert(name);
            }
            Outcome::Exists { name } => {
                found.kept.insert(name);
            }
            // Other files that happen to be in the folder are not worth mentioning.
            Outcome::Skipped { source, reason }
                if ["wav", "mp3", "flac", "m4a", "ogg"]
                    .iter()
                    .any(|known| has_extension(&source, known)) =>
            {
                let name = source.file_name().unwrap_or_default().to_string_lossy();
                found.skipped.push(format!("{name}: {reason}"));
            }
            Outcome::Skipped { .. } => {}
        }
    }
    Ok(())
}
