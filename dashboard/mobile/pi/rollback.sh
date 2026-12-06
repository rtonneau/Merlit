#!/usr/bin/env bash
# Point the served Mobile Dashboard back at an earlier release on the Pi.
#
#   rollback.sh            current -> the previous release (the one before the last swap)
#   rollback.sh <name>     current -> releases/<name> (see `ls ~/literarthur-mobile/releases`)
#   rollback.sh --list     list the releases, newest first, marking current and previous
#
# The swap is the one rebuild.sh does (a new link renamed over `current`), and the release left
# becomes `previous`, so a second rollback.sh undoes the first. rebuild.sh builds again only when
# a new commit changes dashboard/web/, crates/, Cargo.toml or Cargo.lock, so a rollback holds until the next app change on main;
# to undo a bad change for good, `git revert` it on main and let the timer rebuild.
#
# Same environment as rebuild.sh: LITERARTHUR_MOBILE_HOME, LITERARTHUR_MOBILE_LINK.
set -euo pipefail

APP_HOME=${LITERARTHUR_MOBILE_HOME:-$HOME/literarthur-mobile}
LINK=${LITERARTHUR_MOBILE_LINK:-symlink}
RELEASES=$APP_HOME/releases
CURRENT=$APP_HOME/current
PREVIOUS=$APP_HOME/previous
LOCK=$APP_HOME/rebuild.lock

log() { printf 'rollback: %s\n' "$*"; }
die() { printf 'rollback: error: %s\n' "$*" >&2; exit 1; }

case $LINK in symlink|pointer) ;; *) die "LITERARTHUR_MOBILE_LINK must be symlink or pointer, got '$LINK'" ;; esac

read_current() {
  if [ "$LINK" = symlink ]; then
    if [ -L "$CURRENT" ]; then readlink "$CURRENT"; fi
  elif [ -f "$CURRENT" ]; then
    cat "$CURRENT"
  fi
}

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

case ${1:-} in -h|--help) sed -n '2,7p' "$0"; exit 0 ;; esac
[ $# -le 1 ] || die "too many arguments: $* (expected [--list | <release name>])"

if [ "${1:-}" = --list ]; then
  # Read-only, so no lock: a concurrent swap can only make the marks one run old.
  cur=$(read_current)
  prev=$(cat "$PREVIOUS" 2>/dev/null || true)
  [ -d "$RELEASES" ] || die "no releases in $RELEASES"
  for dir in $(ls -1t "$RELEASES"); do
    mark=
    [ "releases/$dir" = "$cur" ] && mark=" (current)"
    [ "releases/$dir" = "$prev" ] && mark=" (previous)"
    printf '%s%s\n' "$dir" "$mark"
  done
  exit 0
fi
if [ $# -eq 1 ]; then
  case $1 in */*|.*|-*|'') die "give a release name from releases/ (see --list), not '$1'" ;; esac
fi

# Take the lock before reading current/previous, so no rebuild swaps them under us.
if command -v flock >/dev/null 2>&1; then
  exec 9>"$LOCK"
  flock -n 9 || die "a rebuild is running; try again when it ends"
else
  mkdir "$LOCK.d" 2>/dev/null || die "a rebuild is running ($LOCK.d exists); try again when it ends"
  trap 'rmdir "$LOCK.d" 2>/dev/null || true' EXIT
fi

cur=$(read_current)
prev=$(cat "$PREVIOUS" 2>/dev/null || true)
if [ $# -eq 1 ]; then
  target=releases/$1
else
  [ -n "$prev" ] || die "no previous release recorded in $PREVIOUS"
  target=$prev
fi
[ -f "$APP_HOME/$target/index.html" ] || die "$target is not a built release (no index.html)"
[ "$target" != "$cur" ] || { log "current already points at $target"; exit 0; }

point_current "$target"
if [ -n "$cur" ]; then printf '%s\n' "$cur" >"$PREVIOUS"; fi
log "current -> $target (was ${cur:-<none>})"
