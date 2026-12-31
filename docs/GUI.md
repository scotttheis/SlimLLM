# SlimLLM desktop app (`slimllm gui`)

A native window for chatting with your local models. It does what `slimllm tui` does (streaming answers, model switching, saved chats, presets, system prompts and MCP tools) and shares its files with the TUI: a chat started in one opens in the other. The Chat tool is a plain HTTP client of llama-server; the optional Audio tool can run a speech model in process while holding the GPU lease.



## Updates

When the window opens, SlimLLM asks its GitHub page once whether a newer version has been
released. If there is one, it shows the version and what changed, with **Later** and **Update
and restart**. Nothing is downloaded until you press the second. The download is checked
against the size and SHA-256 GitHub reports before it replaces anything, and the old files are
put back if the swap fails. Offline, nothing happens. To turn the check off, set
`[updates] feed = ""` in `slimllm.toml`.

From 1.1.0 this works on Windows, Mac and Linux. A Mac or Linux copy of 1.0.8 or older has to be
replaced by hand once. On a Mac the whole app is replaced, so it must stand in Applications (or
another folder you may change), not in the opened `.dmg`. On Linux the program starts again
through `start-slimllm.sh`. A newer version without an update file for your system is shown with
a link to its download page instead. Details: [UPDATE_PLAN_1.0.9.md](UPDATE_PLAN_1.0.9.md).

## Starting it

```text
slimllm gui                         # this computer's engine (started for you)
slimllm gui --url http://192.168.0.10:8080   # another machine (key: SLIMLLM_KEY or --key)
```

The connection is chosen exactly as for `slimllm tui`: `--url`/`--key`, then `SLIMLLM_URL`/`SLIMLLM_KEY`, then `[client] url/key` in the config, then this computer's engine with its first local key. `https://` is not supported (no TLS; use a VPN, see [REMOTE.md](REMOTE.md)).

The window needs a desktop (Windows, or Linux with X11 or Wayland and OpenGL). On Windows, `slimllm` is a console program, so starting it from Explorer or a shortcut also opens a console window; start it from a terminal to avoid that. Logs go to `<data dir>/logs/slimllm-gui.log` (MCP servers: `mcp-<name>.log`). Crashes, failed actions the window reports, and runs that ended without a clean exit also go to `errors.log` (`slimllm errors`).

## The engine

When the app opens and its server address is on this computer, it starts the engine in the background (as `slimllm start`; no model is loaded, no console window). It looks every few seconds and starts the engine again if it stops while the app is open (a crash, `slimllm stop`) or when Audio gives the GPU back, at most once per minute. While Audio holds the GPU nothing is started.

The app says nothing about this unless a start fails. Then a red notice under the top bar gives the reason and the engine log's path, with a **Retry** button; the app does not try again by itself (the failure also goes to `errors.log`). An engine on another computer is never started: a failed request just shows its error.

**First run (task 18.1).** A fresh Windows app start first asks where to keep downloaded engines and models; the program folder is suggested, and another folder can be typed or browsed to. While the engine or every chat model is missing, a panel under the top bar says what is missing, offers three starter models (the one that fits the graphics card is marked "Fits your card"), a folder button for people who already have `.gguf` files, and one **Download** button with plain-words progress and **Cancel**. **Not now** hides it until the app opens again. When the download finishes the app starts the engine and lists the model. The red start-failure notice stays hidden while the panel offers the missing engine. Details: [SETUP.md](SETUP.md). Screenshot: images/gui-setup.png.

## The window

Three columns: saved chats on the left, the conversation in the middle (the input box sits right under it), "Model and settings" on the right, and a status bar along the bottom.

