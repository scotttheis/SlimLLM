# Extending SlimLLM

SlimLLM is a configurator, supervisor and set of clients around an external OpenAI-compatible engine. Most extensions are configuration, not code.

## Add a GPU vendor (AMD, Intel, Apple)

The GPU is llama.cpp's business, not SlimLLM's. Get or build `llama-server` for that GPU (llama.cpp's releases include Vulkan, ROCm/HIP, SYCL and Metal builds; or build llama.cpp with the matching CMake option) and set `[engine] command` to it. Nothing in SlimLLM changes. Keep `ctx_size` and `gpu_layers` in `[[profile]]` suitable for the card's memory. `slimllm doctor` checks `nvidia-smi`; on other vendors it shows a warning, which can be ignored.

## Use a different engine

Any program that serves the OpenAI-compatible API can replace llama-server for the **clients** (`slimllm tui`, `slimllm chat`, `slimllm bench`, the `chat` MCP tool): point them at it with `[client] url` (or `--url` / `SLIMLLM_URL`) and `[client] key`. Model listing in the TUI and `slimllm models` use the router's `GET /models` shape (`data[].id`, `data[].status.value`); an engine without `status` simply shows no load state.

`slimllm start/serve` launch llama-server specifically: the argument list is built in `crates/slimllm-core/src/engine/args.rs` (`build_launch`, `render_presets`). Supporting another engine means a second argument builder there; the supervisor (`engine/supervisor.rs`) only needs a program, arguments and a `/health` URL. Record such a change in the project plan Section 8.

## Add a command or an API client

- CLI commands are in `crates/slimllm-cli/src/` (one file each; `lib.rs` lists them in the `Command` enum). Shared logic belongs in `slimllm-core` (engine control: `engine::control`; chat: `chat::ChatClient`; saved chats: the `ChatStore` trait in `chats`; system prompts: `presets`).
- A new front end reuses `slimllm-core` for chat and storage and `slimllm-mcp` for tools: `client::McpManager` (MCP servers), `toolloop::ToolLoop` with an `Approver` implementation (asks the user), and `client::ClientHooks` (answers sampling and elicitation requests). The TUI (`crates/slimllm-tui`, `mcp_tasks.rs`) and the desktop app (`crates/slimllm-gui`, `backend_mcp.rs`) show the wiring.
- TUI keys live in one table, `crates/slimllm-tui/src/keys.rs`; the help screen is generated from it.

## Add an MCP tool to `slimllm mcp`

Tools are methods with `#[tool(...)]` in `crates/slimllm-mcp/src/server.rs` (inputs in `server_params.rs`; the JSON schema is generated from the input type). Add the name to `ALL_TOOLS` (and to `ENGINE_CONTROL_TOOLS` if it changes the engine), give it MCP annotations, return engine problems as `tool_error(...)`, and add a test in `crates/slimllm-mcp/tests/server.rs`. Document it in `docs/MCP.md`.

## Change chat or system prompt files

Chats (`chats.rs`) and system prompts (`presets.rs`) carry a `format_version`. A change that older SlimLLM versions cannot read raises the version; readers refuse newer versions with a clear message.
