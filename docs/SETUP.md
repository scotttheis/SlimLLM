# First-run setup

SlimLLM needs two things to chat: the **chat engine** (llama.cpp's `llama-server`) and a **chat model** (a `.gguf` file). On a fresh Windows GUI start, SlimLLM asks where to keep downloaded engines and models. It suggests the program folder; you can type or browse to another location. This is saved as `[paths] install_dir`. Chats, pictures, logs and other user data remain in the normal user data folder. Existing installs keep their current paths. On Windows it downloads the engine itself (task 18.1). The first-run panel sets up the engine; a model is chosen and downloaded in the normal Chat model list (task 18.19). Plain-words guide to models: [MODELS.md](MODELS.md).

## Three ways in, same work

| Where | How |
|---|---|
| Desktop app | On a fresh Windows run, choose the folder for engines and models once. Then `slimllm gui` shows a panel under the top bar while the engine is missing (or Windows lacks the Visual C++ runtime), with one **Download** button, progress and **Cancel**. **Not now** hides it until the app opens again. A model is chosen in the Chat list; **Load** downloads it (a models folder you already have is under "Look in another folder…"). When the engine download finishes, the app starts it. |
| Command line | `slimllm setup --status` shows what is missing (models too). `slimllm setup` gets the engine if it is missing and, when the models folder is empty, the starter model that fits the card. `--model small|medium|large|none` picks one; `--audio-gpu` also gets Audio's graphics card libraries (below). Ctrl-C stops; running it again carries on where it stopped. |
| MCP | `setup_status` (`status.audio_gpu` for Audio's libraries), `setup_install` (`engine`, `model`, `audio_gpu`), `setup_cancel` ([MCP.md](MCP.md)). |

## What is downloaded

All of it is pinned in `crates/slimllm-core/src/setup/parts.toml` (built into the program): exact file, size and SHA-256. A file that does not match is thrown away. Interrupted downloads resume. Nothing that is already there is replaced.

| Part | Size | From | Goes to |
|---|---:|---|---|
| Chat engine: `llama-b12069-bin-win-cuda-12.4-x64.zip` | 287 MB | github.com/ggml-org/llama.cpp release b12069 (MIT) | `<install>\engine\llama.cpp-b12069\` |
| CUDA runtime for the engine: `cudart-llama-bin-win-cuda-12.4-x64.zip` | 391 MB | same release (NVIDIA CUDA EULA) | same folder |
| Starter model **small**: Qwen3.5 4B Q4_K_M | 3.0 GB | huggingface.co/ggml-org (Apache-2.0) | `<install>\models\` by default |
| Starter model **medium**: Qwen3 8B Q8_0 | 8.7 GB | same | `<install>\models\` by default |
| Starter model **large**: Qwen3.6 35B-A3B Q4_K_M | 20.5 GB | same | `<install>\models\` by default |
| Audio on the graphics card, only when asked: NVIDIA cuBLAS 12.6.0.22 and cuRAND 10.3.7.37 redistributable zips | 459 MB (658 MB unpacked) | developer.download.nvidia.com `compute/cuda/redist` (NVIDIA CUDA EULA) | `<install>\cuda\12.6.0\` |

`<install>` is the folder selected on a fresh Windows GUI start. If `[paths] install_dir` is unset in older installs or in command-line-only use, it defaults to the data folder (`%LOCALAPPDATA%\slimllm`). `[engine] models_dir`, `[audio] models_dir`, and `[voice] models_dir` can still point to their own folders.

Images (pictures) adds three things: the image engine, about 450 MB, downloaded into `<install>\engine\` when you press Install on the Images tab (or `slimllm setup --images`); the image model, about 24 GB to download, is got from the model list like any chat model (the size is on disk, not the VRAM it needs); and it uses the same NVIDIA libraries as Audio on the graphics card (the row above), so one download serves both. See [IMAGES.md](IMAGES.md).

Only `llama-server` and the libraries it loads are unpacked (about 1.2 GB on disk); the other llama.cpp tools are left out and the zip files are deleted afterwards. Everything then works offline. `<data>` holds chats, pictures, logs and settings (Windows: `%LOCALAPPDATA%\slimllm`); `<install>` holds downloaded engines and models.

The recommendation reads the card's memory with `nvidia-smi`: 6 GB or more gets small, 12 GB medium, 24 GB large.

## Which engine runs

`[engine] command` in the config decides. A full path is used as written (your own llama.cpp build keeps working). The default, the bare name `llama-server`, means the engine setup installed when there is one, otherwise `llama-server` on PATH. `slimllm doctor` checks the same program.

## The program itself on a computer without the CUDA toolkit

`slimllm.exe` links NVIDIA's CUDA libraries for the Audio speech engines. Three of them (`nvcuda.dll`, `cublas64_12.dll`, `curand64_10.dll`) are only loaded when Audio first uses the graphics card; before that, Audio checks they are there and otherwise says so and offers the CPU. The fourth, `cudart64_12.dll` (0.5 MB), is needed as the program starts, so the release ships it beside `slimllm.exe` (`scripts/release.sh`). Chat, the engine, Voice and Audio on the CPU need nothing else.

## Audio on the graphics card without the CUDA toolkit (task 18.5)

Audio's speech engines on the GPU need NVIDIA's cuBLAS (`cublas64_12.dll` + `cublasLt64_12.dll`) and cuRAND (`curand64_10.dll`) of the CUDA version `slimllm.exe` was built with, 12.6.0. A PC with the CUDA toolkit on PATH has them. Otherwise:

- The app's Audio card shows, under **Run on** while **GPU** is chosen, "The graphics card needs NVIDIA's speech libraries" with **Download (459 MB)**, then progress and Cancel. The CPU works without them.
- `slimllm setup --status` names them; `slimllm setup --audio-gpu` downloads them; MCP `setup_install` with `audio_gpu: true`.
- Loading Audio on the GPU without them gives a message that says the same.

The files come from NVIDIA's own redistributable archives (sizes and SHA-256 from `redistrib_12.6.0.json`) and are byte-identical to the toolkit's. Only the three libraries are unpacked; the zips are deleted. When that folder is complete, Audio loads its libraries from there first (by full path), before the program's folder and PATH. `parts.toml`'s `[cuda] version` must follow `CUDA_PATH` in `.cargo/config.toml` (a test checks it); changing the build toolkit means new pins.

## Microsoft's Visual C++ runtime

The engine needs `msvcp140.dll`, `vcruntime140.dll` and `vcruntime140_1.dll`. Most Windows PCs have them. When one is missing, setup, `doctor` and the app's panel say so and give Microsoft's installer (https://aka.ms/vs/17/release/vc_redist.x64.exe). The release ships only `vcruntime140.dll`, which `slimllm.exe` itself needs to open.

## Other systems

Linux has no automatic engine download yet: get llama.cpp b12069 (a CUDA build) yourself and set `[engine] command`. Starter models download the same way on every system.

## Troubleshooting

| Problem | What to do |
|---|---|
| "did not match its pinned size and hash" | The file was damaged on the way and was removed; run setup again. |
| "received nothing for 60 s" | The connection stalled; run setup again to resume. |
| "exists but is not the expected file" | A different file with that name is in the models folder. Move it away, or pick another model. |
| The panel says the engine is missing although you have one | Set `[engine] command` to its full path. |
| Audio on the GPU says NVIDIA's CUDA libraries are missing | Use its Download button or `slimllm setup --audio-gpu`, or choose the CPU. If it names only `nvcuda.dll`, install or update the NVIDIA driver. |
