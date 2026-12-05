#!/usr/bin/env bash
# Local test of rebuild.sh and rollback.sh: no Pi, no systemd, no network, no npm.
#
#   bash dashboard/mobile/pi/test-rebuild.sh
#
# It makes, in a temporary folder (under $TMPDIR), an `origin` clone of this repository's HEAD
# (depth 1, branch renamed main) and a Mobile Dashboard home whose repo/ is a clone of that origin,
# then runs rebuild.sh with LITERARTHUR_MOBILE_BUILD set to a stub that writes
# dist-mobile/index.html holding the commit (or fails), committing to origin between runs:
#
#   1. first run builds and points current at releases/<A>
#   2. a second run with no new commit builds nothing
#   3. a commit outside dashboard/web/ is fast-forwarded but not built
#   4. a commit under dashboard/web/ builds releases/<B> and swaps current to it; previous = A
#   5. a failing build exits non-zero, leaves current on B and no releases/<C>
#   6. a build that succeeds but writes no index.html is refused the same way
#   7. after a fixed build (releases/<C>), --force rebuilds the same commit as releases/<C>-2;
#      with KEEP=2 the older releases are pruned and current and previous kept
#   8. a run while the lock is held does nothing
#   9. rollback.sh points current back at previous, a second rollback.sh undoes it, and a
#      missing release or extra arguments are refused
#  10. rollback.sh refuses to swap while the lock is held
#  11. a commit under crates/ (the Rust of the wasm read core) builds a new release, and the build
#      runs with $CARGO_HOME/bin first on PATH (where pi-setup.sh puts cargo and wasm-bindgen)
#  12. the wasm toolchain wiring, read from the working tree: pi-setup.sh parses (bash -n) and its
#      default wasm-bindgen version equals the crate's pin in crates/wasm/Cargo.toml, and
#      build:mobile (the default build) runs build:wasm first
#
# Symlinks: where `ln -s` makes real links (Linux, macOS, Git Bash with Windows symlink rights),
# the test runs rebuild.sh as on the Pi (`ln -sfn` + `mv -T`). Where it cannot (Git Bash without
# Developer Mode copies or refuses), it runs it with LITERARTHUR_MOBILE_LINK=pointer: the same
# swap, prune and failure logic over a `current` file renamed into place, so the symlink calls
# themselves are not exercised there. The lock is tested with flock where present, else with
# rebuild.sh's lock-folder fallback. To run the symlink and flock paths from Windows, copy the
# scripts into WSL and point LITERARTHUR_TEST_REPO at a plain (non-worktree) clone, e.g.
#   LITERARTHUR_TEST_REPO=/mnt/c/<path>/LiterArthur bash /tmp/pi/test-rebuild.sh
#
# Not covered: npm ci / the real build:mobile and build:wasm (tested by the web tests), git fetch
# over SSH and the deploy key, systemd units and timer, `tailscale serve` following the swapped
# link, pi-setup.sh's installs (rustup, the wasm32 target, wasm-bindgen-cli: checked with bash -n
# and the pin check only), and concurrent readers during the rename.
set -euo pipefail

HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# LITERARTHUR_TEST_REPO: the repository to clone as origin (default: the one holding this script).
ROOT=${LITERARTHUR_TEST_REPO:-$(git -C "$HERE" rev-parse --show-toplevel)}
TMP=$(mktemp -d "${TMPDIR:-/tmp}/literarthur-rebuild-test.XXXXXX")
cleanup() { if [ "${KEEP_TMP:-}" = 1 ]; then echo "kept $TMP"; else rm -rf "$TMP"; fi; }
trap cleanup EXIT

pass=0
ok() { pass=$((pass + 1)); printf 'ok %d - %s\n' "$pass" "$*"; }
fail() { printf 'FAIL - %s\n' "$*" >&2; exit 1; }

# --- link mode ----------------------------------------------------------------------------------
mkdir "$TMP/probe" "$TMP/probe/a"
export MSYS=${MSYS:-winsymlinks:nativestrict}
if ln -s a "$TMP/probe/l" 2>/dev/null && [ -L "$TMP/probe/l" ]; then
  export LITERARTHUR_MOBILE_LINK=symlink
  echo "# link mode: symlink (as on the Pi)"
