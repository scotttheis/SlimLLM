# Architecture

Target design since the 2026-11-09 re-plan (see the project plan Section 8).

Windows and Linux builds use NVIDIA/CUDA; Apple Silicon macOS builds use Metal, selected for the target at compile time (the project plan Rule 18, extended 2026-12-14). Voice (talking and listening) remains deliberately CPU-only and takes no GPU memory.

```text
 [ slimllm tui / chat ]   [ other apps / game / scripts ]   [ slimllm gui     ]
            \                        |                          /
             \                       |   (HTTP, OpenAI-style)   /
              +----------------------+-------------------------+
                                     |
              [ llama-server in router mode (llama.cpp; CUDA or Metal by target) ]
                - /v1/* OpenAI-compatible API, streaming
                - loads/unloads models on demand
                - presets INI, API keys, idle sleep
                                     ^
                                     | (generates config, starts, watches, stops)
              [ slimllm (Rust CLI) ]
                - config -> llama-server arguments + presets INI
                - supervisor, key file, models/status/doctor/bench
```

## Clients

The terminal client (`slimllm tui`, `slimllm chat`), local other programs, and the native GUI call llama-server's OpenAI-compatible HTTP API directly. Saved chats and system prompts are versioned JSON files kept by the client. Remote games can instead use the authenticated MCP HTTP server's OpenAI-compatible chat route, which runs the configured MCP tool loop on the SlimLLM host.

## llama-server (router mode)

The external llama.cpp program serves the API. Given a models folder, it lists the GGUF files, loads the one a request names, unloads others to stay within the configured limits, applies each model's chat template, checks API keys, and can sleep when idle to free VRAM. It binds to `127.0.0.1` by default.

## slimllm

The Rust command-line program turns the TOML config into llama-server arguments and a presets INI file, starts the engine hidden with its output logged to a file, waits until it is ready, restarts it a limited number of times if it crashes, and stops it cleanly. Code: `slimllm-core::engine` (`args` builds the argument list and presets INI, `supervisor` runs the process, `state` is the PID file `<data dir>/run-state.json`, `models` lists models, `process` wraps the OS kill/liveness tools, `control` returns start/stop/status/models results as data for the CLI and the MCP server). `slimllm serve` runs the supervisor in the terminal; `slimllm start` runs the same `serve` hidden in the background, and `slimllm stop` asks it to shut down through a `stop.request` file in the data folder (force-killing the process tree only if it does not answer within 15 s). It also manages the API key file and provides the `models`, `status`, `doctor` and `bench` commands.

## Chat clients

`slimllm-core::client` resolves which server and key a client uses; `slimllm-core::chat` streams `/v1/chat/completions` (SSE) and is shared by every front end; `slimllm-core::chats` stores one JSON file per chat (`<data dir>/chats/<id>.json`, behind the `ChatStore` trait), and `slimllm-core::presets` keeps system prompts in `<data dir>/chat_presets.json`. `slimllm-tui` is the ratatui client: `app.rs` holds the state, `ui.rs` and `overlay.rs` draw, `picker.rs`, `chatlist.rs` and `presetscreen.rs` are the Ctrl-O/Ctrl-L/Ctrl-P screens, `keys.rs` is the one table of key bindings, and `lib.rs` runs the event loop (each request is its own tokio task; Esc aborts it). `slimllm chat` (`slimllm-cli::chat`) asks one question and prints the streamed answer.

`slimllm-gui` (Phase 8, `slimllm gui`) is the egui/eframe desktop client with the same features and files. Its window has three columns (chat history, the feed with the input box under it, "Model and settings") under a row of ribbon tabs. `state.rs` holds the state with no drawing code (`chats.rs`, `models.rs`, `presets.rs`, `ribbon.rs`, `edits.rs`, `tools.rs`, `attach.rs`, `server_requests.rs` add to it; `replies.rs` applies background replies); `view*.rs` draw it each frame and return actions; `backend.rs` and `backend_mcp.rs` run them on a tokio runtime the CLI owns (each request is a task that sends replies on a channel and wakes the window; Stop aborts it). The window loop runs on the main thread outside `block_on`. Tests drive the state and backend against `mock-engine` and `mock-mcp`, and draw the views headless with egui's test context; `real_tests.rs` (ignored) runs the same against a real engine, and `shot.rs` lets the window save a screenshot of itself (`SLIMLLM_GUI_SHOT`).

