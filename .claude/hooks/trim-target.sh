#!/usr/bin/env bash
# SessionStart hook: keeps target/ under a size budget. It runs at session start, so it
# never lands in the middle of a build. Budget: $TARGET_LIMIT_MB, default 10240.
#
# Gentlest first, stopping as soon as target/ is under the budget:
#   1. cargo sweep --installed   artifacts of toolchains no longer installed
#   2. cargo sweep --time 14     artifacts unused for 14 days
#   3. cargo sweep --maxsize     oldest artifacts, down to 80% of the budget
#   4. cargo clean               last resort, only when target/ is inside this repo: a shared
#                                target-dir also holds other projects' builds
# Steps 1-3 need cargo-sweep (`cargo install cargo-sweep`). Always exits 0: a failed trim
# must not block the session. What it prints is shown to Claude.

cd "${CLAUDE_PROJECT_DIR:-$(dirname "$0")/../..}" || exit 0
# Ask cargo: CARGO_TARGET_DIR or `build.target-dir` can put target/ somewhere else.
target=$(cargo metadata --no-deps --offline --format-version 1 2>/dev/null |
  sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p' | sed 's/\\\\/\//g')
target=${target:-target}
[ -d "$target" ] || exit 0
case "$(cd "$target" && pwd -P)/" in "$(pwd -P)"/*) shared= ;; *) shared=1 ;; esac
limit=${TARGET_LIMIT_MB:-10240}
size_mb() { du -sm "$target" 2>/dev/null | cut -f1; }

before=$(size_mb)
[ "${before:-0}" -le "$limit" ] && exit 0

size=$before
steps=()
if command -v cargo-sweep >/dev/null 2>&1; then
  for args in "--installed" "--time 14" "--maxsize $((limit * 8 / 10))MB"; do
    [ "$size" -le "$limit" ] && break
    # shellcheck disable=SC2086
    cargo sweep $args . >/dev/null 2>&1
    size=$(size_mb)
    steps+=("cargo sweep $args")
  done
fi
if [ "$size" -gt "$limit" ] && [ -z "$shared" ]; then
  cargo clean >/dev/null 2>&1
  size=$(size_mb); size=${size:-0}
  steps+=("cargo clean")
fi

if [ ${#steps[@]} -eq 0 ]; then
  echo "$target is shared and holds ${before} MB, over the ${limit} MB budget, but cargo-sweep is not installed: nothing trimmed. Run: cargo install cargo-sweep"
  exit 0
fi
joined=$(printf '%s, then ' "${steps[@]}"); joined=${joined%, then }
echo "$target was ${before} MB, over the ${limit} MB budget: ran ${joined}; now ${size} MB. The next build may take longer."
exit 0
