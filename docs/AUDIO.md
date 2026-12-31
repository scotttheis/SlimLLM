# Audio

Audio is SlimLLM's local audiobook tool. It turns book text into speech with speech models on
this computer. In the desktop app, **Chat | Audio** switches between the existing chat view and
the book and narration tools. Audio appears when the build has the `audio` feature and
`[audio] enabled = true`.

## Requirements

- Speech model files must be present in `[audio] models_dir`. The default model is Kokoro-82M;
  its folder is `Kokoro-82M`. The built-in
  manifest records the expected sizes and SHA-256 hashes.
- `ffmpeg` is needed only to export MP3 or M4B. The default is the `ffmpeg` program on `PATH`;
  set `[audio] ffmpeg` to its full path to use another location.
- On Windows, Audio speech models use NVIDIA CUDA on the GPU; building needs the CUDA toolkit
  and Visual Studio C++ build tools. On Apple Silicon, the Mac build uses Metal instead of
  CUDA and needs Xcode Command Line Tools. Speech engines can also run on the CPU, which is
  slower. Compatibility and speed depend on the speech model; check the model-specific notes
  below and use the CPU fallback if a model operation is unsupported on Metal.
- Audio CLI commands and the GUI switch are included in the default `slimllm-cli` build.
  `cargo build -p slimllm-cli --no-default-features` leaves Audio (and its GPU speech support) out; that build is
  not supported or tested.

## Files

- `[audio] models_dir` contains the speech model folders. If unset, it is
  `<install dir>/audio/models`; on a fresh Windows GUI start, this is the folder chosen for engines and models.
- `[audio] voices_dir` defaults to `<data dir>/audio/voices`. Narrator settings are in
  `<data dir>/audio/narrators.json`.
- `[audio] books_dir` defaults to `<data dir>/audio/books`. Each saved book is a folder with
  its text, narrators and line state. **Only Export keeps generated speech** (user decision,
  2026-12-30): Save writes no new sound. Sound that an earlier version saved in a book stays
  there. Sound in progress is in a temporary folder, removed when the book or the program
  closes, or at the next start after a crash.
- `<data dir>/gpu_lease.json` records Audio's temporary GPU ownership.
- `<data dir>/gui_settings.json` remembers the last tool and the Audio GPU confirmation choice.

## Speech models

RTF is the time to generate divided by the length of the generated audio; a smaller number is
faster. These measurements are from the RTX 3090 runs recorded in `audio_models.toml` and
`docs/ENVIRONMENT.md`; other computers will differ.

