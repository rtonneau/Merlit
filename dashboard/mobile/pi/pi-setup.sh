#!/usr/bin/env bash
# One-time setup of the Mobile Dashboard host on the Raspberry Pi. Idempotent: re-run it after a
# failed step, to add the deploy key, or to install changed scripts and units from the repository.
#
# Run it on the Pi as your own user (not root; it calls sudo where needed), over Tailscale SSH:
#
#   ssh <user>@raspberrypi 'rm -rf literarthur-mobile-setup'                    # from the desktop
#   scp -r dashboard/mobile/pi <user>@raspberrypi:literarthur-mobile-setup
#   ssh -t <user>@raspberrypi bash literarthur-mobile-setup/pi-setup.sh
#
# Remove the old copy first: when the target folder exists, `scp -r` copies into it as
# literarthur-mobile-setup/pi/, and the script would install the old files. Tailscale SSH must be
# on first (`sudo tailscale set --ssh`, once, on the Pi). `-t` gives the script a terminal, so it
# can wait while you add the deploy key.
#
# Steps (each skipped when already done):
#   1. checks the system: Debian or Raspberry Pi OS, arm64 (aarch64) or armv7l, systemd, tailscale
#   2. installs git, curl, xz-utils, ca-certificates, util-linux (flock), openssh-client, and
#      build-essential, pkg-config and libssl-dev (to build wasm-bindgen-cli) with apt when missing
#   3. installs Node.js 22 LTS from nodejs.org (checksum verified) into /usr/local when `node` is
#      missing or older than 22 (dashboard/web/package.json: engines node >= 22)
#   4. creates the deploy key ~/.ssh/literarthur_deploy and prints the `gh repo deploy-key add`
#      command to run on the desktop (read-only), then waits until GitHub accepts the key. SSH to
#      GitHub uses only that key and GitHub's published ed25519 host key, pinned in
#      ~/.ssh/literarthur_known_hosts (no trust on first use)
#   5. clones LiterArthur over SSH into ~/literarthur-mobile/repo (branch main), using that key
#   6. installs the Rust toolchain the build needs for the wasm read core (crates/wasm, built by
#      `npm run build:wasm`, which `build:mobile` runs): rustup (stable, minimal profile, in
#      ~/.cargo and ~/.rustup; the installer script from https://sh.rustup.rs, over HTTPS, has no
#      published checksum), the wasm32-unknown-unknown target, and wasm-bindgen-cli at exactly the
#      version crates/wasm/Cargo.toml pins (`cargo install --locked`; the first install compiles
#      it, several minutes on a Pi). A pin bump on main needs this script re-run: until then the
#      rebuild fails with build:wasm's message and the served app stays as it was
#   7. copies rebuild.sh and rollback.sh into ~/literarthur-mobile/bin and installs
#      literarthur-mobile.service and .timer (every 15 minutes) for this user
#   8. runs a first build through the service (`systemctl start`, which waits for it), enables
#      the timer only once that succeeded, and serves ~/literarthur-mobile/current on the tailnet with
#      `sudo tailscale serve --bg <home>/current` (HTTPS at the root `/` of the Pi's MagicDNS name)
#
# Environment (optional): LITERARTHUR_MOBILE_HOME (default ~/literarthur-mobile),
# LITERARTHUR_MOBILE_REPO_URL (default git@github.com:rtonneau/LiterArthur.git),
# LITERARTHUR_MOBILE_BRANCH (default main). The home must not move once the units are installed
# without re-running this script.
set -euo pipefail

HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
APP_HOME=${LITERARTHUR_MOBILE_HOME:-$HOME/literarthur-mobile}
REPO_URL=${LITERARTHUR_MOBILE_REPO_URL:-git@github.com:rtonneau/LiterArthur.git}
REPO_SLUG=rtonneau/LiterArthur
BRANCH=${LITERARTHUR_MOBILE_BRANCH:-main}
NODE_MAJOR=22
KEY=$HOME/.ssh/literarthur_deploy
KNOWN_HOSTS=$HOME/.ssh/literarthur_known_hosts
# GitHub's ed25519 host key, as published at
# https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/githubs-ssh-key-fingerprints
# (fingerprint SHA256:+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU, checked 2026-11-25).
GITHUB_HOST_KEY='github.com ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl'
UNIT=literarthur-mobile
WASM_TARGET=wasm32-unknown-unknown
# The wasm-bindgen pin of crates/wasm/Cargo.toml, used while the clone's main has no crates/wasm yet
# (main before the wasm read core merged); test-rebuild.sh checks it equals the crate's pin.
WASM_BINDGEN_DEFAULT=0.2.130
CARGO_BIN=${CARGO_HOME:-$HOME/.cargo}/bin

