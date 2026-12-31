# SlimLLM

**SlimLLM replaces Ollama, LM Studio and text-generation-webui.** One app to get models, chat with them and serve them to your other programs (OpenAI-compatible), on your own Windows PC with an NVIDIA graphics card. Mac and Linux versions are in beta.

https://github.com/user-attachments/assets/57ca7f7c-3f02-4b28-b613-875c4ebfe393

<table>
<tr>
<td align="center"><a href="https://github.com/user-attachments/assets/315aca2c-ff8c-4242-a9bb-f387c6c51edf"><img src="docs/films/chat-preview.webp" alt="Chat film"></a><br><b>Chat</b></td>
<td align="center"><a href="https://github.com/user-attachments/assets/555aff4f-d7fb-47d9-b60e-888ffac295ff"><img src="docs/films/images-preview.webp" alt="Images film"></a><br><b>Images</b></td>
<td align="center"><a href="https://github.com/user-attachments/assets/2d603818-29f3-4691-b95c-e35f4dab3c90"><img src="docs/films/audio-preview.webp" alt="Audio film"></a><br><b>Audio</b></td>
</tr>
</table>

**[Download SlimLLM 1.1.0 for Windows](https://github.com/scotttheis/SlimLLM/releases/tag/v1.1.0)** or [1.0.8 for Mac and Linux](https://github.com/scotttheis/SlimLLM/releases/tag/v1.0.8)

- **Windows:** `slimllm-1.1.0-windows.zip`. One zip, no installer. Unpack it and double-click `slimllm-app.exe`.
- **Mac (beta, Apple Silicon):** `slimllm-1.0.8-macos.dmg`. Open it and read `READ ME FIRST.txt`.
- **Linux (beta, NVIDIA card and driver needed):** `slimllm-1.0.8-linux.tar.gz`. Unpack it and run `./start-slimllm.sh`; the first time it offers to download the NVIDIA files it needs (about 600 MB).

**Will it run on my PC?**
- On Windows and Linux you need an NVIDIA graphics card. AMD and Intel cards are not supported yet. On a Mac you need Apple Silicon.
- Chat, pictures and audio on Linux have not been tried with a real graphics card yet, so expect rough edges.
- Version 1.1.0 was built on Windows 10 (22H2) with an RTX 3090; other setups are untested, so tell us how it goes.
- SlimLLM 1.1.0 is not code-signed, so Windows may show a "protected your PC" warning the first time.

## Quickstart

1. Download the zip from the [releases page](../../releases) and unpack it into a folder of your own (about 260 MB unpacked).
2. Double-click `slimllm-app.exe`.
3. On first run the app offers to fetch the chat engine and a starter chat model that fits your card. Say yes and wait for the download (about 3.7 GB for the starter model).
4. Type a message in **Chat**.

![The Images screen: a finished picture, a second one being made, and two reference pictures](docs/images/readme-screenshot.png)

*The Images screen in SlimLLM 1.0.0 (demo content: the pictures are drawn placeholders, not real model output).*

## What you can do

- **Chat**: talk to language models that run on your own graphics card, in the desktop app or in a terminal.
- **Assistant**: talk with Kiana, a 3D character who comes with SlimLLM, or bring your own (`.vrm`).
- **Voice**: speak to the model and hear it answer out loud, sentence by sentence.
- **Audiobooks**: turn text into narrated audio with your choice of voices, and export it.
- **Images**: describe a picture and have it made on your graphics card, then edit it.

## First chat in 5 steps

This first-chat path was measured with the v1.0.0 release zip using the command line. It took about a minute (56 s on our PC) on a fast connection, almost all of it downloading. Version 1.0.1 added the first-run folder choice; 1.0.2 keeps the right panel visible, suggests models by graphics memory with fit badges, and reports each model's memory need through MCP `models_list`. Version 1.0.3 fixes the Images Load race and labels the picture bundle download size separately from its estimated VRAM need. Version 1.0.4 suggests the best chat and picture models for your graphics card, adds favorites, and gives a heart to every model you have. Version 1.0.5 adds the .MD and Assistant buttons, Clear history and an About window. Version 1.0.6 lets an AI assistant read and do through MCP what you can in the window.

1. Unpack the zip into an empty folder and open a terminal there.
2. `slimllm setup --model small` downloads the chat engine (678 MB) and the starter model (Qwen3.5 4B, 3.03 GB, Apache-2.0; for 6 GB cards and up).
3. `slimllm start` starts the engine in the background (a few seconds).
4. `slimllm chat "Say hello in five words"` prints the answer.
5. `slimllm stop` stops the engine and frees the graphics card.

Prefer a window? Double-click `slimllm-app.exe` instead; see [docs/GUI.md](docs/GUI.md) and [docs/SETUP.md](docs/SETUP.md).

## Hardware and disk

Sizes use MB = 1,000,000 bytes and GB = 10^9 bytes. "Measured" means timed or counted on our own PC; "estimated" means not tested on real hardware.

**Program size**

| What | Size | Date | Status |
|---|---|---|---|
| Download (v1.0.4 release zip, no models) | about 63 MB (exact bytes and SHA-256 in release notes) | 2026-12-16 | measured |
| Installed (v1.0.4 unpacked zip, no models) | about 166 MB (includes about 8.5 MB of voice clips) | 2026-12-16 | measured |

**Models (downloaded separately, none are in the zip)**

| Model | Disk size | Date | Status |
|---|---|---|---|
| Chat engine (llama.cpp with CUDA) | 678 MB | 2026-12-08 | measured (pinned file sizes) |
| Chat "small" (Qwen3.5 4B), for 6 GB cards and up | 3.03 GB | 2026-12-08 | measured |
| Chat "medium" (Qwen3 8B), for 12 GB cards and up | 8.71 GB | 2026-12-08 | measured |
| Chat "large" (Qwen3.6 35B-A3B), for 24 GB cards | 20.54 GB | 2026-12-08 | measured |
| Picture engine | 442 MB | 2026-12-08 | measured |
| Picture model (sized to your card; the second one reuses shared files) | up to 26.5 GB for the first, 8.4 GB more for the second | 2026-12-17 | measured |
| Voice (speak, listen, speech detector, all three) | 645 MB | 2026-12 | measured |
| Audio: Kokoro 82M (default) / Qwen3-TTS 0.6B Base / VibeVoice 1.5B | 330 MB / 2.53 GB / 5.42 GB | 2026-12 | measured |

Extra NVIDIA libraries for Audio and Images add 459 MB. Some Audio models have no pinned size yet, so none is quoted.

**Speed** (one PC: NVIDIA GeForce RTX 3090, 24 GB, driver 576.57, v1.0.0 release zip, 2026-12-15)

| Step | Time | Settings | Status |
|---|---|---|---|
| Fresh unpack to first chat answer | 56 s, of which 46.6 s is download (a slower line changes only that) | `setup --model small`, 3.71 GB | measured, one PC |
| First chat answer after `start` | 5.9 s (`start` itself 2.8 s) | small model | measured |
| First picture (model loads for the first time from disk) | 47.9 s | 1024x1024, 8 steps | measured |
| Second picture | 19.2 s | 1024x1024, 8 steps | measured |
| One spoken Voice line | 2.05 s, model load included | stock voice | measured |
| Audiobook, 3 lines | about 13 s to generate | Kokoro | measured |
| Audiobook export to MP3 | under 1 s for 10.1 s of audio | needs ffmpeg, which the zip does not include | measured |

**Graphics memory**

| Your card | What we know | Status |
|---|---|---|
| 24 GB | Everything above, including pictures, was run on a 24 GB card | measured, 2026-12-15 |
| 8, 12 and 16 GB | The picture planner was given each memory size on the 24 GB card and made real pictures at about 13 s (new) and 16 s (change); a real card may be slower | estimated, simulated only, not tested on real cards (2026-12) |
| Under 8 GB | Picture plans were not tried at this size. Chat "small" is meant for 6 GB and up, but that is also not tested on such a card | not tested |

Help us: send a hardware report (the form is `.github/ISSUE_TEMPLATE/hardware_report.yml`).

## For developers

SlimLLM runs an OpenAI-compatible server on your own computer, at `http://127.0.0.1:8080/v1` by default, and acts as an MCP server so tools such as Claude Code can use your local models. One thing to try (after `slimllm setup --images`, which downloads the 442 MB picture engine):

```text
slimllm image create "a red cube on a blue ball, studio lighting" --size 1024x1024
```

Guides: [HTTP API](docs/API.md), [MCP tools and setup](docs/MCP.md), all documents. Pictures, Voice and Audio have their own guides: [docs/IMAGES.md](docs/IMAGES.md), [docs/VOICE.md](docs/VOICE.md), [docs/AUDIO.md](docs/AUDIO.md).

## Privacy and network

SlimLLM only connects to the internet for the jobs below. Nothing else leaves this computer, and there is no telemetry: the code has no analytics, crash-report or usage-tracking library or address (checked by searching all source and dependency lists for telemetry, analytics, Sentry, PostHog and Mixpanel, and by listing every web address the program contains). Your chats, pictures, voice recordings and audiobooks stay on this PC unless you yourself use a remote or search tool.

| What | When | Where it connects (host names only) | Can be turned off? |
|---|---|---|---|
| Model downloads (chat, picture, voice and audio models) | Only when you ask for a model | `huggingface.co` (an optional Hugging Face token is sent only there, and is never logged) | Yes: nothing downloads unless you start it; models you already have work offline |
| Chat engine download (llama.cpp) and its NVIDIA runtime files | During setup, or when you ask for it | `github.com`, `developer.download.nvidia.com` | Yes: only on request; you can place the files yourself |
| Picture engine download (stable-diffusion.cpp) and the picture upscaler model | When you set up pictures or upscaling | `github.com` | Yes: only on request |
| Update check | **On by default** (Mac and Linux: from 1.1.0). Once each time the window opens, and when an assistant uses the update tools | `api.github.com` (this project's releases). Only the version information is fetched; the new program files come from `github.com` and are downloaded only if you accept | Yes: set `feed = ""` under `[updates]` in `slimllm.toml` to turn it off (no check, no update); delete that line to turn it back on |
| Internet search tool | Only while the **Internet** button is on | Your own SearXNG server if set, `api.tavily.com` (only with your key), `html.duckduckgo.com`, `en.wikipedia.org` | Yes: leave the Internet button off |
| Internet fetch tool | Only while the **Internet** button is on and the model asks for a page | Whatever web address the model is asked to read | Yes: leave the Internet button off |
| MCP servers you add | When you configure one and it is used | The address you gave (plain `http://` only) | Yes: remove it from the configuration |
| Remote access | Only if you set a non-local `host` and `allow_remote = true` | None outgoing. SlimLLM opens a port on your network; other computers need an API key to use the models | Yes: off by default (local computer only) |
| Our own GitHub release copies of downloads | Not used yet: every download above comes from its original source | - | - |

## FAQ

**Why "SlimLLM"? Is it the SliM-LLM paper or the `slimllm` Python package?**
No, it is a different thing from both. They only share a similar name.

**Does it work on AMD or Intel graphics?**
Not yet. SlimLLM needs an NVIDIA graphics card.

**Is it offline?**
Chat, pictures, Voice and Audio run on your computer once their files are downloaded. The downloads, and the optional Internet search and remote access features, use the network; see [Privacy and network](#privacy-and-network).

**Windows says "unknown publisher" or SmartScreen blocks the file.**
SlimLLM 1.1.0 is not code-signed, so Windows may warn. To check you have the right file, compare its SHA-256 with the one in the [1.1.0 release notes](https://github.com/scotttheis/SlimLLM/releases/tag/v1.1.0): run `Get-FileHash .\slimllm-1.1.0-windows.zip` in PowerShell.

**Where are my chats and models? How do I uninstall?**
Chats, pictures, logs and other user data stay in `C:\Users\<you>\AppData\Local\slimllm\`. Since version 1.0.1, a fresh Windows app start asks where to keep downloaded engines and models; the program folder is suggested, and you can browse or type another folder. Set `[paths] install_dir` in `slimllm.toml` to change it later. To uninstall, close SlimLLM and delete the program folder; also delete the AppData folder and chosen install folder if you want all downloaded files gone.

**Does it run on Mac or Linux?**
Both are in beta, on the [1.0.8 release page](https://github.com/scotttheis/SlimLLM/releases/tag/v1.0.8): a `.dmg` for Apple Silicon Macs and a `.tar.gz` for Linux with an NVIDIA card. To build from source or send changes back, see [MAC_BETA.md](MAC_BETA.md) and [LINUX_BETA.md](LINUX_BETA.md).

**How do I report a problem or my hardware?**
Open an issue on the GitHub Issues page and pick a form: one for problems, one for hardware reports.

## Help and licence

Something wrong? Run `slimllm doctor`, which checks your setup and says how to fix what it finds, and `slimllm errors`, which shows the error log. Please report problems on the GitHub Issues page of this repository. SlimLLM is released under the MIT licence, see [LICENSE](LICENSE).

## Contributing

To build SlimLLM from source you need [Rust](https://rustup.rs) (stable), Git and an NVIDIA driver. The build includes the CUDA speech engines, so it also needs the CUDA toolkit and the Visual Studio C++ build tools (paths in `.cargo/config.toml`).

1. `cargo build --release` in a clone of this repository.
2. `target/release/slimllm setup` fetches the pinned chat engine and a starter model; `target/release/slimllm doctor` checks everything.
3. `bash scripts/check.sh` runs format, Clippy, tests and doc tests (`--full` adds `cargo audit` and `cargo deny`).

The settings are listed in [config/slimllm.example.toml](config/slimllm.example.toml). The rules and build plan are in the project plan.

## Licence

MIT, see [LICENSE](LICENSE). Borrowed code, fonts, the dictionary and the models keep their
own licences: [DEPENDENCIES.md](DEPENDENCIES.md), [THIRD_PARTY_MODELS.md](THIRD_PARTY_MODELS.md).
