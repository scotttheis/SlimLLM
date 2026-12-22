//! Parameters of the voice tools.

use super::*;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct VoiceSayParams {
    /// What to say.
    pub text: String,
    /// Voice name from voice_list; default is the configured voice.
    pub voice: Option<String>,
    /// Full path of a .wav file to write instead of playing on this computer's speakers.
    pub output: Option<String>,
    /// Replace `output` if it exists (only after the user agreed).
    pub overwrite: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct VoiceTranscribeParams {
    /// Full path of a .wav file (any sample rate; stereo is mixed down).
    pub path: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct VoiceRecordParams {
    /// How many seconds to record (1 to 120).
    pub seconds: u32,
    /// Full path of a .wav file to keep the recording in (16 kHz mono). Optional.
    pub output: Option<String>,
    /// Replace `output` if it exists (only after the user agreed).
    pub overwrite: Option<bool>,
    /// Also turn the recording into text.
    pub transcribe: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct VoicePrepareParams {
    /// Full paths of .wav clips, or folders whose top-level .wav files are used.
    pub paths: Vec<String>,
    /// Voice name, only when preparing exactly one clip; default is the file name.
    pub name: Option<String>,
    /// Replace voices that already exist (only after the user agreed).
    pub force: Option<bool>,
    /// Also save this one folder as the user's voice samples folder (`[voice] clips_dir`),
    /// as Chat's Folder button does.
    pub remember: Option<bool>,
}

/// The real engines (Pocket TTS, Moonshine, cpal) and the cloning encoder.
#[must_use]
pub fn real_voice_options(data_dir: &Path, install_dir: &Path) -> VoiceToolOptions {
    VoiceToolOptions {
        factory: Arc::new(slimllm_voice::engines::RealFactory::new_with_install_dir(
            data_dir,
            install_dir,
        )),
        encoder: slimllm_voice::encoder::real_encoder(data_dir),
        cloning_revision: slimllm_voice::encoder::cloning_revision(),
    }
}
