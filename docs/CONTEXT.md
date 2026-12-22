# Context: size, counter and compaction

How much the model can hold at once, how the terminal chat (CLI) counts it, and what happens when it fills up. State: 2026-11-28 (commit `a5d0ecc`, Session 58).

Words used: the **context** is the model's working memory, measured in **tokens** (pieces of words). **Compaction** replaces older messages with a summary to free room.

## Find your question

| Question | Section | Keywords |
|---|---|---|
| What does it do now? | [In plain words](#in-plain-words) | overview, 90% |
| Why was it wrong before? | [What was wrong](#what-was-wrong-and-why) | 286%, 360%, 32.8k, talking |
| Change the context length | [Context length](#change-the-context-length) | ctx_size, profile, VRAM, restart |
| How does the counter work? | [Counter](#how-the-counter-works) | timings, status bar |
| How does compaction work? | [Compaction](#how-compaction-works) | summary, keep recent, retry |
| Change when or how much it compacts | [Settings in the code](#change-the-compaction-settings) | COMPACT_AT, KEEP_RECENT |
| Install a change | [Build and install](#build-check-and-install-a-change) | release, copy |
| Something looks off | [Troubleshooting](#troubleshooting) | stuck number, too long, out of memory |
| What is not covered? | [Limits](#known-limits) | first message, desktop app |

## In plain words

- `Qwen3.8-27B-Vision` runs with **131,072** tokens. Other models use 32,768.
- The status bar (`ctx used/size (%)`) shows the engine's own count while the model answers.
- Nothing is shortened below **90%**. At 90% the older work is summarized, the newest messages stay word for word, and the model is told to carry on.
- The screen then shows the shorter chat. The full one stays in `/chats`.

## What was wrong, and why

Symptoms (2026-11-28): the counter read 286% to over 360% of 32.8k, compaction removed too much, and the model reported back instead of working.

1. **The longer context never started.** The config said 98,304, but closing the app or the CLI does not stop the background engine (`slimllm serve`). The engine from the day before still ran at 32,768.
2. **Only the sent copy was shortened.** The tool loop trimmed old tool results at 60% and summarized at 75%, but just in what it sent. The chat history and the counter kept everything, so the figure passed 100% and every new message was squashed again from the full chat.

Fix: restart the engine, count with the engine's numbers, compact only at 90%, and make the compacted conversation replace the chat. The 60% trimming step ("shortened older tool results") was removed.

## Change the context length

File: `%APPDATA%\slimllm\slimllm.toml`. A `[[profile]]` named exactly like the model id wins over the `default` profile and over the desktop app's Length, Default and Smart buttons.

```toml
[[profile]]
name = "Qwen3.8-27B-Vision"
ctx_size = 131072
```

1. Copy the file first (earlier copies: `slimllm.toml.bak-*`). `slimllm.toml.bak-ctx131k` is the copy from before the change to 131,072.
2. Edit `ctx_size`.
3. Restart the engine. This stops any answer in progress:

   ```text
   slimllm stop
   slimllm start
   ```

4. Check: `%LOCALAPPDATA%\slimllm\presets.ini` shows the value under the model's name, and after the model loads the log (`%LOCALAPPDATA%\slimllm\logs\llama-server.log`) says `n_ctx_slot = <value>`. The CLI status bar shows it too.

Do not edit `presets.ini`; it is rewritten at every start. Clicking Length, Default or Smart rewrites the config file and drops its comments.

### Video memory (RTX 3090, 24 GB, measured 2026-11-28)

| Qwen3.8-27B-Vision at 131,072, 8-bit attention memory | Used | Free |
|---|---|---|
| After loading | 23,342 MiB | 985 MiB |
| After a 1792x1344 picture | 23,512 MiB | 815 MiB |

There is little room to go higher. If loading fails or other graphics programs run out of memory, lower `ctx_size` (about 114,688 is a reasonable next step; not measured).

The engine runs 4 slots that share the one context (`kv_unified`), so programs asking the same model at the same time share the 131,072.

## How the counter works

1. The CLI adds `timings_per_token: true` to each message (`crates/slimllm-tui/src/app.rs`, `submit`).
2. llama-server then sends `timings` with each streamed piece. Tokens in context = `cache_n + prompt_n + predicted_n` (`context_tokens` in `crates/slimllm-core/src/chat.rs`), passed on as `StreamEvent::Tokens`, then `LoopEvent::Tokens`.
3. `App::on_tokens` (`crates/slimllm-tui/src/context.rs`) updates the status bar and remembers the count for that chat and model.
4. The size comes from the engine (`GET /props`, `n_ctx`), not from the config file.

Before the first answer of a chat, or after switching chat or model, the figure is a count of the chat's text (`POST /tokenize`, `context::measure`). It reads a bit low, because chat formatting and most tool definitions are not counted.

## How compaction works

There are three paths.

| Path | When | Code | Keeps |
|---|---|---|---|
| Tool loop (the CLI normally) | Before a model turn at 90% full, also in the middle of a long job | `crates/slimllm-mcp/src/toolloop.rs` (`nearly_full`, `compact`) and `context_fit.rs` | System prompt, summary, newest messages up to 30% of the context |
| Automatic, without tools | A new message when the chat is 90% full | `context.rs` (`should_auto_compact`, `compact_then_send`) | Summary only |
| By hand: `/compact` | When you type it | `context.rs` (`start_compact`, `finish_compact`) | Summary only |

### The tool-loop path, step by step

1. **How full?** The engine's last count plus an estimate (3 characters = 1 token) for messages added since. Without a count, the whole request is estimated.
2. **Split** (`context_fit::split`). The newest messages that fit in 30% of the context are kept. The kept part never starts with a tool result, and some of the model's work is always summarized. If even the newest group is too big, everything is summarized.
3. **Summarize** (`context_fit::compact`). The same model gets the older part as text (each tool result or call cut to 2,000 characters; the oldest text dropped beyond about two characters per context token), with up to 4,000 tokens for its summary.
4. **Rebuild** (`context_fit::rebuilt`). System prompt, then one user note (the latest request if it is not among the kept messages, the summary, and "Continue the work now, using your tools..."), then the kept messages unchanged.
5. **Carry on.** The loop sends the shorter conversation. The chat shows `Context nearly full: summarizing the older work, then carrying on...`.
6. **Safety net.** If the engine still answers `exceeds the available context size`, it compacts and asks once more.
7. **Replace the chat.** When the turn ends, `LoopOutcome::compacted` holds the new conversation. `continue_compacted` (`tools_ui.rs`) saves the full chat, starts a new one with the same title, settings and approvals, and shows `Context compacted: older work was summarized. The full chat is still in /chats.`

If summarizing fails or returns nothing, nothing is changed and the request goes out as it is.

## Change the compaction settings

All are constants; there is no config setting yet. After a change, [build and install](#build-check-and-install-a-change).

| Constant | Now | Effect of raising it | File (under `crates/`) |
|---|---|---|---|
| `COMPACT_AT` | 90 (%) | Compacts later, less room left for the next step. Used by both automatic paths | `slimllm-mcp/src/context_fit.rs` |
| `KEEP_RECENT` | 30 (%) | More kept word for word, less freed, compacts again sooner | same |
| `SUMMARY_TOKENS` | 4,000 | Longer summary possible (includes any thinking) | same, and a second one in `slimllm-tui/src/context.rs` for `/compact` |
| `SUMMARIZED_CHARS` | 2,000 | Summary sees more of each tool result | `slimllm-mcp/src/context_fit.rs` |
| `TOOL_CHARS` | 600 | The same, for `/compact` and the no-tools path | `slimllm-tui/src/context.rs` |
| `CHARS_PER_TOKEN` | 3 | Estimates read lower, so compaction comes later | `slimllm-mcp/src/context_fit.rs` |
| `SUMMARIZE` | text | What the summary must contain | both files above |
| `CARRY_ON` | text | What the model is told after compaction | `slimllm-mcp/src/context_fit.rs` |

Tests to update with them: `context_fit_tests.rs`, `slimllm-mcp/tests/toolloop.rs` (`a_nearly_full_context_is_summarized_and_the_work_goes_on`), `slimllm-tui/src/context_tests.rs`, `input_tests.rs`, `tools_ui_tests.rs`.

To give another front end the same behaviour, pass `ToolLoop::window` (`Window { size, used }`) and replace its chat with `LoopOutcome::compacted` when that is set.

## Build, check and install a change

```text
bash scripts/check.sh
cargo build --release
```

Close the CLI and the app, then copy `slimllm.exe` and `slimllm-app.exe` from the release folder to `%LOCALAPPDATA%\Programs\SlimLLM\`. A running copy cannot be overwritten (rename it first). Restart the engine if the change affects it. Claude Code also runs the installed `slimllm.exe`.

## Known limits

- **First message with the model not loaded.** With tools on (full access or MCP servers), the CLI reads the size from the engine after the first answer in that turn, or when the engine says the request is too long, so compaction and the retry work (fixed 2026-11-30, `ToolLoop::run_measuring`). Without tools, the size is measured after the first reply.
- **Only the CLI compacts during tool work.** The desktop app, `slimllm chat`, `slimllm mcp` and remote game chat pass `window: None`.
- **A stopped turn is not compacted on screen.** The chat is replaced only when the turn finishes; Esc during a turn leaves the old chat.
- **One huge step** (for example a very long file read at 89%) can still overflow; the retry covers it by compacting once.
- **Details can be lost** in any summary. The full chat is in `/chats`.

## Troubleshooting

| Symptom | Likely cause and fix |
|---|---|
| Size shows the old value | The engine was not restarted: `slimllm stop`, `slimllm start` |
| Percentage far above 100 | An old CLI window is still running: close and reopen it |
| Model fails to load, or slowdowns | Not enough video memory: close other graphics programs or lower `ctx_size` |
| `exceeds the available context size` | See the first known limit |
| `Could not shorten the context: ...` | The summary request failed; the reason follows the colon |
| It stops to report after compaction | Strengthen `CARRY_ON` |

## Evidence and what is still unproven

- `check.sh`: 869 passed, 15 skipped (`check.sh --full` not run; no dependency changes).
- Real model: loaded at 131,072 in 88 s; the engine sends the counts with each piece.
- The user reported it working on 2026-11-28. The engine log at that time peaked at 80,697 tokens (about 62%), so **a 90% compaction with the real model had not yet happened**. It is covered by tests against the stand-in engine only.
