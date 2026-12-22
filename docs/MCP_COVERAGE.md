# MCP feature coverage

Audit for Phase 10.1; updated for Phase 10.6 Audio coverage progress on 2026-11-18. Checked against `slimllm --help`, nested CLI help, the MCP server and web tools, Audio actions, and the GUI ribbon implementations. Coverage means an MCP caller can perform the equivalent product operation; it does not mean MCP launches the TUI/GUI or reproduces their visual layout.

## Status key

- **Covered**: an MCP tool, resource or prompt provides the operation. Cancelling an active MCP request is the chat Stop operation.
- **Partial**: some related operation exists, but the full CLI or GUI capability is not reachable.
- **Gap -> task**: no equivalent MCP operation yet; the named Phase 10 task owns it.
- **Planned -> task**: the feature is planned but not built; its MCP work is assigned to the named Phase 10 task.
- **UI-only**: presentation/navigation affordance with no product operation to expose.

The MCP server offers 138 tools over stdio (136 over HTTP) with Audio, Voice and Images enabled and engine control on; 128 with engine control off (SlimLLM 1.0.0 release build, counted 2026-12-15; the table is in [MCP.md](MCP.md); seven window tools were added on 2026-12-20 and the two sampler preset tools removed on 2026-12-21). The ten tools `load_model`, `unload_model`, `start_engine`, `stop_engine`, `set_load_mode`, `set_models_folder`, `refresh_models`, `update_install`, `open_cli` and `set_chat_tools` require `[mcp_server].allow_engine_control = true`. Audio tools are omitted when `[audio].enabled = false` and Voice tools when `[voice].enabled = false`. State-changing tools are marked destructive and tell the MCP caller to obtain user approval. Configured outbound MCP calls remain refused unless the selected tool is in that server's `auto_approve` list.

## CLI command coverage

