//! THE case table for Phase 14 (the project plan): one entry per tool `slimllm mcp` can offer.
//! 14.1 (contract), 14.2 (every tool, good and bad input), 14.4 (real run) and 14.6 (report)
//! all read this table, so a tool cannot be covered in one step and missing in another.
//! A new tool without an entry here fails `tests/contract.rs` (Rule 17).
//!
//! **Effect** decides the MCP hints the tool must carry (checked by the contract test):
//! - `Read`: changes nothing: no files, settings, engine or model state, no program started,
//!   no sound played. `readOnlyHint = true`.
//! - `Adds`: changes something but only adds, starts or pauses: never deletes, replaces or
//!   overwrites saved data, discards unsaved work, or ends work someone started.
//!   `readOnlyHint = false`, `destructiveHint = false`. Anything that may load a model is at
//!   least `Adds` (loading can push another model out of GPU memory).
//! - `Destructive`: may delete, replace or overwrite (also only behind an `overwrite`/`force`
//!   flag), discard the open working copy, stop or cancel running work, restart or stop the
//!   engine, or take the GPU from Chat (the Audio lease). `destructiveHint = true`.
//!
//! `open_world`: talks to things outside SlimLLM's own data (the Internet, the user's
//! configured MCP server programs, a visible terminal). `idempotent`: calling twice is the
//! same as once (only claimed where it is plainly true).
//!
//! `example` is a valid input; `{tmp}` stands for the test's temporary folder (Rule 11) and
//! `{model}` for a chat model the engine lists (the mock engine's in 14.2, a small GGUF in 14.4).
//! `expect` is text a correct, successful result must contain (content text or structured
//! JSON); 14.2 is the first step that calls the tools and checks it.

/// Which 14.2 part a tool belongs to: (a) Engine, (b) Chat, (c) Audio, (d) Voice, (e) Extras, (f) Images.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Area {
    Engine,
    Chat,
    Audio,
    Voice,
    Extras,
    Images,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Read,
    Adds,
    Destructive,
}

/// When the server offers the tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    Always,
    /// `[mcp_server] allow_engine_control = true`.
    EngineControl,
    /// The `audio` feature and `[audio] enabled`.
    Audio,
    /// The `voice` feature and `[voice] enabled`.
    Voice,
}

/// What a successful call needs besides SlimLLM itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    /// A running llama-server (the mock engine in tests).
    Engine,
    /// An embedding model profile (`embedding = true`).
    EmbeddingModel,
    /// GPU memory (14.4 skips it as "GPU busy" while a game uses the GPU).
    Gpu,
    /// A ready Audio speech model (a fake in tests).
    SpeechModel,
    /// Voice's speaking/listening models (fakes in tests).
    VoiceModels,
    /// The Internet.
    Network,
    /// The user's configured `[[mcp]]` servers (the mock MCP server in tests).
    ConfiguredMcp,
    /// A microphone.
    Microphone,
    /// Speakers (sound is played out loud).
    Speakers,
    /// A desktop to open a window on.
    Desktop,
}

#[derive(Clone, Debug)]
pub struct Case {
    pub tool: &'static str,
    pub area: Area,
    pub gate: Gate,
    pub effect: Effect,
    pub idempotent: bool,
    pub open_world: bool,
    pub example: &'static str,
    pub expect: &'static [&'static str],
    pub needs: &'static [Need],
    /// `None`: safe to run for real in 14.4 (temporary config and data); `Some(reason)`: not.
    pub not_real: Option<&'static str>,
    /// In the 14.2 test fixture (mock engine, fake speech engines) some tools cannot
    /// succeed because they start the real `slimllm` program; this is the error text they
    /// must then give instead. Their real success is checked in 14.4.
    pub mock_error: Option<&'static str>,
}

impl Case {
    pub fn example_json(&self) -> serde_json::Value {
        serde_json::from_str(self.example)
            .unwrap_or_else(|e| panic!("{}: example is not JSON: {e}", self.tool))
    }