In the terminal chat, the status bar takes the engine's token count from the stream, and at 90% full `slimllm-mcp::context_fit` summarizes the older work so the tool loop can carry on: [docs/CONTEXT.md](docs/CONTEXT.md).

## MCP (Phases 6 and 10)

`slimllm-mcp` holds both MCP directions, built on the `rmcp` SDK (revision 2025-11-25). **Server**: `server.rs` (`SlimServer`: chat, engine, saved-chat, profile, operations, embeddings, Audio and Voice tools; 96 tools with Audio and Voice on), `server_handler.rs` (the MCP protocol side: tool list and calls filtered by key grants, resources, prompts), `server_voice.rs` and `server_voice_work.rs` (Voice tools, added with `SlimServer::with_voice`, feature `voice`), `server_embeddings.rs` (Phase 12), `resources.rs` (`slimllm://` resources and prompts from `chat_presets.json`), `http.rs` (`--http`, axum, loopback by default, bearer key for remote), `auth.rs` (live API key validation, named grants and key-bound MCP sessions), and `game_chat.rs` (OpenAI-compatible `/v1/chat/completions` with optional configured MCP tools). Remote MCP tool grants are the named key's allowlist intersected with `[mcp_server].enabled_tools`; remote resources and prompts are disabled. Remote game chat offers only configured tools permitted by `tools_allow`/`tools_deny`, the named grant and the server's `auto_approve`. It has no Internet tools, caps requests at 300 seconds and 1 MiB, and returns HTTP 503 when its configured one or two tool-chat slots are busy. Start/stop/status/models data comes from `slimllm-core::engine::control`, shared with the CLI. **Client**: `client/manager.rs` (`McpManager`: starts `[[mcp]]` servers, isolates failures, restarts a crashed stdio server once, namespaces tools as `<server>__<tool>`), `client/handler.rs` and `client/requests.rs` (progress, list changes, logging, roots, elicitation; sampling in `client/sampling.rs`, answered by the local engine after the front end approves), and `toolloop.rs` (the front-end-independent tool-call loop with an `Approver` trait). **Built-in internet tools**: `web.rs` (`WebTools`: `internet__search` through `web_search.rs`, a chain of SearXNG, Tavily, DuckDuckGo and Wikipedia, and `internet__fetch` for any http/https page) and `web_text.rs` (HTML to text, result parsing); the loop offers them only when a front end passes `ToolLoop::web` (the GUI's Internet button) and runs them without the `Approver`. The TUI (`tools_ui.rs`, `tool_views.rs`, `attach.rs`, `server_requests.rs`, `mcp_tasks.rs`), the desktop app (`slimllm-gui`: `tools.rs`, `attach.rs`, `server_requests.rs`, `backend_mcp.rs`) and `slimllm chat --tools` / `slimllm mcp list|call` (`slimllm-cli::mcp_client`) are front ends of the same code. Standard local chats still call llama-server directly.

Remote sessions are bound to the authenticating key's SHA-256 fingerprint; named grants control tool access, and revocation is checked against the live key file on each request. See [docs/MCP.md](docs/MCP.md) for the complete tool catalog, approval behavior and remote game setup.

## Audio (Phase 9, built through 9.18)

Design: `the design notes`; user guide: `docs/AUDIO.md`. Task 9.16 added doctor checks and release documentation. The 9.17 acceptance passed on 2026-11-17 with the corrected "wound" and "ragged" narrations. Task 9.18 (model picker and downloader) was built on 2026-11-26.

**Design decision 5 — one GPU owner at a time.** A GPU speech model takes the lease in `slimllm-core::engine::lease`: Audio unloads Chat's model and stops `llama-server` before writing `gpu_lease.json`. The router is stopped because an API request could otherwise auto-load a Chat model beside the speech model. `slimllm start` checks the lease and refuses while Audio owns the GPU; API clients pause until it is released. CPU speech never takes the lease. Audio unload, the Chat Release action, or `slimllm audio release` returns the GPU; a stale lease is removed when checked. A persistent OS lock file (`gpu_lease.lock`) serializes checks, stale cleanup, claims and updates across processes; if the lease cannot be checked, GPU access is refused.

- `slimllm-core::audio_config` is `[audio]` (`AudioConfig`, validated in `Config::validate`, unknown keys refused). It lives in core because `Config` parses it and `slimllm-audio` depends on core, not the other way round.
- `slimllm-audio` (library, never depends on the GUI): `manifest.rs` reads `audio_models.toml` (models, file sizes and hashes, licences, and download-only entries); `engines::RealFactory` runs Kokoro, Qwen3-TTS CustomVoice or VibeVoice through `any-tts`; `book.rs`, `session.rs`, `worker.rs`, `narrators.rs`, import and word modules handle narration projects; `export.rs` sends completed lines to FFmpeg. Pickles are refused at run time and `convert.rs` writes converted `.safetensors` plus source metadata under `<models_dir>/converted/` without changing the source files. Fakes are used by tests and by the GUI's mock path. Model picker (9.18): `model_files.rs` (engine list, converted-copy paths and "why is this model not ready", with no engine code, so the GUI builds without the engines), `download.rs` (one file at a time as `.part`, HTTP range resume, SHA-256 per file, existing files never overwritten, 401/403 means sign-in), `install.rs` (catalog rows and install = download + pickle conversion), `hf_token.rs` (the user-typed token in a user-only file) and `own_models.rs` (registered folders of the user's own models, which `RealFactory::installed` lists). A model counts as installed when its files are on disk.
- `slimllm-sound` (9.10): `AudioOut` trait, `CpalOut` (cpal device and rubato resampling), `FakeOut` for tests, `Player` (play lines, pause, stop), `LivePlayer` (one line queued ahead), and WAV read/write. Shared by Audio and Voice. On Linux cpal needs the ALSA development package (libasound2-dev) to build.
- `slimllm-gui` (feature `audio`): the Chat | Audio switch, book table, narrator editor, generation controls, playback, Word Replacer and export UI, and the model picker (`audio_picker.rs` state, `audio_picker_view.rs`, `audio_picker_backend.rs` running downloads on the app runtime). A worker owns the loaded engine; the GUI sends it commands and receives progress and line results.
- `slimllm-cli` (feature `audio`): `slimllm audio models|say|convert|export|status|release`; `slimllm doctor` checks the configured model files and hashes, ffmpeg, the target's GPU backend and lease. The default build includes Audio; `--no-default-features` does not.

