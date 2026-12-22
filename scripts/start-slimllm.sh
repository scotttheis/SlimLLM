#!/usr/bin/env bash
# Opens SlimLLM on Linux. The program needs a few NVIDIA CUDA 12 files that the graphics driver
# does not include. If this computer lacks them, this script asks once, downloads them from
# NVIDIA into lib/ beside the program and checks them. Arguments go to slimllm (default: gui).
set -euo pipefail
cd "$(dirname "$(readlink -f "${BASH_SOURCE[0]}")")"

missing() { ldd ./slimllm | awk '/not found/ { print $1 }'; }

if missing | grep -q '^libcuda\.so'; then
  echo "SlimLLM needs an NVIDIA graphics card and NVIDIA's driver. The driver was not found." >&2
  exit 1
fi

if [ -n "$(missing)" ]; then
  echo "SlimLLM needs NVIDIA's CUDA 12 files, about 600 MB, from developer.download.nvidia.com."
  echo "They go into $PWD/lib. NVIDIA's terms: https://docs.nvidia.com/cuda/eula/"
  read -r -p "Download them now? [y/N] " answer
  case "$answer" in [yY]*) ;; *) echo "Nothing was downloaded."; exit 1 ;; esac
  site=https://developer.download.nvidia.com/compute/cuda/redist
  work=$(mktemp -d "$PWD/download.XXXXXX")
  trap 'rm -rf "$work"' EXIT
  mkdir -p lib
  while read -r path sha256; do
    file="$work/$(basename "$path")"
    curl -fL --retry 3 --progress-bar -o "$file" "$site/$path"
    echo "$sha256  $file" | sha256sum -c --quiet
    mkdir "$work/files"
    tar -xJf "$file" -C "$work/files" --strip-components=1
    cp -P "$work"/files/lib/*.so* lib/
    mkdir -p lib/licences
    cp "$work/files/LICENSE" "lib/licences/$(basename "$path" .tar.xz).txt"
    rm -rf "$work/files" "$file"
  done <<'LIST'
cuda_cudart/linux-x86_64/cuda_cudart-linux-x86_64-12.6.77-archive.tar.xz f74689258a60fd9c5bdfa7679458527a55e22442691ba678dcfaeffbf4391ef9
libcurand/linux-x86_64/libcurand-linux-x86_64-10.3.7.77-archive.tar.xz 981339cc86d7b8779e9a3c17e72d8c5e1a8a2d06c24db692eecabed8e746a3c7
libcublas/linux-x86_64/libcublas-linux-x86_64-12.6.4.1-archive.tar.xz ec682bac6387f9cdfd0c20b25a16cd6ed0b8b3b7ff42be9eaeb41828e3a72572
LIST
  rm -rf "$work"
  if [ -n "$(missing)" ]; then
    echo "These files are still missing; install them with your package manager:" >&2
    missing >&2
    exit 1
  fi
fi

if [ $# -eq 0 ]; then set -- gui; fi
exec ./slimllm "$@"