    /// The 14.2 part letter.
    pub fn part(&self) -> char {
        match self.area {
            Area::Engine => 'a',
            Area::Chat => 'b',
            Area::Audio => 'c',
            Area::Voice => 'd',
            Area::Extras => 'e',
            Area::Images => 'f',
        }
    }
}

const fn c(tool: &'static str, area: Area, effect: Effect, example: &'static str) -> Case {
    let gate = match area {
        Area::Audio => Gate::Audio,
        Area::Voice => Gate::Voice,
        _ => Gate::Always,
    };
    Case {
        tool,
        area,
        gate,
        effect,
        idempotent: false,
        open_world: false,
        example,
        expect: &[],
        needs: &[],
        not_real: None,
        mock_error: None,
    }
}

impl Case {
    const fn expect(mut self, expect: &'static [&'static str]) -> Self {
        self.expect = expect;
        self
    }
    const fn needs(mut self, needs: &'static [Need]) -> Self {
        self.needs = needs;
        self
    }
    const fn control(mut self) -> Self {
        self.gate = Gate::EngineControl;
        self
    }
    const fn idempotent(mut self) -> Self {
        self.idempotent = true;
        self
    }
    const fn open_world(mut self) -> Self {
        self.open_world = true;
        self
    }
    const fn not_real(mut self, reason: &'static str) -> Self {
        self.not_real = Some(reason);
        self
    }
    const fn mock_error(mut self, text: &'static str) -> Self {
        self.mock_error = Some(text);
        self
    }
}

use Area::{Audio as A, Chat as C, Engine as E, Extras as X, Voice as V};
use Effect::{Adds, Destructive as Del, Read};
use Need::*;

/// The engine tools that restart it start the real `slimllm` program, absent in 14.2.
const NO_PROGRAM: &str = "cannot start the background server";
const PLAYS: &str = "plays sound out loud; the tool asks for the user's agreement first";

#[path = "cases_more.rs"]
mod more;

/// Every tool; later ones are in `cases_more.rs`.
pub fn cases() -> Vec<Case> {
    let mut all = listed();
    all.extend(more::cases());
    all
}

