//! Shared sound output, resampling, WAV, file playback and live playback support.

pub mod audio_in;
pub mod audio_out;
mod current_device;
pub mod error;
pub mod fake_out;
mod feed;
mod input_queue;
pub mod live;
mod live_worker;
mod output_queue;
mod output_stream;
pub mod player;
mod player_worker;
pub mod resample;
pub mod stream_resample;
pub mod wav;

pub use audio_in::{CAPTURE_FRAME, CAPTURE_RATE, MicCapture, input_device_names};
pub use audio_out::{AudioOut, CpalOut, output_device_names};
pub use error::SoundError;
pub use fake_out::{FakeOut, PlayedChunk};
pub use live::{LiveClip, LivePlayer};
pub use player::{PlayEvent, PlayItem, Player};

/// Whether a stream that reported this must be opened again. The others are remarks on a
/// stream that goes on: a hiccup, or a system that moved it to another device by itself.
fn ends_stream(kind: cpal::ErrorKind) -> bool {
    use cpal::ErrorKind::{DeviceChanged, RealtimeDenied, Xrun};
    !matches!(kind, DeviceChanged | RealtimeDenied | Xrun)
}

#[cfg(test)]
mod tests {
    use cpal::ErrorKind;

    #[test]
    fn a_hiccup_does_not_end_a_stream_but_a_changed_device_does() {
        for goes_on in [
            ErrorKind::Xrun,
            ErrorKind::RealtimeDenied,
            ErrorKind::DeviceChanged,
        ] {
            assert!(!super::ends_stream(goes_on), "{goes_on:?}");
        }
        for ends in [ErrorKind::StreamInvalidated, ErrorKind::DeviceNotAvailable] {
            assert!(super::ends_stream(ends), "{ends:?}");
        }
    }
}