| Part | What it does |
|---|---|
| Tabs (top) | **Chat**, **View**, **Help**. Click a tab to open its ribbon under it; click it again (or press **Esc**) to close it. One tab is open at a time. **Chat**: New, Rename, Delete, and the open chat's details (model, personality, message count, file). **View**: show or hide the chat history and the right bar, and expand or collapse all tool calls. **Help**: Keyboard shortcuts, About (version, server, data folder). Engine errors show at the right of the tab row. |
| Left panel | Saved chats, newest first. Click to open; **+ New chat**. The **⋯** button on a row (or right-click) opens Open, Rename and Delete (delete asks first). Switching is refused while an answer streams. At the bottom: **Clear history** (asks first, then deletes every saved chat; off while an answer streams), **Export...** (the open chat to your Downloads folder, as a story, with "AI:"/name labels, or as JSON) and **Import...** (`.txt` exports or `.json` chats become saved chats). |
| Right bar | Top to bottom. **Model**: the router's list, the model's state (unloaded / loading / loaded / sleeping), **Load** and **Unload**, **Folder...** (pick the models folder; subfolders are searched too; the engine restarts) and **Refresh** (rescan the folder; the engine restarts, so models that are gone disappear). **Tools**: the **Internet**, **CLI** (Chat only) and **.MD** buttons. **Voice** is available in Voice builds even when `[voice] enabled` is false; its switch starts or stops the runtime, which opens the microphone only when started. Listen and Speak, a voice picker with Preview and Folder (your own voice files or recordings), a state line with a microphone level bar, and collapsible Voice settings are below it; a small dot by the message box shows the microphone. The `[voice] enabled` setting still gates Voice CLI and MCP tools. See [VOICE.md](VOICE.md).
| Chat | A phone-style feed: your messages on the right in blue, answers on the left in gray with the model's name under them; code in monospace frames; tool calls as collapsible blocks (name, status, time; open one for the arguments, progress and result); SlimLLM notes as small gray text. The **…** under a message opens **Edit** (change the text in place; the model sees the edited text from the next message on), **Redo** (last answer only: drop it, with its tool calls, and ask again) and **Remove** (an answer alone, or a question with its whole answer; a removed question goes back into the input box so you can change it and send it again). |
| Input | **Enter** sends, and **Shift+Enter** starts a new line. **Stop** (or **Esc**) cancels generation. A partial answer stays in the conversation. If generation stopped before any answer text arrived, the question goes back into the box. |
| Status bar | Server, model, loading state, tokens per second of the last answer, MCP summary. At the right end, **VRAM**: the video memory Chat's engine (llama-server and the model processes it starts) and Audio's loaded model hold right now, such as `VRAM  Chat 5.2 GB · Audio 640 MB`, read every 3 seconds; a side with nothing loaded is left out. The numbers are the ones Task Manager shows (Windows "GPU Process Memory" counters; `nvidia-smi` per-process figures elsewhere). Audio's figure is what the app holds beyond its own window drawing. Code: `crates/slimllm-core/src/gpu_memory.rs`, `crates/slimllm-gui/src/vram_watch.rs`. |

A chat is saved as JSON in `<data dir>/chats/` after every answer (also failed or cancelled ones), after every edit, and when the window closes; its title is the first question until you rename it. Closing the window during an answer counts as Stop. When the window closes and the engine runs on this computer, the loaded models are unloaded so the video memory is free again (a server on another machine keeps its models). Theme, the last model, which panels are open and the Internet button are remembered in `<data dir>/gui_settings.json`.

The icons under an answer are **Edit** (pencil), **Redo** (circular arrow), **Remove** (trash) and, under the latest answer, **Continue**. Hover over an icon for one second to see its title. While Voice and Speak are on, **Play**, **Pause** and **Stop** stand under the right end of the bubble of the newest answer, the one being read aloud; they stay there while the answer arrives. To let the model write on from the end of the latest answer (also after a saved edit), press **Continue** under it, in Chat or the Assistant tab (also in its right-click menu as **Continue this answer**). When the conversation ends with an unanswered question or tool results, **Continue** appears at the bottom of the conversation and generates an answer from there. Redo applies to the latest turn. Message actions are unavailable while an answer streams or an edit is open.

**Spelling (2026-12-01).** The message box, the Edit box and the picture description box underline misspelled words with a red wave. Right-click an underlined word for up to six suggestions (click one to swap it in) or **Add to dictionary**, which keeps the word in `<data dir>/spelling_words.txt` (one word per line; you can edit the file, lines starting with `#` are ignored). The checking is done by Windows' own spelling checker, in your Windows language (US English if Windows has none for it), so words you added to Windows are accepted too. Where Windows has no checker, the built-in dictionary is used: US English (SCOWL, built in; see `crates/slimllm-core/dict/README_en_US.txt`), and accented spellings such as "café" are accepted. Not checked: anything in backticks, links, paths, emails, file names, words with digits, and words with a capital after the first letter (GPU, SlimLLM). The same checker is the MCP tool `spell_check`, and `add_spelling_word` adds to the same list.

