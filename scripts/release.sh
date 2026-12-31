#!/usr/bin/env bash
# Release build: builds slimllm with --release and puts it, the example config and a short
# install note into dist/slimllm-<version>-<os>/, then archives that folder: on Windows as
# .zip (with the picked narrator clips and a .zip.sha256 beside it), elsewhere as .tar.gz.
# Neither engine is included: SlimLLM downloads the chat engine on first run and the picture
# engine from the Images tab (crates/slimllm-core/src/setup/parts.toml).
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
TARGET_DIR="${CARGO_TARGET_DIR:-target}"

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*) OS=windows; EXE=slimllm.exe ;;
  Darwin) OS=macos; EXE=slimllm ;;
  *) OS=linux; EXE=slimllm ;;
esac
NAME="slimllm-${VERSION}-${OS}"
OUT="dist/${NAME}"

# A program built for others must not name this computer's folders (user name, project, caches).
# The flags below cover Rust code only. C code keeps the path of its crate, so to ship, point
# CARGO_HOME at a folder without your user name, holding a real copy of registry/ and git/ (one
# library follows a junction back to the original).
native() {
  if [ "$OS" = windows ]; then
    cygpath -a -w "$1"
  else
    mkdir -p "$1" && (cd "$1" && pwd)
  fi
}
CARGO_DIR=$(native "${CARGO_HOME:-$HOME/.cargo}")
SOURCE_DIR=$(native .)
BUILD_DIR=$(native "$TARGET_DIR")
flags=$(printf '%s\037%s\037%s' "--remap-path-prefix=$CARGO_DIR=cargo" \
  "--remap-path-prefix=$SOURCE_DIR=slimllm" "--remap-path-prefix=$BUILD_DIR=target")
if [ "$OS" = linux ]; then
  # NVIDIA's CUDA files may sit in lib/ beside the program (scripts/start-slimllm.sh puts them
  # there). The old-style rpath also covers the files those files need.
  flags=$(printf '%s\037%s' "$flags" '-Clink-arg=-Wl,--disable-new-dtags,-rpath,$ORIGIN/lib')
fi
export CARGO_ENCODED_RUSTFLAGS="$flags"

echo "== cargo build --release"
cargo build --release -p slimllm-cli
# No -i: Git Bash's grep crashes on -i with -F, and a crash must stop the release too.
for private in "$(native "${USERPROFILE:-$HOME}")" "$SOURCE_DIR"; do
  for form in "$private" "${private//\\//}"; do
    found=0
    grep -a -q -F -e "$form" "${TARGET_DIR%/}/release/${EXE}" || found=$?
    if [ "$found" != 1 ]; then
      echo "the program names a folder of this computer (or the check failed, $found): $form" >&2
      exit 1
    fi
  done
done
rm -rf "$OUT"
mkdir -p "$OUT"
cp "${TARGET_DIR%/}/release/${EXE}" "$OUT/"
# The double-click launcher: opens the window without a terminal.
if [ "$OS" = windows ]; then cp "${TARGET_DIR%/}/release/slimllm-app.exe" "$OUT/"; fi
if [ "$OS" = linux ]; then install -m 755 scripts/start-slimllm.sh "$OUT/"; fi
cp config/slimllm.example.toml "$OUT/slimllm.example.toml"
cp README.md "$OUT/README.md"
cp docs/AUDIO.md "$OUT/AUDIO.md"
cp docs/AVATAR.md "$OUT/AVATAR.md"
cp docs/VOICE.md "$OUT/VOICE.md"
cp docs/MCP.md "$OUT/MCP.md"
cp docs/REMOTE.md "$OUT/REMOTE.md"
cp docs/GUI.md "$OUT/GUI.md"
cp docs/CONTEXT.md "$OUT/CONTEXT.md"
cp docs/SEARCH.md "$OUT/SEARCH.md"
cp THIRD_PARTY_MODELS.md "$OUT/THIRD_PARTY_MODELS.md"
cp LICENSE "$OUT/LICENSE.txt"
cp THIRD_PARTY_NOTICES.md "$OUT/THIRD_PARTY_NOTICES.md"

