#!/bin/sh
# Install Lattice from GitHub releases, for the machine this runs on.
#   curl -fsSL https://raw.githubusercontent.com/idnwit/lattice/main/install.sh | sh -s -- worker
#   ... | sh -s -- relay --version dev --bin-dir ~/bin
# Components (default: worker):
#   worker  latticed, latticed-proc and the lattice CLI (Linux, macOS)
#   relay   lattice-relay (Linux, macOS; Docker: ghcr.io/idnwit/lattice-relay)
#   deck    Lattice.app into ~/Applications (macOS on Apple silicon)
#   all     worker and relay, plus deck on macOS
# Options: --version stable|dev (default stable, `latest` means stable; falls back to dev when
# no stable release exists), --bin-dir DIR (default ~/.local/bin), --app-dir DIR (default
# ~/Applications), --dry-run (print the plan, the relay, unit files and commands; no network,
# no writes, no questions), --relay URL|none (the worker's home relay; asked on the tty
# otherwise), --no-service (do not install the worker services).
# Each binary has its own version: a binary whose `--version` equals the channel's
# versions.txt is kept, every other one is downloaded and its sha256 checked. The deck is
# always replaced (docs/specs/features/install-update.md rules 53a-53h; D62).
# Env: LATTICE_VERSION, LATTICE_BIN_DIR, LATTICE_APP_DIR, LATTICE_RELAY (flags win);
# LATTICE_RELEASES_URL (a mirror laid out like GitHub releases).
# Worker: the relay goes into config.toml through `lattice config set relay.addr` (an existing
# config.toml is never changed), then latticed-proc and latticed run as user services:
# systemd user units lattice-proc.service and lattice-daemon.service on Linux, LaunchAgents
# dev.lattice.proc and dev.lattice.daemon on macOS (docs/specs/features/install-update.md).
# A running latticed-proc of another build version becomes the new binary in place, without
# ending a session; the replaced binary stays as latticed-proc.prev (docs/architecture/14-proc-state.md).
# latticed restarts only when it or latticed-proc was replaced, or latticed-proc upgraded.
set -eu

REPO="idnwit/lattice"
BASE="${LATTICE_RELEASES_URL:-https://github.com/${REPO}/releases}"

version="${LATTICE_VERSION:-stable}"
bin_dir="${LATTICE_BIN_DIR:-${HOME:-}/.local/bin}"
app_dir="${LATTICE_APP_DIR:-${HOME:-}/Applications}"
dry_run=0
no_service=0
relay="${LATTICE_RELAY:-}"
components=""

die() { echo "install.sh: $*" >&2; exit 1; }

while [ $# -gt 0 ]; do
  case "$1" in
    worker|relay|deck|all) components="${components} $1"; shift ;;
    --version) [ $# -ge 2 ] || die "--version needs a value"; version="$2"; shift 2 ;;
    --version=*) version="${1#*=}"; shift ;;
    --bin-dir) [ $# -ge 2 ] || die "--bin-dir needs a value"; bin_dir="$2"; shift 2 ;;
    --bin-dir=*) bin_dir="${1#*=}"; shift ;;
    --app-dir) [ $# -ge 2 ] || die "--app-dir needs a value"; app_dir="$2"; shift 2 ;;
    --app-dir=*) app_dir="${1#*=}"; shift ;;
    --dry-run) dry_run=1; shift ;;
    --relay) [ $# -ge 2 ] || die "--relay needs a value"; relay="$2"; shift 2 ;;
    --relay=*) relay="${1#*=}"; shift ;;
    --no-service) no_service=1; shift ;;
    -h|--help) sed -n '2,26p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) die "unknown argument: $1 (see --help)" ;;
  esac
done
[ -n "$components" ] || components="worker"

case "$version" in
  stable|dev) ;;
  latest) version=stable ;;
  *) die "invalid --version '${version}' (use stable or dev)" ;;