else
  export LITERARTHUR_MOBILE_LINK=pointer
  echo "# link mode: pointer (this system makes no symlinks; ln -sfn/mv -T not exercised)"
fi
rm -rf "$TMP/probe"

# --- repositories -------------------------------------------------------------------------------
G="git -c user.name=test -c user.email=test@example.invalid -c commit.gpgsign=false"
# core.longpaths: some paper paths exceed MAX_PATH under a temp folder on Windows (no effect elsewhere).
git clone --quiet --config core.longpaths=true --no-local --depth 1 "file://$ROOT" "$TMP/origin"
git -C "$TMP/origin" checkout --quiet -B main
export LITERARTHUR_MOBILE_HOME=$TMP/home
mkdir -p "$LITERARTHUR_MOBILE_HOME"
git clone --quiet --config core.longpaths=true --branch main "$TMP/origin" "$LITERARTHUR_MOBILE_HOME/repo"

commit() { # commit <path> <message>: change a file in origin and commit it
  mkdir -p "$TMP/origin/$(dirname "$1")"
  date +%s%N >>"$TMP/origin/$1"
  $G -C "$TMP/origin" add "$1"
  $G -C "$TMP/origin" commit --quiet -m "$2"
  git -C "$TMP/origin" rev-parse HEAD
}

H=$LITERARTHUR_MOBILE_HOME
GOOD='mkdir -p dist-mobile && printf "%s\n" "$LITERARTHUR_MOBILE_SHA" > dist-mobile/index.html'
BAD='mkdir -p dist-mobile && echo half > dist-mobile/partial && exit 3'
EMPTY='mkdir -p dist-mobile && echo nothing > dist-mobile/other.txt'

current() {
  if [ "$LITERARTHUR_MOBILE_LINK" = symlink ]; then readlink "$H/current"; else cat "$H/current"; fi
}
served() { cat "$H/$(current)/index.html"; }
rebuild() { LITERARTHUR_MOBILE_BUILD=$1 bash "$HERE/rebuild.sh" "${@:2}"; }
releases() { ls -1 "$H/releases" | sort | tr '\n' ' '; }

# 1. first run
A=$(git -C "$TMP/origin" rev-parse HEAD)
rebuild "$GOOD" >"$TMP/out" 2>&1 || { cat "$TMP/out"; fail "first build exited non-zero"; }
[ "$(current)" = "releases/$A" ] || fail "current is '$(current)', expected releases/$A"
[ "$(served)" = "$A" ] || fail "served index.html is '$(served)'"
[ "$(cat "$H/last-built")" = "$A" ] || fail "last-built not $A"
ok "first build: current -> releases/${A:0:12}"

# 2. nothing new
rebuild "$BAD" >"$TMP/out" 2>&1 || { cat "$TMP/out"; fail "no-change run exited non-zero"; }
grep -q 'nothing to do' "$TMP/out" || { cat "$TMP/out"; fail "no-change run did not skip"; }
[ "$(current)" = "releases/$A" ] || fail "no-change run moved current"
ok "no new commit: nothing built"

# 3. change outside dashboard/web/
X=$(commit notes/rebuild-test.md "outside the app")
rebuild "$BAD" >"$TMP/out" 2>&1 || { cat "$TMP/out"; fail "outside-change run exited non-zero"; }
grep -q 'no change under dashboard/web/' "$TMP/out" || { cat "$TMP/out"; fail "outside change was built"; }
[ "$(git -C "$H/repo" rev-parse HEAD)" = "$X" ] || fail "repo not fast-forwarded to $X"
[ "$(current)" = "releases/$A" ] || fail "outside change moved current"
ok "commit outside dashboard/web/: fast-forwarded, not built"

