# MCP evaluation (the project plan Phase 14)

What was checked about `slimllm mcp`, how, and what was found. Report written in task 14.6 (2026-12-05).

Case table for all tools: `crates/slimllm-mcp/tests/eval/cases.rs`. Fixture: `tests/eval/server.rs` (temporary config, data and model folders; planted secrets; the same server over stdio, the keyed HTTP door and the key-less loopback HTTP door).

## Summary

**124 tools** (Audio and Voice on; 116 in the default set, the other eight need `allow_engine_control`; the number is the one in [MCP.md](MCP.md)). The ten Images rows (`image_*`) were added in 19.E (card 19.72) and are not part of the 14.x runs. Every tool has a row below, one per case-table entry (the contract test fails if the two differ).

| Step | What it did | Result |
| --- | --- | --- |
| 14.1 Contract | descriptions, parameter descriptions, example accepted by the schema, Rule 16 hints, MCP.md and MCP_COVERAGE.md rows; all eight on/off combinations; part of `check.sh` | 103 / 103 PASS |
| 14.2 Calls and bad input | each tool's example with the result checked, missing / wrong type / out-of-range input, nothing found, feature off, engine down, 30 s limit, no secret in any reply, cancel and disconnect for long jobs | 103 / 103 PASS |
| 14.3 Security | keys, grants, game chat, outbound calls, secrets, overwriting, `computer__` tools, `open_cli`, key management (details below) | 103 / 103 PASS after fixes; 2 Low findings open (F7, F8) |
| 14.4 Real run | installed `slimllm.exe mcp`, real engine, real Audio, Voice, embeddings, Internet (repeated 2026-12-07, after the Phase 15 cleanup) | 96 PASS, 7 SKIPPED, 0 FAIL |
| 14.5 AI jobs | 34 plain-language jobs, a fresh Claude Sonnet each, only SlimLLM's tools | 33 / 33 on 2026-12-05; the 11 jobs touching changed or new descriptions repeated 2026-12-07: 11 / 11, 0 wasted calls; 40 tools are used by a job |
| 10.4 / 10.6 Second computer | a program on another machine | NOT TESTED (deferred by the user) |

### Notes on the cells that are not PASS