| CLI command or operation | MCP equivalent | Status / owner |
|---|---|---|
| `serve` (foreground engine lifecycle) | `start_engine`, `stop_engine`, `engine_status` | Covered: engine lifecycle is exposed; a terminal foreground session is presentation and process ownership |
| `.MD` button (`Background` in the Assistant tab), Tools menu, Assistant button (in the Assistant tab) and its Rename | `chat_tools`, `set_chat_tools` | Covered; setting needs the engine-control opt-in, never over HTTP |
| `tui --full-access` (the CLI button) | `open_cli` | Covered; engine-control opt-in. Opens the window; the person types in it |
| `start`, `stop`, `status` | `start_engine`, `stop_engine`, `engine_status` | Covered; engine controls are opt-in |
| `models` | `list_models` | Covered for GGUF models |
| `token create`, `token list`, `token revoke` | `create_api_key`, `list_api_keys`, `revoke_api_key` | Covered; existing key values and key-file contents are never returned; a newly created key is returned once |
| `tui`, `gui` | Chat and engine actions below | UI-only launchers; their product operations are exposed individually |
| `chat [PROMPT]`, including `--model`, `--system` | `chat`, `send_saved_chat`, `save_saved_chat`, `list_system_prompts`, `list_models` | Covered for one-shot and persistent conversations |
| `chat --tools` / `--yes` | `list_configured_mcp`, `call_configured_mcp_tool`, `read_configured_resource`, `get_configured_prompt` | Covered: callers can inspect and use configured tools/content; outbound calls still require `auto_approve` or interactive TUI/GUI approval |
| `doctor`, `doctor --quick` | `doctor` (`full`) | Covered; quick by default (Audio model files checked by size, seconds), `full=true` also checks SHA-256 (minutes); diagnostic output does not include API key values |
| `bench` | `benchmark` | Covered |
| `setup`, `setup --model ID`, `setup --status` | `setup_status`, `setup_install` (`engine`, `model`), `setup_cancel` | Covered (2026-12-08, task 18.1): same `slimllm_core::setup` work; the download runs in the background and `setup_status` reports it |
| `errors` (error log: crashes, failed commands, desktop-app errors, unclean exits) | `recent_errors` | Covered (2026-11-26) |
| `mcp` stdio/HTTP server mode | The MCP endpoint; authenticated remote grants and `/v1/chat/completions` with `use_mcp_tools` | Implemented and locally tested in 10.4; live second-machine acceptance remains open |
| `mcp list` | `list_configured_mcp` | Covered; reports configured client servers, tools, resources, resource templates and prompts |
| `mcp call SERVER TOOL [JSON]` | `call_configured_mcp_tool` | Covered; calls outside `auto_approve` are refused |
| `audio convert PATH` | `audio_convert_models` | Covered; source is read-only, converted files go under `[audio] models_dir/converted`, and `audio_status` reports progress if the caller disconnects |
| `audio models` | `audio_list_models` | Covered |
| `audio say TEXT --out FILE.wav` | `audio_say`, `audio_status`, `audio_stop` | Covered: writes one spoken line directly to WAV without changing the open book; supports preset, clip or converted prompt voices, speed/style, CPU/GPU and approved replacement. Work runs in the background, status survives caller disconnect, and stop cancels synthesis and returns the lease. |
| `audio export BOOK OUT` | `audio_open_book`, `audio_export`, `audio_status` | Covered for MP3/M4B exports |
| `audio status`, `audio release` | `audio_status`, `audio_stop`, `audio_release_lease` | Covered (2026-11-19): MCP reports its lease and returns it when its work stops; `audio_release_lease` clears a crashed owner's lease like `slimllm audio release` and needs `force` (with the user's approval) for a live but stuck owner. |
| `image create`, `image edit`, `image retry` | `image_create`, `image_edit`, `image_retry`, `image_status` | `slimllm image create`, `edit`, `retry`, `status`; the MCP tools start a background picture job and `image_status` (with `wait_seconds`; its `plan` and `memory` fields show how the engine was set up and the graphics/RAM reading behind it) follows it |
| - (window menu) | `image_upscale`, `image_status` | the Upscale menu (2x, 4x, 6x, 8x) under a picture |
| - (window button) | `image_improve`, `image_status` | the Improve button and typed "improve it" (24 GB cards); the MCP tool starts a background job that `image_status` follows |
| Images tab model picker and Add my own model | `image_models`, `image_select_model` | Lists the built-in and local picture models, registers compatible folders and selects the next model |
| Images tab Load, Unload (window only) | `image_load`, `image_release` | `image_load` loads the picture model and keeps it until `image_release`; `image_status` reports `loaded` |
| `image stop`, `image release` | `image_stop`, `image_release` | `slimllm image release` (no CLI stop command); stop cancels the running job, release hands the GPU back (needs `force` for a live other owner) |
| `image list`, `image show`, `image export` | `image_list`, `image_get`, `image_export` | `slimllm image list`, `show`, `export`; export needs a full path and an `overwrite` flag to replace a file |
| `image rename`, `image delete`; Clear history and Undo (window) | `image_manage` | `slimllm image rename`, `delete`; delete and `clear_all` need `confirm: true` and an Output folder |
| Draw this button, picture proposal (Chat) | `image_prompt`, `image_create` | `image_prompt` only writes the prompt; approving is `image_create` |
| Output folder (Images tab) | `image_output` | No CLI command; `get`, `set`, `copy` |
| Folder button (Images tab) | `image_folder` | No CLI command; `open: true` shows the folder in the file manager |
| Global `--config`, `--help`, `--version` | MCP server config path, protocol discovery and server implementation version | Covered as invocation/discovery metadata; these options do not mutate application state |

## GUI ribbon and Chat coverage

