//! Disposable sample data for the GUI's self-capture path.

use std::collections::HashSet;
use std::fs;

use slimllm_audio::book::BookSettings;
use slimllm_audio::narrators::{AccentTag, GenderTag, Narrator};
use slimllm_audio::session::Session;
use slimllm_audio::traits::VoiceRef;
use slimllm_audio::words::WordRule;
use slimllm_audio::worker::GenState;

use crate::audio_gen::ExportState;
use crate::state::GuiState;

pub(crate) fn install(state: &mut GuiState) {
    let source = (1..=12)
        .map(|number| format!("Sample line {number:02} for the book table."))
        .collect::<Vec<_>>()
        .join(" ");
    let mut session =
        match Session::from_text("The Sample Book", source, BookSettings::default(), None) {
            Ok(session) => session,
            Err(error) => {
                tracing::error!("sample book could not be created: {error}");
                return;
            }
        };

    for number in 1..=12 {
        let id = number.to_string();
        let narrator = if number <= 6 { "Avery" } else { "Morgan" };
        if let Err(error) = session.set_line_narrator(&id, Some(narrator.to_owned())) {
            tracing::error!("sample narrator could not be assigned: {error}");
        }
    }
    for id in ["2", "4", "8"] {
        if write_sample_audio(&session, id)
            && let Err(error) = session.record_line_done(
                id,
                Some(if id == "8" { "Morgan" } else { "Avery" }.to_owned()),
                "Sample Voice".into(),
                1.2,
            )
        {
            tracing::error!("sample audio status could not be recorded: {error}");
        }
    }
    if let Err(error) = session.edit_line_text("4", "This edited sample line has stale audio.") {
        tracing::error!("sample stale status could not be set: {error}");
    }
    if let Err(error) = session.record_line_failure("6", "Example generation failure") {
        tracing::error!("sample failed status could not be set: {error}");
    }

    state.audio.book.install_session(session);
    state.audio.narrators.narrators = vec![
        sample_narrator(
            "Avery",
            "fake",
            "alice",
            [214, 105, 111, 255],
            AccentTag::Us,
            GenderTag::Female,
        ),
        sample_narrator(
            "Morgan",
            "fake",
            "bob",
            [87, 148, 209, 255],
            AccentTag::Uk,
            GenderTag::Male,
        ),
        sample_narrator(
            "Riley",
            "other-engine",
            "reader",
            [130, 118, 173, 255],
            AccentTag::Other,
            GenderTag::Other,
        ),
    ];
    state
        .audio
        .narrators
        .set_engine(Some("fake".into()), vec!["alice".into(), "bob".into()]);
    state.audio.book.selection = HashSet::from(["3".into(), "4".into()]);
    state.audio.book.anchor = Some("3".into());
}

pub(crate) fn install_generate_preview(state: &mut GuiState) {
    install(state);
    state.audio.loaded_model = Some("Fake Audio Model".into());
    state.audio.generating = true;
    state.audio.generation.phase = GenState::Processing;
    state.audio.generation.progress_done = 3;
    state.audio.generation.progress_total = 12;
    // Line 4 is being spoken now (its row shows the spinner).
    state.audio.generation.generating_line = Some("4".into());
    state.audio.book.selection = HashSet::from(["3".into()]);
    state.audio.book.anchor = Some("3".into());
}

pub(crate) fn install_export_preview(state: &mut GuiState) {
    install(state);
    state.audio.loaded_model = Some("Fake Audio Model".into());
    state.audio.generation.export_state = ExportState::Exporting;
    state.audio.generation.export_percent = 40;
    state.audio.generation.live_streaming = true;
}

pub(crate) fn install_narrator_manager_preview(state: &mut GuiState) {
    install(state);
    state.audio.narrators.manager_open = true;
    state.audio.narrators.select(Some("Avery"));
}

pub(crate) fn install_word_replacer_preview(state: &mut GuiState) {
    install(state);
    state.audio.words.open = true;
    state.audio.words.list_name = "Book style".into();
    state.audio.words.rules = vec![
        WordRule {
            find: "colour".into(),
            replace: "color".into(),
            whole_word: true,
            match_case: false,
        },
        WordRule {
            find: "Mr.".into(),
            replace: "Mister".into(),
            whole_word: false,
            match_case: true,
        },
    ];
}

fn write_sample_audio(session: &Session, line_id: &str) -> bool {
    let path = match session.audio_path(line_id) {
        Ok(path) => path,
        Err(error) => {
            tracing::error!("sample audio path is unavailable: {error}");
            return false;
        }
    };
    let Some(parent) = path.parent() else {
        tracing::error!("sample audio path has no parent directory");
        return false;
    };
    if let Err(error) = fs::create_dir_all(parent).and_then(|()| fs::write(path, b"sample audio")) {
        tracing::error!("sample audio file could not be created: {error}");
        return false;
    }
    true
}

fn sample_narrator(
    name: &str,
    engine: &str,
    preset: &str,
    color: [u8; 4],
    accent: AccentTag,
    gender: GenderTag,
) -> Narrator {
    Narrator {
        name: name.into(),
        engine: engine.into(),
        voice: VoiceRef::Preset(preset.into()),
        speed: 1.0,
        pitch_semitones: 0.0,
        style: None,
        color,
        accent,
        gender,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use slimllm_audio::book::LineStatus;

    use super::{install, install_export_preview, install_generate_preview};

    #[test]
    fn screenshot_sample_has_twelve_rows_two_voices_selection_and_mixed_statuses() {
        let mut state = crate::view::tests::state();
        state.audio.enabled = true;

        install(&mut state);

        assert_eq!(state.audio.book.rows.len(), 12);
        assert_eq!(state.audio.narrators.narrators.len(), 3);
        assert_eq!(state.audio.book.selection.len(), 2);
        assert_eq!(state.audio.book.rows[1].status, LineStatus::Done);
        assert_eq!(state.audio.book.rows[3].status, LineStatus::Stale);
        assert_eq!(state.audio.book.rows[5].status, LineStatus::Failed);
        assert_eq!(state.audio.book.rows[0].narrator.as_deref(), Some("Avery"));
        assert_eq!(
            state.audio.book.rows[11].narrator.as_deref(),
            Some("Morgan")
        );
        assert_eq!(
            state.audio.narrators.narrators[2].needs_engine(Some("fake")),
            Some("needs other-engine".into())
        );
    }

    #[test]
    fn generation_preview_has_processing_progress_a_failed_line_and_one_selection() {
        let mut state = crate::view::tests::state();
        state.audio.enabled = true;

        install_generate_preview(&mut state);

        assert_eq!(state.audio.generation.progress_text(), "Processing 3/12");
        assert!(state.audio.generating);
        assert_eq!(state.audio.book.rows[5].status, LineStatus::Failed);
        assert_eq!(state.audio.book.selection, HashSet::from(["3".into()]));
    }

    #[test]
    fn export_preview_shows_progress_and_a_live_stream() {
        let mut state = crate::view::tests::state();
        state.audio.enabled = true;

        install_export_preview(&mut state);

        assert_eq!(state.audio.generation.export_label(), "Exporting 40%");
        assert!(state.audio.generation.live_streaming);
        assert!(
            state
                .audio
                .book
                .rows
                .iter()
                .any(|row| row.status == LineStatus::Done)
        );
    }
}