step() { printf '\n== %s\n' "$*"; }
log() { printf '   %s\n' "$*"; }
die() { printf 'pi-setup: error: %s\n' "$*" >&2; exit 1; }

# --- 1. system --------------------------------------------------------------------------------
step "Checking the system"
[ "$(id -u)" -ne 0 ] || die "run this as your own user, not root (it calls sudo where needed)"
USER_NAME=$(id -un)
[ -r /etc/os-release ] || die "no /etc/os-release: only Debian / Raspberry Pi OS is supported"
# shellcheck disable=SC1091
. /etc/os-release
case " ${ID:-} ${ID_LIKE:-} " in
  *" debian "*|*" raspbian "*) ;;
  *) die "unsupported OS '${PRETTY_NAME:-${ID:-unknown}}': only Debian / Raspberry Pi OS is supported" ;;
esac
ARCH=$(uname -m)
case $ARCH in
  aarch64|arm64) NODE_ARCH=arm64 ;;
  armv7l) NODE_ARCH=armv7l ;;
  *) die "unsupported architecture '$ARCH': only arm64 (aarch64) and armv7l are supported" ;;
esac
[ -d /run/systemd/system ] || die "systemd is not running: the rebuild timer needs it"
command -v sudo >/dev/null || die "sudo is missing"
command -v tailscale >/dev/null || die "tailscale is missing: install it (https://tailscale.com/download/linux) and join the tailnet"
for f in rebuild.sh rollback.sh "$UNIT.service" "$UNIT.timer"; do
  [ -f "$HERE/$f" ] || die "missing $HERE/$f: run pi-setup.sh from the dashboard/mobile/pi folder"
done
log "${PRETTY_NAME:-$ID}, $ARCH, user $USER_NAME, home $APP_HOME"

