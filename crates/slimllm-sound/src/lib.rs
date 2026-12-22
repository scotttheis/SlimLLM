//! Shared sound output, resampling, WAV, file playback and live playback support.

pub mod audio_in;
pub mod audio_out;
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
