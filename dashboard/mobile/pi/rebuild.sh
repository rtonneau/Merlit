#!/usr/bin/env bash
# Rebuild the Mobile Dashboard on the Pi from `main` and swap the served folder.
#
# Run by literarthur-mobile.service (every 15 minutes, from literarthur-mobile.timer); its
# output goes to the journal (`journalctl -u literarthur-mobile`). By hand:
#
#   rebuild.sh            fetch, fast-forward main, build only when the app's sources changed:
#                         dashboard/web/, or the Rust of its wasm read core (crates/, Cargo.toml,
#                         Cargo.lock)
#   rebuild.sh --force    build even when nothing changed
#
# Layout under LITERARTHUR_MOBILE_HOME (default ~/literarthur-mobile, set by pi-setup.sh):
#
#   repo/                 the clone of LiterArthur (branch main), fast-forwarded here
#   releases/<sha>/       one built app per commit (`<sha>-2`, ... when the same commit is rebuilt)
#   current -> releases/<sha>    the served folder (`tailscale serve --bg <home>/current`)
#   previous              the release `current` pointed at before the last swap (rollback.sh)
#   last-built            the commit of the last successful build
#   rebuild.lock          the lock against overlapping runs
#
# A release is built in repo/dashboard/web (its `dist-mobile/`, removed first), moved into
# releases/, and only then `current` is switched to it, atomically: a new link is made next to it
# and renamed over it (`ln -sfn` + `mv -T`). The link is relative (`releases/<sha>`): tailscale
# serve opens the served path through an os.Root of its parent folder, which follows relative
# links that stay inside it and refuses absolute ones. A failed build removes its output, leaves
# `current`, `previous` and `last-built` as they were and exits non-zero. After a swap, releases
# older than the newest LITERARTHUR_MOBILE_KEEP are pruned; `current` and `previous` are never pruned.
#
# Environment (all optional):
#   LITERARTHUR_MOBILE_HOME    the folder above (default ~/literarthur-mobile)
#   LITERARTHUR_MOBILE_BRANCH  the branch to follow (default main)
#   LITERARTHUR_MOBILE_BUILD   the build command, run by bash in repo/dashboard/web; it must write
#                              dist-mobile/index.html (default: npm ci && npm run build:mobile, which
#                              runs build:wasm first: cargo and wasm-bindgen from pi-setup.sh step 6)
#   CARGO_HOME                 where rustup put cargo (default ~/.cargo); its bin/ is put first on
#                              PATH, since the service's PATH has only the system folders
#   LITERARTHUR_MOBILE_KEEP    how many releases to keep (default 3, at least 2)
#   LITERARTHUR_MOBILE_LINK    `symlink` (default) or `pointer`: for test-rebuild.sh on systems
#                              without symlinks, `current` is then a file holding the release path,
#                              replaced by the same write-then-rename. Never use `pointer` on the Pi.
set -euo pipefail

APP_HOME=${LITERARTHUR_MOBILE_HOME:-$HOME/literarthur-mobile}
BRANCH=${LITERARTHUR_MOBILE_BRANCH:-main}
BUILD=${LITERARTHUR_MOBILE_BUILD:-npm ci && npm run build:mobile}
KEEP=${LITERARTHUR_MOBILE_KEEP:-3}
LINK=${LITERARTHUR_MOBILE_LINK:-symlink}
APP_DIR=dashboard/web
OUT=dist-mobile
# What the app is built from: a commit touching none of these is not rebuilt.
SOURCES=("$APP_DIR" crates Cargo.toml Cargo.lock)
export PATH=${CARGO_HOME:-$HOME/.cargo}/bin:$PATH

REPO=$APP_HOME/repo
RELEASES=$APP_HOME/releases
CURRENT=$APP_HOME/current
PREVIOUS=$APP_HOME/previous
LAST=$APP_HOME/last-built
LOCK=$APP_HOME/rebuild.lock

log() { printf 'rebuild: %s\n' "$*"; }
die() { printf 'rebuild: error: %s\n' "$*" >&2; exit 1; }

force=0
for arg in "$@"; do
  case $arg in
    --force) force=1 ;;
    -h|--help) sed -n '2,14p' "$0"; exit 0 ;;
    *) die "unknown argument: $arg (expected --force)" ;;
  esac
done

case $KEEP in ''|*[!0-9]*) die "LITERARTHUR_MOBILE_KEEP must be a number, got '$KEEP'" ;; esac
[ "$KEEP" -ge 2 ] || KEEP=2
case $LINK in symlink|pointer) ;; *) die "LITERARTHUR_MOBILE_LINK must be symlink or pointer, got '$LINK'" ;; esac
[ -d "$REPO/.git" ] || die "no clone at $REPO (run pi-setup.sh first)"
mkdir -p "$RELEASES"