# Licence texts that must travel with the binary: the fonts egui bundles (OFL-1.1,
# Ubuntu Font Licence, MIT for the emoji/icon fonts) and libloading (ISC). See DEPENDENCIES.md.
REGISTRY="${CARGO_HOME:-$HOME/.cargo}/registry/src"
mkdir -p "$OUT/THIRD_PARTY"
cp crates/slimllm-gui/assets/fonts/Inter-LICENSE.txt "$OUT/THIRD_PARTY/fonts-Inter-LICENSE.txt"
cp crates/slimllm-gui/assets/fonts/JetBrainsMono-OFL.txt "$OUT/THIRD_PARTY/fonts-JetBrainsMono-OFL.txt"
# The spelling dictionary built into slimllm (SCOWL); its notice must travel with copies.
cp crates/slimllm-core/dict/README_en_US.txt "$OUT/THIRD_PARTY/dictionary-en_US-SCOWL-README.txt"
# The word list behind the lip sync (CMU); BSD 2-clause, so its notice travels too.
cp crates/slimllm-voice/assets/lips/cmudict-LICENSE.txt "$OUT/THIRD_PARTY/words-CMUdict-LICENSE.txt"
for file in OFL.txt UFL.txt Hack-Regular.txt egui-icons.txt emoji-icon-font-mit-license.txt; do
  src=$(ls "$REGISTRY"/*/epaint_default_fonts-0.37.0/fonts/"$file" 2>/dev/null | head -1)
  [ -n "$src" ] || { echo "missing font licence $file (run cargo fetch)" >&2; exit 1; }
  cp "$src" "$OUT/THIRD_PARTY/fonts-$file"
done
src=$(ls "$REGISTRY"/*/libloading-0.8.9/LICENSE 2>/dev/null | head -1)
[ -n "$src" ] || { echo "missing libloading licence (run cargo fetch)" >&2; exit 1; }
cp "$src" "$OUT/THIRD_PARTY/libloading-LICENSE.txt"
# Windows: slimllm.exe needs NVIDIA's CUDA runtime (cudart64_12.dll) before main runs (its
# speech kernels register with it; crates/slimllm-cli/build.rs). Ship the one from the toolkit
# the program was built with (.cargo/config.toml), so it starts without the toolkit installed.
if [ "$OS" = windows ]; then
  cuda=${CUDA_PATH:-$(sed -n 's/^CUDA_PATH = "\(.*\)"/\1/p' .cargo/config.toml)}
  [ -f "$cuda/bin/cudart64_12.dll" ] || { echo "missing $cuda/bin/cudart64_12.dll" >&2; exit 1; }
  cp "$cuda/bin/cudart64_12.dll" "$OUT/"
  echo "cudart64_12.dll is NVIDIA's CUDA runtime, redistributed under the NVIDIA CUDA Toolkit End User License Agreement: https://docs.nvidia.com/cuda/eula/" \
    > "$OUT/THIRD_PARTY/cudart-NOTICE.txt"
  # vcruntime140.dll from the same compiler, so slimllm.exe always opens and can say what else is
  # missing. msvcp140 is deliberately not shipped (crates/slimllm-core/src/setup/runtime.rs).
  ccbin=$(sed -n 's/^NVCC_CCBIN = "\(.*\)"/\1/p' .cargo/config.toml)
  crt=$(ls "${ccbin%/Tools/MSVC/*}"/Redist/MSVC/*/x64/Microsoft.VC*.CRT/vcruntime140.dll | tail -1)
  cp "$crt" "$OUT/"
  echo "vcruntime140.dll is Microsoft's Visual C++ runtime, redistributed under the Visual Studio redistributable terms." \
    > "$OUT/THIRD_PARTY/vcruntime-NOTICE.txt"
fi

# Ready-made narrator clips the user picked (the open-questions list Q1), each a .wav plus the
# .reference.txt read beside it. The Audio tab copies them into the user's data and lists them
# as narrators (slimllm_audio::builtin::seed_packaged_narrators). Voices/ is private and never
# committed: SLIMLLM_VOICES points at it when it is not ./Voices. Only Windows insists on it.
if [ "$OS" = windows ] || [ -n "${SLIMLLM_VOICES:-}" ]; then
  voices=${SLIMLLM_VOICES:-Voices}
  [ -d "$voices" ] || { echo "voice clips folder not found: $voices (set SLIMLLM_VOICES)" >&2; exit 1; }
  mkdir -p "$OUT/narrators"
  for clip in Man01 Man02 Man03 Man04 Man05 Man06 Woman01 Woman02 Woman03 Woman07 Woman09 \
    Woman10 Woman11 Woman12 Woman13 Woman14 Girl04 Girl06 Girl07 Girl08 Boy05; do
    for file in "$clip.wav" "$clip.reference.txt"; do
      [ -f "$voices/$file" ] || { echo "missing voice clip $voices/$file" >&2; exit 1; }
      cp "$voices/$file" "$OUT/narrators/$file"
    done
  done
fi

# The one avatar people get: Kiana in her IT clothes, without a closet. The program copies her into
# the user's data once (slimllm_core::avatars::add_packaged). Avatars/ is private like Voices/.
if [ "$OS" = windows ] || [ -n "${SLIMLLM_AVATARS:-}" ]; then
  avatars=${SLIMLLM_AVATARS:-Avatars}
  [ -s "$avatars/Kiana.vrm" ] || { echo "missing $avatars/Kiana.vrm (set SLIMLLM_AVATARS)" >&2; exit 1; }
  mkdir -p "$OUT/avatars"
  cp "$avatars/Kiana.vrm" "$avatars/Kiana.personality.txt" "$OUT/avatars/"
fi

if [ "$OS" = macos ]; then
cat > "$OUT/INSTALL.txt" <<NOTE
SlimLLM ${VERSION} for macOS (Apple Silicon)

Unpack ${NAME}.tar.gz and keep the folder together. SlimLLM is a command-line program with a
desktop window; no separate app bundle is included.

To open the desktop app, open Terminal, change to the unpacked folder, and run:

  ./slimllm gui

On first run, choose setup to download the Apple Silicon chat engine and a chat model. Models
and engines are downloads and are not included in this archive. The Images tab can install its
own engine and model. Run ./slimllm doctor to check your setup.

Optional configuration: copy slimllm.example.toml to
~/Library/Application Support/slimllm/slimllm.toml. Audio and Voice need their separate model
files; see AUDIO.md and VOICE.md. The other guides and third-party notices are included here.

NOTE
else
cat > "$OUT/INSTALL.txt" <<NOTE
SlimLLM ${VERSION} (${OS})

Windows: unzip ${NAME}.zip anywhere you like (for example your Documents folder); it makes a
folder named ${NAME} holding the program. Nothing else is installed with it: the chat engine
and models download on first run, and the picture engine and picture model from the Images tab.
The narrators folder holds ready-made voice clips. The Audio tab adds them to its narrators by
itself the first time it runs (they are for Qwen3-TTS Base). The avatars folder holds Kiana, the
character of the Assistant tab; she is copied to your own avatars the first time, and an update
never changes your avatars or their settings.

1. Windows: double-click slimllm-app.exe (or run "${EXE} gui" or "${EXE} setup"). On first run it downloads the chat engine
   (llama.cpp b12069 for NVIDIA cards, about 0.7 GB) and a starter chat model you pick.
   A fresh GUI run asks where engines and models should go; the program folder is suggested,
   or type/browse to another folder. Chats and pictures stay in your AppData folder. Command-line
   setup without this choice uses %LOCALAPPDATA%\slimllm unless [paths] install_dir is configured.
   The engine needs Microsoft's Visual C++ runtime (most PCs have it). If setup says it is
   missing, install https://aka.ms/vs/17/release/vc_redist.x64.exe
   Linux: get llama-server (an NVIDIA CUDA build from
   https://github.com/ggml-org/llama.cpp/releases, tested with b12069).
2. Optional: copy slimllm.example.toml to the config folder as slimllm.toml:
     Windows: %APPDATA%\slimllm\slimllm.toml
     Linux:   ~/.config/slimllm/slimllm.toml
   Set [engine] command (path to llama-server, not needed after setup) and models_dir.
3. Run "${EXE} doctor" and fix anything it marks FAIL.
4. "${EXE} start" runs the engine in the background; "${EXE} tui" opens the chat in the terminal, "${EXE} gui" in a window (GUI.md).
   The OpenAI-compatible API is http://127.0.0.1:8080/v1 by default.
5. MCP (Claude Code and tools for local models): see MCP.md. Remote access: REMOTE.md.
6. Audio needs speech model files and ffmpeg for MP3/M4B export; see AUDIO.md.
7. Images: press Install on the Images tab (or run "${EXE} setup --images"). It downloads the picture
   engine, the picture model and any NVIDIA libraries still missing.

Audio guide: AUDIO.md. Voice guide: VOICE.md (needs the voice model files; scripts/fetch-voice-models.sh in the source).
Audio and Voice model licences and use limits: THIRD_PARTY_MODELS.md.

Linux: run the engine as a systemd user service (~/.config/systemd/user/slimllm.service):

  [Unit]
  Description=SlimLLM (llama-server supervisor)
  After=network-online.target

  [Service]
  ExecStart=%h/.local/bin/slimllm serve
  Restart=on-failure

  [Install]
  WantedBy=default.target

then: systemctl --user daemon-reload && systemctl --user enable --now slimllm

Licences: SlimLLM uses open-source Rust crates under permissive licences (see
DEPENDENCIES.md in the source). One, option-ext 0.2.0, is MPL-2.0; its source is at
https://crates.io/crates/option-ext/0.2.0. The desktop app bundles fonts (SIL Open Font
License, Ubuntu Font Licence, MIT) and uses libloading (ISC); their licence texts are in
THIRD_PARTY/.
NOTE
fi

if [ "$OS" = linux ]; then
  {
    printf 'START HERE (Linux): run ./start-slimllm.sh in this folder. The first time, it offers to\n'
    printf 'download the NVIDIA CUDA 12 files the program needs (about 600 MB). You need an NVIDIA\n'
    printf 'graphics card and its driver.\n\n'
    cat "$OUT/INSTALL.txt"
  } > "$OUT/INSTALL.new" && mv "$OUT/INSTALL.new" "$OUT/INSTALL.txt"
fi

if [ "$OS" = windows ]; then
  # A zip Windows Explorer opens. Zip without zip64 tops out at 4 GiB, and some unzip tools
  # fail at 2 GiB, so no single file may reach 2 GiB.
  big=$(find "$OUT" -type f -size +2147483647c)
  [ -z "$big" ] || { echo "file of 2 GiB or more, cannot ship in the zip: $big" >&2; exit 1; }
  ARCHIVE="dist/${NAME}.zip"
  rm -f "$ARCHIVE" "$ARCHIVE.sha256"
  wintar="${SYSTEMROOT:-C:/Windows}/System32/tar.exe"  # bsdtar; Git Bash's GNU tar has no zip
  if [ -x "$(cygpath -u "$wintar")" ]; then
    (cd dist && "$(cygpath -u "$wintar")" -a -cf "${NAME}.zip" "$NAME")
  else
    powershell -NoProfile -Command "Compress-Archive -Path '$(cygpath -w "$OUT")' -DestinationPath '$(cygpath -w "$ARCHIVE")'"
  fi
  [ -f "$ARCHIVE" ] || { echo "zip was not written: $ARCHIVE" >&2; exit 1; }
  big=$(find "$ARCHIVE" -size +2147483647c)
  [ -z "$big" ] || { echo "the zip is 2 GiB or more: $ARCHIVE" >&2; exit 1; }
  # "<hash>  <file>" (Git Bash's sha256sum would write "*<file>").
  hash=$(sha256sum < "$ARCHIVE" | cut -d' ' -f1)
  printf '%s  %s\n' "$hash" "${NAME}.zip" > "$ARCHIVE.sha256"
  echo "SHA-256: $(cat "$ARCHIVE.sha256")"
else
  ARCHIVE="dist/${NAME}.tar.gz"
  tar -czf "$ARCHIVE" -C dist "$NAME"
fi
if [ "$OS" = linux ]; then
  # What "Update and restart" downloads: only the program files (crates/slimllm-core/src/updates.rs).
  rm -f "dist/${NAME}-update.zip"
  (cd "$OUT" && zip -q -X "../${NAME}-update.zip" slimllm start-slimllm.sh)
fi
echo "== installed size (MB)"
du -sm "$OUT" "$OUT/THIRD_PARTY" 2>/dev/null || true
{
  for d in "$OUT" "$OUT/THIRD_PARTY"; do
    [ -d "$d" ] && find "$d" -maxdepth 1 -type f -exec basename {} \;
  done | sort | uniq -d | while read -r dup; do echo "shared: $dup"; done
} || true
echo "Release folder: $OUT"
echo "Archive: $ARCHIVE"
