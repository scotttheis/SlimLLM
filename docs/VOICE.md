# Voice: talk to SlimLLM and let it talk back

Voice runs inside the program, on the CPU, with no helper servers and no Python. It has three parts:

- **Speaking:** Pocket TTS (Kyutai), through the `ptts` crate. About 0.17 times real time on two threads; the first sound comes after roughly 0.2 s.
- **Listening:** Moonshine base (English), through the pure-Rust `tract` runtime.
- **Hearing you start and stop:** Silero VAD, also through `tract`.

Voice is off until you turn on the **Voice** switch in the Chat right bar. It never takes the GPU,
so Chat and Audio keep working while it runs. The switch is available in the desktop app even
when `[voice] enabled` is false; that config setting gates Voice CLI and MCP tools.

## Turn it on

1. Put the model files in the Voice folder (default `<install folder>/voice/models`): `bash scripts/fetch-voice-models.sh`. Every file is checked against a pinned SHA-256; a file that does not match is never loaded.
2. Make your voices (optional, once): `slimllm voice prepare <folder of .wav clips>`. This needs the gated cloning model (`bash scripts/fetch-voice-models.sh --with-cloning`, with a Hugging Face token that accepted Kyutai's terms; the terms forbid cloning anyone without their consent). The running app never loads the cloning model. Clips of at least 3 s are used; the first 10 s count. Files that are not usable `.wav` files are skipped with a reason.
3. In the config file set `[voice] enabled = true` to use Voice CLI and MCP tools (and set `models_dir`, `voices_dir` if they are not the defaults). `slimllm doctor` checks the files, the hashes, that a voice exists, and that a microphone and speakers are present. The desktop Chat switch can be used independently of that setting.
4. Start the desktop app (`slimllm gui`). The **Voice** section is in the right bar, under Tools.

## The desktop app

- The **Voice** switch loads the models in the background ("Loading the voice models...") and then shows **Ready**, **Listening**, **Hearing you...**, **Speaking** or **Paused**. Turning it off frees the models and the devices.
- **Listen** and **Speak** are separate. Listen off closes the microphone; Speak off silences the speakers. They are locked while the models load.
- The **voice picker** lists your prepared voices, then the five stock ones. **Preview** says a short sentence in the chosen voice. **Folder** adds your own voices: ready-made voice files (`.safetensors`, under 20 MB) are copied in, and each new `.wav` recording (3 s or more, first 10 s used) is made into a voice, which needs the voice-cloning model (see below). The folder is remembered as `[voice] clips_dir`, is only read, and its subfolders are not searched; choose it again after adding files. The choice is remembered in `gui_settings.json`.
- **Voice settings** (open the small arrow): send what I say automatically (off: it goes into the message box after anything you have typed, and you can keep dictating; listening pauses only once you type yourself), microphone, speakers, and the pause that ends a sentence. Devices and pause apply the next time Voice is turned on.
- Answers are spoken sentence by sentence while they stream. Code blocks are skipped (it says "Code omitted" once per block), links read as their text, web addresses as just the site name, and tool calls, tool results, resources and server prompts are never spoken.
- Under the newest answer, while Voice and Speak are on, are **Play**, **Pause** and **Stop** keys. Pause holds the reading where it is and Play or Pause carries on; Stop ends it; Play, when nothing is being read, reads the last answer again.
- **Esc** or **Stop** silences the speech at once, even after the answer has finished. Starting a new chat, opening another chat or choosing another model also silences it.
- The microphone is dropped while the app speaks and for 300 ms after, and listening pauses while an answer streams, while you type in the message box, and while a dialog (tool approval, MCP request) is open. **Voice never answers a dialog**: a spoken "approve" does nothing.
- **Plugging a headset in or out** is fine at any time: the microphone and the speech move to the device Windows (or the system) now uses, and speech goes on where it was. A device picked by name in Voice settings that is not connected is replaced by the default one. With no microphone at all it waits for one; speech waits too, with the mouth at rest, until there are speakers or you press Stop. The Audio tab does the same (`slimllm-sound`: `audio_in.rs`, `output_stream.rs`).
- A small dot by the message box shows what the microphone is doing.

## Commands

| Command | What it does |
|---|---|
| `slimllm voice list` | List the stock voices and the voices you prepared |
| `slimllm voice prepare <wav or folder> [--name N] [--force]` | Turn clips into voice files, once |
| `slimllm voice say "text" [--voice V] [--out F.wav] [--force]` | Speak, or write a `.wav` file (full path) |
| `slimllm voice transcribe <wav>` | Turn a `.wav` file into text |
| `slimllm voice listen` | Print what the microphone hears until Ctrl-C; with `input_device = "file:<wav>"` it plays that file as the microphone |
| `slimllm voice devices` | List microphones and speakers and which ones the config picks |
| `slimllm voice test-tone` | Play a one-second 440 Hz tone on the speakers |
| `slimllm voice record <secs> <wav> [--force]` | Record from the microphone into a 16 kHz mono `.wav` |

## Settings (`[voice]`)

`enabled`, `listen`, `speak`, `models_dir`, `voices_dir`, `voice`, `stt_model`, `input_device`, `output_device`, `tts_threads`, `stt_threads`, `vad_threshold` (0.5), `silence_ms` (700), `min_speech_ms` (250), `max_utterance_secs` (30), `resume_after_ms` (300), `auto_send` (true), `max_speak_chars` (4000). `clips_dir` is your own folder of .wav voice samples: the Folder button beside Preview in Chat (or `voice_prepare` with `remember=true`) saves it and turns each new recording into a voice. Recordings are only read. `input_device` may be `file:<path.wav>` to feed a recording instead of a microphone (at most 60 s and 50 MB). Every setting is in [config/slimllm.example.toml](../config/slimllm.example.toml). `stt_threads` is not applied yet: the listening runtime is single-threaded.

## Safety

Only `.safetensors`, `.onnx` and `.json` model files are loaded; pickle formats are refused. Model files are hash-checked. Voice shows and speaks text from the model but never acts on it, and never answers an approval, sampling or elicitation dialog.

## Troubleshooting

- **"Missing files ..." in the Voice section** or a FAIL in `slimllm doctor`: run `scripts/fetch-voice-models.sh`.
- **No microphone found** on Windows: Settings, Privacy & security, Microphone, allow desktop apps.
- **It hears itself:** use headphones, or raise `resume_after_ms`.
- **It cuts you off:** raise `silence_ms` in Voice settings.
- **A voice sounds wrong:** prepare it again from a cleaner clip of at least 5 s.

## Licences

Pocket TTS weights are CC-BY-4.0 (Kyutai); Moonshine is MIT; Silero VAD is MIT. See [THIRD_PARTY_MODELS.md](../THIRD_PARTY_MODELS.md).

## For other programs

Every Voice feature is also an MCP tool for Claude Code, games and other agents (Rule 17, task 10.5). They are offered when `[voice] enabled = true`, use the same CPU engines, and load them only for the call:

| Tool | What it does |
|---|---|
| `voice_list`, `voice_devices` | The stock and prepared voices (and the default), the microphones and speakers. |
| `voice_say` | Speaks text on this computer's speakers, or writes a `.wav` with `output` (a full path; an existing file only with `overwrite=true`). |
| `voice_transcribe` | Turns a `.wav` file into text. |
| `voice_record` | Records 1-120 s from the microphone, optionally keeps a `.wav` and/or transcribes it. The microphone is private: the tool asks the AI to get your permission every time. |
| `voice_prepare` | Prepares voices from your clips, like `slimllm voice prepare`; existing voices are replaced only with `force=true`. |

Do not grant `voice_record` to a remote program you would not let listen in the room (see "Grant carefully" in MCP.md).
