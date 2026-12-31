# MCP in SlimLLM

[MCP](https://modelcontextprotocol.io) (Model Context Protocol) connects AI programs with tools. SlimLLM uses it in two directions:

1. **SlimLLM as an MCP server** (`slimllm mcp`, this part): Claude Code, Claude Desktop or any other MCP host can list your local models, check the engine, and ask a local model a question.
2. **SlimLLM as an MCP client** (part 2): your local models use tools from MCP servers you configure, inside `slimllm tui`, `slimllm gui` and `slimllm chat`.

SlimLLM speaks MCP revisions **2026-07-28** and **2025-11-25** using the official Rust SDK `rmcp`. As a server it works with a client of either revision. As a client it tries the new revision first and falls back to the old one (`initialize` handshake). Local chat clients call llama-server directly. Remote MCP and game access use the dedicated authenticated MCP HTTP server described below.

## Part 1: `slimllm mcp` (SlimLLM as a server)

### Register it with Claude Code

```sh
claude mcp add slimllm -- /full/path/to/slimllm mcp
```

On Windows use the full path to `slimllm.exe`, for example `claude mcp add slimllm -- C:\Tools\slimllm\slimllm.exe mcp`. To use a config file other than the default one, pass it through the environment:

```sh
claude mcp add slimllm -e SLIMLLM_CONFIG=/path/to/slimllm.toml -- /full/path/to/slimllm mcp
```

`claude mcp list` shows whether it connects. Remove it with `claude mcp remove slimllm`.

### Claude Desktop

Add this to Claude Desktop's `claude_desktop_config.json` (Settings, Developer, Edit Config) and restart it:

```json
{
  "mcpServers": {
    "slimllm": {
      "command": "C:\\Tools\\slimllm\\slimllm.exe",
      "args": ["mcp"],
      "env": { "SLIMLLM_CONFIG": "C:\\Users\\me\\AppData\\Roaming\\slimllm\\slimllm.toml" }
    }
  }
}
```

The `env` entry is optional.

### Tools

The MCP server's tools are listed below by group. How many it offers depends on the settings, so the counts are in one table (SlimLLM 1.0.0 release build, counted 2026-12-15 with Audio, Voice and Images on):

| Connection | Engine control on | Engine control off |
|---|---|---|
| stdio (`slimllm mcp`) | 142 | 133 |
| HTTP (`slimllm mcp --http`) | 138 | 130 |

The eleven tools `load_model`, `unload_model`, `release_all_models`, `start_engine`, `stop_engine`, `set_load_mode`, `set_models_folder`, `refresh_models`, `update_install`, `open_cli` and `set_chat_tools` require `[mcp_server] allow_engine_control = true`; `open_cli` and `set_chat_tools` are never offered over HTTP. `enabled_tools` can further narrow the list. Audio tools are omitted when `[audio].enabled = false`, and the six Voice tools when `[voice].enabled = false`.

| Area | Tools | What they do |
|---|---|---|
| Desktop app window | `reset_pane_widths` | `reset_pane_widths` with `tab` `chat`, `voice`, `audio`, `images` or `assistant` puts that tab's side panes back to their default widths, like the **Default** button at the bottom of its right pane (`voice` is part of Chat's right pane). Other tabs keep their widths; an open window applies it the next time it redraws. |
| About, web pages, Voice section, pop-ups, Stop | `app_info`, `open_link`, `window_voice`, `window_popups`, `answer_popup`, `stop_window`, `queue_picture`, `set_install_folder` | Queue a picture in the open window's Images tab; the first-run folder question; what About and Help show; open SlimLLM's own web pages; read or set the Voice section; read and answer the pop-up an outside app raised; press Stop in the window. The switch, the read-aloud keys, pop-ups and Stop need an open window. `open_link`, `window_voice`, `answer_popup` and `set_install_folder` are not offered over HTTP. `answer_popup` lets an AI approve requests itself. |
| Updates | `update_status`, `update_install` | `update_status` says whether a newer SlimLLM has been released (the check the window makes on opening). `update_install` with that `version` puts it in place, on Windows, Mac and Linux; it needs `allow_engine_control`. `can_install` is false when a release has no update file for this system. |
| Look of the app | `view_settings`, `reset_pane_widths` | `view_settings` reads or sets the tab (`chat`, `audio`, `images`, `assistant`), light/dark, the side panels, the Internet switch, the Assistant tab's avatar (`avatar`; the result lists the available ones and their folder), tool calls and the open chat; `reset_pane_widths` puts their widths back. |
| Personalities | `save_personality`, `delete_personality` | The Assistant tab's personalities: a name, the personality in words (the model is told them in that tab) and the gestures switched off. `save_personality` adds or changes one (`rename_to` renames); `delete_personality` removes it and its avatars go back to `Default`. `avatar_get` returns `personalities` and the chosen avatar's `personality`; `avatar_set` chooses it (`personality`), and its `gestures_off` then changes that personality's list. A personality without a list of its own, or one set back to the avatar's list, uses the avatar's. None of these is offered over HTTP. A `voice` (a name from `voice_list`, empty to clear) goes on a personality with `save_personality`; `avatar_set` (`voice`) puts it on the chosen personality, or on the avatar while it has `Default`; `avatar_get` returns the `voice` in use. |
| Avatar | `avatar_get`, `avatar_set`, `avatar_picture` | The Assistant tab's 3D character. `avatar_get`: which one, the available ones, whether the open window has it ready or why not, its authors and license, the view, `follow_mouse`, `lighting`, and `talking` (its mouth follows what Voice says; make it speak with `window_voice`). `avatar_set`: choose one by name, turn, tilt, zoom, `move_x` and `move_y` (where it stands; moving or turning it also makes its body, hair and clothes swing), or `reset_view`; `follow_mouse` lets its eyes and head follow the mouse or not (saved); `lighting` is how it is lit, `none`, `flat`, `solid`, `material` or `rendered` (saved; `avatar_look`'s `light` shows only with `none`); `paused` makes it stand still or move again (saved); `mood` (`thinking`, `answering`, `finished`, `error`) shows that face for a few seconds, to see it (needs an open window); `gesture` makes one now (`wave`, `nod`, `shake`, `shrug`, `think`, `point`, `bow`, `arms-crossed`, and the female ones with `-f` after the name); `background` sets what is behind it (saved): `show` (`none`, `picture`, `slideshow`), `picture` (a png, jpg, webp or gif; webp and gif may move), `folders`, `every_seconds`, `by_time` with `morning`, `day`, `evening`, `night` folders, and `drift`; `avatar_get` returns it; `gesture_cast` (`male`, `female`, `both`) is which the chosen avatar's replies use (saved for that avatar, no window needed); `gestures_off` lists the ones replies do not set off (saved for the chosen avatar, or for its personality when it has one; no window needed). `avatar_get` also returns `gestures`, `gesture_cast`, `gestures_off` and `window.gesture`, and `window.outfit` and `window.outfits` (the clothes worn and all there are, `Everyday` first; see `avatar_outfit`). `avatar_picture`: a picture of it as it is seen now (also while another tab is showing). The view, the pause and the picture need an open window. `avatar_set` and `avatar_picture` are never offered over HTTP. |
| Moving the avatar | `avatar_list`, `avatar_pose`, `avatar_motion`, `avatar_look`, `avatar_outfit` | Full control of the Assistant tab's character; all need an open window with an avatar, and none is offered over HTTP. `avatar_list` (`what`: `summary`, `bones`, `faces`, `parts`, `materials`, `motions`) names everything the chosen file has. `avatar_pose` turns `bones` ([x, y, z] degrees from arms straight out), mixes `faces` (0 to 1), moves (`place`) or turns (`turn`) the whole character in `seconds`, and stays until `release` or for `hold` seconds. `avatar_motion` plays a ready-made motion, a mood (`hungry`, `smug`, `wink`; all under `moods` in the `motions` list), a gesture or a kept one (`play`), or `steps` the caller writes; `repeat`, `stop`, `save_as` (with `replace`), `import` (a `.vrma` file) and `delete`. `avatar_look` hides and shows parts, changes any material (`color`, `plain`, `opacity`, `glow`, `shade`, `outline`, `rim`, `picture`), the `light`, where the `eyes` look, and the `switches` (blinking, breathing, swaying, eyes, lip-sync, moods, hair); the file itself is never changed. `avatar_outfit` changes its clothes (`outfit`: a name or one of its hints, `Everyday` for the usual ones); without it, it tells what is worn and lists the outfits with their hints. The model that chats in the Assistant tab gets the same five, also without full access (then it cannot read files from elsewhere on the computer); `avatar_set` `model_moves` false takes them away. |
| Compact a chat | `compact_saved_chat` | The local model sums a saved chat up into a new saved chat; the old one stays. |
| Keep models loaded | `keep_loaded` | With `for_me: true`, an AI picks its own minutes for the chat and picture models it loads itself (the person's boxes are untouched; other programs can still take the graphics card; it ends with the server, and a chat model then stays as it is). Without it, reads each tab's **Keep loaded** minutes; with `tab` (`chat`, `images`, `audio`) and `minutes`, sets one (0, the default, never unloads by itself). The timers run in the desktop app, so they act only while it is open. |
| Models and engine | `list_models`, `favorite_model`, `engine_status`, `chat`, `release_all_models` (free the graphics card from whatever holds it; force for another program's hold), `load_model`, `unload_model`, `start_engine`, `stop_engine`, `open_cli` (opens the full-access CLI window; GUI.md) | List available models (favorites first; `favorite_model` hearts a Chat or Audio model like the app's pickers), inspect engine state (`engine_status` includes `engine_vram_mb`: the video memory llama-server and the model processes it started hold now, `null` when the engine is not running or the PC cannot tell), ask a local model, and manage model/engine lifecycle. `load_model`, `unload_model`, `start_engine` and `stop_engine` require `allow_engine_control`. |
| Saved chats | `list_saved_chats`, `get_saved_chat`, `create_saved_chat`, `save_saved_chat`, `rename_saved_chat`, `delete_saved_chat`, `send_saved_chat`, `redo_saved_chat`, `continue_saved_chat`, `edit_saved_chat_message`, `remove_saved_chat_turn` | Manage saved conversations. Pass the chat ID to `continue_saved_chat` to append generated text to its final assistant answer, including a saved edit, or to answer a question or tool results it ends with. `save_saved_chat` without an `id` creates a new chat (missing times are filled in). Writing or generating into saved chats requires approval from the MCP host. |
| Profiles and prompts | `list_profiles`, `set_load_mode`, `set_models_folder`, `refresh_models`, `list_system_prompts`, `save_system_prompt`, `delete_system_prompt` | Inspect model profiles and manage model loading settings and system prompts. Settings that restart the engine require `allow_engine_control`. |
| Operations and Internet | `list_api_keys`, `create_api_key`, `revoke_api_key`, `doctor`, `recent_errors`, `benchmark`, `internet_search`, `internet_fetch` | Inspect key metadata (never existing secrets), create or revoke a named key, run diagnostics or a model benchmark, and search/fetch untrusted web content. A new key is returned once. |
| First-run setup | `setup_status`, `setup_install`, `setup_cancel` | See what SlimLLM still needs to chat (the chat engine, a chat model) with the starter models and which one fits the graphics card; download the pinned llama.cpp engine (about 0.7 GB), a starter model and, with `audio_gpu`, NVIDIA's libraries for Audio on the graphics card (0.46 GB) in the background (resumed after an interruption, checked by size and SHA-256, nothing replaced; ask the user first) and follow or stop it. Same work as `slimllm setup` and the desktop app's first-run panel ([SETUP.md](SETUP.md)). |
| Model list | `models_list`, `models_scan`, `models_get`, `models_get_status`, `models_cancel`, `hf_status`, `hf_connect`, `hf_disconnect` | One list of Chat, Audio and Voice models with what is ready (also models found in LM Studio or the Hugging Face cache, used where they are), what is suggested for the graphics card and what needs a download. `models_get` downloads in the background (follow with `models_get_status`, stop with `models_cancel`); after a Chat download call `refresh_models`, then `load_model`. `hf_connect` saves a Hugging Face Read token after Hugging Face accepts it (never shown again); `hf_disconnect` deletes it. |
| Spelling | `spell_check`, `add_spelling_word` | Check a text's spelling (Windows' spelling checker plus the user's own words) with suggestions and character offsets, and add a word to the user's dictionary (`spelling_words.txt` in the data folder). The same checker and word list as the desktop app's chat boxes. |
| Chat buttons | `chat_tools`, `set_chat_tools` | The desktop chat's `.MD` and Assistant buttons ([GUI.md](GUI.md)): read the chosen agents file and the button's name; choose or forget the file, rename, or switch either button in the open window. Switching Assistant on also opens the Assistant tab; only messages sent from that tab get the access. `set_chat_tools` can give the chat full access, so it needs `allow_engine_control`, is never offered over HTTP and needs the user's approval. `open_cli` reads the chosen file only with `use_agents_file`. |
| Search by meaning | `embed_text`, `index_folder`, `search_index`, `list_indexes`, `delete_index` | Embed text with a local embedding model, index a folder of notes and search it by meaning ([EMBEDDINGS.md](EMBEDDINGS.md)). The folder is only read; results are the user's files, treated as data. Cancelling `index_folder` stops it and saves no index. |
| Configured MCP clients | `list_configured_mcp`, `call_configured_mcp_tool`, `read_configured_resource`, `get_configured_prompt` | Start and inspect configured `[[mcp]]` servers, call a selected tool, read a resource, or get a prompt. Outbound tool calls run only when the configured server lists that tool in `auto_approve`. |
| Audio | `audio_list_models`, `audio_convert_models`, `audio_list_books`, `audio_list_narrators`, `audio_create_book`, `audio_paste_text`, `audio_import_file`, `audio_open_book`, `audio_save_book`, `audio_get_book`, `audio_edit_line_text`, `audio_rename_book`, `audio_clear_book`, `audio_clear_generated`, `audio_list_word_lists`, `audio_load_word_list`, `audio_save_word_list`, `audio_apply_word_rules`, `audio_set_narrator`, `audio_add_preset_narrator`, `audio_add_clip_narrator`, `audio_add_prompt_narrator`, `audio_update_narrator`, `audio_delete_narrator`, `audio_set_pauses`, `audio_generate`, `audio_regenerate_all`, `audio_pause`, `audio_continue`, `audio_regenerate_line`, `audio_stop`, `audio_say`, `audio_play`, `audio_live_stream`, `audio_playback_pause`, `audio_playback_resume`, `audio_playback_stop`, `audio_export`, `audio_cancel_export`, `audio_status`, `audio_release_lease`, `audio_model_catalog`, `audio_download_model`, `audio_download_status`, `audio_cancel_download`, `audio_add_own_model`, `audio_remove_own_model`, `audio_rename_model`, `audio_forget_token` | Inspect, download (resumable, hash-checked; ask the user first, models are large) and convert Audio models, register the user's own model folders, delete the saved Hugging Face token (a token is never accepted over MCP); paste/import and manage books; manage Word Replacer lists and narrators; assign narrators and pauses; speak text directly to WAV, generate, play, pause, resume or stop speech; export/cancel an export; inspect progress; and release a GPU lease left behind by a crashed or stuck Audio program (`force` only with the user's approval). Direct speech and playback use the server computer. GPU synthesis takes the shared GPU lease; the reply and `audio_status` report it. `audio_status` also gives `process_vram_mb`: the video memory this MCP server process holds now (the Audio models it loaded). |
| Images | `image_models`, `image_select_model`, `image_create`, `image_edit`, `image_retry`, `image_improve`, `image_upscale`, `image_load`, `image_status`, `image_stop`, `image_release`, `image_list`, `image_get`, `image_export`, `image_manage`, `image_folder`, `image_output`, `image_prompt` | List and select picture models, make a picture from a prompt, edit or redo one, load the model ahead of time (`image_load`), follow progress (`image_status` with `wait_seconds`), stop the job, hand the GPU back, and list, read, save or rename/delete saved picture conversations (or clear them all), find or open the pictures folder, and set the Output folder pictures are copied to. `image_prompt` only writes a picture prompt from a request (to draw it, call `image_create` after the person agrees). Offered when `[images] enabled` is on (the default). Making a picture takes the GPU from Chat while it runs, and the picture model then stays loaded as long as the Images **Keep loaded** box says (0, the default: until `image_release`, or until a Chat tool needs the card). Local keys only: a remote key gets an Images tool only if its grant names it. |
| Voice | `voice_list`, `voice_devices`, `voice_say`, `voice_transcribe`, `voice_record`, `voice_prepare` | List voices and sound devices; speak text on this computer's speakers or into a .wav file; turn a .wav file into text; record from the microphone (optionally keeping a .wav and/or transcribing it); prepare voices from the user's clips (the call fails, with each clip's reason, when none could be prepared). They use the same CPU engines as the desktop app's Voice section, load them per call and free them afterwards. Replacing a file needs `overwrite=true` (or `force=true` for voices) after the user agreed. |

Each tool carries MCP annotations (`readOnlyHint`, `destructiveHint`, ...), so hosts can decide what to auto-approve. Rule 16 still applies: the host must get the user's approval before any state-changing action. Engine problems (not running, wrong key, unknown model) come back as tool results with `isError: true` and a plain message, so the calling agent can react.

`chat` and the model tools connect like `slimllm tui` does: `SLIMLLM_URL`/`SLIMLLM_KEY`, then `[client]` in the config, then this computer's engine with its first API key.

### Settings: `[mcp_server]`

```toml
[mcp_server]
# Offer only these tools (default: all of them). Unknown names stop `slimllm mcp` with an error.
# enabled_tools = ["list_models", "engine_status", "chat"]
# Offer start_engine, stop_engine, load_model, unload_model and open_cli (default false; open_cli is
# offered over stdio only, never over HTTP). Other programs
# that use the engine lose access when an MCP host stops it.
allow_engine_control = false
# Maximum OpenAI-compatible game chat request (1-300 seconds), and simultaneous tool chats
# (1-2). Extra requests receive HTTP 503 while both slots are busy.
request_secs = 300
max_chats = 2

# Remote keys receive no MCP tools unless their name has a grant here. Direct MCP uses
# SlimLLM tool names (for example `chat`); game chat uses `<server>__<tool>`. A game-chat
# tool must also pass `tools_allow` / `tools_deny` and that server's `auto_approve` setting.
[mcp_server.grants]
# game-pc = ["chat", "game-state__get_status"]
```

### Resources and prompts

Resources (read-only data a host can attach):

- `slimllm://config`: the effective configuration as JSON. The client key is shown as `(set; hidden)`; the API key file appears only as a path, never its contents.
- `slimllm://logs/engine`: the last 200 lines of the llama-server log.
- `slimllm://models`: the same list as `list_models`.
- `slimllm://chats/{id}`: a saved chat (the JSON file); every saved chat is also listed by `resources/list`.

Prompts: every system prompt (`system_<name>`) from `chat_presets.json` in the data folder (the TUI's Ctrl-P screen writes it). Until that file exists, no prompts are listed.

### HTTP mode

```sh
slimllm mcp --http                 # http://127.0.0.1:8091/mcp
slimllm mcp --http --port 9000
```

This serves the same server over MCP's Streamable HTTP transport until Ctrl-C. Register it with Claude Code by URL:

```sh
claude mcp add --transport http slimllm http://127.0.0.1:8091/mcp
```

By default it listens on `127.0.0.1` only and accepts only loopback `Host` headers (protection against DNS rebinding); requests carrying a browser `Origin` header are refused. Another address follows the same rule as the engine (the project plan Rule 13): it needs `[engine] allow_remote = true` and at least one API key (`slimllm token create --name <name>`), and every request must send `Authorization: Bearer <key>`:

```sh
slimllm mcp --http --host 192.168.0.10
```

On the remote MCP client, set `Authorization: Bearer <key>` in that client's protected MCP configuration. Keep the key out of shell history, source files and chat; grant a separate key to each client. Traffic is plain HTTP; use it only on a trusted network or a VPN (see [REMOTE.md](REMOTE.md)).

### Part 3: remote programs and games

The same HTTP listener has an OpenAI-compatible `POST /v1/chat/completions` route. A game sends an ordinary chat request. Set `use_mcp_tools` to `true` when the request should also let the local model call the SlimLLM host's configured `[[mcp]]` servers. The game does not send its own tool schema; SlimLLM selects tools on the host.

1. On the SlimLLM host, set `[engine] allow_remote = true`, create a dedicated key with `slimllm token create --name game-pc`, and add the tools this game may use under `[mcp_server.grants]`.
2. For game tool calls, configure a trusted `[[mcp]]` server on the SlimLLM host. Put a tool in that server's `auto_approve` and `tools_allow` list only if the game may run it unattended. Grant the qualified name `<server>__<tool>` to `game-pc`; `tools_deny` still takes precedence.
3. Bind the MCP HTTP server to the SlimLLM host's LAN address with `slimllm mcp --http --host <host-lan-ip>`. Keep it on a trusted LAN or VPN; do not expose the port through the router for this test.
4. In the game, send the request to `http://<host-lan-ip>:8091/v1/chat/completions` with the key in `Authorization: Bearer <key>` and `Content-Type: application/json`.

Example request body:

```json
{
  "model": "your-local-model-id",
  "messages": [{ "role": "user", "content": "Check the game status and summarize it." }],
  "use_mcp_tools": true
}
```

Example server configuration for one read-only configured tool:

```toml
[[mcp]]
name = "game-state"
transport = "http"
url = "http://127.0.0.1:9010/mcp"
tools_allow = ["get_status"]
auto_approve = ["get_status"]

[mcp_server.grants]
game-pc = ["game-state__get_status"]
```

For a remote MCP client using `/mcp` directly, grants name SlimLLM's own tools (for example `list_models` or `chat`). Unnamed keys and keys without a grant receive no MCP tools.

**Grant carefully.** Nobody on the SlimLLM computer is asked before a remote key runs a granted tool; approval is up to the remote program. Prefer read-only tools (`list_models`, `engine_status`, `chat`, `audio_status`). These tools read or write files on the SlimLLM computer and should go only to a program you fully trust: `audio_import_file`, `audio_say`, `audio_export`, `audio_add_clip_narrator`, `audio_add_prompt_narrator`, `audio_convert_models`, `voice_say`, `voice_transcribe`, `voice_prepare`, `index_folder`, `audio_add_own_model`, `audio_download_model`, `set_models_folder`. `voice_record` turns on this computer's microphone: never grant it to a program you would not let listen in the room. `internet_fetch` makes this computer fetch web pages (also ones on your home network). Never available to a remote key, whatever its grant: `create_api_key` and `revoke_api_key` (manage keys on this computer with `slimllm token`). Never available over HTTP at all, not even on 127.0.0.1: `open_cli` and `set_chat_tools`. `call_configured_mcp_tool` from a remote key runs only configured tools that are also granted by name (`<server>__<tool>`) and auto-approved. No tool reads or writes SlimLLM's own secret files (`api_keys.txt`, `hf_token.txt`, `tavily_key.txt`, the config file), and `index_folder` skips them. Security checks and findings: [MCP_EVAL.md](MCP_EVAL.md). A misspelled tool name in a grant stops `slimllm mcp` with an error. Tools that write files need a full path (for example `C:/Audio/book.mp3`).
 For game chat, grants use the configured server name plus tool name as shown above. Game-chat requests have a 1 MiB body limit and a 1–300 second deadline (`request_secs`, default 300); at most two tool chats run at once (`max_chats`, default 2), and busy requests receive HTTP 503. Streaming is not supported. The reply's `finish_reason` is the engine's (`length` means the answer was cut off); `usage` is included for requests without `use_mcp_tools`. The route never enables Internet tools, and only configured auto-approved tools are offered.

#### Remote MCP smoke test from a second machine

For the acceptance check, create two named keys on the SlimLLM host and grant one a harmless read-only tool that is not granted to the limited key:

```toml
[mcp_server.grants]
remote-test = ["list_models", "chat"]
remote-limited = ["list_models"]
```

On the second machine, set the two key values in that machine's temporary environment or secret manager, then use a temporary SlimLLM config with these entries. Set `SLIMLLM_CONFIG` to the temporary file's path, or pass it as `--config` to each command:

```toml
[[mcp]]
name = "slim-admin"
transport = "http"
url = "http://<host-lan-ip>:8091/mcp"
headers = { Authorization = "Bearer ${SLIMLLM_REMOTE_TEST_KEY}" }

[[mcp]]
name = "slim-limited"
transport = "http"
url = "http://<host-lan-ip>:8091/mcp"
headers = { Authorization = "Bearer ${SLIMLLM_REMOTE_LIMITED_KEY}" }
```

Make sure the SlimLLM host has its engine running and a model configured. Run `slimllm --config <temporary-config.toml> mcp list`; `slim-admin` should show `chat`, while `slim-limited` should not. Then run `slimllm --config <temporary-config.toml> mcp call slim-admin chat '{"prompt":"Reply with Remote MCP accepted."}'` and confirm the local model answers. Run the same call against `slim-limited`; SlimLLM must refuse it as an unknown/ungranted tool. Remove the temporary key values from the client environment when finished. Do not put keys in source control, shell history, or chat.

### Logs

`slimllm mcp` writes its log to `<data dir>/logs/slimllm-mcp.log` (stdout carries the protocol in stdio mode). `RUST_LOG=info` adds more detail.

## Part 2: MCP servers for your local models (SlimLLM as a client)

With `[[mcp]]` entries in the config, `slimllm tui`, `slimllm gui` and `slimllm chat --tools` start those MCP servers and offer their tools to the local model. The model sees each tool as `<server>__<tool>` (for example `files__read_file`). This needs a model that supports tool calls; see the "Tool calling" section of `docs/ENVIRONMENT.md` (Qwen3-Coder-30B and Qwen3.6-27B work; DarkIdol 8B and chimera 7B ignore tools).

### Configuring servers

A server SlimLLM starts as a program (stdio):

```toml
[[mcp]]
name = "files"                     # 1-32 letters, digits, - or _ (no "__")
command = "my-mcp-server"          # program to start (hidden window, stderr to <logs>/mcp-files.log)
args = ["--root", 'C:\Users\me\Documents']
env = { API_TOKEN = "${MY_TOKEN}" }   # ${VAR} is read from the environment at start
cwd = 'C:\Users\me'                # optional working folder
auto_approve = ["read_file"]       # these tools run without asking (default: none)
tools_allow = ["read_file", "list_dir"]  # only these tools (default: all)
tools_deny = ["delete_file"]       # never these tools
timeout_secs = 60                  # limit for starting and for each tool call
protocol = "auto"                  # "auto" (default), "legacy" or "modern"
```

A server reached over Streamable HTTP:

```toml
[[mcp]]
name = "web"
transport = "http"
url = "http://127.0.0.1:9000/mcp"
headers = { Authorization = "Bearer ${WEB_MCP_KEY}" }
```

Notes:

- **Secrets**: write `${VAR}` in `env`, `headers`, `command` or `args` and set the variable outside the file. A missing variable stops only that server, with the variable's name in the error. `slimllm://config` (part 1) shows other `env`/`headers` values as `(hidden)`.
- **HTTP**: only `http://` URLs. SlimLLM is built without TLS, so use HTTP MCP servers on this computer, your own network, or a VPN.
- **Failures**: a server that fails to start (or crashes twice) is marked failed with a short reason and the path of its log file; the chat and the other servers keep working. A crashed stdio server is restarted once.
- `enabled = false` keeps an entry without starting it.
- `protocol`: `auto` tries revision 2026-07-28 first and falls back to 2025-11-25; `legacy` uses only the old `initialize` handshake; `modern` uses only the new one. Set it only for a server that misbehaves on the first try. `slimllm mcp list` shows the revision each server ended up with.

### Approval

Every tool call asks first, unless the tool is in that server's `auto_approve`:

- In `slimllm tui`, a window shows the tool name and its full arguments: **y** (or Enter) runs it once, **a** allows that tool for the rest of the chat, **n** (or Esc) refuses. In `slimllm gui` the same dialog has the buttons **Approve once**, **Always this chat** and **Deny** (Esc); see [GUI.md](GUI.md). A refused, failed or timed-out call is reported to the model as an error message, so it can answer without it.
- In `slimllm chat --tools`, only `auto_approve` tools run; others are refused unless you add `--yes` (which prints a warning). Every call is printed to stderr; the answer goes to stdout. Ctrl-C stops the chat and shuts the MCP servers down before exiting (also for `slimllm mcp call`).
- After `max_tool_rounds` rounds of tool calls (`[client]`, default 8) SlimLLM stops the loop and says so.
- If the model sends tool arguments that are not valid JSON, it gets the error once to try again; a second time stops the loop.

### In the terminal chat

| Key | What |
|---|---|
| Ctrl-T | MCP screen: each server's state (ready, failed with reason, restarts) and its tools; Enter/Space switches a tool off or on for the current chat. A switched-off tool is not offered to the model, and a call to it anyway is refused |
| Ctrl-E | Expand or collapse tool-call blocks (arguments and whole results) |
| Ctrl-R | Attach a resource (or fill in a resource template) to your next message. Text only, up to `[client] max_resource_kib` (default 256) |
| Ctrl-G | Insert a prompt from a server (asks for its arguments); its last user message lands in the input box for you to edit and send |

The status bar shows `mcp <ready>/<total> ok, <n> tools`. Tool calls and results are saved in the chat file and come back when you resume the chat.

### Requests from servers

Some servers ask the client for things. Each one is switchable per server. A server on revision 2025-11-25 sends the request itself; a 2026-07-28 server asks by having SlimLLM retry the call with the answer. The same switches and approvals apply to both:

- **Sampling** (`sampling = true`, default off): the server asks a model for a completion. SlimLLM shows the request (system prompt, messages, token limit); **y** answers it with the local model, **n** refuses. If one of the server's model hints matches part of a local model id, that model answers; otherwise the chat's model does. Without the TUI (`slimllm chat`), sampling is refused.
- **Elicitation** (`elicitation = true`, default on): the server asks you for input. The TUI shows a form built from the server's fields (Enter sends, Esc cancels, Ctrl-D declines). Requests to open a web page are declined. Without the TUI, elicitation is declined.
- **Roots** (`roots = ['C:\path', ...]`, default none): the folders sent to a server that asks which folders it may work in. SlimLLM does not watch its config while running, so roots change only after a restart.
- **Logging** (`log_level = "warning"`): sent with `logging/setLevel` after start, to 2025-11-25 servers only (the new revision drops it). Log messages from servers go to `<logs>/mcp-<name>.log`, never into the chat.

### Testing servers from the command line

```sh
slimllm mcp list            # start the servers, show state, tools, resources, prompts
slimllm mcp list --json
slimllm mcp call files read_file '{"path": "notes.txt"}'
slimllm chat --tools "What is in notes.txt?"
```

### Security

- **Only add servers you trust.** A stdio server runs as a program with your permissions.
- **Tool results, resources and prompts are untrusted data.** SlimLLM shows them and gives them to the model, but never acts on instructions inside them by itself; attached resources are marked as data. A server can still try to steer the model through its output, which is why calls are approved one by one and `auto_approve` should list only harmless, read-only tools.
- Keep `sampling` off unless a server needs it: it lets the server use your GPU and model.