# 4. change under dashboard/web/
B=$(commit dashboard/web/rebuild-test.txt "app change")
rebuild "$GOOD" >"$TMP/out" 2>&1 || { cat "$TMP/out"; fail "app-change build exited non-zero"; }
[ "$(current)" = "releases/$B" ] || fail "current is '$(current)', expected releases/$B"
[ "$(served)" = "$B" ] || fail "served index.html is '$(served)', expected $B"
[ "$(cat "$H/previous")" = "releases/$A" ] || fail "previous is not releases/$A"
[ -d "$H/releases/$A" ] || fail "previous release removed"
ok "successful build swapped current: releases/${A:0:12} -> releases/${B:0:12}, previous kept"

# 5. failing build
C=$(commit dashboard/web/rebuild-test.txt "broken app change")
if rebuild "$BAD" >"$TMP/out" 2>&1; then cat "$TMP/out"; fail "failing build exited 0"; fi
grep -q 'build failed' "$TMP/out" || { cat "$TMP/out"; fail "no 'build failed' message"; }
[ "$(current)" = "releases/$B" ] || fail "failing build moved current to '$(current)'"
[ "$(served)" = "$B" ] || fail "failing build changed the served app"
[ ! -e "$H/releases/$C" ] || fail "failing build left releases/$C"
[ ! -e "$H/repo/dashboard/web/dist-mobile" ] || fail "failing build left dist-mobile/"
[ "$(cat "$H/last-built")" = "$B" ] || fail "failing build changed last-built"
ok "failing build exited non-zero and left current on releases/${B:0:12}"

# 6. build without index.html
if rebuild "$EMPTY" >"$TMP/out" 2>&1; then cat "$TMP/out"; fail "build without index.html exited 0"; fi
[ "$(current)" = "releases/$B" ] || fail "build without index.html moved current"
[ ! -e "$H/releases/$C" ] || fail "build without index.html left releases/$C"
ok "build that wrote no index.html refused, current unchanged"

# 7. fixed build, then --force twice with KEEP=2: prune keeps current and previous
rebuild "$GOOD" >"$TMP/out" 2>&1 || { cat "$TMP/out"; fail "fixed build exited non-zero"; }
[ "$(current)" = "releases/$C" ] || fail "fixed build: current is '$(current)'"
LITERARTHUR_MOBILE_KEEP=2 rebuild "$GOOD" --force >"$TMP/out" 2>&1 || { cat "$TMP/out"; fail "--force exited non-zero"; }
[ "$(current)" = "releases/$C-2" ] || fail "--force: current is '$(current)', expected releases/$C-2"
[ "$(cat "$H/previous")" = "releases/$C" ] || fail "--force: previous is not releases/$C"
[ "$(releases)" = "$(printf '%s\n' "$C" "$C-2" | sort | tr '\n' ' ')" ] || fail "after prune releases are: $(releases)"
ok "--force rebuilt the same commit as releases/${C:0:12}-2; KEEP=2 pruned to current + previous"

# 8. lock held
before=$(current)
if command -v flock >/dev/null 2>&1; then
  exec 8>"$H/rebuild.lock"; flock -n 8 || fail "cannot take the test lock"
  rebuild "$GOOD" --force >"$TMP/out" 2>&1 || { cat "$TMP/out"; fail "locked run exited non-zero"; }
  exec 8>&-
  how=flock
else
  mkdir "$H/rebuild.lock.d"
  rebuild "$GOOD" --force >"$TMP/out" 2>&1 || { cat "$TMP/out"; fail "locked run exited non-zero"; }
  rmdir "$H/rebuild.lock.d"
  how="lock folder"
fi
grep -q 'another run holds' "$TMP/out" || { cat "$TMP/out"; fail "locked run did not stop"; }
[ "$(current)" = "$before" ] || fail "locked run moved current"
ok "run while the lock is held ($how) did nothing"