| GUI area / visible action | MCP equivalent | Status / owner |
|---|---|---|
| Assistant tab: choosing the avatar, its **Folder** button | `view_settings` (`avatar`; returns `avatars` and `avatars_folder`) | Covered (2026-12-21) |
| Tool switch: Assistant / Chat / Audio / Images | `view_settings` (`tab`) | Covered (2026-12-20; Assistant 2026-12-21) |
| Chat ribbon: **New** | `create_saved_chat` | Covered |
| Chat ribbon: **Rename**, **Delete** | `rename_saved_chat`, `delete_saved_chat` | Covered; ask user approval before changing saved data |
| Chat ribbon: read-only **Details** | `get_saved_chat`, `list_saved_chats`, `slimllm://config` | Covered |
| Apps through the **Assistant** button (the MCP ribbon was removed 2026-12-19) | `set_chat_tools`, `list_configured_mcp`, `call_configured_mcp_tool` | Covered |
| **View**: **Expand all**, **Collapse all** tool calls | `view_settings` (`tool_calls`) | Covered (2026-12-20); needs an open window |
| Favorite (heart) in the Chat and Audio model pickers: favorites listed first | `favorite_model`, `list_models`, `audio_list_models` | Covered (2026-12-07): same `favorite_models.json` as the window |
| **Default** button at the bottom of each right pane (Chat incl. Voice, Audio, Images, Assistant) | `reset_pane_widths` | Covered (2026-12-11): the same `gui_settings.json` widths; an open window applies it the next time it redraws |
| "A newer SlimLLM is available": the check on opening, **Update and restart** | `update_status`, `update_install` | Covered (2026-12-13): the same `updates.rs` as the window; MCP installs but does not restart programs |
| **Compact** (the context gauge button) | `compact_saved_chat` | Covered (2026-12-13): the same wording as the window (`compact.rs`) |
| View tab: light/dark, show or hide the side panels | `view_settings` | Covered (2026-12-13): the same `gui_settings.json`; an open window applies it when it next redraws |
| **Keep loaded** minutes box under Load and Unload (Chat, Images, Audio) | `keep_loaded` | Covered (2026-12-13): the same `keep_loaded.json` as the window |
| First-run panel: missing engine and model, starter model choice, Download with progress, Cancel, Not now | `setup_status`, `setup_install`, `setup_cancel` | Covered (2026-12-08, task 18.1); "Not now" only hides the panel |
| Model lists (Chat, Audio, Voice): Ready / Suggested / More, found models, "Look in another folder", Load downloads first with progress and Stop, Hugging Face chip and connect dialog, Disconnect | `models_list`, `models_scan`, `models_get`, `models_get_status`, `models_cancel`, `hf_status`, `hf_connect`, `hf_disconnect` | Covered (task 18.10): the same `models_hub::Hub` and `slimllm_core::hf` code as the app; `audio_forget_token` runs the same code as `hf_disconnect`; a Chat download ends with "call refresh_models, then load_model" because only the app restarts the engine itself |
| Spelling in the message and edit boxes: red underline, right-click suggestions, Add to dictionary | `spell_check`, `add_spelling_word` | Covered (2026-12-01): same checker and `spelling_words.txt` as the window |
| Chat answer and model selection | `chat`, `send_saved_chat`, `list_models`, `load_model`, `unload_model` | Covered; engine controls are opt-in |
| Personality (system prompt) selection and editing | `list_system_prompts`, `save_system_prompt`, `delete_system_prompt` | Covered |
| Profile and model folder/load-mode settings | `list_profiles`, `set_load_mode`, `set_models_folder`, `refresh_models` | Covered; changes require approval and engine controls enabled |
| Chat **Stop**, **Redo**, **Continue**, remove a turn, edit a user/assistant message | MCP request cancellation, `redo_saved_chat`, `continue_saved_chat`, `remove_saved_chat_turn`, `edit_saved_chat_message` | Continue appends to the final assistant answer. |
| Saved-chat panel: **New chat**, open, save, **Rename**, **Delete** | `create_saved_chat`, `get_saved_chat`, `list_saved_chats`, `save_saved_chat`, `rename_saved_chat`, `delete_saved_chat` | Covered |
| Saved-chat panel: **Clear history** | `delete_saved_chat` with `all` | Covered; ask user approval first |
| Internet search and fetch | `internet_search`, `internet_fetch` | Covered; direct MCP tools are available to the caller; the GUI's saved toggle is a UI preference |
| View ribbon: **Show/Hide chat history**, **Show/Hide right bar**, the right-bar icon | `view_settings` | Covered |
| Help ribbon: **Keyboard shortcuts**, **About** (version, **Copy info**, license, notices, links) | `app_info` | Covered (2026-12-20) |
| **Report a problem**, **Support Me**, GitHub link, **Open the token page**, **Open its page** | `open_link` | Covered (2026-12-20); only those addresses, not over HTTP |
| **Stop** (answer, picture, audiobook) in the open window | `stop_window` | Covered (2026-12-20) |
| **Internet** switch, **Don't ask again**, opening a saved chat | `view_settings` (`internet`, `ask_before_unloading`, `open_chat`) | Covered (2026-12-20) |
| Pop-ups from outside apps: **Answer**/**Refuse**, **Send**/**Decline**/**Cancel** | `window_popups`, `answer_popup` | Covered (2026-12-20); an AI using them can approve requests itself (user decision) |
| Right bar: model and engine status/load/unload | `list_models`, `engine_status`, `load_model`, `unload_model`, `start_engine`, `stop_engine` | Covered; controls require engine-control opt-in |
| Right bar: profiles, system prompts, MCP settings, API-key display/settings | Profile and prompt tools; configured-MCP tools; `list_api_keys`, `create_api_key`, `revoke_api_key` | Covered; existing API key values are never returned |
| Chat actions: approve once, always this chat, deny | `call_configured_mcp_tool` is gated by `auto_approve` | Covered: direct MCP callers retain their approval policy; SlimLLM refuses outbound calls outside `auto_approve` |

## Audio actions

| Audio action (CLI or GUI) | MCP equivalent | Status / owner |
|---|---|---|
| Inspect speech models; convert a model; speak a line / save WAV | `audio_list_models`, `audio_convert_models`, `audio_say` | Covered: direct speech writes WAV without modifying the open book; it accepts the CLI's preset/clip/prompt voice options, speed/style, model and device choices. |
| Model picker: list with default, download with progress/cancel/resume, sign-in token, add/remove own model, forget token (task 9.18) | `audio_model_catalog`, `audio_download_model`, `audio_download_status`, `audio_cancel_download`, `audio_add_own_model`, `audio_remove_own_model`, `audio_rename_model`, `audio_forget_token` | Covered (2026-11-26). `audio_model_catalog` returns each model's `licence`; `audio_download_model` tells the AI to tell the user the licence first (IndexTTS-2: Bilibili + CC-BY-NC-4.0, 17.17). Saving a token is desktop-app only by design: a secret never passes through an AI tool. |
| Audio GUI Book: import TXT/EPUB, paste text/HTML, drop file; edit/select lines; assign or clear narrator; clear generated audio and lines | `audio_import_file`, `audio_paste_text`, `audio_create_book`, `audio_open_book`, `audio_get_book`, `audio_edit_line_text`, `audio_save_book`, `audio_clear_book`, `audio_list_books`, `audio_set_narrator`, `audio_set_pauses`, `audio_clear_generated` | Covered: callers provide HTML/plain text or file paths; `audio_get_book` returns line IDs for selection-based actions. Clearing the open book discards only its unsaved working copy. |
| Audio GUI Generate: Generate All/Selected, Pause, Continue, Regenerate All, Stop; progress/status | `audio_generate`, `audio_regenerate_all`, `audio_pause`, `audio_continue`, `audio_regenerate_line`, `audio_stop`, `audio_live_stream`, `audio_status` | Covered: Generate All fills unfinished lines and accepts selected IDs; Regenerate All marks every completed line stale before running. Live Stream follows the same model and GPU lease controls. |
| Audio playback: Play, selection/from-start playback, Pause/Resume, Stop, Live Stream | `audio_play`, `audio_playback_pause`, `audio_playback_resume`, `audio_playback_stop`, `audio_live_stream`, `audio_status` | Covered: plays completed lines in book order, follows a running job as its lines finish, or streams synthesis from a selected line; status reports transport state and live queue depth. Live playback stop also stops synthesis and returns its GPU lease. |
| Narrators: filter, add preset/clip/prompt, rename, edit voice/speed/pitch/tags/color, delete | `audio_list_narrators`, `audio_add_preset_narrator`, `audio_add_clip_narrator`, `audio_add_prompt_narrator`, `audio_update_narrator`, `audio_delete_narrator`, `audio_set_narrator` | Covered for listing, preset/clip/prompt creation, settings and voice updates, clip `clone_mode` (auto/voice only/voice and words), rename, assignment and delete. The accent/gender filters are GUI presentation; callers can filter the returned list. |
| Export: choose MP3/M4B and pauses, export, progress/cancel | `audio_set_pauses`, `audio_export`, `audio_status`, `audio_cancel_export` | Covered for MP3/M4B export and progress/cancel |
| Tools: Word Replacer rule lists (add/edit/remove/load/save/apply); save/open book | `audio_open_book`, `audio_get_book`, `audio_rename_book`, `audio_save_book`, `audio_list_word_lists`, `audio_load_word_list`, `audio_save_word_list`, `audio_apply_word_rules` | Covered for ordered rule-list persistence and application, book details and rename/save/open. |
| Audio model load/unload, device selection, GPU lease status/release | `audio_generate`, `audio_regenerate_all`, `audio_regenerate_line`, `audio_say`, `audio_live_stream`, `audio_status`, `audio_stop`, `audio_release_lease` | Covered: MCP selects CPU/GPU, reports its lease and returns it when work stops; `audio_release_lease` recovers an orphaned lease (2026-11-19). |
| Audio View/Help and Chat/Audio selector | None | UI-only; underlying state and operations remain 10.3 scope |

## Voice actions

Built in tasks 8.18-8.30; MCP tools added in task 10.5 (2026-11-26).

| Voice action | MCP equivalent | Status |
|---|---|---|
| `voice list`; `voice devices` | `voice_list`, `voice_devices` | Covered |
| `voice say` (out loud or `--out`); `voice test-tone` | `voice_say` | Covered: speakers or a .wav file; replacing a file needs `overwrite=true`. A spoken sentence stands in for the test tone. |
| `voice transcribe` | `voice_transcribe` | Covered |
| `voice record`; `voice listen` | `voice_record` (with `transcribe=true` for listening) | Covered: 1-120 s per call; the description asks the host to get the user's permission each time. |
| `voice prepare` | `voice_prepare` | Covered: clips are never changed; `force=true` replaces existing voices. |
| GUI Voice switch, Listen/Speak toggles, voice picker and Preview, read-aloud keys, device and pause settings | `window_voice` | Covered (2026-12-20); the switch and keys need an open window; Esc is `stop_window` |

## Every button

A test (`window_link_tests.rs`) reads the window's source and fails when a button or switch
label is missing here, so a new one cannot arrive without its MCP route (Rule 17).

| Buttons and switches | How MCP does it |
|---|---|
| `Cancel`, `Close`, `Back`, `Keep`, `Later`, `Not now`, `(none)` | Closes a question or page, or picks nothing: an MCP caller simply does not ask |
| `Select All` | Leave out the line IDs: `audio_set_narrator`, `audio_generate` and `audio_play` then cover every line |
| `Regen`, `Regenerate All`, `Clear Generated`, `Clear Lines`, `Clear Narrator` | `audio_regenerate_line`, `audio_regenerate_all`, `audio_clear_generated`, `audio_clear_book`, `audio_set_narrator` |
| `Manage Narrators…`, `Add preset`, `Add WAV clip…`, `Add converted prompt…`, `Apply changes`, `Delete`, `Rename`, `Really delete` | the `audio_*_narrator`, `*_saved_chat`, preset and prompt tools |
| `Clear filters` | `audio_list_narrators` returns every narrator |
| `Add my own model...`, `Forget token`, `Open its page` | `audio_add_own_model`, `audio_forget_token`, `open_link` |
| `Open Saved Book…`, `Save (Ctrl+S)`, `Word Replacer…`, `Add rule`, `Load`, `Save list`, `Match case`, `Whole word` | `audio_open_book`, `audio_save_book`, the `audio_*_word_list` tools and `audio_apply_word_rules` |
| `Folder...`, `Folder`, `Refresh`, `Pick folder`, `Change` | `set_models_folder`, `refresh_models`, `models_scan`, `audio_add_own_model`, `voice_prepare`, `image_folder`, `image_output` |
| `About`, `Quick start`, `Keyboard shortcuts`, `Check for updates`, `Copy the version and computer details, for a bug report.`, `Free and open source · MIT License`, `Third-party notices` | `app_info`, `update_status` |
| `Report a problem`, `Support Me`, `github.com/scotttheis/SlimLLM`, `Open the token page` | `open_link` |
| `Don't ask again` | `view_settings` (`ask_before_unloading`) |
| `Release`, `Release Audio model`, `Release Images model`, `Release Chat model`, `Release and continue` | `unload_model` (Chat), `audio_release_lease`, `audio_stop`, `image_release`; `image_load` and `image_create` do not ask |
| `Add to dictionary` | `add_spelling_word` |
| `Copy`, `Copy code`, `Paste` | The caller already has the text (`get_saved_chat`) or passes its own file (`image_edit`) |
| `Fork`, `Attach`, `Start from scratch`, `Retry`, `Undo`, `Save`, `Improve`, `Upscale…`, `New`, `Open`, `Clear history`, `Clear` | `image_edit`, `image_create`, `image_retry`, `image_manage`, `image_export`, `image_improve`, `image_upscale`, `image_list`, `image_get`; for chats `create_saved_chat`, `delete_saved_chat` |
| `Browse…`, `Yes, install it here` | `set_install_folder` |
| `Update and restart` | `update_install` |
| `Import...`, `Save .json`, `Save file`, `Save this chat to your Downloads folder` | `get_saved_chat`, `save_saved_chat` |
| `Edit`, `Redo`, `Remove`, `Draw this`, `Compact` | `edit_saved_chat_message`, `redo_saved_chat`, `remove_saved_chat_turn`, `image_prompt`, `compact_saved_chat` |
| `Stop` | `stop_window` |
| `Connect to Hugging Face`, `Connect`, `Disconnect` | `hf_connect`, `hf_disconnect` (the token itself is typed only in the app) |
| `CLI`, `Change file…`, `Forget file` | `open_cli`, `set_chat_tools` |
| `Length`, `Default`, `Smart` | `set_load_mode` (also the Default pane-width button: `reset_pane_widths`) |
| `Always this chat`, `Approve once`, `Deny` | Not reachable since Assistant acts without asking; no pop-up appears |
| `Answer`, `Refuse`, `Send`, `Decline` | `answer_popup` |
| `Internet` | `view_settings` (`internet`) |
| `Add` | `save_system_prompt` |
| `Expand all tool calls`, `Collapse all tool calls` | `view_settings` (`tool_calls`) |
| `From NVIDIA's own download site, checked, and kept for offline use` | `setup_install` (`engine`) fetches the same files |
| `Voice`, `Listen`, `Speak`, `Preview`, `Send what I say automatically` | `window_voice` |

## Search by meaning (embeddings)

Built in task 12.1 as MCP tools first (Rule 17); there is no CLI command or GUI button for it.

| Action | MCP equivalent | Status |
|---|---|---|
| Turn texts into vectors | `embed_text` | Covered: needs an `embedding = true` profile ([EMBEDDINGS.md](EMBEDDINGS.md)) |
| Index a folder of notes | `index_folder` | Covered: the folder is only read; an index with the same name is replaced |
| Search an index by meaning | `search_index` | Covered: passages are returned as data, best first |
| List and delete indexes | `list_indexes`, `delete_index` | Covered: deleting never touches the indexed folder |

## Contract check (task 14.1)

`crates/slimllm-mcp/tests/contract.rs` fails the build when an offered tool (in any on/off combination of Audio, Voice and engine control) has no entry in the case table `tests/eval/cases.rs`, lacks a description for itself or a parameter, has a schema that rejects its example, carries read-only/destructive/open-world hints that differ from its case, or is not named in this file and in `docs/MCP.md`.

## Remaining Phase 10 ownership

- **10.3**: core Audio book, narrator, generation, lease, status and export lifecycle. Fake tests and a real Claude Code book/export acceptance passed; remaining Audio partials/gaps above transfer to 10.6 for closure or explicit reassignment.
- **10.4**: authenticated network access, per-key tool grants, and game-facing chat that can use configured MCP tools. Design, implementation, regression coverage and local acceptance are complete; the second-machine acceptance is still pending.
- **10.5**: done 2026-11-26: six Voice tools with fake-engine tests (`crates/slimllm-mcp/tests/voice.rs`). Future Voice work must add its MCP tool as part of that work.
- **10.6**: the full tool catalog and remote game setup walkthrough are documented in `docs/MCP.md`. Claude Code used read-only Chat (`list_saved_chats`), Engine (`engine_status`) and Audio (`audio_status`) tools through the current build. Book operations, Word Replacer, narrator management, generation, model conversion, direct WAV speech and playback are covered. Voice coverage is complete (10.5); remote client acceptance from 10.4 remains. Orphan-lease recovery was first left to the local CLI, against Rule 17; `audio_release_lease` closed that gap on 2026-11-19.
