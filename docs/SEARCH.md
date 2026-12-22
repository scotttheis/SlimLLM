# Internet search setup

The GUI's **Internet** button gives the model `internet__search` and `internet__fetch`
(see [GUI.md](GUI.md#internet)). Search tries these engines in order and uses the first one
that answers; the model is told which one answered and why any earlier ones did not:

| # | Engine | Needs | Limits | Notes |
|---|---|---|---|---|
| 1 | **Exa** | Nothing | Free rate limit (number not published) | The search words go to Exa. |
| 2 | **Firecrawl** | Nothing | Free daily limit per internet connection | The search words go to Firecrawl. |
| 3 | **SearXNG** (your own server) | `searxng_url` in the config | None from SlimLLM's side | Asks many engines at once (Google, Bing, Brave, DuckDuckGo, Wikipedia...). |
| 4 | **Tavily** | Free key in `tavily_key.txt` | 1,000 searches a month (free plan) | Made for AI models: writes a short answer and returns the useful text of each page. |
| 5 | **DuckDuckGo** | Nothing | Bot check after a few searches | After its bot check SlimLLM leaves it alone for 5 minutes. SlimLLM never tries to get around the check. |
| 6 | **Wikipedia** | Nothing | Generous | Facts and topics, not news. Always there as the last resort. |

If every engine fails, the model is told, search is switched off for the rest of that
answer, and the model answers from what it knows (saying it may be out of date).

To keep searches away from Exa and Firecrawl (for example to use only your own SearXNG
server), add `free_search = false` under `[client]` in `slimllm.toml`.

## 1. SearXNG on Proxmox (optional)

SearXNG is a free, private meta-search engine. One small container on a Proxmox server
gives SlimLLM searching with no key and no quota.

1. In the Proxmox web UI, open the **node's Shell** (not a container's).
2. Run the community helper script (it creates a Debian 13 container: 2 cores, 2 GB RAM,
   7 GB disk; read it first at
   https://github.com/community-scripts/ProxmoxVE/blob/main/ct/searxng.sh if you like):

   ```bash
   bash -c "$(curl -fsSL https://raw.githubusercontent.com/community-scripts/ProxmoxVE/main/ct/searxng.sh)"
   ```

   Pick **Default settings**. At the end it prints the address, e.g. `http://192.168.0.20:8888`.
3. Open that address in a browser and search once to check it works.
4. The script already allows JSON output (`/etc/searxng/settings.yml`, `search: formats:`
   lists `json`), which SlimLLM needs. If you set SearXNG up another way, add it:

   ```yaml
   search:
     formats:
       - html
       - json
   ```

   then restart it (`systemctl restart searxng` in the container). Without it SearXNG
   answers 403 and SlimLLM says so in the tool result.
5. Tell SlimLLM where it is. In `%APPDATA%\slimllm\slimllm.toml`, under `[client]`:

   ```toml
   [client]
   searxng_url = "http://192.168.0.20:8888"
   ```

   (or set the variable `SLIMLLM_SEARXNG`). Restart the GUI. The log
   (`%LOCALAPPDATA%\slimllm\logs\slimllm-gui.log`) shows
   `internet search engines: SearXNG, ...` on the first message with Internet on.

Keep SearXNG on the home network only; do not forward its port to the internet.

## 2. Tavily (optional, best answers)

1. Sign up at https://app.tavily.com (free, no card) and copy the key (`tvly-...`).
2. Put it on one line in `%LOCALAPPDATA%\slimllm\tavily_key.txt` (lines starting with `#`
   are ignored), or set the variable `TAVILY_API_KEY`.

It is read on every message, so no restart is needed. With SearXNG also set, Tavily is the
backup when SearXNG is down.

## Checking

`cargo test -p slimllm-mcp --lib live_internet -- --ignored --nocapture` runs one real
search and one real page read and prints which engine answered.
