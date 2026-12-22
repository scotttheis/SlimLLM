//! Audio MCP tool parameters. Every field has a doc comment: it becomes the parameter's
//! description, which `tests/contract.rs` requires (task 14.1).

use super::*;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AudioBookParams {
    /// Name of a saved book, as listed by audio_list_books.
    pub name: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AudioNarratorNameParams {
    /// Name of a saved narrator, as listed by audio_list_narrators.
    pub name: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AudioEditLineParams {
    /// Line ID from audio_get_book.
    pub line_id: String,
    /// The new text for that line.
    pub text: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AudioRenameBookParams {
    /// New name for the open book (also its folder name when saved).
    pub name: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AudioWordRuleParams {
    /// Text to look for.
    pub find: String,
    /// Text to put in its place (how it should be spoken).
    pub replace: String,
    /// Match whole words only.
    pub whole_word: bool,
    /// Match upper and lower case exactly.
    pub match_case: bool,
}

impl From<AudioWordRuleParams> for WordRule {
    fn from(rule: AudioWordRuleParams) -> Self {
        Self {
            find: rule.find,
            replace: rule.replace,
            whole_word: rule.whole_word,
            match_case: rule.match_case,
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AudioWordListParams {
    /// Name of a saved word list, as listed by audio_list_word_lists.
    pub name: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AudioSaveWordListParams {
    /// Name to save the list under (replaces a list with that name).
    pub name: String,
    /// Replacement rules, applied in this order.
    pub rules: Vec<AudioWordRuleParams>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AudioApplyWordRulesParams {
    /// Replacement rules, applied in this order to every line of the open book.
    pub rules: Vec<AudioWordRuleParams>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AudioCreateBookParams {
    /// Name of the new book.
    pub name: String,
    /// The book's text.
    pub text: String,
    /// Narrator for every line; default: none (the model's first voice).
    pub narrator: Option<String>,
    /// `sentence` (default) or `paragraph`: how the text is split into lines.
    pub split: Option<String>,
    /// Pause between lines in the export, in milliseconds (at most 60000).
    pub pause_line_ms: Option<u32>,
    /// Pause between sentences inside a long line, in milliseconds (at most 60000).
    pub pause_sentence_ms: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AudioPasteTextParams {
    /// Name of the new book.
    pub name: String,
    /// HTML uses paragraph, heading, list and line-break structure. Script/style/head content is omitted.
    pub html: Option<String>,
    /// Plain text is used when HTML is absent or contains no readable text.
    pub text: Option<String>,
    /// Narrator for every line; default: none (the model's first voice).
    pub narrator: Option<String>,
    /// `sentence` (default) or `paragraph`: how the text is split into lines.
    pub split: Option<String>,
    /// Pause between lines in the export, in milliseconds (at most 60000).
    pub pause_line_ms: Option<u32>,
    /// Pause between sentences inside a long line, in milliseconds (at most 60000).
    pub pause_sentence_ms: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AudioRegenerateAllParams {
    /// Ready Audio model ID from audio_list_models. Defaults to the first ready model.
    pub model: Option<String>,
    /// `cpu` or `gpu`; overrides [audio] device for this job. GPU holds the shared GPU lease.
    pub device: Option<AudioDeviceParam>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AudioConvertParams {
    /// A .pt/.pth file or a folder containing PyTorch model files.
    pub path: PathBuf,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AudioImportBookParams {
    /// Name of the new book.
    pub name: String,
    /// Full path of a .txt or .epub file on the SlimLLM computer.
    pub path: PathBuf,
    /// Narrator for every line; default: none (the model's first voice).
    pub narrator: Option<String>,
    /// `sentence` (default) or `paragraph`: how the text is split into lines.
    pub split: Option<String>,
    /// Pause between lines in the export, in milliseconds (at most 60000).
    pub pause_line_ms: Option<u32>,
    /// Pause between sentences inside a long line, in milliseconds (at most 60000).
    pub pause_sentence_ms: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AudioNarratorParams {
    /// Name of the new narrator (must not exist yet).
    pub name: String,
    /// Ready Audio model ID from audio_list_models.
    pub model: String,
    /// One of that model's preset voices.
    pub voice: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AudioNarratorFileParams {
    /// Name of the new narrator (must not exist yet).
    pub name: String,
    /// Ready Audio model ID from audio_list_models.
    pub model: String,
    /// Full path of the voice file on the SlimLLM computer.
    pub path: PathBuf,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AudioClipNarratorParams {
    /// Name of the new narrator (must not exist yet).
    pub name: String,
    /// Ready Audio model ID from audio_list_models.
    pub model: String,
    /// Full path of the .wav reference clip on the SlimLLM computer.
    pub path: PathBuf,
    /// Cloning models only: `auto` (default; uses the clip's .reference.txt when present),
    /// `xvector` (voice only; for a clip whose text does not match), or `icl` (voice and
    /// words; refused without a .reference.txt).
    pub clone_mode: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AudioUpdateNarratorParams {
    /// The narrator's current name.
    pub old_name: String,
    /// A new name; omit to keep it.
    pub name: Option<String>,
    /// Supply `model` and `preset` together to switch to a model preset voice.
    pub model: Option<String>,
    /// A preset voice of `model`; supply both together.
    pub preset: Option<String>,
    /// Speaking speed, 0.5 to 2.0.
    pub speed: Option<f32>,
    /// Pitch shift in semitones, -12 to 12.
    pub pitch_semitones: Option<f32>,
    /// Style or emotion instruction, for models that support one.
    pub style: Option<String>,
    /// Set true to clear the current style; omit to leave it unchanged.
    pub clear_style: Option<bool>,
    /// Display color as four numbers 0-255: red, green, blue, alpha.
    pub color: Option<[u8; 4]>,
    /// `us`, `uk` or `other`.
    pub accent: Option<String>,
    /// `m`, `f` or `other`.
    pub gender: Option<String>,
    /// Clip narrators only: `auto` (re-read the clip's .reference.txt), `xvector` (voice
    /// only) or `icl` (voice and words; needs a .reference.txt).
    pub clone_mode: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AudioSetNarratorParams {
    /// Existing narrator name, or null to clear the assignment.
    pub narrator: Option<String>,
    /// Omit to set every line; otherwise update only these line IDs.
    pub line_ids: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AudioSetPausesParams {
    /// Pause between lines in the export, in milliseconds (at most 60000); omit to keep it.
    pub pause_line_ms: Option<u32>,
    /// Pause between sentences inside a long line, in milliseconds (at most 60000); omit to keep it.
    pub pause_sentence_ms: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AudioGenerateParams {
    /// Ready Audio model ID from audio_list_models. Defaults to the first ready model.
    pub model: Option<String>,
    /// Overrides [audio] device for this job. GPU generation holds the shared GPU lease.
    pub device: Option<AudioDeviceParam>,
    /// Omit to generate all unfinished lines; otherwise generate only these unfinished line IDs.
    pub line_ids: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AudioRegenParams {
    /// Line ID from audio_get_book.
    pub line_id: String,
    /// Ready Audio model ID from audio_list_models. Defaults to the first ready model.
    pub model: Option<String>,
    /// `cpu` or `gpu`; overrides [audio] device for this job. GPU holds the shared GPU lease.
    pub device: Option<AudioDeviceParam>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AudioPlaybackParams {
    /// Omit to play every completed line from the beginning; otherwise play these completed line IDs in book order.
    pub line_ids: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AudioSayParams {
    /// The text to speak.
    pub text: String,
    /// Full path of the WAV file to write on the SlimLLM computer.
    pub output: PathBuf,
    /// Ready Audio model ID from audio_list_models. Defaults to the first ready model.
    pub model: Option<String>,
    /// A preset voice of the model, e.g. `af_heart` for Kokoro (audio_list_narrators shows
    /// each narrator's voice). Give exactly one of `voice`, `clip` or `prompt`.
    pub voice: Option<String>,
    /// Full path of a WAV reference clip (at least 3 seconds) to copy the voice from.
    pub clip: Option<PathBuf>,
    /// What is said in `clip`; read from a neighbouring .reference.txt when omitted.
    pub transcript: Option<String>,
    /// Full path of a converted .safetensors voice prompt.
    pub prompt: Option<PathBuf>,
    /// Between 0.5 and 2.0; defaults to 1.0.
    pub speed: Option<f32>,
    /// Style or emotion instruction, for models that support one.
    pub style: Option<String>,
    /// `cpu` or `gpu`; overrides [audio] device. GPU holds the shared GPU lease.
    pub device: Option<AudioDeviceParam>,
    /// Replacing an existing WAV requires explicit approval.
    pub overwrite: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AudioLiveStreamParams {
    /// Starting line ID; defaults to the first line in the open book.
    pub from: Option<String>,
    /// Ready Audio model ID from audio_list_models. Defaults to the normal Audio setting.
    pub model: Option<String>,
    /// Overrides [audio] device for this job. GPU synthesis holds the shared GPU lease.
    pub device: Option<AudioDeviceParam>,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum AudioDeviceParam {
    Cpu,
    Gpu,
}

impl From<AudioDeviceParam> for Device {
    fn from(device: AudioDeviceParam) -> Self {
        match device {
            AudioDeviceParam::Cpu => Self::Cpu,
            AudioDeviceParam::Gpu => Self::Gpu,
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AudioExportParams {
    /// Full path of the MP3 or M4B file to write on the SlimLLM computer.
    pub output: PathBuf,
    /// mp3 or m4b; defaults to the output extension or [audio] export_format.
    pub format: Option<String>,
    /// Replacing an existing export requires explicit approval.
    pub overwrite: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AudioReleaseParams {
    /// Release even though the program holding the lease is still running. Ask the user first.
    pub force: Option<bool>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct AudioStatusParams {
    /// Seconds to wait (at most 600) for running generation, direct speech or export to
    /// finish before answering. Default 0: answer at once. Playback is not waited for.
    pub wait_seconds: Option<u64>,
}