| Model | What it does | Measured speed and status |
|---|---|---|
| Kokoro 82M | Fast default with stock voices. This PC's snapshot has the `af_heart` voice. | RTF 0.053 in the task 9.5 run; about 1.9 GB above the idle GPU use. |
| Qwen3-TTS 1.7B CustomVoice | Higher-quality narration with named speakers such as `ryan`, `serena` and `uncle_fu`. Clip cloning is not available in the Rust engine. | RTF 0.67-0.75 in task 9.5; first load was 17 seconds. |
| Qwen3-TTS Base 0.6B and 1.7B (engine `qwen3-tts-clone`) | Copies a voice from a WAV clip of 3 seconds or more. With a neighbouring `<clip>.reference.txt` it uses the clip and its words (ICL); without one it uses the voice only and logs that. MCP `clone_mode` on `audio_add_clip_narrator` / `audio_update_narrator` chooses `auto` (default), `xvector` (voice only, for a clip whose text does not match its audio) or `icl` (refused without a transcript); the choice is stored as the narrator's transcript (none = voice only). Both sizes share one engine id, so a clip narrator works with either. What it reads from a clip is saved in `audio/clone_cache/` (JSON with `format_version`, keyed by model folder, weights size and time, clip SHA-256 and transcript), so a clip is read once; a changed clip, transcript or model recomputes. Cache files are derived data, safe to delete. | RTF 0.56-0.65, +2.6 to +5.3 GB VRAM (docs/ENVIRONMENT.md, 17.7). |
| IndexTTS-2 (engine `indextts2`, 22,050 Hz) | Copies a voice from a WAV clip (the first 15 seconds are used; its words are not needed). Clip narrators only; `clone_mode` has no effect. What it reads from a clip (speaker latents, emotion vector, timbre vector, reference mel, prompt condition) is saved as one `.safetensors` file per clip in `audio/clone_cache/indextts2/` (`format_version` in its metadata, keyed by engine id, size and time of the converted weights, and the clip's SHA-256); on a repeat the conditioning models are never loaded. Damaged, other-version or stale files are recomputed; they are derived data, safe to delete. About 4.8 GB of video memory. Files are in the Audio folder and converted once. | RTF about 3 on the long test line (17.16c); second run of a clip 9.1 s -> 4.5 s on a short line (17.17). |
| VibeVoice 1.5B | Slow narration that can clone a voice from a WAV clip. The current path runs in F32; BF16 fails in the reference-audio path. | RTF 6.4-8.4 in task 9.5. |

The manifest also lists OmniVoice, Qwen3-TTS VoiceDesign, VibeVoice Realtime 0.5B and Voxtral
4B TTS. They have no file list or no engine in this build yet, so the picker shows them as
unavailable. Voxtral is licensed CC BY-NC 4.0 for non-commercial use only.

### Getting a model (the picker, task 9.18)

The Audio right bar picks installed models from a dropdown (with a Loaded / Loading... state shown
next to it), then lists downloadable models in the **Get models** card: each with its size and
what it is good for, and one marked **(default)** (Kokoro: quick and clear). Nothing is
downloaded until you click **Download**. Files go into `[audio] models_dir`, one at a time as
`<file>.part`; after an interruption (or **Cancel**) a second click continues where it stopped
(HTTP range requests). Every file is checked against the SHA-256 in `audio_models.toml`; a file
that does not match is removed, and a file already in the folder is never overwritten. PyTorch
files are then converted to safetensors automatically. The tokenizers that the Qwen3-TTS and
VibeVoice snapshots lack come from their base models at pinned revisions.

**Gated models:** the picker opens the sign-in step: **Open its page** (accept the terms in your
browser), paste a Hugging Face token, **Save**. The token is kept only in
`<data dir>/hf_token.txt`, readable by your user alone; it is sent only to that model's
downloads and never logged. **Forget token** deletes it. None of today's models are gated.

**Add my own model...** registers a folder with your own model: `.safetensors` weights,
`config.json` and, for Qwen3-TTS and VibeVoice, `tokenizer.json`. The engine is recognised from
`config.json`. `.pt`, `.pth`, `.bin` and `.ckpt` files are refused (convert them first). The folder
is never copied or changed; the list lives in `<data dir>/audio_own_models.json`.

The same is available to AI tools over MCP: `audio_model_catalog`, `audio_download_model`,
`audio_download_status`, `audio_cancel_download`, `audio_add_own_model`,
`audio_remove_own_model`, `audio_rename_model`, `audio_forget_token`. A token is never accepted over MCP.

## The GPU lease

Chat and Audio share one GPU. When Audio loads a model on the GPU, SlimLLM unloads Chat's model,
stops `llama-server`, then writes the lease. **API clients pause while Audio holds the GPU.**
`slimllm start` and API requests are refused with a lease message until Audio gives the GPU
back. Use **Unload** in Audio, the Chat banner's **Release**, or `slimllm audio release` to
return it. If the Audio owner is still running but stuck, `slimllm audio release --force` is
the manual recovery command. Chat's model is not loaded again automatically; Chat offers a
Reload action.

CPU runs never take the GPU lease, so Chat and API clients can keep using the GPU.

## Using Audio

1. Open a book, paste text, or import a `.txt` or `.epub` file.
2. Choose or add narrators. The Narrators card lists every narrator whose model is installed (loaded or not) and is hidden when there are none; each installed model's own voices are saved as narrators the first time Audio starts (a deleted one stays deleted). The 21 ready-made clips in the download (`narrators/`, inside the app on a Mac) are copied to `<data dir>/audio/packaged-narrators` and added once too, for Qwen3-TTS Base. Search, sort and accent/gender choices appear only when they change the list; **Rename** on a row (and under the model picker for models) changes the label only. For a model, type the new label and click the small save icon below the field, aligned to its right edge; Enter also saves and Esc cancels; Tools > Manage Narrators… opens the manager. A narrator can use an engine preset, a WAV clip of at least three
   seconds, or a converted voice prompt.
3. Click a narrator in the right-hand list: the selected lines get it, or every line when none is selected. Picked before you open text, it goes on every imported or pasted line. The line menu is also available. **Select All** and Ctrl+A (Cmd+A on a Mac) select every line.
4. Use **Generate** to make speech for all lines or the selection.
5. Play a completed line, the selection, or the book. While lines are being generated, Play starts with the finished ones and goes on in book order as the others finish.
6. Use **Word Replacer** to apply ordered find-and-replace rules to the working book.
7. **Save Without Audio** keeps the book's text, narrators and settings. Changes to an opened saved book are kept only on Save. The generated speech is kept only by **Export**: export before you close the book.
8. **Export** completed lines as an MP3 or M4B audiobook. Export uses `ffmpeg`.

## CLI and doctor

The Audio commands are:

```text
slimllm audio models
slimllm audio say --out speech.wav "Text to speak"
slimllm audio convert PATH
slimllm audio export BOOK OUT [--format mp3|m4b]
slimllm audio status
slimllm audio release [--force]
```

`convert` accepts one pickle file or a folder and writes `.safetensors` files under
`<models_dir>/converted/`; it never changes the source files. `release --force` is only for an
Audio process that is still alive but stuck. Run `slimllm audio --help` or a subcommand's
`--help` for details.

When Audio is off, `slimllm doctor` prints
`[OK  ] audio: off ([audio] enabled = false)`. When it is on, doctor checks the models folder,
manifest file sizes and hashes, ffmpeg, this build's graphics support (CUDA on Windows, Metal
on Apple Silicon), and the GPU lease. A missing or damaged default model file is a FAIL. A
missing ffmpeg or GPU is a WARN, so it does not fail doctor; without ffmpeg, only MP3/M4B
export is unavailable.