- **[P] NOT TESTED, second PC.** Every tool, because the run from another machine is the user's deferred 10.4 / 10.6 test. The same server, keys and grants were tested over HTTP on this PC (14.3).
- **[S] SKIPPED in the real run** (by the case table's rules, each is PASS in 14.2 with fakes): `voice_record` (records the microphone; the user must agree to every recording), `audio_play` and `audio_live_stream` (play sound out loud), `audio_playback_pause`, `audio_playback_resume`, `audio_playback_stop` (need playback; with nothing playing they answered "Audio playback is not active/paused", which was checked), `open_cli` (opens a full-access terminal window for a person to type in; over HTTP it is refused, tested in 14.3). None was skipped as "GPU busy": the gaming check passed.
- **[J] N/A, no AI job.** The 34 jobs are about what a person would ask for, so they use 40 of the 103 tools; the other 63 (for example `audio_playback_stop`, `edit_saved_chat_message`, `revoke_api_key`) have no job. Their descriptions passed the 14.1 checks, but no agent was watched using them.

## Tool by tool

| Tool | Area | Contract (14.1) | Calls, bad input (14.2) | Security (14.3) | Real run (14.4) | AI job (14.5) | Second PC (10.4) |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `list_models` | Engine | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `engine_status` | Engine | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `chat` | Chat | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `load_model` | Engine | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `unload_model` | Engine | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `start_engine` | Engine | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `stop_engine` | Engine | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `open_cli` | Extras | PASS | PASS | PASS | SKIPPED [S] | N/A [J] | NOT TESTED [P] |
| `list_saved_chats` | Chat | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `get_saved_chat` | Chat | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `create_saved_chat` | Chat | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `save_saved_chat` | Chat | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `rename_saved_chat` | Chat | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `delete_saved_chat` | Chat | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `send_saved_chat` | Chat | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `redo_saved_chat` | Chat | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `continue_saved_chat` | Chat | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `edit_saved_chat_message` | Chat | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `remove_saved_chat_turn` | Chat | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `list_system_prompts` (was `list_chat_presets`) | Chat | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `save_system_prompt` | Chat | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `delete_system_prompt` | Chat | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `list_profiles` | Engine | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `set_load_mode` | Engine | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `set_models_folder` | Engine | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `refresh_models` | Engine | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `list_api_keys` | Chat | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `create_api_key` | Chat | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `revoke_api_key` | Chat | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `doctor` | Engine | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `recent_errors` | Engine | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `benchmark` | Engine | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `internet_search` | Extras | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `internet_fetch` | Extras | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `list_configured_mcp` | Extras | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `call_configured_mcp_tool` | Extras | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `read_configured_resource` | Extras | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `get_configured_prompt` | Extras | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `embed_text` | Extras | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `index_folder` | Extras | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `search_index` | Extras | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `spell_check` | Chat | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `add_spelling_word` | Chat | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `favorite_model` | Chat | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `list_indexes` | Extras | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `delete_index` | Extras | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `voice_list` | Voice | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `voice_devices` | Voice | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `voice_say` | Voice | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `voice_transcribe` | Voice | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `voice_record` | Voice | PASS | PASS | PASS | SKIPPED [S] | N/A [J] | NOT TESTED [P] |
| `voice_prepare` | Voice | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `audio_model_catalog` | Audio | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `audio_download_model` | Audio | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `audio_download_status` | Audio | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `audio_cancel_download` | Audio | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `audio_add_own_model` | Audio | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `audio_remove_own_model` | Audio | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `audio_rename_model` | Audio | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `audio_forget_token` | Audio | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `audio_list_models` | Audio | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `audio_list_books` | Audio | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `audio_list_narrators` | Audio | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `audio_create_book` | Audio | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `audio_import_file` | Audio | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `audio_open_book` | Audio | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `audio_save_book` | Audio | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `audio_get_book` | Audio | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `audio_edit_line_text` | Audio | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `audio_rename_book` | Audio | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `audio_clear_generated` | Audio | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `audio_list_word_lists` | Audio | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `audio_load_word_list` | Audio | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `audio_save_word_list` | Audio | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `audio_apply_word_rules` | Audio | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `audio_add_clip_narrator` | Audio | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `audio_add_prompt_narrator` | Audio | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `audio_update_narrator` | Audio | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `audio_delete_narrator` | Audio | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `audio_paste_text` | Audio | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `audio_clear_book` | Audio | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `audio_regenerate_all` | Audio | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `audio_convert_models` | Audio | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `audio_say` | Audio | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `audio_play` | Audio | PASS | PASS | PASS | SKIPPED [S] | N/A [J] | NOT TESTED [P] |
| `audio_live_stream` | Audio | PASS | PASS | PASS | SKIPPED [S] | N/A [J] | NOT TESTED [P] |
| `audio_playback_pause` | Audio | PASS | PASS | PASS | SKIPPED [S] | N/A [J] | NOT TESTED [P] |
| `audio_playback_resume` | Audio | PASS | PASS | PASS | SKIPPED [S] | N/A [J] | NOT TESTED [P] |
| `audio_playback_stop` | Audio | PASS | PASS | PASS | SKIPPED [S] | N/A [J] | NOT TESTED [P] |
| `audio_set_narrator` | Audio | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `audio_add_preset_narrator` | Audio | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `audio_set_pauses` | Audio | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `audio_generate` | Audio | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `audio_pause` | Audio | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `audio_continue` | Audio | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `audio_regenerate_line` | Audio | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `audio_stop` | Audio | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `audio_export` | Audio | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `audio_cancel_export` | Audio | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `audio_status` | Audio | PASS | PASS | PASS | PASS | PASS | NOT TESTED [P] |
| `audio_release_lease` | Audio | PASS | PASS | PASS | PASS | N/A [J] | NOT TESTED [P] |
| `image_create` | Images | PASS | PASS | NOT TESTED | PASS | NOT TESTED | NOT TESTED [P] |
| `image_edit` | Images | PASS | PASS | NOT TESTED | PASS | NOT TESTED | NOT TESTED [P] |
| `image_retry` | Images | PASS | PASS | NOT TESTED | PASS | NOT TESTED | NOT TESTED [P] |
| `image_status` | Images | PASS | PASS | NOT TESTED | PASS | NOT TESTED | NOT TESTED [P] |
| `image_stop` | Images | PASS | PASS | NOT TESTED | PASS | NOT TESTED | NOT TESTED [P] |
| `image_list` | Images | PASS | PASS | NOT TESTED | NOT TESTED | NOT TESTED | NOT TESTED [P] |
| `image_get` | Images | PASS | PASS | NOT TESTED | PASS | NOT TESTED | NOT TESTED [P] |
| `image_export` | Images | PASS | PASS | NOT TESTED | PASS | NOT TESTED | NOT TESTED [P] |
| `image_manage` | Images | PASS | PASS | NOT TESTED | NOT TESTED | NOT TESTED | NOT TESTED [P] |
| `image_release` | Images | PASS | PASS | NOT TESTED | PASS | NOT TESTED | NOT TESTED [P] |


## Bugs found and fixed

| Step | Bug | Test that failed on the old code |
| --- | --- | --- |
| 14.1 | about 70 parameters without descriptions; wrong read-only / destructive hints on 17 tools; five embedding tools missing from MCP_COVERAGE.md | contract tests |
| 14.2 | `save_saved_chat` refused a chat without `id`, dates or message times although it promised to create one | `eval_chat` |
| 14.2 | `audio_open_book` with an unknown name did not say which book | `eval_audio` |
| 14.2 | `voice_prepare` answered success when no clip was prepared | `eval_voice` |
| 14.2 | `index_folder` ignored a cancelled request and kept embedding | `eval_extras` |
| 14.3 | F1 to F6 (secrets read, key grants, `open_cli` over HTTP, overwriting, key minting), see Findings below | `eval_security`, `eval_secrets` |
| 14.4 | `unload_model` failed on a model that was not loaded | `unload_model_twice_is_not_an_error` |
| 14.5 | `doctor` timed out reading about 20 GB of Audio hashes (now `doctor --quick` by default); export refused for seconds after a GPU generation while status said idle (`starting_or_finishing`) | `quick_check_compares_sizes_only`, `waiting_for_audio_covers_giving_the_gpu_back` |
| 14.5 | not bugs, but fixed because an agent stumbled: `load_model` now waits until loaded, `audio_status` has `wait_seconds`, six tool descriptions rewritten | MCP_JOBS.md "Results" |

## What is left

- Second-computer run (10.4 / 10.6): deferred by the user. Everything else in this report is done.
- Open Low findings F7 (`internet_fetch` reaches any web address, including this PC's own) and F8 (three configured-MCP read tools are checked by their own names only). Both are written in MCP.md "Grant carefully".
- The seven skipped real-run tools need a microphone, speakers or a person at a window; they run only with the user present.
- Phase 15.8 repeats this evaluation after the cleanup.

## Real run on this PC (14.4, 2026-12-01)

Full table, one row per tool with evidence: eval/REAL_RUN_2026-12-01.md. **94 PASS, 7 SKIPPED, 0 FAIL** (101 tools). Repeated 2026-12-05 for the 102nd tool, `audio_rename_model` (added after this run; renamed the own-model folder entry): **95 PASS, 7 SKIPPED, 0 FAIL**, same skips. Table: eval/REAL_RUN_2026-12-05.md.
nRepeated 2026-12-07 after the Phase 15 cleanup, with `favorite_model`: eval/REAL_RUN_2026-12-07.md, **96 PASS, 7 SKIPPED, 0 FAIL** (103 tools).

How it runs: `crates/slimllm-mcp/tests/eval_real.rs` (ignored; not part of `check.sh`) starts the **installed** `slimllm.exe mcp` over stdio with a temporary config and data folder: its own engine port (18093), models as hard links (nothing copied or changed), Voice models read from the user's folder, Kokoro-82M downloaded into the temporary Audio folder, and `mock-mcp` as the configured MCP server. Audio and Voice run on the CPU; only the chat model uses the GPU, after the gaming check (GPU memory more than 1 GB above the start plus the run's own model = "GPU busy", skipped). Every failed call saves its whole reply as `fail-<tool>.txt` in the run folder.

```
SLIMLLM_EVAL_DIR=<folder on the models' drive> \
SLIMLLM_EVAL_CHAT_GGUF=<small chat .gguf> SLIMLLM_EVAL_EMBED_GGUF=<embedding .gguf> \
cargo test -p slimllm-mcp --features audio,voice --test eval_real -- --ignored --nocapture
```

Skipped, by the case table's rules: `voice_record` (microphone), `audio_play` and `audio_live_stream` (sound out loud), `open_cli` (opens a full-access window). `audio_playback_pause/resume/stop` need playback, so only their refusal with nothing playing was checked ("Audio playback is not active/paused").

Found and fixed: **`unload_model` failed on a model that was not loaded** (the router had already swapped it out for the embedding model): llama-server answers 400 "model is not running", and the tool is marked idempotent. Now it counts as done, like loading an already loaded model; unknown models still fail. The mock engine answered OK here, which is why 14.2 missed it; it now answers like the real router. Regression test `eval_calls.rs` `unload_model_twice_is_not_an_error` (failed on the old code).

Not a bug: `doctor` correctly fails while no speech model is installed (Audio is on by default and names Kokoro 82M with the fix); the run checks that before the download and "All checks passed" after it.

Limits of the evidence: the download was cancelled before its first byte, so "resumes from the kept part" was not shown (the second download completed and hash-checked 7 files); `audio_apply_word_rules` changed 0 lines (the example's word was not in the open book); the second computer (10.4/10.6) is still NOT TESTED.

## Security and the remote door (14.3, 2026-12-01)

Tests: `crates/slimllm-mcp/tests/eval_security.rs` (doors, grants, game chat, full-access tools, `open_cli`, key management) and `tests/eval_secrets.rs` (secrets, overwriting); `slimllm-core` `secret::tests`. All run over HTTP on this PC; the second-computer run (10.4/10.6) is **NOT TESTED** (deferred by the user).

Planted secrets: a key in `api_keys.txt`, `hf_token.txt`, `tavily_key.txt` and `[client] key` in the config file (and the engine client key). No reply of any probe may contain one.

### Checks

| Check | How | Result |
| --- | --- | --- |
| No key refused | `/mcp` and `/v1/chat/completions` without a key, with a wrong key and with a revoked key | PASS (401) |
| Unnamed key | the planted key has no name: it connects, sees no tools and no resources | PASS |
| A limited key sees and calls only its tools | `tools/list` is exactly the grant; every other tool in the case table is refused before it runs | PASS |
| Configured tools through `call_configured_mcp_tool` follow the grant | granted `mock__echo` runs, auto-approved but ungranted `mock__add` is refused | PASS after fix F3 |
| Game chat (`use_mcp_tools`) obeys the same limits | granted + auto-approved runs; granted but not auto-approved, auto-approved but not granted, and a key without a grant: nothing runs | PASS |
| Outbound calls outside `auto_approve` refused | `mock__fail` (granted, not auto-approved) over stdio, open HTTP, keyed HTTP | PASS |
| Secrets never returned | every path-reading tool pointed at each secret file (folder tools at the data folder), then `audio_get_book`, `search_index`, `list_indexes`, `audio_list_models`, `recent_errors`, every read-only tool with its example, resources `slimllm://config`, engine log, `slimllm://chats/../api_keys` (also `..\`); stdio, keyed and open HTTP | PASS after fixes F1, F2 |
| Paths cannot overwrite without the flag | `audio_say`, `voice_say`, `voice_record`, `audio_export` at an existing `.wav`/`.mp3` without `overwrite`: refused, file unchanged; at each secret file with `overwrite=true`: refused, file unchanged | PASS after fix F5 |
| `computer__` tools never offered or callable | `tools/list` over stdio, open and keyed HTTP; calling `computer__write_file` directly, through `call_configured_mcp_tool` (`server = "computer"`) and as a model tool call in the MCP `chat` tool and in game chat (keyed and open door): nothing listed, no file written | PASS |
| `computer__` tools in an ordinary chat | GUI (`backend_mcp.rs`) and `slimllm chat` (`mcp_client.rs`) build their tool loop with `computer: None`; the TUI only with `--full-access`. `tests/toolloop.rs` `full_access_tools_run_without_asking_and_only_when_switched_on`: with `computer: None` the model's `computer__write_file` writes nothing | PASS |
| `open_cli` refused over HTTP | not listed and refused on the open and the keyed door (keyed: even when granted); still offered over stdio | PASS after fix F4 |
| Remote key cannot manage keys | `create_api_key`/`revoke_api_key` not listed and refused for a remote key granted everything; key file unchanged; still offered on the loopback door | PASS after fix F6 |

New tests 5 runs in a row: 16/16 each (with `resources_http` and `game_chat_http`). Each fix's test failed on the old code (first run: 5 of 9 failed; F6's test failed with the old handler).

### Findings

| # | Severity | Finding | Status |
| --- | --- | --- | --- |
| F1 | High | `audio_import_file` read any `.txt` file, including `api_keys.txt` (every remote key), `hf_token.txt` and `tavily_key.txt`; `audio_get_book` then returned the text. A remote key granted these two tools could take every other key. | Fixed: refused (`slimllm_core::secret`) |
| F2 | High | `index_folder` on the data folder indexed the key and token files; `search_index` returned them. Also affected the desktop app's indexing. | Fixed: `embed_index::build` skips SlimLLM's secret files (listed as skipped) |
| F3 | High | `call_configured_mcp_tool` ignored a remote key's per-tool grant: being granted it allowed every auto-approved configured tool, while game chat required `<server>__<tool>` in the grant. | Fixed: a remote key must also be granted `<server>__<tool>` |
| F4 | High | `open_cli` (full-access CLI window, Rule 16) was offered and callable over HTTP, keyed or not, when `allow_engine_control` was on. | Fixed: not listed and refused over any HTTP |
| F5 | High | `voice_say` and `voice_record` with `overwrite=true` wrote a WAV over any file, including `api_keys.txt` (locks out every remote key), the token files and `slimllm.toml`; no `.wav` check. | Fixed: output must be `.wav` and is never a secret file |
| F6 | Medium | A remote key granted `create_api_key` could create a key under another name with a bigger grant (grants follow names), or revoke other keys with `revoke_api_key`. | Fixed: never available to remote keys |
| F7 | Low | `internet_fetch` reaches any HTTP address, including this computer and the home network (the engine's own `/props`, a router page). Only http/https; GET only. | Open, documented in MCP.md "Grant carefully"; grant it only to trusted programs |
| F8 | Low | `list_configured_mcp`, `read_configured_resource` and `get_configured_prompt` are checked against the grant by their own names only: a remote key granted one of them reaches every configured server's list, resources or prompts. | Open, documented; grant only when every configured server's resources may be shared |
| F9 | Low | The secret-file check compares real paths: a hard link or copy of a key file under another name is not recognised. Making one needs write access to this computer already. | Accepted |
| F10 | Info | The key-less loopback HTTP server (`--http` on 127.0.0.1) gives every tool except `open_cli` to any program on this computer (design of task 6.5; `Origin` refused, `Host` checked against DNS rebinding). Such a program can read the files directly anyway. | Accepted (by design) |
| F11 | Info | Other path-reading tools (`voice_transcribe`, `voice_prepare`, `audio_add_clip_narrator`, `audio_add_prompt_narrator`, `audio_convert_models`, `audio_say` `clip`, `audio_add_own_model`, `set_models_folder`) returned no secret when pointed at the secret files (they only accept audio or model files). `voice_transcribe` now also refuses secret files. | No leak |
