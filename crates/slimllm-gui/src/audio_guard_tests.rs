use slimllm_audio::worker::GenState;

use super::{GuardedOperation, blocked_reason};
use crate::audio_gen::ExportState;
use crate::audio_state::AudioState;

const OPERATIONS: [GuardedOperation; 8] = [
    GuardedOperation::DeleteLines,
    GuardedOperation::DeleteNarrator,
    GuardedOperation::ChangeLineNarrator,
    GuardedOperation::ChangeNarratorVoice,
    GuardedOperation::ClearGenerated,
    GuardedOperation::WordReplacer,
    GuardedOperation::OpenSavedBook,
    GuardedOperation::LoadOrUnload,
];

#[test]
fn generation_and_pause_block_every_guarded_operation() {
    for phase in [GenState::Processing, GenState::Paused] {
        let state = AudioState {
            generating: true,
            generation: crate::audio_gen::AudioGenState {
                phase,
                ..Default::default()
            },
            ..Default::default()
        };
        for operation in OPERATIONS {
            assert_eq!(
                blocked_reason(&state, operation),
                Some("Stop generation first"),
                "{operation:?} while the worker is active"
            );
        }
    }
}

#[test]
fn exporting_blocks_word_replacer_open_saved_and_clear_generated() {
    let state = AudioState {
        generation: crate::audio_gen::AudioGenState {
            export_state: ExportState::Exporting,
            ..Default::default()
        },
        ..Default::default()
    };

    for operation in [
        GuardedOperation::WordReplacer,
        GuardedOperation::OpenSavedBook,
        GuardedOperation::ClearGenerated,
    ] {
        assert_eq!(
            blocked_reason(&state, operation),
            Some("Wait for export to finish")
        );
    }
    assert_eq!(blocked_reason(&state, GuardedOperation::DeleteLines), None);
}

#[test]
fn idle_audio_allows_guarded_operations() {
    let state = AudioState::default();

    for operation in OPERATIONS {
        assert_eq!(blocked_reason(&state, operation), None, "{operation:?}");
    }
}
