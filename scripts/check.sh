#!/usr/bin/env bash
# Quality checks. Fast by default; audit and deny run with --full or when
# Cargo.lock / deny.toml differ from HEAD (dependency changes).
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

# Some bash installs ship their own cargo without rustfmt; prefer the rustup toolchain.
if ! cargo fmt --version >/dev/null 2>&1; then
  for dir in "${HOME:-}/.cargo/bin" "${USERPROFILE:-}/.cargo/bin"; do
    if [ -x "$dir/cargo" ] || [ -x "$dir/cargo.exe" ]; then PATH="$dir:$PATH"; break; fi
  done
fi

FULL=0
if [ "${1:-}" = "--full" ]; then FULL=1; fi

echo "== fmt =="
cargo fmt --all -- --check
echo "== clippy =="
cargo clippy --workspace --all-targets -- -D warnings
echo "== nextest =="
# The Windows sandbox denies CreateSpellChecker; omit only its API integration test.
CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-1}" \
NEXTEST_TEST_THREADS="${NEXTEST_TEST_THREADS:-2}" \
cargo nextest run --workspace ${CHECK_NEXTEST_ARGS:-}
echo "== doc test =="
cargo test --workspace --doc

# Checked after the builds above, because cargo updates Cargo.lock while building.
if ! git diff --quiet HEAD -- Cargo.lock deny.toml 2>/dev/null; then FULL=1; fi

if [ "$FULL" -eq 1 ]; then
  echo "== audit =="
  if [ "${CHECK_OFFLINE:-0}" = "1" ]; then
    cargo audit --no-fetch
  else
    cargo audit
  fi
  echo "== deny =="
  deny_args=()
  if [ -n "${CARGO_DENY_CONFIG:-}" ]; then
    deny_args+=(--config "$CARGO_DENY_CONFIG")
  fi
  if [ "${CHECK_OFFLINE:-0}" = "1" ]; then
    deny_args+=(--offline)
  fi
  cargo deny "${deny_args[@]}" check
  echo "ALL CHECKS PASSED (full)"
else
  echo "ALL CHECKS PASSED (fast; audit/deny skipped, no dependency changes)"
fi