# --- 2. packages ------------------------------------------------------------------------------
step "System packages"
missing=()
command -v git >/dev/null || missing+=(git)
command -v curl >/dev/null || missing+=(curl)
command -v xz >/dev/null || missing+=(xz-utils)
[ -f /etc/ssl/certs/ca-certificates.crt ] || missing+=(ca-certificates)
command -v flock >/dev/null || missing+=(util-linux)
command -v ssh-keygen >/dev/null || missing+=(openssh-client)
command -v cc >/dev/null || missing+=(build-essential)
command -v pkg-config >/dev/null || missing+=(pkg-config)
dpkg -s libssl-dev >/dev/null 2>&1 || missing+=(libssl-dev)
if [ ${#missing[@]} -gt 0 ]; then
  log "installing ${missing[*]}"
  sudo apt-get update -q
  sudo apt-get install -y -q "${missing[@]}"
else
  log "git, curl, xz, ca-certificates, flock, ssh-keygen, cc, pkg-config, libssl-dev present"
fi
for c in git curl xz flock ssh ssh-keygen cc pkg-config; do
  command -v "$c" >/dev/null || die "$c is still missing after apt-get install"
done

# --- 3. Node.js -------------------------------------------------------------------------------
step "Node.js $NODE_MAJOR LTS"
have_major=0
if command -v node >/dev/null; then have_major=$(node -p 'process.versions.node.split(".")[0]' 2>/dev/null || echo 0); fi
if [ "$have_major" -ge "$NODE_MAJOR" ]; then
  log "node $(node --version) present"
else
  base=https://nodejs.org/dist/latest-v$NODE_MAJOR.x
  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT
  curl -fsSL "$base/SHASUMS256.txt" -o "$tmp/SHASUMS256.txt"
  file=$(grep -o "node-v[0-9.]*-linux-$NODE_ARCH\.tar\.xz" "$tmp/SHASUMS256.txt" | head -n1)
  [ -n "$file" ] || die "no linux-$NODE_ARCH build of Node $NODE_MAJOR in $base"
  log "downloading $file"
  curl -fsSL "$base/$file" -o "$tmp/$file"
  (cd "$tmp" && grep " $file\$" SHASUMS256.txt | sha256sum -c --quiet -) || die "checksum mismatch for $file"
  sudo tar -xJf "$tmp/$file" -C /usr/local --strip-components=1 --no-same-owner \
    --exclude="${file%.tar.xz}/CHANGELOG.md" --exclude="${file%.tar.xz}/LICENSE" \
    --exclude="${file%.tar.xz}/README.md"
  hash -r
  log "installed node $(/usr/local/bin/node --version) in /usr/local"
fi
command -v npm >/dev/null   || die "npm is missing (a distribution node without npm?): install npm, or remove that node so this script installs Node $NODE_MAJOR"

# --- 4. deploy key ----------------------------------------------------------------------------
step "Deploy key"
mkdir -p "$HOME/.ssh"
chmod 700 "$HOME/.ssh"
if [ ! -f "$KEY" ]; then
  ssh-keygen -q -t ed25519 -N '' -C "literarthur-mobile@$(hostname)" -f "$KEY"
  log "created $KEY"
else
  log "$KEY exists"
fi
printf '%s
' "$GITHUB_HOST_KEY" >"$KNOWN_HOSTS"
chmod 644 "$KNOWN_HOSTS"
# -F /dev/null and IdentityAgent=none: the user's ~/.ssh/config (a `Host github.com` with its own
# IdentityFile) and a running ssh-agent must not take part. Otherwise the key check passes in an
# interactive login, through the user's personal key, before the deploy key is added, and the
# service, which has neither the agent nor that key, then fails to fetch.
SSH_CMD="ssh -F /dev/null -i $KEY -o IdentitiesOnly=yes -o IdentityAgent=none -o UserKnownHostsFile=$KNOWN_HOSTS -o StrictHostKeyChecking=yes -o BatchMode=yes"
key_ok() { GIT_SSH_COMMAND=$SSH_CMD git ls-remote --heads "$REPO_URL" "$BRANCH" >/dev/null 2>&1; }
if key_ok; then
  log "GitHub accepts the key"
else
  cat <<EOF

   GitHub does not accept this key yet. Its public key:

     $(cat "$KEY.pub")

   Add it to the repository as a read-only deploy key. On the desktop (gh signed in), save the
   line above as literarthur_deploy.pub and run:

     gh repo deploy-key add literarthur_deploy.pub --repo $REPO_SLUG --title "literarthur-mobile@$(hostname)"

   (no --allow-write: the key stays read-only), or paste it in GitHub: Settings > Deploy keys >
   Add deploy key, "Allow write access" unticked.
EOF
  if [ -t 0 ]; then
    while ! key_ok; do
      read -r -p "   Press Enter once the key is added (Ctrl-C to stop; re-run this script later) " _
    done
    log "GitHub accepts the key"
  else
    die "deploy key not accepted yet; add it as above and re-run pi-setup.sh"
  fi
fi

# --- 5. clone ---------------------------------------------------------------------------------
step "Clone"
mkdir -p "$APP_HOME/releases" "$APP_HOME/bin"
if [ -d "$APP_HOME/repo/.git" ]; then
  log "$APP_HOME/repo exists ($(git -C "$APP_HOME/repo" remote get-url origin))"
  git -C "$APP_HOME/repo" config core.sshCommand "$SSH_CMD"
else
  GIT_SSH_COMMAND=$SSH_CMD git clone --branch "$BRANCH" --config core.sshCommand="$SSH_CMD" \
    "$REPO_URL" "$APP_HOME/repo"
  log "cloned $REPO_URL ($BRANCH) into $APP_HOME/repo"
fi

# --- 6. Rust toolchain ------------------------------------------------------------------------
step "Rust toolchain (the wasm read core)"
export PATH=$CARGO_BIN:$PATH
if command -v rustup >/dev/null; then
  log "rustup $(rustup --version 2>/dev/null | head -n1 | cut -d' ' -f2) present"
  # Keep stable current: a later Cargo.lock bump may raise the minimum Rust version.
  rustup update stable --no-self-update || log "rustup update failed (offline?); keeping the current toolchain"
else
  command -v cargo >/dev/null && die "cargo is installed without rustup (a distribution Rust?): remove it (rustup manages the wasm32 target), then re-run"
  log "installing rustup (stable, minimal profile)"
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
    | sh -s -- -y --profile minimal --default-toolchain stable --no-modify-path
  hash -r
fi
rustup show active-toolchain >/dev/null 2>&1 || rustup default stable
rustup target add "$WASM_TARGET"
pin=$(sed -n 's/^wasm-bindgen *= *"=\([0-9][0-9.]*\)".*/\1/p' "$APP_HOME/repo/crates/wasm/Cargo.toml" 2>/dev/null | head -n1) || pin=
if [ -z "$pin" ]; then
  pin=$WASM_BINDGEN_DEFAULT
  log "$BRANCH has no crates/wasm yet: wasm-bindgen-cli $pin (this script's default)"
fi
have=$(wasm-bindgen --version 2>/dev/null | cut -d' ' -f2 || true)
if [ "$have" = "$pin" ]; then
  log "wasm-bindgen-cli $have present"
else
  log "installing wasm-bindgen-cli $pin${have:+ (replacing $have)}: compiles it, several minutes"
  cargo install wasm-bindgen-cli --version "$pin" --locked --force
fi
log "$(rustc --version), target $WASM_TARGET, $(wasm-bindgen --version)"

# --- 7. scripts and units ---------------------------------------------------------------------
step "Scripts and systemd units"
# Copies, not the repository's files: a change to rebuild.sh on main reaches the Pi only when
# this script is re-run, so a bad commit cannot break the rebuild loop itself.
# Each script is written under a temporary name and renamed over the old one (a new inode): a
# timer run still executing the old rebuild.sh keeps reading its own file, never the new text.
for s in rebuild.sh rollback.sh; do
  install -m 755 "$HERE/$s" "$APP_HOME/bin/.$s.new"
  mv -f "$APP_HOME/bin/.$s.new" "$APP_HOME/bin/$s"
done
for u in service timer; do
  sed -e "s|@USER@|$USER_NAME|g" -e "s|@APP_HOME@|$APP_HOME|g" -e "s|@BRANCH@|$BRANCH|g" "$HERE/$UNIT.$u" \
    | sudo tee "/etc/systemd/system/$UNIT.$u" >/dev/null
done
sudo systemctl daemon-reload
log "installed $APP_HOME/bin/{rebuild,rollback}.sh and $UNIT.{service,timer} (User=$USER_NAME)"

# --- 8. first build and serve -----------------------------------------------------------------
step "First build"
if [ -L "$APP_HOME/current" ]; then
  log "current -> $(readlink "$APP_HOME/current"); rebuilding only if the app changed"
fi
# Through the service, not rebuild.sh directly: `systemctl start` waits for a oneshot to end, and
# when a timer run is already going (a re-run of this script) it waits for that run instead of
# losing the lock to it. The timer is enabled only after this succeeded.
log "building (can take several minutes on a Pi; log: journalctl -u $UNIT -f)"
if ! sudo systemctl start "$UNIT.service"; then
  sudo journalctl -u "$UNIT" -n 30 --no-pager || true
  die "the first build failed (journalctl -u $UNIT); fix it and re-run pi-setup.sh"
fi
[ -f "$APP_HOME/current/index.html" ] || die "no built app at $APP_HOME/current (journalctl -u $UNIT)"
log "current -> $(readlink "$APP_HOME/current")"
sudo systemctl enable --now "$UNIT.timer" >/dev/null
log "enabled $UNIT.timer"

step "Serve on the tailnet"
# tailscale serve on a directory path needs root; --bg keeps the config across reboots.
# `tailscale serve reset` removes it (the kill switch).
sudo tailscale serve --bg "$APP_HOME/current"
sudo tailscale serve status || true

cat <<EOF

Done. The Mobile Dashboard is served at the HTTPS URL above (the Pi's MagicDNS name, root /),
on the tailnet only. The timer rebuilds it every 15 minutes when dashboard/web/ or crates/ changes on $BRANCH:
  systemctl list-timers $UNIT.timer
  journalctl -u $UNIT -n 50
  $APP_HOME/bin/rollback.sh          (back to the previous release)
EOF