fn listed() -> Vec<Case> {
    vec![
        // (a) Engine, models, profiles, doctor, benchmark, errors
        c("list_models", E, Read, "{}").expect(&["models"]),
        c("engine_status", E, Read, "{}").expect(&["running"]),
        c("chat", C, Adds, r#"{"prompt":"Say hi.","max_tokens":16}"#)
            .needs(&[Engine, Gpu]).expect(&["text"]),
        c("load_model", E, Adds, r#"{"model":"{model}"}"#).control().idempotent()
            .needs(&[Engine, Gpu]).expect(&["Loaded"]),
        c("unload_model", E, Adds, r#"{"model":"{model}"}"#).control().idempotent()
            .needs(&[Engine]).expect(&["Unloaded"]),
        c("start_engine", E, Adds, "{}").control().idempotent().expect(&["running"])
            .mock_error(NO_PROGRAM),
        c("stop_engine", E, Del, "{}").control().idempotent().expect(&["was_running"]),
        c("open_cli", X, Del, r#"{"model":"{model}"}"#).control().open_world()
            .needs(&[Desktop]).expect(&["CLI opened"])
            .not_real("opens a full-access terminal window for a person to type in"),
        // (b) Saved chats, prompts, API keys
        c("list_saved_chats", C, Read, "{}").expect(&["["]),
        c("get_saved_chat", C, Read, r#"{"id":"{chat_id}"}"#).expect(&["messages"]),
        c("create_saved_chat", C, Adds, r#"{"title":"Eval"}"#).expect(&["id"]),
        c("save_saved_chat", C, Del,
            r#"{"chat":{"format_version":1,"title":"Eval","messages":[]}}"#).expect(&["id"]),
        c("rename_saved_chat", C, Del, r#"{"id":"{chat_id}","title":"Renamed"}"#)
            .expect(&["Renamed"]),
        c("delete_saved_chat", C, Del, r#"{"id":"{chat_id}"}"#).expect(&["Deleted"]),
        c("send_saved_chat", C, Adds, r#"{"id":"{chat_id}","prompt":"Say hi."}"#)
            .needs(&[Engine, Gpu]).expect(&["answer", "saved"]),
        c("redo_saved_chat", C, Del, r#"{"id":"{chat_id}"}"#)
            .needs(&[Engine, Gpu]).expect(&["answer", "saved"]),
        c("continue_saved_chat", C, Del, r#"{"id":"{chat_id}"}"#)
            .needs(&[Engine, Gpu]).expect(&["answer", "saved"]),
        c("edit_saved_chat_message", C, Del, r#"{"id":"{chat_id}","index":0,"content":"Hi"}"#)
            .expect(&["saved"]),
        c("remove_saved_chat_turn", C, Del, r#"{"id":"{chat_id}","index":0}"#)
            .expect(&["removed"]),
        c("list_system_prompts", C, Read, "{}").expect(&["system_prompts", "assistant"]),
        c("save_system_prompt", C, Del, r#"{"name":"eval","prompt":"Be brief."}"#)
            .expect(&["eval"]),
        c("delete_system_prompt", C, Del, r#"{"name":"eval"}"#).expect(&["eval"]),
        c("list_profiles", E, Read, "{}").expect(&["default", "ctx_size"]),
        c("set_load_mode", E, Del, r#"{"mode":"smart"}"#).control().expect(&["smart"])
            .mock_error(NO_PROGRAM),
        c("set_models_folder", E, Del, r#"{"folder":"{tmp}/models"}"#).control()
            .expect(&["models"]).mock_error(NO_PROGRAM),
        c("refresh_models", E, Del, "{}").control().expect(&["running"]).mock_error(NO_PROGRAM),
        c("list_api_keys", C, Read, "{}").expect(&["unnamed_count"]),
        c("create_api_key", C, Adds, r#"{"name":"eval-key"}"#).expect(&["sl-"]),
        c("revoke_api_key", C, Del, r#"{"name":"eval-key"}"#).expect(&["eval-key"]),
        c("doctor", E, Read, "{}").expect(&["llama-server"])
            .mock_error("cannot run slimllm doctor"),
        c("recent_errors", E, Read, r#"{"max_lines":20}"#).expect(&["path", "text"]),
        c("benchmark", E, Adds, r#"{"prompt":"hello","count":1,"max_tokens":8}"#)
            .needs(&[Engine, Gpu]).expect(&["requests"]),
        // (e) Internet, configured MCP servers, embeddings
        c("internet_search", X, Read, r#"{"query":"SlimLLM test","max_results":3}"#)
            .open_world().needs(&[Network]).expect(&["http"]),
        c("internet_fetch", X, Read, r#"{"url":"https://example.com/","max_chars":2000}"#)
            .open_world().needs(&[Network]).expect(&["Example"]),
        c("list_configured_mcp", X, Adds, "{}").open_world().needs(&[ConfiguredMcp])
            .expect(&["tools"]),
        c("call_configured_mcp_tool", X, Del,
            r#"{"server":"mock","tool":"echo","arguments":{"text":"hi"}}"#)
            .open_world().needs(&[ConfiguredMcp]).expect(&["hi"])
            .not_real("runs a tool of the user's own configured servers; checked with the mock MCP server"),
        c("read_configured_resource", X, Adds, r#"{"server":"mock","uri":"mock://hello"}"#)
            .open_world().needs(&[ConfiguredMcp]).expect(&["Hello"]),
        c("get_configured_prompt", X, Adds,
            r#"{"server":"mock","name":"greet","arguments":{"name":"Ari"}}"#)
            .open_world().needs(&[ConfiguredMcp]).expect(&["Ari"]),
        c("embed_text", X, Adds, r#"{"model":"embed","texts":["a cat","a dog"]}"#)
            .needs(&[Engine, EmbeddingModel]).expect(&["vectors"]),
        c("index_folder", X, Del, r#"{"name":"notes","folder":"{tmp}/notes","model":"embed"}"#)
            .needs(&[Engine, EmbeddingModel]).expect(&["notes"]),
        c("search_index", X, Adds, r#"{"name":"notes","query":"pets","top_k":3}"#)
            .needs(&[Engine, EmbeddingModel]).expect(&["score"]),
        c("spell_check", C, Read, r#"{"text":"I recieve teh mesage.","max_suggestions":3}"#)
            .expect(&["recieve", "receive"]),
        c("add_spelling_word", C, Adds, r#"{"word":"Ollamo"}"#).idempotent()
            .expect(&["Ollamo"]),
        c("setup_status", E, Read, "{}").expect(&["needs_setup", "recommended_model"]),
        c("setup_install", E, Adds, r#"{"engine":false,"model":"none"}"#).idempotent()
            .open_world().expect(&["Nothing to download"]),
        c("setup_cancel", E, Adds, "{}").expect(&["setup download"]),
        c("models_list", E, Read, "{}").expect(&["models", "availability"]),
        c("models_scan", E, Adds, "{}").idempotent().expect(&["matched", "found_chat"]),
        // Already here, so nothing is downloaded (the mock engine lists models with no file).
        c("models_get", E, Adds, r#"{"id":"{model}"}"#).idempotent().open_world()
            .expect(&["already here"]).mock_error("There is no model"),
        c("models_get_status", E, Read, "{}").expect(&["downloads"]),
        c("models_cancel", E, Adds, r#"{"id":"small"}"#).expect(&["cancelled"]),
        c("hf_status", E, Read, "{}").open_world().expect(&["connected"]),
        // Not shaped like a token (a space inside), so nothing is sent to Hugging Face.
        c("hf_connect", E, Del, r#"{"token":"not a token"}"#).idempotent().open_world()
            .mock_error("does not look like a Hugging Face token")
            .not_real("saves a Hugging Face token; needs a real one from the user"),
        c("hf_disconnect", E, Del, "{}").idempotent().expect(&["deleted"]),
        c("favorite_model", C, Adds, r#"{"list":"chat","id":"eval-model"}"#).idempotent()
            .expect(&["eval-model"]),
        c("chat_tools", C, Read, "{}").idempotent().expect(&["Agents file"]),
        c("set_chat_tools", C, Del, r#"{"assistant_name":"Jarvis"}"#).control().idempotent()
            .expect(&["Jarvis"]),
        c("app_info", E, Read, "{}").idempotent().expect(&["MIT License"]),
        c("open_link", X, Adds, r#"{"link":"model_page","model":"no-such-model"}"#).open_world()
            .needs(&[Desktop]).expect(&["Opened"])
            .not_real("opens a web page in the browser"),
        c("window_voice", X, Del, "{}").expect(&["Saved choices"]),
        c("window_popups", C, Read, "{}").idempotent().expect(&["No SlimLLM window"]),
        c("answer_popup", X, Del, r#"{"id":1,"reply":"refuse"}"#)
            .expect(&["answered"]).not_real("needs a pop-up from an outside app in an open window"),
        c("stop_window", X, Del, r#"{"what":"answer"}"#).idempotent()
            .expect(&["Stop"]).not_real("needs an open window"),
        c("set_install_folder", X, Adds, r#"{"folder":"relative"}"#)
            .expect(&["Saved"]).not_real("writes the user's own settings"),
        c("reset_pane_widths", C, Adds, r#"{"tab":"chat"}"#).idempotent()
            .expect(&["default widths"]),
        c("keep_loaded", C, Adds, "{}").idempotent().expect(&["Chat"]),
        c("update_status", E, Read, "{}").open_world().expect(&["off"]),
        c("update_install", E, Del, r#"{"version":"9.9.9"}"#).control().open_world()
            .expect(&["off"]).not_real("replaces the program's own files"),
        c("list_indexes", X, Read, "{}").expect(&["["]),
        c("delete_index", X, Del, r#"{"name":"notes"}"#).expect(&["deleted"]),
        c("voice_list", V, Read, "{}").expect(&["alba"]),
        c("voice_devices", V, Read, "{}").expect(&["microphones", "speakers"]),
        c("voice_say", V, Del, r#"{"text":"Hello.","output":"{tmp}/say.wav"}"#)
            .needs(&[VoiceModels]).expect(&["say.wav"]),
        c("voice_transcribe", V, Read, r#"{"path":"{tmp}/clip.wav"}"#)
            .needs(&[VoiceModels]).expect(&["text"]),
        c("voice_record", V, Del, r#"{"seconds":1,"transcribe":true}"#)
            .needs(&[VoiceModels, Microphone]).expect(&["text"])
            .not_real("records the microphone; the user must agree to every recording"),
        c("voice_prepare", V, Del, r#"{"paths":["{tmp}/clips"],"name":"eval"}"#)
            .needs(&[VoiceModels]).expect(&["eval"]),
        // (c) Audio
        c("audio_model_catalog", A, Read, "{}").expect(&["default"]),
        c("audio_download_model", A, Adds, r#"{"id":"kokoro-82m"}"#).open_world()
            .needs(&[Network]).expect(&["download"])
            .not_real("downloads a speech model of up to several GB"),
        c("audio_download_status", A, Read, "{}").expect(&["running"]),
        c("audio_cancel_download", A, Adds, "{}").expect(&["download"]),
        c("audio_add_own_model", A, Adds, r#"{"folder":"{tmp}/own-model","name":"Mine"}"#)
            .expect(&["id", "engine"]),
        c("audio_remove_own_model", A, Del, r#"{"id":"{own_model_id}"}"#).expect(&["Removed"]),
        c("audio_rename_model", A, Adds, r#"{"id":"fake","name":"Reader"}"#).expect(&["Renamed"]),
        c("audio_forget_token", A, Del, "{}").expect(&["Token", "deleted"]),
        c("audio_list_models", A, Read, "{}").needs(&[SpeechModel]).expect(&["id"]),
        c("audio_list_books", A, Read, "{}").expect(&["["]),
        c("audio_list_narrators", A, Read, "{}").expect(&["["]),
        c("audio_create_book", A, Del, r#"{"name":"Eval Book","text":"One line.\n\nTwo line.","split":"paragraph"}"#)
            .expect(&["Eval Book"]),
        c("audio_import_file", A, Del, r#"{"name":"Imported","path":"{tmp}/book.txt"}"#)
            .expect(&["Imported"]),
        c("audio_open_book", A, Del, r#"{"name":"Eval Book"}"#).expect(&["Eval Book"]),
        c("audio_save_book", A, Del, "{}").expect(&["Eval Book"]),
        c("audio_get_book", A, Read, "{}").expect(&["lines"]),
        c("audio_edit_line_text", A, Del, r#"{"line_id":"{line_id}","text":"Changed line."}"#)
            .expect(&["changed", "line_id"]),
        c("audio_rename_book", A, Del, r#"{"name":"Renamed Book"}"#).expect(&["Renamed Book"]),
        c("audio_clear_generated", A, Del, "{}").expect(&["Cleared"]),
        c("audio_list_word_lists", A, Read, "{}").expect(&["["]),
        c("audio_load_word_list", A, Read, r#"{"name":"eval"}"#).expect(&["find"]),
        c("audio_save_word_list", A, Del,
            r#"{"name":"eval","rules":[{"find":"Dr.","replace":"Doctor","whole_word":true,"match_case":true}]}"#)
            .expect(&["eval"]),
        c("audio_apply_word_rules", A, Del,
            r#"{"rules":[{"find":"One","replace":"First","whole_word":true,"match_case":false}]}"#)
            .expect(&["changed"]),
        c("audio_add_clip_narrator", A, Adds,
            r#"{"name":"Clip","model":"fake","path":"{tmp}/clip.wav","clone_mode":"auto"}"#)
            .needs(&[SpeechModel]).expect(&["Clip"]),
        c("audio_add_prompt_narrator", A, Adds,
            r#"{"name":"Prompt","model":"fake","path":"{tmp}/prompt.safetensors"}"#)
            .needs(&[SpeechModel]).expect(&["Prompt"]),
        c("audio_update_narrator", A, Del, r#"{"old_name":"Reader","speed":1.1}"#)
            .expect(&["Reader"]),
        c("audio_delete_narrator", A, Del, r#"{"name":"Reader"}"#).expect(&["Reader"]),
        c("audio_paste_text", A, Del, r#"{"name":"Pasted","html":"<p>One.</p><p>Two.</p>"}"#)
            .expect(&["Pasted"]),
        c("audio_clear_book", A, Del, "{}").expect(&["Discarded"]),
        c("audio_regenerate_all", A, Del, r#"{"device":"cpu"}"#).needs(&[SpeechModel])
            .expect(&["generat"]),
        c("audio_convert_models", A, Del, r#"{"path":"{tmp}/model.pt"}"#)
            .expect(&["converted"]),
        c("audio_say", A, Del, r#"{"text":"Hello.","output":"{tmp}/say.wav","voice":"alice","device":"cpu"}"#)
            .needs(&[SpeechModel]).expect(&["say.wav"]),
        c("audio_play", A, Adds, "{}").needs(&[Speakers]).expect(&["play"]).not_real(PLAYS),
        c("audio_live_stream", A, Del, r#"{"device":"cpu"}"#).needs(&[SpeechModel, Speakers])
            .expect(&["live"]).not_real(PLAYS),
        c("audio_playback_pause", A, Adds, "{}").expect(&["pause"]),
        c("audio_playback_resume", A, Adds, "{}").expect(&["resum"]),
        c("audio_playback_stop", A, Del, "{}").expect(&["stop"]),
        c("audio_set_narrator", A, Del, r#"{"narrator":"Reader"}"#).expect(&["changed"]),
        c("audio_add_preset_narrator", A, Adds, r#"{"name":"Reader","model":"fake","voice":"alice"}"#)
            .needs(&[SpeechModel]).expect(&["Reader"]),
        c("audio_set_pauses", A, Del, r#"{"pause_line_ms":500,"pause_sentence_ms":200}"#)
            .expect(&["500"]),
        c("audio_generate", A, Del, r#"{"device":"cpu"}"#).needs(&[SpeechModel])
            .expect(&["generat"]),
        c("audio_pause", A, Adds, "{}").expect(&["pause"]),
        c("audio_continue", A, Adds, "{}").expect(&["continu"]),
        c("audio_regenerate_line", A, Del, r#"{"line_id":"{line_id}","device":"cpu"}"#)
            .needs(&[SpeechModel]).expect(&["generat"]),
        c("audio_stop", A, Del, "{}").expect(&["stop"]),
        c("audio_export", A, Del, r#"{"output":"{tmp}/book.mp3","format":"mp3"}"#)
            .expect(&["export"]),
        c("audio_cancel_export", A, Del, "{}").expect(&["cancel"]),
        c("audio_status", A, Read, "{}").expect(&["generation", "playback"]),
        c("audio_release_lease", A, Del, "{}").idempotent().expect(&["lease"]),
    ]
}
