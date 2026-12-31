# Dependencies

## Rust crates

Add each crate here with its purpose and reason when it is introduced; the approved list is in the project plan.

| Crate | Purpose | Reason |
|---|---|---|
| `axum` | HTTP server for the mock engine (test tool) and for `slimllm mcp --http` (task 6.5) | Approved in the project plan Section 6 for the mock engine; also serves rmcp's Streamable HTTP service (Section 8, task 6.5); brings in `matchit` 0.8.4 (MIT AND BSD-3-Clause, narrow cargo-deny exception). |
| `clap` | Parse CLI arguments and provide help/version output | Required by the CLI task; derive API keeps the entry point small. |
| `directories` | Locate the platform-specific config and data directories | Uses the operating system's standard config location and XDG paths on Linux. |
| `tempfile` (dev only) | Temporary directories in unit tests | Approved test helper; tests never touch the real user directories. |
| `serde` | Deserialize typed configuration sections | Keeps TOML data mapped to ordinary Rust structs. |
| `serde_json` | Build and parse JSON bodies in the mock engine and its tests | Standard JSON crate; approved. |
| `thiserror` | Define the shared core error type | Provides standard error and display implementations from the enum definition. |
| `hex` | Hex-encode the 32 random bytes of an API key | Approved (IDs / keys). |
| `rand` | Random bytes for API keys (`rand::fill`, a cryptographically secure generator seeded from the OS) | Approved; 0.10. |
| `reqwest` | HTTP client: engine health checks, router status, chat streaming, MCP Streamable HTTP client | Approved; 0.13 since task 6.3 (the version `rmcp` uses, so only one copy is built; no code changes were needed). `default-features = false` with `json`, `stream` and `rustls` (since 2026-11-11): llama-server is still reached over plain HTTP, but the GUI's internet tools (`internet__search`, `internet__fetch`) need HTTPS. `rustls` uses the aws-lc-rs provider and the Windows/OS certificate store (`rustls-platform-verifier`); the `rustls-no-provider` + ring alternative was rejected because reqwest then panics when any client is built before a provider is installed. New licence exceptions in `deny.toml`: aws-lc-rs, aws-lc-sys, rustls-webpki, untrusted (ISC), subtle (BSD-3-Clause), webpki-root-certs (CDLA-Permissive-2.0). |
| `time` | Local date written next to each API key; RFC 3339 times in saved chats | Approved ("time or chrono"); `time` chosen as the smaller crate. Feature `local-offset` (adds `libc` and `num_threads` on Unix only) so dates match the user's calendar; falls back to UTC. Feature `formatting` (task 5.4) writes RFC 3339 chat times; it adds no compiled crates (`time-macros` appears in Cargo.lock but is not built). |
| `tokio` | Async runtime for the engine supervisor and the mock engine | Approved; features: macros, multi-thread runtime, net, time, io-util, io-std (stdio MCP servers, task 6.2), process, sync, signal, fs. |
| `toml` | Parse standard TOML configuration files | Implements the project's chosen config format without custom parsing. |
| `tracing` | Emit structured log events | Provides the CLI startup event and future project logs. |
| `tracing-subscriber` | Format logs and filter them with `RUST_LOG` | Required by the CLI logging task. |
| `ratatui` | Terminal UI widgets and layout for `slimllm tui` | Approved; 0.30. Feature `unstable-rendered-line-info` (no extra crates) gives `Paragraph::line_count`, so the chat keeps the newest wrapped line at the bottom. Brings in `foldhash` 0.2.0 (Zlib, narrow cargo-deny exception). |
| `crossterm` | Terminal backend and key events for the TUI | Approved; 0.29 (the version ratatui uses), feature `event-stream` so keys arrive as an async stream next to streamed chat replies. |
| `arboard` | Copy and paste in the terminal chat, where mouse capture turns off the console's own (already in the lock file through eframe) | Approved 2026-11-27 (user asked for selection in the message box); 3.7, text only (no default features). |
| `futures-util` | `StreamExt` for the crossterm event stream; `join_all` to start MCP servers together | Approved. |
| `eframe` (with `egui`) | Desktop app window, widgets and event loop for `slimllm gui` (Phase 8) | Approved in Section 6 (task 8.1, compared with iced; measurements in docs/ENVIRONMENT.md). Pinned `=0.37.0`, `default-features = false` with `glow` (OpenGL renderer; no wgpu), `default_fonts`, `clipboard`, `x11`, `wayland`. No `accesskit`: on Linux it pulls in `zbus`/`zvariant`, flagged unmaintained by cargo-audit (RUSTSEC-2026-0370..0372). Brings in winit, glutin, arboard and the fonts; six narrow cargo-deny exceptions (see License checks). |
| `image` | Open, turn, shrink and write reference and result pictures (`slimllm-image`, Images, 19.B.1) | 0.25, `default-features = false`, features `png`, `jpeg`, `webp` only. Brings `zune-jpeg`, `zune-core`, `image-webp` and friends; all passed cargo-deny with no new exception. |
| `base64` | The image engine's HTTP interface carries pictures as base64 | 0.22; already in Cargo.lock. |
| `flate2` | Decode the gzip stream in the macOS llama.cpp engine archive | Direct dependency on macOS only; already in Cargo.lock. `slimllm-voice` also unpacks the lip sync's word list with it, on every system. |
| `tar` | Read and validate entries in the macOS llama.cpp engine archive, preserving executable modes | Direct dependency on macOS only; already in Cargo.lock. |
| `objc2-metal` | Read Metal's recommended working set for the Apple Silicon Images memory budget | `=0.3.2`, macOS arm64 only, with the `MTLDevice` feature. |