**Getting a model** (found on this PC, suggested for your graphics card, Load downloads the first time, Stop, Hugging Face): see [MODELS.md](MODELS.md).

The model picker follows the engine's loaded model. Open it to see loaded entries in green with the `(loaded)` label. To switch, select another model and press **Load** or send a message. Opening a saved chat keeps the loaded model or a model you've just selected. The saved model is a fallback when the router has no active model and you haven't selected one.

**Pane widths.** Every side pane can be dragged wider or narrower; each tab remembers its own widths in `gui_settings.json`. **Default**, at the bottom right of the right pane beside Light | Dark, puts that tab's panes back to their default widths (Voice is part of Chat's right pane). MCP: `reset_pane_widths`.

**Look (2026-11-26 polish).** All styling lives in `crates/slimllm-gui/src/theme.rs` (colors, spacing, radii, shadows) and `theme_fonts.rs`. The interface font is Inter (regular, medium and semibold) and code uses JetBrains Mono; both are built into the app (SIL Open Font License, see `DEPENDENCIES.md`). Raised surfaces (dialogs, menus, the message box, settings cards) float on soft shadows; the Chat | Audio and Light | Dark switches are segmented controls; Voice settings use on/off switches; every dialog shares one style with its main action in blue (red when it removes something). Answers are shown with their Markdown: bold, italics, inline code, headings, bullet and numbered lists, quotes. On Windows the title bar follows the theme. Shared pieces: `view_widgets.rs` (segmented control, tabs, switch, notice), `view_dialog.rs` (dialogs and tool windows), `view_markdown.rs` and `markdown.rs`.

## Audio tool

When this build has the `audio` feature and `[audio] enabled = true`, the **Chat | Audio** switch appears at the left of the ribbon row. Audio has a **left bar** (the Audiobook Maker column: plain raised buttons with carved-in icons; a click, or a running mode, lights a soft outline around the icon: green Play, orange Paused, red Stop, blue otherwise; see **Button icons** below) and **Tools**, **View** and **Help** dropdown menus like Chat's; a control lives in one place only. The left bar opens or pastes text (the window also accepts dropped `.txt` and `.epub` files); the main area shows an editable, virtualized line table with narrator choices, audio status, and clear controls. Click any part of a line's row other than a button or narrator dropdown to select it; Ctrl-click (Cmd-click on a Mac) and Shift-click select multiple lines; **Select All** and Ctrl+A (Cmd+A) select every line, also while the cursor is in a line's text. A click in the **NARRATORS** list goes to the selected lines, or to every line when none is selected; picked before any text is open, it goes on every line of the text opened next. The table menu applies to the selection its row belongs to. Imports create a temporary working book and do not change saved books. **Tools** holds Save, Open Saved Book and Word Replacer; **Help > Quick start** opens a short guide. The right bar is laid out like Chat's: next to **SPEECH MODEL** a dot and word show the model's state (green Loaded, red Not loaded, amber **Loading...** / **Unloading...** with a spinner and a pulsing dot while it works). One card holds the installed-model dropdown (each with its approximate video memory; the loaded one in green), **Run on** GPU/CPU (locked while a model is loaded), equal-width Load/Unload and any operation error. **Rename** below the model picker opens a text field; click the small save icon below it, aligned to the field's right edge, to keep the new name. Enter saves too; Esc cancels. Below the model cards (after **GET MODELS**), the **NARRATORS** card lists only the narrators of the model chosen in the dropdown (or the loaded one when none is chosen); switching models switches the list, and other models' narrators never show. Select one or more lines, then click a narrator name to assign it to those lines. A long list gets a search box. One **Filter** button opens a menu that stays open while you pick: sort by name, gender or accent, and narrow by gender, accent and voice kind (**Built-in** or **My voices**). The menu offers only choices that would change the list, and the button shows how many are on ("Filter · 2"), with **Clear filters** in the menu. Unknown accent or gender ("Other") is never shown on a row or offered as a filter. Rows have no Rename; rename in **Manage Narrators** (type a new name, **Apply changes**), which also lists only the chosen model's narrators and opens voice presets, clips and prompts. The dropdown's size is the most the model needs **while generating** (Kokoro: up to about 2 GB); a loaded, idle model holds less, and the status bar shows what it holds now. Downloads sit in their own **GET MODELS** card below. Every row there shows a muted "Licence: ..." line under its description (none for your own folders), so the licence is read before **Download** is pressed; there is no extra confirm window. IndexTTS-2 shows both its licences. In the light theme the left bar's raised buttons have a deeper white-to-grey face, a firmer outline, a contact shadow plus a soft drop shadow, and a darker bottom lip, so they read as raised as clearly as in the dark theme.