# --- lock: one run at a time (flock where available, else a lock folder) -----------------------
if command -v flock >/dev/null 2>&1; then
  exec 9>"$LOCK"
  if ! flock -n 9; then log "another run holds $LOCK; nothing to do"; exit 0; fi
else
  # Fallback for systems without flock (Git Bash in test-rebuild.sh). A run killed with SIGKILL
  # leaves the folder behind; remove $LOCK.d by hand then.
  if ! mkdir "$LOCK.d" 2>/dev/null; then log "another run holds $LOCK.d; nothing to do"; exit 0; fi
  trap 'rmdir "$LOCK.d" 2>/dev/null || true' EXIT
fi

# --- the served-folder link ---------------------------------------------------------------------
# read_current: the release `current` points at (`releases/<name>`), or nothing when there is none.
read_current() {
  if [ "$LINK" = symlink ]; then
    if [ -L "$CURRENT" ]; then readlink "$CURRENT"; fi
  elif [ -f "$CURRENT" ]; then
    cat "$CURRENT"
  fi
}

# point_current <releases/name>: make `current` point there in one rename.
point_current() {
  local tmp="$APP_HOME/.current.tmp.$$"
  rm -rf "$tmp"
  if [ "$LINK" = symlink ]; then
    ln -sfn "$1" "$tmp"
    mv -Tf "$tmp" "$CURRENT"
  else
    printf '%s\n' "$1" >"$tmp"
    mv -f "$tmp" "$CURRENT"
  fi
}

# --- fetch and fast-forward ---------------------------------------------------------------------
git -C "$REPO" fetch --quiet origin "$BRANCH" || die "git fetch origin $BRANCH failed"
if [ "$(git -C "$REPO" rev-parse --abbrev-ref HEAD)" != "$BRANCH" ]; then
  git -C "$REPO" checkout --quiet "$BRANCH" || die "cannot check out $BRANCH in $REPO"
fi
git -C "$REPO" merge --ff-only --quiet FETCH_HEAD \
  || die "$BRANCH cannot be fast-forwarded to origin/$BRANCH (local commits or a force push?); $REPO left as is"
head=$(git -C "$REPO" rev-parse HEAD)
log "$BRANCH at $head"

# --- anything to build? -------------------------------------------------------------------------
cur=$(read_current)
last=$(cat "$LAST" 2>/dev/null || true)
if [ "$force" -eq 0 ] && [ -n "$cur" ] && [ -d "$APP_HOME/$cur" ] && [ -n "$last" ]; then
  if [ "$last" = "$head" ]; then
    log "already built $head; nothing to do"
    exit 0
  fi
  if git -C "$REPO" cat-file -e "$last^{commit}" 2>/dev/null \
     && git -C "$REPO" diff --quiet "$last" "$head" -- "${SOURCES[@]}"; then
    log "no change under $APP_DIR/, crates/, Cargo.toml or Cargo.lock since $last; nothing to build"
    exit 0
  fi
fi

# --- build into a new release -------------------------------------------------------------------
name=$head
i=1
while [ -e "$RELEASES/$name" ]; do i=$((i + 1)); name=$head-$i; done
incoming=$RELEASES/.incoming-$name

web=$REPO/$APP_DIR
rm -rf "$web/$OUT" "$incoming"
log "building $head in $web: $BUILD"
if ! (cd "$web" && LITERARTHUR_MOBILE_SHA=$head bash -c "$BUILD"); then
  rm -rf "$web/$OUT"
  die "build failed; current left at ${cur:-<none>}"
fi
if [ ! -f "$web/$OUT/index.html" ]; then
  rm -rf "$web/$OUT"
  die "build wrote no $OUT/index.html; current left at ${cur:-<none>}"
fi
mv "$web/$OUT" "$incoming"
mv "$incoming" "$RELEASES/$name"
touch "$RELEASES/$name"

# --- swap ---------------------------------------------------------------------------------------
point_current "releases/$name"
if [ -n "$cur" ]; then printf '%s\n' "$cur" >"$PREVIOUS"; fi
printf '%s\n' "$head" >"$LAST"
log "current -> releases/$name (was ${cur:-<none>})"

# --- prune: keep the newest $KEEP, never current or previous ------------------------------------
prev=$(cat "$PREVIOUS" 2>/dev/null || true)
n=0
for dir in $(ls -1t "$RELEASES"); do
  n=$((n + 1))
  [ "$n" -le "$KEEP" ] && continue
  case "releases/$dir" in "releases/$name"|"$prev") continue ;; esac
  rm -rf "${RELEASES:?}/$dir"
  log "pruned releases/$dir"
done
# Left-overs of an interrupted run (ls -1t skips dot names).
rm -rf "$RELEASES"/.incoming-*