## GGUF files

Model files stay in the user's models folder. They are user data: never modified by SlimLLM and excluded from backups.

## Images (Phase 19)

The platform build uses CUDA on Windows/Linux and Metal on Apple Silicon macOS. Apple Silicon Images reads Metal's recommended working set and uses the FLUX.2 Klein bundle in its model catalog; the Windows/NVIDIA path keeps its existing CUDA model catalog.

User guide: [docs/IMAGES.md](docs/IMAGES.md).

- `slimllm-image` (library, no egui, rmcp or candle; depends on core) owns the image bundle, the one background worker, the saved conversations and the shared operations (`ops.rs`) that GUI, CLI and MCP all call.
- The engine is the pinned stable-diffusion.cpp `sd-server` (`master-1221-9e2415c`), run as a hidden child process like llama-server. A crash or out-of-memory in it cannot end SlimLLM, and its memory returns to the system when it ends. No model code is ported.
- The memory planner (`plan.rs`, probe in `probe.rs`) picks the strategy and budget before each job from free graphics memory and free RAM. There is no user tuning.
- Shared GPU lease in core: `engine/lease.rs` (owners Audio and Images, `child_pid` kill on orphans) and `engine/handoff.rs` (take and give back). Chat's engine is stopped for an image job and handed back afterwards; Audio and Images wait for each other.
- Stored under `<data>\images\` (conversations in `images\conversations\`); a picture is never overwritten.
- The release package does not carry the engine: the Images tab, `slimllm setup --images` or `setup_install` downloads `[image_engine]` from `setup/parts.toml`. An `image-engine\` folder beside the program is still used when present.

## Voice (Phase 8, tasks 8.18-8.30)

Design: `the design notes`; user guide: `docs/VOICE.md`. Speech in and out runs in-process on dedicated threads, never on tokio workers or the window thread.

- `slimllm-core::voice_config` is `[voice]` (`VoiceConfig`, validated in `Config::validate`).
- `slimllm-sound` also holds the microphone: `MicCapture` (cpal input, mono downmix, a drop-oldest `InputQueue`, `StreamResampler` to 16 kHz, 512-sample frames).
- `slimllm-avatar` (library, no drawing and no window): reads VRM 1.0 and 0.x character files. `glb.rs`, `json.rs`, `access.rs` (checked reads of the file), `build.rs`, `materials.rs` (surfaces, anime shading), `materials_old.rs` (0.x surfaces turned into 1.0's), `vrm.rs` (bone and face names, 0.x turned into 1.0's), `model.rs`; `pose.rs` (bones, relaxed arms, face mixing) and `constraint.rs` (helper bones); `idle.rs` (breathing, swaying, blinking) and `lookat.rs` (eyes within the file's limits); `speech.rs` (the mouth for the sounds around now, docs/LIP_SYNC.md); `gesture.rs`, `ready.rs` with `ready.json` (motions), `feel.rs` with `moods.json` (moods), `vrma.rs` (imported motions) and `spring.rs` (hair and cloth). The window side is in `slimllm-gui`: `avatar_state.rs` (loading, mouse, pictures for MCP), `avatar_alive.rs` (30 steps a second, pause, what the eyes follow), `avatar_camera.rs`, `avatar_gl.rs`, `avatar_gl_model.rs`, `avatar_gl_material.rs`, `avatar_gl_program.rs`, `avatar_shader.rs` (soft, unlit and MToon anime shading, outlines, backdrop); `avatar_remote.rs` and `avatar_order.rs` (what MCP and the model ask for), `avatar_gestures.rs`, `avatar_gesture_panel.rs`, `avatar_feel.rs` (the hidden tags in a reply; names and instructions in `slimllm-core` `feelings.rs`), `avatar_personality.rs`.
- `slimllm-voice` (library, never depends on egui or llama-server): `manifest.rs` reads `voice_models.toml` and checks hashes; engines `tts.rs` (Pocket TTS via `ptts`), `stt.rs` (Moonshine via `tract`), `vad.rs` (Silero via `tract`), `encoder.rs` and `prepare.rs` (voice files from clips). Text path: `clean.rs` (code filter and sentence cleaning) then `sentences.rs` then `speaker.rs` and `speaker_worker.rs` (one worker, request ids, immediate `stop()`); `lips/` finds which sound is heard when, for the avatar's mouth (docs/LIP_SYNC.md). Hearing path: `audio_in.rs`/`file_in.rs` then `gate.rs` (half-duplex gate) then `segmenter.rs` (pre-roll, silence, minimum and maximum length) then `listen.rs`. `runtime.rs` ties them together (`VoiceRuntime`, states and events in `state.rs`); `engines.rs` is the real `EngineFactory`, `fakes.rs` the test one.
- `slimllm-gui` (feature `voice`): `voice_state.rs` is plain state and a command queue, `view_voice.rs` the right-bar section and mic dot, `voice_backend.rs` owns the runtime. Answer text reaches the speaker from `replies.rs`/`tools.rs`; Stop, chat and model switches silence it; `on_exit` stops Voice first.
- `slimllm-cli` (feature `voice`): `slimllm voice ...`; `slimllm doctor` checks files, hashes, voices and devices.
- `slimllm-mcp` (feature `voice`): `voice_list`, `voice_devices`, `voice_say`, `voice_transcribe`, `voice_record`, `voice_prepare` through the same `EngineFactory`; engines are loaded per call and dropped afterwards.

## Embeddings (Phase 12)

Guide: `docs/EMBEDDINGS.md`. An embedding model gets a `[[profile]]` with `embedding = true`, which the presets INI passes to llama-server so that model loads in embedding mode. `slimllm-core::embeddings` is a direct client of `/v1/embeddings` (batches of 32, cosine similarity); `slimllm-core::embed_index` splits a folder's text files into overlapping passages, stores vectors in `<data dir>/embeddings/<name>.json` and ranks passages for a question. `slimllm-mcp::server_embeddings` exposes it as five tools. Like chat, it talks to llama-server directly; there is no proxy.

## Desktop app look

All styling lives in `slimllm-gui`: `theme.rs` (palettes, spacing, radii, shadows, button helpers), `theme_fonts.rs` (Inter and JetBrains Mono, built in), `view_widgets.rs` (segmented control, tabs, switch, notice card), `view_dialog.rs` (modal and tool-window style), `markdown.rs`/`view_markdown.rs` (answers drawn with their Markdown) and `app_icon.rs` (the window icon drawn in code). Views take colors and sizes from the theme only.

## Developer tools

`crates/xtask` (`cargo xtask backup`, never shipped) is the project backup in Rust; `scripts/backup.sh` calls it.
