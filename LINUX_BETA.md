# Linux beta: how to build, test and send changes back

Linux is planned but has not been built or tried. **If you are an AI working on this code on a
Linux computer, follow these steps** and explain things to the owner in plain words.

## Set up

1. SlimLLM supports NVIDIA cards only. Building it needs the NVIDIA CUDA Toolkit (version 12.6,
   as used on Windows) even on a computer with no NVIDIA card. Install the toolkit only, not a
   graphics driver, on a computer without the card. It is large: check free disk space first.
2. Install Rust (rustup), a C/C++ compiler the toolkit supports, and whatever system packages
   the build asks for. Ask the owner before anything that needs `sudo`.
3. `.cargo/config.toml` holds Windows paths. Do not edit it. Set the variables yourself before
   any cargo command, for example:
   `export CUDA_PATH=/usr/local/cuda-12.6 NVCC_CCBIN="$(command -v g++)"`

## Fix and send back

1. Start from the newest `main`: `git fetch origin`, then
   `git switch -c linux-changes origin/main`. If `linux-changes` already exists, check for work
   on it that is not in `main` before reusing it, and tell the owner. Do not discard it.
2. Build (`cargo build --release -p slimllm-cli`) and run `bash scripts/check.sh`. Then open the
   window (`target/release/slimllm gui`) and ask the owner to try the menus and settings.
3. Without an NVIDIA card, chat, voice, audio and pictures cannot be tested. Say so plainly.
4. This repository is **public**. Commit no personal or work information: no names, emails,
   computer names, folder paths, addresses, tokens or logs. Use the repository owner's GitHub
   `noreply` address as the commit email.
5. In the commit message, say what changed, what was tested and what was not.
6. Ask the owner before pushing, then run `git push -u origin linux-changes`.
   **Never push to `main`**, and do not create tags or releases.

## Making the Linux download

Only when the owner asks for it, after the fixes are merged into `main`.

1. `git switch main && git pull --ff-only`, then `bash scripts/release.sh`. It writes
   `dist/slimllm-<version>-linux.tar.gz`.
2. Unpack it into a new folder and check that the program starts and the window opens.
3. When the owner says it works, add the file to the existing release, and nothing else:
   `gh release upload v<version> dist/slimllm-<version>-linux.tar.gz -R scotttheis/SlimLLM`
   Tell the owner first if it has never been tried with an NVIDIA card.
