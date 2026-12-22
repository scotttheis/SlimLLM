# API

SlimLLM does not add its own HTTP API in front of the models. Programs talk to **llama-server** directly; SlimLLM starts it with the right settings (the project plan 1.3.3: no proxy).

## The OpenAI-compatible API (llama-server)

- Base URL: `http://<engine host>:<engine port>/v1`, by default `http://127.0.0.1:8080/v1` (`slimllm status` prints it).
- `GET /v1/models` lists the models in `models_dir` with their state (`loaded`, `loading`, `unloaded`, `sleeping`).
- `POST /v1/chat/completions` with `"model": "<id>"`: the id is the file name without `.gguf` (or a profile name, see `[[profile]]`). The router loads that model first if needed; with `models_max = 1` it unloads the other one. `"stream": true` returns server-sent events ending with `data: [DONE]`.
- Tool calling: send OpenAI `tools` (and `"parallel_tool_calls": true` for several calls at once); models whose chat template supports tools answer with `tool_calls`. Shapes, quirks and which models work: `docs/ENVIRONMENT.md`, "Tool calling".
- Keys: when the key file has keys, every request needs `Authorization: Bearer <key>` (`slimllm token create`); without one the answer is HTTP 401.

The full reference is llama.cpp's server documentation for the version in use (b12069: `tools/server/README.md` in the llama.cpp repository at tag b12069). The router-mode behaviour SlimLLM relies on is recorded in `docs/ENVIRONMENT.md`, "Router mode".

## Router endpoints SlimLLM uses

| Endpoint | Used for |
|---|---|
| `GET /health` | readiness (200 when the router is up) |
| `GET /models` | model list and load state (`slimllm models`, `status`, the TUI picker and its loading indicator) |
| `POST /models/load`, `POST /models/unload` with `{"model": "<id>"}` | the `load_model` / `unload_model` MCP tools; the router answers at once and loads in the background (`load_model` then waits until the model is loaded, up to `wait_seconds`, default 180) |

## What SlimLLM adds

- **Configuration and supervision**: `slimllm serve/start/stop/status` (hidden start, readiness, limited restarts, logs).
- **API keys**: `slimllm token` writes llama-server's key file.
- **MCP**: `slimllm mcp` serves models, status and a `chat` tool to MCP hosts over stdio or Streamable HTTP (`http://127.0.0.1:8091/mcp` with `--http`); see [MCP.md](MCP.md). It calls the API above like any other client.
- **Clients**: `slimllm tui`, `slimllm chat`, `slimllm bench`.

## Calling the API

```sh
curl http://127.0.0.1:8080/v1/chat/completions -H "Content-Type: application/json" \
  -H "Authorization: Bearer $SLIMLLM_KEY" \
  -d '{"model": "chimera-apex-7b.Q5_K_M", "messages": [{"role": "user", "content": "Hi"}], "max_tokens": 64}'
```

Any OpenAI-compatible client library works with `base_url` set to the address above and the key as `api_key` (any text if no keys are configured). For low latency (for example a game): a small model, `models_max = 1`, small `max_tokens`, and `"stream": true`; see [REMOTE.md](REMOTE.md).
