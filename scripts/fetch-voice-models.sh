#!/usr/bin/env bash
# Download the Voice models listed in crates/slimllm-voice/voice_models.toml (task 8.19).
#
#   scripts/fetch-voice-models.sh [--dir <models dir>] [--with-cloning]
#
# - Default folder: $SLIMLLM_VOICE_MODELS, else C:/Models/Voice.
# - Uses only curl and sha256sum. Every file is downloaded to a .part file, checked against its
#   pinned SHA-256, and only then renamed; a file that is already present with the right hash is
#   not downloaded again. A second run prints "all present, hashes OK".
# - --with-cloning also fetches the gated cloning weights (only `slimllm voice prepare` needs
#   them). It reads HF_TOKEN from the environment; the token is passed to curl through stdin so it
#   never appears in a process list, a log or a file. Nothing here stores or prints it.
# - Files marked `source_in_repo` are copied from this repository.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

dir="${SLIMLLM_VOICE_MODELS:-C:/Models/Voice}"
with_cloning=0
while [ $# -gt 0 ]; do
  case "$1" in
    --dir) dir="$2"; shift 2 ;;
    --with-cloning) with_cloning=1; shift ;;
    -h|--help) sed -n 2,14p "$0"; exit 0 ;;
    *) echo "unknown option: $1" >&2; exit 2 ;;
  esac
done

manifest=crates/slimllm-voice/voice_models.toml
[ -f "$manifest" ] || { echo "missing $manifest" >&2; exit 1; }

field() { sed -n "s/.*[ {]$1 = \"\([^\"]*\)\".*/\1/p" <<<"$2" | head -n1; }

mkdir -p "$dir"
downloaded=0 present=0 skipped=0 failed=0
mdir="" gated=false

while IFS= read -r line; do
  case "$line" in
    "[[model]]") mdir=""; gated=false ;;
    dir\ =*) mdir=$(sed -n 's/^dir = "\(.*\)"/\1/p' <<<"$line") ;;
    gated\ =*) gated=$(sed -n 's/^gated = \(.*\)/\1/p' <<<"$line") ;;
    \ \ \{\ path\ =*)
      path=$(field path "$line"); sha=$(field sha256 "$line")
      url=$(field url "$line"); local_src=$(field source_in_repo "$line")
      target="$dir/$mdir/$path"
      if [ "$gated" = true ] && [ "$with_cloning" -eq 0 ]; then skipped=$((skipped+1)); continue; fi
      if [ -z "$sha" ]; then
        echo "NOT PINNED: $mdir/$path has no SHA-256 yet (see the manifest status); skipping" >&2
        skipped=$((skipped+1)); continue
      fi
      if [ -f "$target" ] && [ "$(sha256sum "$target" | cut -d' ' -f1)" = "$sha" ]; then
        present=$((present+1)); continue
      fi
      mkdir -p "$(dirname "$target")"
      echo "fetching $mdir/$path"
      if [ -n "$local_src" ]; then
        cp "$local_src" "$target.part"
      elif [ "$gated" = true ]; then
        [ -n "${HF_TOKEN:-}" ] || { echo "HF_TOKEN is not set; cannot fetch $mdir/$path" >&2; failed=$((failed+1)); continue; }
        printf 'header = "Authorization: Bearer %s"\n' "$HF_TOKEN" |
          curl -sSL --fail --config - -o "$target.part" "$url" || { rm -f "$target.part"; failed=$((failed+1)); continue; }
      else
        curl -sSL --fail -o "$target.part" "$url" || { rm -f "$target.part"; failed=$((failed+1)); continue; }
      fi
      got=$(sha256sum "$target.part" | cut -d' ' -f1)
      if [ "$got" != "$sha" ]; then
        echo "HASH MISMATCH for $mdir/$path (expected $sha, got $got); file removed" >&2
        rm -f "$target.part"; failed=$((failed+1)); continue
      fi
      mv "$target.part" "$target"; downloaded=$((downloaded+1))
      ;;
  esac
done < "$manifest"

if [ "$failed" -gt 0 ]; then echo "$failed file(s) failed" >&2; exit 1; fi
if [ "$downloaded" -eq 0 ]; then
  echo "all present, hashes OK ($present files, $skipped skipped)"
else
  echo "done: $downloaded downloaded, $present already present, $skipped skipped"
fi