esac
[ -n "$bin_dir" ] || die "empty bin dir (set --bin-dir or HOME)"
# Service units name binaries by absolute path.
case "$bin_dir" in /*) ;; *) bin_dir="$(pwd)/${bin_dir}" ;; esac

os="${LATTICE_TEST_OS:-$(uname -s)}"
arch="${LATTICE_TEST_ARCH:-$(uname -m)}"
# A shell under Rosetta reports x86_64 on Apple silicon: install the native build.
if [ "$os" = Darwin ] && [ "$arch" = x86_64 ] && [ -z "${LATTICE_TEST_ARCH:-}" ] \
  && [ "$(sysctl -n hw.optional.arm64 2>/dev/null || echo 0)" = 1 ]; then
  arch=arm64
fi
case "${os}/${arch}" in
  Linux/x86_64|Linux/amd64) target="x86_64-unknown-linux-musl" ;;
  Linux/aarch64|Linux/arm64) target="aarch64-unknown-linux-musl" ;;
  Darwin/x86_64) target="x86_64-apple-darwin" ;;
  Darwin/arm64|Darwin/aarch64) target="aarch64-apple-darwin" ;;
  *) die "unsupported platform ${os}/${arch} (supported: Linux x86_64 and aarch64, macOS x86_64 and arm64); build from source instead" ;;
esac

# Expand `all` and check each component against this platform.
plan=""
for c in $components; do
  case "$c" in
    all)
      plan="${plan} worker relay"
      [ "$target" = aarch64-apple-darwin ] && plan="${plan} deck" ;;
    deck)
      [ "$target" = aarch64-apple-darwin ] || die "deck is built for macOS on Apple silicon only (this is ${os}/${arch})"
      plan="${plan} deck" ;;
    *) plan="${plan} ${c}" ;;
  esac
done

# The binaries of a component; each is named as its package (Install rule 53g table).
bins_of() { # $1 = component
  case "$1" in
    worker) echo "latticed latticed-proc lattice" ;;
    relay) echo "lattice-relay" ;;
  esac
}

asset_of() { # $1 = binary, or deck
  case "$1" in
    deck) echo "lattice-deck-${target}.zip" ;;
    *) echo "$1-${target}.tar.gz" ;;
  esac
}

# The installed binary's build version: the second field of its `--version`; empty when it
# is missing, fails, or answers nothing within 3 s (rule 53d: a latticed-proc older than
# `--version` serves instead).
installed_version() { # $1 = binary
  [ -x "${bin_dir}/$1" ] || return 0
  probe=$(mktemp) || return 0
  "${bin_dir}/$1" --version >"$probe" 2>/dev/null </dev/null &
  probe_pid=$!
  n=0
  while kill -0 "$probe_pid" 2>/dev/null && [ "$n" -lt 30 ]; do
    sleep 0.1
    n=$((n + 1))
  done
  if kill -0 "$probe_pid" 2>/dev/null; then
    kill "$probe_pid" 2>/dev/null || true
    sleep 0.2
    kill -9 "$probe_pid" 2>/dev/null || true
    : > "$probe"
  fi
  wait "$probe_pid" 2>/dev/null || true
  awk 'NR == 1 { print $2 }' "$probe"
  rm -f "$probe"
}

# Binaries this run replaced (rule 57: what restarts depends on it).
changed=""
is_changed() { # $1 = binary
  case " ${changed} " in *" $1 "*) return 0 ;; *) return 1 ;; esac
}
# Rule 57: latticed restarts when it or latticed-proc was replaced, or the running
# latticed-proc upgraded in place.
latticed_stale() {
  is_changed latticed || is_changed latticed-proc || [ "${proc_upgraded:-0}" = 1 ]
}

fetch() { # $1 = url, $2 = output file
  if command -v curl >/dev/null 2>&1; then curl -fsSL "$1" -o "$2"
  elif command -v wget >/dev/null 2>&1; then wget -q "$1" -O "$2"
  else die "need curl or wget"; fi
}

warn() { echo "install.sh: warning: $*" >&2; }

# Like fetch, but tells a missing file from a failure: 0 fetched, 4 HTTP 404, 1 any other
# failure (its error printed).
fetch_or_404() { # $1 = url, $2 = output file
  if command -v curl >/dev/null 2>&1; then
    code=$(curl -sSL -o "$2" -w '%{http_code}' "$1") || return 1
    case "$code" in
      2??) return 0 ;;
      404) return 4 ;;
      *) echo "install.sh: $1: HTTP ${code}" >&2; return 1 ;;
    esac
  elif command -v wget >/dev/null 2>&1; then
    if err=$(wget -q --server-response "$1" -O "$2" 2>&1); then return 0; fi
    case "$err" in *" 404 "*) return 4 ;; esac
    echo "$err" >&2
    return 1
  else die "need curl or wget"; fi
}

# Prints a command; runs it unless --dry-run.
run() {
  echo "+ $*"
  [ "$dry_run" = 1 ] || "$@"
}

# --- Worker relay (docs/specs/features/install-update.md rules 47-53) ---

# The data dir, resolved as latticed resolves it (docs/specs/core/01-connectivity.md, Files).
data_dir() {
  if [ -n "${LATTICE_DATA_DIR:-}" ]; then echo "$LATTICE_DATA_DIR"
  elif [ "$os" = Darwin ]; then echo "${HOME}/Library/Application Support/lattice"
  elif [ -n "${XDG_DATA_HOME:-}" ]; then echo "${XDG_DATA_HOME}/lattice"
  else echo "${HOME}/.local/share/lattice"; fi
}

config_file() {
  if [ -n "${LATTICE_CONFIG:-}" ]; then echo "$LATTICE_CONFIG"
  else echo "$(data_dir)/worker/config.toml"; fi
}

# The tty answers: stdin is the curl pipe, so questions go to /dev/tty.
have_tty() { (exec </dev/tty) 2>/dev/null; }

# Asks for the relay on the tty; prints the answer (default: none).
ask_relay() {
  {
    echo "Relay for this worker:"
    echo "  [1] none (direct only, default)"
    echo "  [2] self-hosted: udp://host:port"
    printf "Choice [1]: "
  } >/dev/tty
  read -r choice </dev/tty || choice=""
  case "$choice" in
    ""|1|none) echo none ;;
    2)
      printf "Relay URL (udp://[<relay id>@]host:port): " >/dev/tty
      read -r url </dev/tty || url=""
      echo "$url" ;;
    *) echo "$choice" ;;
  esac
}

# Records the relay with `lattice config set relay.addr`: it validates the URL, and it uses
# the running latticed or takes the worker lock (rule 34). Never touches an existing file.
configure_relay() {
  file=$(config_file)
  if [ -e "$file" ]; then
    current=$( (unset LATTICE_RELAY; "${bin_dir}/lattice" config get relay.addr 2>/dev/null | tail -n 1) || true)
    echo "relay:      ${current:-unknown} (kept: ${file} exists)"
    [ -z "$relay" ] || warn "${file} exists and was left unchanged; --relay/LATTICE_RELAY ignored. Use: lattice config set relay.addr ${relay}"
    return 0
  fi
  answer="$relay"
  asked=0
  if [ -z "$answer" ] && have_tty; then answer=$(ask_relay); asked=1; fi
  [ -n "$answer" ] || answer=none
  # The data dir as latticed makes it: private to this user.
  (umask 077 && mkdir -p "$(data_dir)")
  while :; do
    if out=$( (unset LATTICE_RELAY; "${bin_dir}/lattice" config set relay.addr "$answer") 2>&1); then
      echo "$out"
      return 0
    fi
    case "$out" in
      *config.invalid_value*) ;;
      *) die "recording the relay failed: ${out}" ;;
    esac
    # An invalid URL asks again on a tty (rule 50); without one it fails.
    [ "$asked" = 1 ] || die "config.invalid_value: relay '${answer}' is not none or udp://[<relay id>@]host:port with a canonical host"
    echo "config.invalid_value: '${answer}' is not none or udp://[<relay id>@]host:port with a canonical host" >/dev/tty
    answer=$(ask_relay)
    [ -n "$answer" ] || answer=none
  done
}

# --- Worker services (docs/specs/features/install-update.md rules 54-58) ---
# Two units: a latticed restart must never take latticed-proc and its PTYs with it.
# TBD: unit and agent names, file and log locations (docs/specs/features/install-update.md).
PROC_UNIT="lattice-proc.service"
DAEMON_UNIT="lattice-daemon.service"
PROC_LABEL="dev.lattice.proc"
DAEMON_LABEL="dev.lattice.daemon"
systemd_dir="${XDG_CONFIG_HOME:-${HOME:-}/.config}/systemd/user"
agents_dir="${HOME:-}/Library/LaunchAgents"
logs_dir="${HOME:-}/Library/Logs/Lattice"

# Writes stdin to $1 through a temporary file; prints it instead under --dry-run.
write_file() {
  if [ "$dry_run" = 1 ]; then
    echo "--- $1"
    cat
    return 0
  fi
  mkdir -p "$(dirname "$1")"
  cat > "$1.tmp"
  mv -f "$1.tmp" "$1"
  echo "wrote $1"
}

# A path as one systemd command-line word: quoted, `%` escaped.
sd_word() { printf '"%s"' "$(printf '%s' "$1" | sed 's/%/%%/g')"; }
# A string as plist text.
xml_text() { printf '%s' "$1" | sed -e 's/&/\&amp;/g' -e 's/</\&lt;/g' -e 's/>/\&gt;/g'; }

# $1 = description, $2 = binary, $3 = extra [Unit] lines, $4 = extra [Service] lines.
# Rule 55: restart on failure with backoff; stop after 5 failures in 60 s (proposed).
systemd_unit() {
  cat <<UNIT
[Unit]
Description=$1
Documentation=https://github.com/idnwit/lattice/blob/main/docs/specs/features/install-update.md
StartLimitIntervalSec=60
StartLimitBurst=5$3

[Service]
ExecStart=$(sd_word "${bin_dir}/$2")
Restart=on-failure
RestartSec=5$4

[Install]
WantedBy=default.target
UNIT
}

# $1 = label, $2 = binary, $3 = log file name, $4 = extra keys (trusted plist XML).
launchd_plist() {
  cat <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>$1</string>
  <key>ProgramArguments</key>
  <array>
    <string>$(xml_text "${bin_dir}/$2")</string>
  </array>
  <key>EnvironmentVariables</key>
  <dict>
    <key>TMPDIR</key>
    <string>$(xml_text "$mac_tmpdir")</string>
  </dict>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <dict>
    <key>SuccessfulExit</key>
    <false/>
  </dict>
  <key>ThrottleInterval</key>
  <integer>5</integer>$4
  <key>StandardOutPath</key>
  <string>$(xml_text "${logs_dir}/$3")</string>
  <key>StandardErrorPath</key>
  <string>$(xml_text "${logs_dir}/$3")</string>
</dict>
</plist>
PLIST
}

# The user manager answers: systemd runs and this session reaches its user bus.
have_user_systemd() {
  command -v systemctl >/dev/null 2>&1 && systemctl --user show-environment >/dev/null 2>&1
}

manual_start() { echo "start the worker by hand: latticed-proc & latticed"; }

# Rules 11-13 and 19 (docs/architecture/14-proc-state.md): the running latticed-proc becomes
# the new binary in place (same pid, no session ends). Runs whenever the daemon runs (rule
# 57): the command leaves an equal build version alone, so a rerun retries a failed upgrade.
# Args: an env prefix for the command (none, or `env TMPDIR=...`). Prints what happened and
# never fails. Sets proc_upgraded=1 when the daemon became the new binary, proc_old=1 when it
# predates in-place upgrades.
proc_upgrade() {
  proc_old=0
  proc_upgraded=0
  if [ "$dry_run" = 1 ]; then
    echo "+ ${*:+$* }${bin_dir}/latticed-proc upgrade"
    return 0
  fi
  if out=$("$@" "${bin_dir}/latticed-proc" upgrade 2>&1); then st=0; else st=$?; fi
  case "$st" in
    0)
      echo "$out"
      case "$out" in *"upgraded in place"*) proc_upgraded=1 ;; esac ;;
    2) proc_old=1 ;;
    *) echo "latticed-proc kept running the old version: ${out#latticed-proc upgrade: }" ;;
  esac
}

systemd_install() {
  if [ "$dry_run" = 0 ] && ! have_user_systemd; then
    # Rule 58: no service manager: continue as --no-service.
    warn "systemctl --user is not available (no systemd, a container, or WSL without systemd): worker services not installed"
    manual_start
    return 0
  fi
  systemd_unit "Lattice process daemon (latticed-proc)" latticed-proc "" "
# Stop and restart kill only the daemon, never the processes it spawned.
KillMode=process" | write_file "${systemd_dir}/${PROC_UNIT}"
  # Rule 55: latticed-proc starts first.
  systemd_unit "Lattice worker daemon (latticed)" latticed "
Wants=${PROC_UNIT}
After=${PROC_UNIT}" "" | write_file "${systemd_dir}/${DAEMON_UNIT}"
  proc_was_active=0
  proc_old=0
  if [ "$dry_run" = 0 ] && systemctl --user is-active --quiet "$PROC_UNIT"; then proc_was_active=1; fi
  run systemctl --user daemon-reload || { warn "systemctl --user daemon-reload failed"; return 0; }
  run systemctl --user enable "$PROC_UNIT" "$DAEMON_UNIT" || { warn "enabling the worker services failed"; return 0; }
  # Rule 57: a running latticed-proc upgrades in place when its build version differs (start
  # is a no-op then). latticed restarts when stale; otherwise start is a no-op while it runs.
  [ "$dry_run" = 0 ] || echo "# if ${PROC_UNIT} is active:"
  if [ "$dry_run" = 1 ] || [ "$proc_was_active" = 1 ]; then proc_upgrade; fi
  run systemctl --user start "$PROC_UNIT" || warn "starting ${PROC_UNIT} failed (journalctl --user -u ${PROC_UNIT})"
  daemon_action=start
  if [ "$dry_run" = 1 ]; then
    echo "# if latticed or latticed-proc changed, or latticed-proc upgraded:"
    run systemctl --user restart "$DAEMON_UNIT"
    echo "# else:"
  elif latticed_stale; then
    daemon_action=restart
  fi
  run systemctl --user "$daemon_action" "$DAEMON_UNIT" || warn "starting ${DAEMON_UNIT} failed (journalctl --user -u ${DAEMON_UNIT})"
  if [ "$proc_old" = 1 ]; then
    echo "latticed-proc kept running: it predates in-place upgrades, so the new binary takes over at its next start. Restarting it now ends running sessions: systemctl --user restart ${PROC_UNIT}"
  fi
  user="${USER:-$(id -un)}"
  # TBD: start at boot without a login (linger)? The script only prints the hint.
  if [ "$dry_run" = 1 ]; then
    echo "# if linger is off: loginctl enable-linger \"${user}\""
  elif [ "$(loginctl show-user "$user" --property=Linger --value 2>/dev/null || true)" != yes ]; then
    echo "linger is off: the worker stops when you log out. To keep it running: loginctl enable-linger \"${user}\""
  fi
}

# Waits up to 10 s until launchd no longer knows $1 (bootout returns before the job is gone).
launchd_wait_gone() {
  n=0
  while launchctl print "gui/${uid}/$1" >/dev/null 2>&1 && [ "$n" -lt 10 ]; do
    sleep 1
    n=$((n + 1))
  done
}

launchd_install() {
  uid=$(id -u)
  proc_old=0
  # The CLI finds the runtime dir through TMPDIR: give the agents the login session's value.
  mac_tmpdir=$(getconf DARWIN_USER_TEMP_DIR 2>/dev/null || true)
  [ -n "$mac_tmpdir" ] || mac_tmpdir="${TMPDIR:-/tmp}"
  proc_plist="${agents_dir}/${PROC_LABEL}.plist"
  daemon_plist="${agents_dir}/${DAEMON_LABEL}.plist"
  run mkdir -p "$logs_dir"
  launchd_plist "$PROC_LABEL" latticed-proc proc.log "
  <key>AbandonProcessGroup</key>
  <true/>" | write_file "$proc_plist"
  launchd_plist "$DAEMON_LABEL" latticed daemon.log "" | write_file "$daemon_plist"
  # Rules 55 and 57: latticed-proc first; never reload a running one (that ends sessions):
  # a replaced one upgrades in place instead.
  if [ "$dry_run" = 1 ]; then
    echo "# if ${PROC_LABEL} is loaded already:"
    proc_upgrade env TMPDIR="$mac_tmpdir"
    echo "# if ${PROC_LABEL} is not loaded:"
    run launchctl enable "gui/${uid}/${PROC_LABEL}"
    run launchctl bootstrap "gui/${uid}" "$proc_plist"
  elif launchctl print "gui/${uid}/${PROC_LABEL}" >/dev/null 2>&1; then
    proc_upgrade env TMPDIR="$mac_tmpdir"
    if [ "$proc_old" = 1 ]; then
      echo "latticed-proc kept running: it predates in-place upgrades, so the new binary and plist take over at next login. Reloading it now ends running sessions: launchctl bootout gui/${uid}/${PROC_LABEL}, then rerun this script"
    fi
  else
    run launchctl enable "gui/${uid}/${PROC_LABEL}" || true
    if ! run launchctl bootstrap "gui/${uid}" "$proc_plist"; then
      # Rule 58: no GUI login session (SSH only): continue as --no-service.
      warn "loading ${PROC_LABEL} failed (no GUI login session? log in at the console, then rerun)"
      manual_start
      return 0
    fi
  fi
  # Rule 57: a loaded latticed stays unless stale.
  if [ "$dry_run" = 1 ]; then
    echo "# if latticed or latticed-proc changed, latticed-proc upgraded, or ${DAEMON_LABEL} is not loaded:"
  elif ! latticed_stale \
    && launchctl print "gui/${uid}/${DAEMON_LABEL}" >/dev/null 2>&1; then
    echo "latticed is current and loaded: left running"
    return 0
  fi
  # Not loaded yet on a first install: nothing to boot out.
  run launchctl bootout "gui/${uid}/${DAEMON_LABEL}" 2>/dev/null || true
  [ "$dry_run" = 1 ] || launchd_wait_gone "$DAEMON_LABEL"
  run launchctl enable "gui/${uid}/${DAEMON_LABEL}" || true
  run launchctl bootstrap "gui/${uid}" "$daemon_plist" \
    || warn "loading ${DAEMON_LABEL} failed (see ${logs_dir}/daemon.log)"
}

services_install() {
  [ -n "${HOME:-}" ] || { warn "HOME is not set: worker services skipped"; manual_start; return 0; }
  case "$os" in
    Linux) systemd_install ;;
    Darwin) launchd_install ;;
    *) warn "no worker services for ${os}"; manual_start ;;
  esac
}

base_url() { echo "${BASE}/download/${version}"; }

echo "target:     ${target}"
echo "components:${plan}"
echo "bin dir:    ${bin_dir}"
case "$plan" in *deck*) echo "app dir:    ${app_dir}" ;; esac
want_worker=0
case "$plan" in *worker*) want_worker=1 ;; esac
if [ "$dry_run" = 1 ]; then
  # Rule 53g: no network, so no versions.txt: print what is installed and where a changed
  # binary would come from.
  if [ "$version" = stable ]; then echo "version:    stable (dev when no stable release exists)"
  else echo "version:    ${version}"; fi
  for c in $plan; do
    if [ "$c" = deck ]; then
      echo "deck:       always replaced, from $(base_url)/$(asset_of deck)"
      continue
    fi
    for b in $(bins_of "$c"); do
      v=$(installed_version "$b")
      if [ -n "$v" ]; then echo "${b}: installed ${v}; from $(base_url)/$(asset_of "$b") unless ${version} lists ${v}"
      else echo "${b}: installed none; from $(base_url)/$(asset_of "$b")"; fi
    done
  done
  if [ "$want_worker" = 1 ]; then
    # Rule 53: print the relay it would write; ask nothing.
    if [ -e "$(config_file)" ]; then echo "relay:      kept ($(config_file) exists)"
    else echo "relay:      ${relay:-none} (would run: lattice config set relay.addr ${relay:-none})"; fi
    [ "$no_service" = 1 ] || services_install
  fi
  exit 0
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT INT TERM

# Rules 53b-53c: the channel's versions.txt; `stable` falls back to `dev` only while it does
# not exist (HTTP 404).
if fetch_or_404 "$(base_url)/versions.txt" "${tmp}/versions.txt"; then st=0; else st=$?; fi
if [ "$st" = 4 ] && [ "$version" = stable ]; then
  echo "install.sh: no stable release yet, using the rolling dev build" >&2
  version=dev
  fetch "$(base_url)/versions.txt" "${tmp}/versions.txt" || die "download failed: $(base_url)/versions.txt"
elif [ "$st" != 0 ]; then
  die "download failed: $(base_url)/versions.txt"
fi
echo "version:    ${version}"

download() { # $1 = asset; verifies its sha256
  url="$(base_url)/$1"
  fetch "$url" "${tmp}/$1" || die "download failed: ${url}"
  fetch "${url}.sha256" "${tmp}/$1.sha256" || die "download failed: ${url}.sha256"
  expected=$(awk '{print $1}' "${tmp}/$1.sha256")
  if command -v sha256sum >/dev/null 2>&1; then actual=$(sha256sum "${tmp}/$1" | awk '{print $1}')
  elif command -v shasum >/dev/null 2>&1; then actual=$(shasum -a 256 "${tmp}/$1" | awk '{print $1}')
  else die "need sha256sum or shasum to verify the download"; fi
  [ -n "$expected" ] && [ "$expected" = "$actual" ] || die "checksum mismatch for $1 (expected ${expected}, got ${actual})"
}

# Rule 53d: fetches binary $1 into ${tmp}/x unless its installed build version is the
# channel's; adds it to `todo`.
todo=""
stage_bin() { # $1 = binary
  b="$1"
  want=$(awk -v b="$b" '$1 == b { print $2; exit }' "${tmp}/versions.txt")
  [ -n "$want" ] || die "$(base_url)/versions.txt lists no ${b}"
  if [ "$(installed_version "$b")" = "$want" ]; then
    echo "${b} ${want} is current"
    return 0
  fi
  asset=$(asset_of "$b")
  download "$asset"
  mkdir -p "${tmp}/x"
  tar -xzf "${tmp}/${asset}" -C "${tmp}/x" "$b"
  echo "$want" > "${tmp}/x/${b}.version"
  todo="${todo} ${b}"
}

# Replaces binary $1 with the staged one.
replace_bin() { # $1 = binary
  b="$1"
  mkdir -p "$bin_dir"
  # Rule 17 (docs/architecture/14-proc-state.md): a new latticed-proc whose resume fails
  # runs the replaced binary, kept beside it. The same binary again keeps the older .prev;
  # the rename below replaces the binary in one step.
  if [ "$b" = latticed-proc ] && [ -e "${bin_dir}/${b}" ] \
    && ! cmp -s "${bin_dir}/${b}" "${tmp}/x/${b}"; then
    cp -p "${bin_dir}/${b}" "${bin_dir}/${b}.prev"
  fi
  mv -f "${tmp}/x/${b}" "${bin_dir}/.${b}.new"
  chmod 755 "${bin_dir}/.${b}.new"
  mv -f "${bin_dir}/.${b}.new" "${bin_dir}/${b}"
  changed="${changed} ${b}"
  echo "installed ${bin_dir}/${b} $(cat "${tmp}/x/${b}.version")"
}

# Rule 53e: every line and every asset first; nothing is replaced before all succeeded.
for c in $plan; do
  case "$c" in
    worker|relay) for b in $(bins_of "$c"); do stage_bin "$b"; done ;;
    # Rule 53f: the deck has no --version, so it is always replaced.
    deck) download "$(asset_of deck)" ;;
  esac
done
for b in $todo; do replace_bin "$b"; done
case "$plan" in
  *deck*)
    mkdir -p "$app_dir"
    rm -rf "${app_dir}/Lattice.app"
    ditto -x -k "${tmp}/$(asset_of deck)" "$app_dir"
    echo "installed ${app_dir}/Lattice.app"
    ;;
esac

case "$plan" in
  *worker*|*relay*)
    case ":${PATH}:" in
      *":${bin_dir}:"*) ;;
      *) echo "add it to your PATH:  export PATH=\"${bin_dir}:\$PATH\"" ;;
    esac ;;
esac
if [ "$want_worker" = 1 ]; then
  configure_relay
  # Rule 56: --no-service prints how to start both daemons by hand.
  if [ "$no_service" = 1 ]; then manual_start; else services_install; fi
  echo "see docs/specs/core/01-connectivity.md to pair a deck"
fi