# 9. rollback and undo
bash "$HERE/rollback.sh" >"$TMP/out" 2>&1 || { cat "$TMP/out"; fail "rollback exited non-zero"; }
[ "$(current)" = "releases/$C" ] || fail "rollback: current is '$(current)', expected releases/$C"
bash "$HERE/rollback.sh" >"$TMP/out" 2>&1 || { cat "$TMP/out"; fail "second rollback exited non-zero"; }
[ "$(current)" = "releases/$C-2" ] || fail "second rollback: current is '$(current)'"
if bash "$HERE/rollback.sh" no-such-release >"$TMP/out" 2>&1; then fail "rollback to a missing release exited 0"; fi
[ "$(current)" = "releases/$C-2" ] || fail "failed rollback moved current"
if bash "$HERE/rollback.sh" "$C" extra >"$TMP/out" 2>&1; then fail "rollback with two arguments exited 0"; fi
grep -q 'too many arguments' "$TMP/out" || { cat "$TMP/out"; fail "rollback with two arguments: no message"; }
[ "$(current)" = "releases/$C-2" ] || fail "rollback with two arguments moved current"
ok "rollback.sh went back to the previous release, a second rollback undid it, bad arguments refused"

# 10. rollback while the lock is held
if command -v flock >/dev/null 2>&1; then
  exec 8>"$H/rebuild.lock"; flock -n 8 || fail "cannot take the test lock"
  if bash "$HERE/rollback.sh" >"$TMP/out" 2>&1; then fail "rollback under the lock exited 0"; fi
  exec 8>&-
else
  mkdir "$H/rebuild.lock.d"
  if bash "$HERE/rollback.sh" >"$TMP/out" 2>&1; then fail "rollback under the lock exited 0"; fi
  rmdir "$H/rebuild.lock.d"
fi
grep -q 'a rebuild is running' "$TMP/out" || { cat "$TMP/out"; fail "rollback under the lock: no message"; }
[ "$(current)" = "releases/$C-2" ] || fail "rollback under the lock moved current"
ok "rollback.sh refused to swap while the lock is held ($how)"

# 11. change under crates/: rebuilt, with $CARGO_HOME/bin first on PATH
export CARGO_HOME=$TMP/cargo
mkdir -p "$CARGO_HOME/bin"
printf '#!/bin/sh\necho fake\n' >"$CARGO_HOME/bin/literarthur-fake-tool"
chmod +x "$CARGO_HOME/bin/literarthur-fake-tool"
TOOL='mkdir -p dist-mobile && printf "%s\n" "$LITERARTHUR_MOBILE_SHA" > dist-mobile/index.html && command -v literarthur-fake-tool > dist-mobile/tool.txt'
D=$(commit crates/rebuild-test.txt "wasm core change")
rebuild "$TOOL" >"$TMP/out" 2>&1 || { cat "$TMP/out"; fail "crates/ change build exited non-zero"; }
[ "$(current)" = "releases/$D" ] || { cat "$TMP/out"; fail "crates/ change: current is '$(current)', expected releases/$D"; }
[ "$(served)" = "$D" ] || fail "crates/ change: served index.html is '$(served)'"
[ "$(cat "$H/$(current)/tool.txt")" = "$CARGO_HOME/bin/literarthur-fake-tool" ] \
  || fail "the build did not find \$CARGO_HOME/bin first on PATH: '$(cat "$H/$(current)/tool.txt")'"
ok "commit under crates/ rebuilt releases/${D:0:12}, with \$CARGO_HOME/bin first on PATH"

# 12. wasm toolchain wiring (working tree)
TREE=$(cd "$HERE/../../.." && pwd)
bash -n "$HERE/pi-setup.sh" || fail "pi-setup.sh does not parse"
pin=$(sed -n 's/^wasm-bindgen *= *"=\([0-9][0-9.]*\)".*/\1/p' "$TREE/crates/wasm/Cargo.toml")
default=$(sed -n 's/^WASM_BINDGEN_DEFAULT=//p' "$HERE/pi-setup.sh")
[ -n "$pin" ] || fail "crates/wasm/Cargo.toml has no exact wasm-bindgen pin"
[ "$default" = "$pin" ] || fail "pi-setup.sh WASM_BINDGEN_DEFAULT=$default, crates/wasm pins $pin"
grep -q '"build:mobile": "npm run build:wasm && ' "$TREE/dashboard/web/package.json" \
  || fail "build:mobile does not run build:wasm first"
ok "pi-setup.sh parses and installs wasm-bindgen-cli $pin (the crate's pin); build:mobile runs build:wasm first"


echo "# all $pass checks passed: a successful build swapped current, a failing build left it on the previous release"
