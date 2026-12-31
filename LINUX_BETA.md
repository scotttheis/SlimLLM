# Linux beta: how to build, test and send changes back

Linux is planned but has not been built or tried. **If you are an AI working on this code on a
Linux computer, follow these steps** and explain things to the owner in plain words.

## Set up

1. SlimLLM supports NVIDIA cards only. Building it needs the NVIDIA CUDA Toolkit (version 12.6,
   as used on Windows) even on a computer with no NVIDIA card. Install the toolkit only, not a
   graphics driver, on a computer without the card. It is large: check free disk space first.
2. Install Rust (rustup), a C/C++ compiler the toolkit supports, and whatever system packages
   the build asks for. Ask the owner before anything that needs `sudo`. On Ubuntu 24.04
   (tried on Pop!_OS 24.04) this worked, with GCC 13.3 as the C/C++ compiler:
   `sudo apt install build-essential cmake pkg-config libasound2-dev libfontconfig1-dev libxkbcommon-dev libudev-dev`.
   `scripts/check.sh` also needs `cargo-nextest` (`cargo install cargo-nextest` if it is not
   already installed).
3. `.cargo/config.toml` holds Windows paths. Do not edit it. Set the variables yourself before
   any cargo command, for example:
   `export CUDA_PATH=/usr/local/cuda-12.6 NVCC_CCBIN="$(command -v g++)" PATH="/usr/local/cuda-12.6/bin:$PATH"`. On a computer with
   no NVIDIA card there is no `nvidia-smi`, so candle's kernel build cannot detect the card
   and fails with `ComputeCapDetectionFailed`. Set `CUDA_COMPUTE_CAP` to the compute
   capability of the card the binary will run on (for example `86` for the RTX 3090 used on
   Windows): `export CUDA_COMPUTE_CAP=86`. Do not set it on a computer that has its own card:
   detection is right there, and a wrong value compiles kernels for the wrong card.

## Fix and send back

1. Start from the newest `main`: `git fetch origin`, then
   `git switch -c linux-changes origin/main`. If `linux-changes` already exists, check for work
   on it that is not in `main` before reusing it, and tell the owner. Do not discard it.
2. Build (`cargo build --release -p slimllm-cli`) and run `bash scripts/check.sh`. Then open the
   window (`target/release/slimllm gui`) and ask the owner to try the menus and settings.
3. Without an NVIDIA card, chat, voice, audio and pictures cannot be tested. Say so plainly.
   On Linux the program also links `libcuda.so.1` directly (candle/cudarc dynamic-linking,
   and ELF has no delay-load like the Windows build), so on a toolkit-only computer with no
   driver the loader stops it before `main`: even `--help`, `doctor` and `gui` cannot open.
   For local testing on such a computer only, point the loader at the toolkit stub (its CUDA
   calls fail with `CUDA_ERROR_STUB_LIBRARY`):
   `mkdir -p ~/.local/lib/slimllm-stub && ln -s /usr/local/cuda-12.6/targets/x86_64-linux/lib/stubs/libcuda.so ~/.local/lib/slimllm-stub/libcuda.so.1`,
   then run with `LD_LIBRARY_PATH="$HOME/.local/lib/slimllm-stub"`. The window, menus,
   settings and `doctor` then work; anything that needs the GPU still cannot be tested.
   Loading the driver library at runtime on Linux, like the Windows delay-load, is still TODO.
4. This repository is **public**. Commit no personal or work information: no names, emails,
   computer names, folder paths, addresses, tokens or logs. Use the repository owner's GitHub
   `noreply` address as the commit email.
5. In the commit message, say what changed, what was tested and what was not.
6. Ask the owner before pushing, then run `git push -u origin linux-changes`.
   **Never push to `main`**, and do not create tags or releases.

## The Assistant tab

It has not been drawn on a real Linux computer. Try what [MAC_BETA.md](MAC_BETA.md) lists
under "The Assistant tab", and say which desktop (X11 or Wayland) and graphics driver it was.

## Known Linux findings

- The program is linked to `libcudart.so.12`, `libcublas.so.12` and `libcurand.so.10`, which the
  driver does not include. `scripts/start-slimllm.sh` (in the download) fetches them from NVIDIA
  into `lib/`, and `scripts/release.sh` makes the program look there.

- Loading a CUDA speech model (Kokoro) on a toolkit-only computer fails with the stub
  error above (`CUDA_ERROR_STUB_LIBRARY`, shown as `<Failure when calling cuGetErrorString()>`).
  That is expected with no card or driver and the stub library; it is not a broken model,
  and it does not happen on a computer with a card and driver. The raw driver error is
  unhelpful though: a plain "no NVIDIA GPU" message, or a CPU fallback for basic small
  models (speech and chat), would let integrated-graphics PCs (for example Intel) do
  more than open the window. Worth considering.
- Unix `is_alive` now rejects pid 0 and pids above `i32::MAX`. Before, checking the
  sentinel pid `u32::MAX` ran `kill -0`, which wraps to pid_t -1 ("signal every
  process") and succeeds, so a stale GPU lease looked held and the two stale-lease
  `doctor` tests failed on Linux.
- To retest on 1.0.7, which now tells finished processes apart: the `slimllm-cli` test `stop_works_while_the_engine_is_still_starting`
  fails on Linux: `stop` while the engine is still starting does not stop the server
  within 15 s and it has to be force-stopped.
- Caution: in one Linux session, full `scripts/check.sh` nextest runs repeatedly logged
  the desktop session out around the mock-engine tests, even detached and with the
  idle-logout timer disabled; the cause is still open. Investigate before re-running
  the full suite on such a PC.

## Making the Linux download

GitHub makes it: the "Mac and Linux" workflow (under Actions) leaves a `slimllm-linux` download
with the `.tar.gz`. To make one yourself: `bash scripts/release.sh`.

A published release cannot be changed, so never try to add a file to one: a Linux fix goes out
with the next version.