For model setup, CLI commands, GPU leases, file locations and troubleshooting, see [AUDIO.md](AUDIO.md).

**Generate, play and export (left bar).** The Generate buttons start all lines or the selected lines, regenerates one row or the whole book, and pauses or continues a running job. Its progress label shows the worker phase and counts; the transport bar plays selected completed audio or all completed lines, with Pause and Stop. A blue outline marks the button to press next once the job can run (a loaded model and a narrator chosen for every line it covers): Generate Selected Line while some lines are selected, Generate All when all or none are. While a job runs, Play starts with that job's finished lines and goes on in book order as the others finish. The green Play button starts from the beginning when stopped and resumes the current position when paused. It is disabled during active playback. Pause keeps its shape: while playback is paused the key stays lit (gold), and a second press resumes. Stop ends playback, after which Play starts from the beginning again. While a job runs, the row being spoken shows a small blue spinner between its narrator dropdown and its status; it goes when that line is done, fails or is skipped, or when the job stops. The Export Audiobook button saves completed lines as an MP3 or M4B audiobook in the background, shows export progress on its button, and lets a second click cancel. Its line and sentence pause sliders save with the open book, and Live Stream sends newly generated audio to the output device while the outline of its icon pulses red.

**Button icons (2026-12-04).** The left bar's icons are one family, drawn in code in `crates/slimllm-gui/src/audio_metal.rs` (no image files): every icon sits on the same grid (its unit is 40% of the button height, at most 15 px), every line has the same weight, corners are softly rounded, and every arrow ends in the same small solid arrowhead. Shapes are solid only where the solid shape is the symbol (Play, Pause, Stop). **Generate All** is a page with a folded corner and three lines, **Generate Selected Line** the same page with one line; **Regenerate All** is one clockwise sweep with the arrowhead; **Export Audiobook** is level bars with an arrow; **Live Stream** is a play shape between broadcast arcs. Icons are carved deep: a bright lip along the lower edges, a dark shade along the upper edges, then the cut (Export and Live Stream keep a shallow cut, a fine lip only). A test (`every_icon_stays_in_its_slot_at_one_shared_height`) keeps any new icon inside its slot and about one unit tall.