## Model terms and voice consent

Read [THIRD_PARTY_MODELS.md](../THIRD_PARTY_MODELS.md) before using or sharing model files.
IndexTTS-2 has two licences: the Bilibili Model Use License (its own weights) and CC-BY-NC-4.0 (the semantic codec: personal use only, no commercial use). The model picker shows each model's licence under its description before the Download button, and `audio_model_catalog` returns it as `licence`.
Kokoro and Qwen3-TTS list Apache-2.0; VibeVoice lists MIT but its model card limits use to
research and prohibits impersonation without recorded consent. Voxtral is non-commercial.
Cloning a real person's voice needs that person's consent. Keep model attribution and licence
terms when sharing weights.

## Troubleshooting

- **No sound:** check the operating system's default output device and volume, then try Play on
  a completed line again.
- **A model has a size or SHA-256 FAIL:** check `[audio] models_dir` and restore the file from
  the model source and revision listed in `audio_models.toml` and
  [THIRD_PARTY_MODELS.md](../THIRD_PARTY_MODELS.md). Do not edit a hard-linked original.
- **ffmpeg is missing:** install it or set `[audio] ffmpeg` to its full path, then run
  `slimllm doctor` again.
- **The lease is stuck:** run `slimllm audio status`; unload Audio or run
  `slimllm audio release`. Add `--force` only if its owner is still running and stuck.
- **Out of memory:** close other GPU workloads or choose Kokoro. CPU mode avoids taking the GPU
  but runs slowly; set `[audio] device = "cpu"`.
- **No NVIDIA card (for example Intel graphics):** Audio picks the CPU by itself on Windows.
  Use Kokoro: about 0.9 GB of memory. On an i7-14700K that was busy with other work it took
  1.1 to 2.9 times as long as the speech lasts (2026-12-22); a slower processor needs longer. The other models are too heavy for a CPU.
  Chat and Images still need an NVIDIA card.