GPU feature selection is target-specific: Windows/Linux use Candle's `cuda` features and macOS uses `metal`. The build selects one backend for its target; SlimLLM has no runtime GPU-backend switch.

## License checks

`deny.toml` globally allows `Apache-2.0`, `MIT`, and `Unicode-3.0`, the SPDX identifiers reported for the locked third-party dependency graph on 2026-11-04. It has nine exact-version exceptions. Six come with `eframe` (task 8.2, all permissive; `scripts/release.sh` puts the font licences and the libloading ISC notice in `THIRD_PARTY/` of the release archive): `epaint_default_fonts` `=0.37.0` (the fonts egui bundles: OFL-1.1 and Ubuntu-font-1.0, which cover font files only and allow bundling them in programs), `clipboard-win` `=5.4.3` and `error-code` `=3.4.0` (BSL-1.0, no notice needed in binaries), `slotmap` `=1.1.1` and `foldhash` `=0.1.5` (Zlib) and `libloading` `=0.8.9` (ISC, keep the notice). `foldhash` `=0.2.0` (brought in by `ratatui` through `hashbrown`, part of the `slimllm` binary) may use `Zlib`, a short permissive license that needs no notice in binary releases. `matchit` `=0.8.4` (brought in by `axum`, used only by the never-distributed mock engine) may use `BSD-3-Clause`, a permissive license. `option-ext` `=0.2.0` may use `MPL-2.0`; this is the transitive dependency brought in by `directories` 6.0.0. The exception does not allow MPL-2.0 globally or for any other package or version. It records approval for SlimLLM's current personal, local-only use. If distributing an executable, make the MPL-covered source available and tell recipients how to obtain it; the MPL's file-level terms do not put the rest of SlimLLM under MPL. See the [MPL FAQ](https://www.mozilla.org/en-US/MPL/2.0/FAQ/) and [license text](https://www.mozilla.org/en-US/MPL/2.0/).

The Audio crates (task 9.3) add nine more exact-version exceptions and the advisory ignores listed in the Audio section below.

The application-internal workspace packages set `publish = false`; cargo-deny skips only those unpublished members because SlimLLM has no chosen SPDX license. Third-party dependencies, including dev-dependencies, remain checked against the explicit global allowlist and the exceptions above. Before publishing any package, choose its license and add the corresponding license file. After changing `Cargo.lock`, run `cargo deny list --format tsv --layout crate`, review any newly reported license, and update the allowlist or add a narrowly scoped exception only after approval.

## External tools

The project uses the Rust toolchain, Bash and Git. Windows/Linux NVIDIA builds use `nvidia-smi`; Apple Silicon macOS uses the system Metal libraries. The engine is `llama-server` (b12069, `vendor/llama.cpp-bin/` on Windows; the macOS build installs its matching archive). To check whether a process is alive and to stop one by PID, SlimLLM runs the operating system's own tools: `kill` on Unix, `tasklist` and `taskkill` on Windows, and `ps` on macOS. The GUI uses macOS `osascript` for native file and folder dialogs (see the project plan Section 8, 2026-11-09 and 2026-12-14).

Audio export also runs the external `ffmpeg` program as a hidden child process. By default it
looks for `ffmpeg` on `PATH`; `[audio] ffmpeg` can name a different program or full path. It is
not bundled. Audio narration still works without it, but MP3 and M4B export do not.

Images (Phase 19) runs `sd-server`, the HTTP program of stable-diffusion.cpp release `master-1221-9e2415c` (MIT; pinned in `setup/parts.toml` `[image_engine]`), as a hidden child process, the way llama-server is run. It is downloaded on request (Images tab or setup), not shipped in the release package; its licence texts (stable-diffusion.cpp, ggml, cutlass, boringssl, libwebp, libwebm) are unpacked beside it. It uses the NVIDIA CUDA 12.6 libraries that Audio already downloads (`[cuda]` in `setup/parts.toml`); no CUDA toolkit is needed.
On Apple Silicon macOS, the pinned image engine uses Metal and does not download CUDA libraries.

| `rmcp` | MCP protocol for `slimllm mcp` (server) and the MCP client manager (task 6.3) | Approved in Section 6; the official Rust SDK, pinned `=3.9.0` (released 2026-11-05), Apache-2.0. `default-features = false` with `server`, `client`, `macros`, `transport-io` (stdio server), `transport-child-process` (stdio client), `transport-streamable-http-client-reqwest` (HTTP client, no TLS backend chosen, so plain HTTP only), `transport-streamable-http-server` and `elicitation`. Brings in `rmcp-macros`, `schemars` 1.2 (required by the `server` feature for tool schemas; Section 6 allows it), `chrono` (via schemars' `chrono04` feature), `process-wrap`, `sse-stream`, `sha2`, `async-trait`, `futures`, `pastey`, and the `windows` crates on Windows. All licences pass the cargo-deny allowlist with no new exceptions. |

## Audio speech models and engine crates (Phase 9; built through task 9.16)

Model files and their licences are in `THIRD_PARTY_MODELS.md` and `crates/slimllm-audio/audio_models.toml`. The crates below entered the project in task 9.3. Checked in the 9.1 spike (`C:\tmp\SlimLLM\audio-spike`, report copied to `docs/AUDIO_SPIKE_REPORT.md`). They are optional: `slimllm-audio`'s `candle` feature and `slimllm-cli`'s `audio` feature (both on by default) turn them on. The target selects CUDA on Windows/Linux or Metal on macOS; `cargo build -p slimllm-cli --no-default-features` omits Audio.

| Crate | Why | Notes |
|---|---|---|
| `any-tts` `=0.2.0` | Runs the Kokoro, Qwen3-TTS, VibeVoice and OmniVoice speech engines through `slimllm-audio` | MIT OR Apache-2.0. Features `kokoro`, `qwen3-tts`, `omnivoice`, `vibevoice`; `cuda` is slimllm-audio's separate `cuda` feature; `default-features = false` (drops `voxtral`, CC BY-NC, and the `download` feature, which pulls in reqwest). |
| `candle-core` `=0.10.2` | The code-free pickle reader and the safetensors writer for `slimllm audio convert` | MIT OR Apache-2.0. `default-features = false`. |
| `candle-nn` `=0.10.2` | Layers for the Qwen3-TTS speaker encoder (17.4, voice cloning) | MIT OR Apache-2.0. `default-features = false`. Same version candle and any-tts already pull. |
| `candle-transformers` `=0.10.2` | Mimi encoder parts (SEANet, transformer, downsample, RVQ) for the Qwen3-TTS clip-code encoder (17.5, ICL cloning) | MIT OR Apache-2.0. `default-features = false`. Same version any-tts already pulls; no new crate in Cargo.lock. |
| `any-tts` `=0.2.0` (vendored) | Speech engines; copied verbatim to `third_party/any-tts` with a small hook patch (see its PATCHES.md) | MIT OR Apache-2.0. `[patch.crates-io]`, excluded from the workspace. |
| `candle-core`, `candle-nn` in `slimllm-image` | Runs the upscaling network (Images > Upscale) on the graphics card | Same versions and features as for Audio; no new crate. Not optional: a `--no-default-features` build of `slimllm-cli` now has them too. |
| `zip` `9` (9.5.1 resolved) | Opens PyTorch `.pt`/`.pth` archives and EPUB files; since 18.1 also unpacks the pinned llama.cpp engine archives in `slimllm-core` (`setup`, entry by entry, never `extract()`) | MIT. `deflate` feature only. A second copy, `zip` 7.4.0, stays inside candle and any-tts (see below). |
| `hound` `3` (3.5.1) | Reads and writes WAV files (`slimllm-audio::wavio`) | MIT/Apache-2.0; on the Section 6 list for Audio. |
| `cpal` `0.18` | Sound output on the default device (`slimllm-sound`) | Apache-2.0; on the Section 6 list. Needs libasound2-dev on Linux. |
| `rubato` `5` | Resampling to the device rate (`slimllm-sound`) | MIT; on the Section 6 list. |
| `safetensors` `=0.7.0` | Serializes the renamed Kokoro weights in memory | Apache-2.0; same version candle uses (no second copy). |
| `sha2` `0.10` | Streaming SHA-256 for model manifests, converted-file source records and remote API-key session identities | MIT OR Apache-2.0. Doctor hashes manifest files without reading a whole model into memory; the same crate records converted-file source hashes and fingerprints a presented key without retaining its value in the MCP session map. |
| `encoding_rs` `0.8` | Decode text imports as Windows-1252 when no UTF-8 or UTF-16 BOM applies | Keeps the documented TXT fallback in the Rust importer. |
| `quick-xml` `0.42` | Read the EPUB container and OPF metadata | Finds the package document and follows its spine order. |
| `html5ever` `0.40` | Parse pasted HTML into structural text | Used with `markup5ever_rcdom` to retain paragraph, heading and list boundaries. |
| `markup5ever_rcdom` `=0.40.1` | Hold the parsed HTML tree used by the paste importer | Pairs with `html5ever`; the importer extracts text without a browser engine. |
| `glam` `0.34` | 3D maths for the Assistant tab's character (`slimllm-avatar`) | MIT OR Apache-2.0; no dependencies of its own; `std` only, default features off. The character files themselves are read by our own code (`serde_json`), so no `gltf` crate. |
| `rustfft` `6` | Pitch shift in the Audio post-processing path; the lip sync's view of the voice (`slimllm-voice`) | Supplies FFT operations for the phase vocoder; `rubato` handles resampling and time stretch. |

**cargo-deny and cargo-audit gate (decision the project plan Section 8, 2026-11-13; applied in task 9.3).** The any-tts dependency set failed `cargo deny check` on licences and advisories. `deny.toml` now has exact-version exceptions, each with a comment naming who brings the crate in: six CC0-1.0 `encoding-index-*` / `encoding_index_tests` crates `=1.20141219.5` / `=0.1.4` (public domain; any-tts -> lindera -> encoding), `encoding_rs` `=0.8.44` (BSD-3-Clause part), `zlib-rs` `=0.6.8` (Zlib; via lindera's flate2) and `libloading` `=0.9.1` (ISC; candle's `cuda` feature -> cudarc). `rustls-webpki` and `libloading` 0.8.9 keep their existing exceptions: this lockfile resolves `rustls-webpki` 0.103.16, not the .17 the spike's lockfile had. Seven advisories are ignored in both `deny.toml` and `.cargo/audit.toml`, each with a reason: four `zip` 7.4.0 advisories (RUSTSEC-2026-0367, -0368, -0369, -0429; all about `extract()`, which candle and any-tts never call and our own code must never call, enforced by `crates/slimllm-audio/tests/no_extract.rs`) and three unmaintained crates (`encoding` RUSTSEC-2021-0153, `unsafe-libyaml` RUSTSEC-2024-0449, `paste` RUSTSEC-2024-0436). An eighth, RUSTSEC-2026-0097 (`rand` 0.7.3, a build-time macro dependency of `kana2phone`), only `cargo audit` reports, so it is in `.cargo/audit.toml` alone. `deny.toml` now checks all features (`[graph] all-features = true`), so the CUDA build is covered. Nothing is allowed globally. Re-check all of it at every `any-tts` or candle upgrade (a newer release may drop `zip` 7 or `lindera`).

**Voice crates (chosen by the 8.18 spike, 2026-11-19; added to Cargo.toml in 8.20, 8.22 and 8.25-8.26; `cargo deny` passes with them in the workspace).** `ptts =0.7.1` (MIT OR Apache-2.0, `default-features = false, features = ["hf"]`; its `audio` feature pulls `symphonia`, MPL-2.0, which `deny.toml` rejects, so WAV is read with `hound` and resampled with `rubato`) runs Pocket TTS on the CPU; `tract-onnx 0.23.10` (MIT OR Apache-2.0) runs Moonshine base EN and Silero VAD; `tokenizers` (Apache-2.0, `fancy-regex`, no `onig`) reads `tokenizer.json`. `cargo deny check` passed for both sets on 2026-11-19 with the workspace `deny.toml` (spike lockfiles); the final check runs when the crates are added to the workspace. Not used: `pocket-tts` (candle, pulls Intel MKL and a second candle version), `whisper-rs`, `ort` (C++).

## Model downloads (task 9.18, 2026-11-26)

`slimllm-audio` and `slimllm-gui` now use `reqwest` (already an approved workspace dependency, rustls only) to download speech models; `axum` is a test-only dependency of `slimllm-audio` for the local download test server.

## Developer tools (crates/xtask, 2026-11-26)

`cargo xtask backup` (Phase 11) uses `tar`, `flate2` and `walkdir`, which were already in `Cargo.lock` through the speech engine (`any-tts` -> `lindera`), plus the workspace's `time` and `anyhow`. The crate is never shipped.

## Fonts (GUI polish, 2026-11-26)

Since 2026-12-13 spelling is checked by the Windows spelling checker (`ISpellChecker`, through the `windows` crate: no new crates); the bundled dictionary is the fallback where Windows has none. The spelling dictionary (2026-12-01) is the US English Hunspell dictionary from SCOWL, version 2020.12.07 (`hunspell-en_US-2020.12.07.zip` from the SCOWL project on SourceForge, sha256 `616348ad645a716d91c8a6645065e710f15e9dda3ffef60cdf7ec8a4e27975af`), in `crates/slimllm-core/dict/` and built into `slimllm`. Its terms (Kevin Atkinson's SCOWL notice, with the BSD Ispell and public-domain word-list notices it includes) allow use and redistribution as long as the copyright notice goes with copies; `dict/README_en_US.txt` is that notice and `scripts/release.sh` copies it to `THIRD_PARTY/`. It is read by SlimLLM's own Rust code (`slimllm_core::spell`): no new crates.

Inter 4.1 (Regular, Medium, SemiBold) and JetBrains Mono 2.304 (Regular) are built into the desktop app from crates/slimllm-gui/assets/fonts. Both are SIL Open Font License 1.1; the licence files ship in the release archive under THIRD_PARTY/. No new crates.
