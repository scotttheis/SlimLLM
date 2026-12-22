# Remote access

By default llama-server listens on `127.0.0.1`, so only programs on this computer can use it. This page explains how to let other computers (another PC, a game on another machine) use the models, and how to keep that safe.

## Before you start: plain HTTP

The API is **plain HTTP**. Anyone who can watch the network between the two computers can read the prompts, the answers and the API key. Use remote access only:

- **over a VPN** such as WireGuard or Tailscale (recommended), or on a home network you trust, or
- **behind a TLS reverse proxy** (for example Caddy or nginx) that adds HTTPS in front of llama-server.

Never forward the port to the internet from your router.

## 1. Create an API key

```text
slimllm token create --name game-pc
```

The key (`sl-` followed by 64 hex characters) is printed **once**; copy it into the client now. Give each computer or program its own named key, so you can revoke one without touching the others.

```text
slimllm token list               names and dates only, never the keys
slimllm token revoke game-pc     delete that key
```

Keys are stored in `<data dir>/api_keys.txt`, llama-server's own key file, in plain text, readable only by your user (mode 0600 on Linux; on Windows it gets the permissions of its folder, which is private in the default data folder inside your user profile). If you set `[paths] data_dir` to a folder outside your profile (for example on another drive), other users of the PC may be able to read the keys; keep `data_dir` in your profile or restrict that folder yourself. llama-server reads it once at start, so **after creating or revoking a key, run `slimllm stop` and then `slimllm start`**. Until then a revoked key still works.

## 2. Turn on remote mode

In your config file (`slimllm.toml`), section `[engine]`:

```toml
[engine]
host = "192.168.0.10"   # this computer's LAN or VPN address; "0.0.0.0" = every network
allow_remote = true
port = 8080
```

Prefer the address of the one network you want (for example the VPN address) over `0.0.0.0`. SlimLLM refuses to start with a non-loopback `host` unless `allow_remote = true` **and** the key file holds at least one key; revoking the last key therefore stops remote mode from starting.

Then restart: `slimllm stop`, `slimllm start`. `slimllm status` shows the address.

## 3. Firewall

- **Windows:** the first time llama-server listens on a network address, Windows may ask whether to allow it. Allow it for **private** networks only. To add the rule yourself (PowerShell as administrator):
  `New-NetFirewallRule -DisplayName "SlimLLM llama-server" -Direction Inbound -Protocol TCP -LocalPort 8080 -Action Allow -Profile Private`
- **Linux (ufw):** `sudo ufw allow from 192.168.0.0/24 to any port 8080 proto tcp` (limit it to your LAN or VPN range).

## 4. Call the API

From the other computer (replace the address, port, key and model name):

```bash
curl http://192.168.0.10:8080/v1/chat/completions \
  -H "Authorization: Bearer sl-..." \
  -H "Content-Type: application/json" \
  -d '{"model": "chimera-apex-7b.Q5_K_M", "messages": [{"role": "user", "content": "Hello"}], "max_tokens": 64}'
```

- `"model"` is the GGUF file name without `.gguf` (see `slimllm models`). The server loads it on first use, which takes a few seconds or more for big models.
- `GET /v1/models` lists the models (it also needs the key).
- A missing or wrong key gets HTTP 401 `{"error":{"message":"Invalid API Key",...}}`.

Any OpenAI-compatible client library works: set its base URL to `http://<address>:<port>/v1` and its API key to your `sl-...` key. For example, in the OpenAI SDKs that is `base_url` / `baseURL` plus `api_key` / `apiKey`.

## 5. Settings for a game client (low latency)

- Keep **one** small model loaded: `models_max = 1`, always request the same model, and set `idle_sleep_secs = 0` so it is never unloaded between requests (the first request after a sleep or a model switch waits for the load).
- Use a small, fast model (for example a 7B-8B Q4/Q5) and a small context profile (`ctx_size = 4096` or less).
- Ask for short answers: a small `max_tokens` (32-128) and a `stop` list if the answer has a fixed shape.
- Use `"stream": true` if the game can show words as they arrive.
- Send one request at a time per game client; parallel requests share the GPU and each gets slower.

## 6. What is (and is not) protected

- Remote clients only reach the router at `host:port`, and every request except `/health` needs a key.
- When a model is loaded, the router starts a model process that listens on a **random port on 127.0.0.1 without a key** (measured: the router on `192.168.0.10:8094`, its model process on `127.0.0.1:52949`). Other computers cannot reach it, but any program running on this computer could. That is fine on a single-user PC; do not use remote mode on a shared machine with users you do not trust.
- SlimLLM has no per-key limits or admin-only keys; every key can use every model.