**Narrators, Word Replacer and saved books.** Add narrators from a loaded engine's presets, a WAV clip of at least 3 seconds, (needs a cloning model: Qwen3-TTS Base or VibeVoice or IndexTTS-2; a neighbouring .reference.txt is used when present) or a converted voice prompt; rename, recolour, tune speed and pitch, and filter by accent, gender or voice kind. The user's 41 clips in `Voices\` (private, never committed) are registered twice (2026-12-05): on Qwen Base (engine `qwen3-tts-clone`, shown for either Qwen Clone model) under the clip name (`Man01`), and on VibeVoice as `Man01 (VibeVoice)`, because narrator names are unique across all engines. Man/Boy are tagged M, Woman/Girl F; the three `*English*` clips are tagged UK (a guess; the user may change it). Word Replacer applies ordered rules and reports how many lines changed. Save Without Audio (Ctrl+S) stores the working book under `audio/books/`; Open Saved Book opens a working copy, and changes reach the saved book only on the next Save. Imports never modify saved books.

Loading an Audio model on the GPU may unload Chat's model and pause Chat and API clients while Audio holds the GPU lease. The confirmation preference and the last selected tool are saved in `gui_settings.json`. When another tool holds the GPU, a notice at the top of Chat, the Assistant tab, Audio and Images names the tool and its model and offers **Release Audio model** or **Release Images model**. A Chat model in memory gives the same notice in Audio (when it runs on the GPU) and Images, with **Release Chat model**. Chat models unloaded for Audio are offered as **Reload** buttons. Images asks (**Release and continue**) before it unloads a loaded Chat model.

Before generating, Audio checks that every line it is about to speak has a narrator the loaded model can use, and names the first line that has none. If a line fails, the first error is shown with the summary.













## Anonymous chat

**Anonymous**, under **Compact** beside the message box, starts a chat that is never saved; it is
solid blue while one is open. Press it again, start or open another chat, or close SlimLLM, and
everything in it is gone. While it is on:

- nothing goes to History, and the chat cannot be exported;
- drawing, Internet and Access are off, because each would leave a trace or send words elsewhere;
- Voice works as usual. It never writes sound to disk, and ending the chat silences it.

The words go to the server in the status bar, as always: with a server on another computer, that
computer sees them.

## Images tool

The **Assistant | Chat | Audio | Images** switch at the left of the top row opens Images, where you describe a picture in words and the app draws it on your graphics card. A conversation is a list of turns: your description on the right, and under it a card that shows progress ("Step 5 of 8") with a **Stop** button while it works, and then the finished picture. A new description after a finished picture changes that picture; a new conversation (**New**) starts from nothing. The list on the left holds your earlier pictures; click one to open it, and rename or delete it from its menu.

**Send and Stop.** Type in the box at the bottom and press **Send** (the same button turns into **Stop** while a picture is being made; a stopped picture can be tried again with **Retry**). If sending fails, your words are put back in the box. **Reference pictures.** **Attach** adds up to 3 of your own pictures as a guide; they show as small thumbnails with a **×** to remove one. Click a reference picture, waiting or sent, to see it large (click outside it or press Esc to close); right-click it, or the large view, and choose **Copy** for the full-size picture. It opens in the folder you last attached from (until the app is closed; the Pictures folder the first time). You can also add a picture by dragging the file onto the window, or by pasting a copied picture (**Ctrl+V**, or right-click the conversation or the box and choose **Paste**). Once sent, the pictures you added show as small thumbnails beside your words. **Copy** on a finished picture (the button, or right-click the picture) puts the full-size picture on the clipboard. The **Copy** under your own message copies its words. **Undo** under a finished picture deletes it and its message (the Output folder copy too) and, when the box is empty, puts your words and reference pictures back in it. **Save** asks where to put a copy of the finished picture and never replace an existing file without asking; the original stays in the app's own folder.

**The graphics card.** Making a picture needs the graphics card, so it takes it from Chat while it works (Chat is paused and its model may be unloaded), and gives it back about a minute after the last picture, or at once when you close the app. **Where pictures are kept:** under the data folder in `images\` (one folder per conversation, with the pictures and a small `conversation.json`); nothing there is changed by Save or Export.



## How models load

Every model loads the same way: 32768 tokens of context, an 8-bit attention memory, and at most 512 tokens of thinking for reasoning models such as Qwen3.x. The **Length**, **Default** and **Smart** buttons were removed on 2026-12-22. A config file still holding Length or Smart goes back to Default when the window opens (`config::return_to_default_mode`; the first rewrite keeps the original as `slimllm.toml.orig`). A `default` `[[profile]]` with other values, and profiles for single models, stay as written. The MCP tool `set_load_mode` still switches, until the window opens again.

While a model thinks, the answer bubble shows only the spinner; the thinking itself is not shown.

## Personalities

The editor (**Edit personalities** in Chat's right bar) changes `<data dir>/chat_presets.json`, the same file as the TUI's Ctrl-P screen. Pick a personality (system prompt) for this chat, or "(none)". **Add**, **Edit** and **Delete** change the file (it is only written when you edit). A chat stores the personality as its text, so editing a saved one later does not change old chats ("(custom)"). Sampler presets were removed on 2026-12-21: the model's own sampling defaults always apply, and old lists of them are ignored.

In the **Assistant** tab the Personality box chooses the **avatar** instead: the `.vrm` files in `<data dir>/avatars`, by file name. **Folder** opens that folder. The choice is remembered. **Personality** under it is this avatar's personality; each avatar remembers its own, and any personality can go on any avatar. **New** writes one and **Edit** opens a second pane beside the right bar with its **Name**, **Personality in words** and gesture switches (**Delete** is there too). The words and name are told to the model in this tab only. **Default**, always on top, acts as before: the conversation is the same as Chat's, so a personality picked in Chat applies; its pane holds the assistant's **Name**. Saved in `<data dir>/personalities.json`.

## Internet

The **Internet** button in the right panel, under TOOLS (just below the model), switches the internet on or off for the next messages (lit while on). It gives the model two built-in tools, with no MCP server needed:

- `internet__search`: searches the web and returns titles, links and snippets (8 by default; the model can ask for more). It tries Exa, then Firecrawl (both free without a key), then SearXNG (your own server), Tavily (with a key), DuckDuckGo and Wikipedia, and says which one answered; setup in [SEARCH.md](SEARCH.md).
- `internet__fetch`: reads any http or https address and returns the page as text, with links as `[text](url)` so the model can follow them. Long pages come in parts of 20,000 characters (the model asks for the next part with `start`, or for bigger parts with `max_chars`). Redirects are followed; downloads stop at 10 MB; images, PDFs and other binary files are refused.

While the button is on, these calls run **without any approval dialog** and with no site limits; they show in the chat as tool blocks like MCP calls. While it is off, the tools are not offered at all. The switch applies from the next message (not to a running answer) and is remembered between starts. Resume uses the current tool settings for an unanswered question or tool results. When resuming the text of an existing answer, it generates only the rest of that answer.

If every engine fails, search is switched off for the rest of that answer, so the model answers with what it has (or reads known sites) instead of retrying until the tool-round limit. After DuckDuckGo's bot check, SlimLLM leaves it alone for 5 minutes. Reading pages with `internet__fetch` is not affected. Page contents are untrusted data, like MCP results: shown and passed to the model, never acted on by SlimLLM itself.

## CLI button (full access)

**CLI**, next to Internet under TOOLS, opens the chosen model in a new terminal window (the same as `slimllm tui --full-access`).

- The model can read, create, change and delete any file your Windows account can reach, and run any command, **without asking**. There is no undo. Press Esc to stop it.
- It starts in `[client] work_dir` (default: your home folder) and reads that folder's `AGENTS.md` before your first message. The engine starts if needed.
- Each message may use up to 100 tool rounds (`[client] max_tool_rounds` overrides this).
- The status bar shows the context length (`ctx used/size`). `/compact` or `/clear` free it by hand.

## .MD, Assistant and apps

- **.MD** (under TOOLS; called **Agents.md** in the Assistant tab): the first click asks for your agents file and remembers it; later clicks switch it on and off. While lit, the file is read fresh from disk before each message you send. Its text is not copied into saved chats (a reply may quote it). **Tools > Change file** and **Forget file** manage it. A missing file, or one too big for the model, is reported and switches .MD off; your typed message stays.
- **Assistant tab** (the first tab at the top): the same conversation as Chat, on the left, with a 3D character in the center and the message box under it. Drag the edge between them to share the room. The chat history stays in the Chat tab. The character, its personality, gestures, moods and background are described in [AVATAR.md](AVATAR.md). The CLI button is only in Chat.
- **Assistant button** (in that tab, under TOOLS between **Internet** and **Agents.md**; a blue outline while on; its name, for example "Jarvis", is set in the Default personality's pane): while lit, messages **sent from the Assistant tab** can read, write and edit any file and run any command **without asking**, and configured app tools run without asking too. Each command and file change shows in the chat. If Internet is also on, text on a web page could talk the model into running a command.
- Messages sent from Chat never have this access, even while the button is lit. Changing tabs does not stop an answer that is already running.
- Both buttons are off on every new chat, reopened chat and app restart.
- **CLI** follows .MD: lit, the terminal reads the chosen file in every folder; unlit, it reads no agents file. A terminal you start yourself with `slimllm tui --full-access` still reads AGENTS.md (`--agents-file`, `--no-agents-file` override).
- **Apps** (`[[mcp]]` servers) come with the **Assistant** button: while it is lit, messages sent from the Assistant tab can use them, without asking, and each starts only when first needed (list apps, find a tool, describe it, use it). With the button off no app is offered. There is no separate MCP button, window, per-tool switch or resource/prompt picker in the chat window.
- MCP: `chat_tools`, `set_chat_tools`, and `open_cli` with `use_agents_file`.

### Staying inside the context

- The percent left of the message box follows each step while an answer with tools is running.
- When the model repeats a call and gets the same long text back (reading a file again, say), it is sent a short note instead of a second copy.

How it works, its limits and how to change it: [CONTEXT.md](CONTEXT.md).

- The status bar shows the engine's own token count, updated while it answers (until the first answer of a chat, a count of the chat's text).
- With tools (the CLI): nothing is touched below 90% full. Then the older work is summarized, the newest messages (up to 30% of the context) stay word for word, and the model carries on. The chat on screen becomes that shorter one; the earlier messages stay in `/chats`.
- Without tools: at 90% a new message first compacts the whole chat, then is sent.
- A longer context for one model: add a `[[profile]]` with that model's id as `name` and a `ctx_size`, then restart the engine (`slimllm stop`; the open app starts it again within about a minute, or run `slimllm start`; closing the app does not restart it). It wins over the `default` profile for that model.

### Editing and selecting (terminal chat)

| Keys or mouse | What it does |
|---|---|
| Esc (idle) | Drop the selection, else empty the message box, else quit |
| Ctrl-A, Ctrl-U | Select the whole message; empty the box |
| Shift+arrows, Shift+Home/End, drag | Select part of the message (typing replaces it) |
| Ctrl+Left/Right, Ctrl-W or Ctrl+Backspace, Ctrl+Delete | Move or delete by word |
| Ctrl-C, Ctrl-X, Ctrl-V or right click | Copy the selection, cut, paste (line breaks become spaces) |
| Drag over the chat, wheel | Select and copy chat text (copied on release); scroll |

The console's own mouse selection is off while the chat runs.

### Commands

Type `/` in the message box for a drop-down: Up/Down select, Enter runs, Tab completes, Esc closes.

| Command | What it does |
|---|---|
| `/clear` or `/context clear` | New chat with an empty context (instructions stay) |
| `/context` | About how many tokens are used, and how many fit |
| `/compact` | Replace the conversation with the model's summary of it (the full chat stays in `/chats`) |
| `/cd <folder>` | Change the working folder; that folder's `AGENTS.md` is added to the starting one |
| `/model`, `/chats`, `/prompts`, `/tools` | Open the matching screen |
| `/help`, `/exit` | List commands and keys; close |

## Opening without a black window

Run `slimllm-app` (next to `slimllm`) to open the desktop app with no terminal window behind it.

## MCP tools

With `[[mcp]]` servers in the config ([MCP.md](MCP.md)), the model reaches them through the **Assistant** button, for messages sent from the Assistant tab. A server that fails to start never blocks the chat.

- **Sampling** (a server asks your local model for a completion; `sampling = true` for that server): a dialog shows the whole request; **Answer** lets the local engine answer (a model named by the server's hint if one matches, else the chat's model), **Refuse** (or Esc) refuses.
- **Elicitation** (a server asks you for input): a form built from the server's schema; **Send**, **Decline**, or **Cancel** (Esc).

Tool results, resources, prompts and server requests are untrusted data: SlimLLM shows them and passes them to the model, and never acts on instructions inside them by itself. Only add MCP servers you trust.

## Keyboard

| Key | Where | Action |
|---|---|---|
| Enter / Ctrl+Enter | input box | send |
| Shift+Enter | input box | new line |
| Esc | while answering | stop the answer |
| Esc | in a dialog or Help window | Refuse / Cancel, or close it |
| Esc | ribbon open, nothing else going on | close the ribbon |
| Tab, Shift+Tab | anywhere | move between buttons and fields; Enter or Space presses a button |

The same table is in the app under **Help > Keyboard shortcuts**.

## Screenshots (for docs and checks)

The window can take a picture of itself and close, which is how the images in `docs/images/` are made (outside capture tools were unreliable on Windows with display scaling). Use a test config with its own `[paths] data_dir` so your chats are not touched:

```text
SLIMLLM_GUI_SHOT=C:\tmp\shot.png       # turns it on; PNG or BMP is written
SLIMLLM_GUI_SHOT_RIBBON=view           # optional: open chat, view or help first
SLIMLLM_GUI_SHOT_CHAT=<chat id>        # optional: open this saved chat first
SLIMLLM_GUI_SHOT_TOOL=audio            # optional: select audio, chat, images or assistant
SLIMLLM_GUI_SHOT_AVATAR=Kyle           # optional: this character (a name, or any .vrm file)
SLIMLLM_GUI_SHOT_FACE=happy            # optional: with this face; sound:M is the mouth of a sound (CMU names)
SLIMLLM_GUI_SHOT_OUTFIT=Yoga           # optional: wearing this outfit from its closet
SLIMLLM_GUI_SHOT_CLOSET=1              # optional: its closet open in the left pane
SLIMLLM_GUI_SHOT_PERSONALITY=1         # optional: the pane its personality is written in
SLIMLLM_GUI_SHOT_VIEW=30,0,4           # optional: turn, tilt (degrees) and zoom
SLIMLLM_GUI_SHOT_LOOK=1,0.5            # optional: where it looks; 0,0 is you, 1,1 the top right corner
SLIMLLM_GUI_SHOT_AUDIO_TAB=help        # optional: open Audio's Help > Quick start window (Tools and View are dropdowns)
SLIMLLM_GUI_SHOT_AUDIO_MODAL=true      # optional: show the GPU confirmation modal
SLIMLLM_GUI_SHOT_AUDIO_BOOK_SAMPLE=true # optional: show a 12-line sample book
SLIMLLM_GUI_SHOT_AUDIO_DEMO=generate|export|narrators|words # optional: show Audio examples
SLIMLLM_GUI_SHOT_IMAGES_DEMO=true     # optional: Images with a finished turn, a running one (5 of 8) and two reference pictures; drawn in a temp folder, never saved
SLIMLLM_GUI_SHOT_DELAY_MS=2500         # optional: wait before the picture
SLIMLLM_GUI_SIZE=1280x760              # optional: window size (also works without a shot)
SLIMLLM_GUI_THEME=dark                 # optional: light or dark
slimllm --config test.toml gui
```

A screenshot run never writes `gui_settings.json`, so the theme and tool it forces do not become your saved settings. The window closes normally afterwards, so models are unloaded and MCP servers stop as usual. The real-model acceptance (`crates/slimllm-gui/src/real_tests.rs`, ignored by default) drives the same state and backend as the window; its module comment lists the variables it needs.

## Keep loaded

**Tools > Keep loaded** on each tab takes a number of minutes. After
that long without use, that tab's model is unloaded. **0**, the default, keeps it loaded until
you press **Unload**. Use from other programs (AI tools, the CLI) counts for Chat too. The
timers run while the app is open; `keep_loaded` over MCP reads and sets the same values.

## Scrolling and the large picture

- **Wheel speed** follows Windows' "lines to scroll" mouse setting (3 lines is about 100 points a notch; read once at start with `reg query`). Elsewhere it is 3 lines.
- **Middle-click scrolling** (`wheel_scroll.rs`): a middle click puts a mark down; moving up or down from it scrolls, faster the farther. A click, Esc, the wheel or switching windows stops it; holding the button and letting go also stops it. It rewrites the raw mouse input, so every scrolling area gets it. It is off while the large picture is open. The mark also shows over areas that cannot scroll.
- **Large picture** (`image_preview.rs`): the wheel zooms at the pointer (up to 8 points to a picture pixel), dragging moves a zoomed picture, a click puts a zoomed picture back to fitted, a double-click zooms in, Esc or a click outside closes it. Right-click still offers Copy.
- Speed: the scroll rate grows steeply with distance from the mark (reaches `FASTEST`, 20,000 points a second, far from it). The user tried zoom, wheel speed and autoscroll on 2026-12-20 and liked them; the click-to-fit change is built and installed, not yet tried. No automated tests cover any of this yet.
