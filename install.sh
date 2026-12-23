#!/bin/sh
# Install Lattice: asks what to install, then downloads it, starts it, and pairs it.
#   curl -fsSL https://raw.githubusercontent.com/idnwit/lattice/main/install.sh | sh
#   ... | sh -s -- deck worker --yes
# Contract: docs/specs/operations/01-install-update.md and 08-user-services.md.
# Everything is a function and `main` is the last line, so a download that stops
# early runs nothing.
set -eu

usage() {
  cat <<'USAGE'
Usage: install.sh [component...] [option...]

Components (asked when none is given):
  deck        the app you look at (Linux x86_64, macOS on Apple silicon)
  worker      runs your terminals (Linux)
  relay       helps machines that cannot reach each other (Linux)
  uninstall   removes services and programs, keeps your configuration

Options:
  --reach local|lan|relay   how decks reach the worker
  --relay udp://IP:PORT     the relay to use
  --pair TEXT               pairing text of the other machine
  --port PORT               UDP port of the worker (default 7100)
  --version dev|vX.Y.Z      what to install (default: the newest version)
  --bin-dir DIR             where programs go (default ~/.local/bin)
  --no-service              do not install background services
  --yes                     ask nothing, accept the defaults
  --dry-run                 print the plan and stop
USAGE
}

say() { printf '%s\n' "$*"; }
step() { printf '\n==> %s\n' "$*"; }
warn() { printf 'warning: %s\n' "$*" >&2; }
die() { printf 'install.sh: %s\n' "$*" >&2; exit 1; }
has() { case " $components " in *" $1 "*) return 0 ;; *) return 1 ;; esac; }

# --- Arguments and platform ---

need_value() { [ "$1" -ge 2 ] || die "$2 needs a value"; }

parse_args() {
  components="" reach="" relay="${LATTICE_RELAY:-}" pair_text="" port=7100
  channel="${LATTICE_VERSION:-}" bin_dir="${LATTICE_BIN_DIR:-$HOME/.local/bin}"
  service=1 yes=0 dry_run=0
  while [ $# -gt 0 ]; do
    case "$1" in
      deck|worker|relay|uninstall) components="$components $1" ;;
      --reach) need_value $# "$1"; reach="$2"; shift ;;
      --relay) need_value $# "$1"; relay="$2"; shift ;;
      --pair) need_value $# "$1"; pair_text="$2"; shift ;;
      --port) need_value $# "$1"; port="$2"; shift ;;
      --version) need_value $# "$1"; channel="$2"; shift ;;
      --bin-dir) need_value $# "$1"; bin_dir="$2"; shift ;;
      --no-service) service=0 ;;
      --yes|-y) yes=1 ;;
      --dry-run) dry_run=1 ;;
      --help|-h) usage; exit 0 ;;
      *) die "unknown argument: $1 (see --help)" ;;
    esac
    shift
  done
  case "$channel" in
    ""|dev) ;;
    v[0-9]*) case "$channel" in *[!0-9A-Za-z.+-]*) die "--version is dev or a version such as v0.2.0" ;; esac ;;
    *) die "--version is dev or a version such as v0.2.0" ;;
  esac
  case "$reach" in ""|local|lan|relay) ;; *) die "--reach is local, lan, or relay" ;; esac
  case "$port" in ""|0*|*[!0-9]*|??????*) die "--port is a number from 1 to 65535" ;; esac
  [ "$port" -le 65535 ] || die "--port is a number from 1 to 65535"
  case "$bin_dir" in /*) ;; *) bin_dir="$PWD/$bin_dir" ;; esac
}

detect_platform() {
  os=$(uname -s) arch=$(uname -m)
  # A shell under Rosetta reports x86_64 on Apple silicon.
  if [ "$os" = Darwin ] && [ "$(sysctl -n hw.optional.arm64 2>/dev/null || echo 0)" = 1 ]; then
    arch=arm64
  fi
  deck_asset="" target=""
  case "$os/$arch" in
    Linux/x86_64|Linux/amd64)
      target=x86_64-unknown-linux-musl deck_asset=lattice-deck-x86_64-unknown-linux-gnu.tar.gz ;;
    Linux/aarch64|Linux/arm64) target=aarch64-unknown-linux-musl ;;
    Darwin/arm64) target=aarch64-apple-darwin deck_asset=lattice-deck-aarch64-apple-darwin.zip ;;
    *) die "no build for $os $arch yet; build from source instead" ;;
  esac
  if [ "$os" = Darwin ]; then
    data_home="$HOME/Library/Application Support"
  else
    data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
  fi
  # A deck and a worker have different identities, so they never share a directory.
  deck_dir="${LATTICE_DATA_DIR:-$data_home/lattice}"
  worker_dir="$data_home/lattice-worker"
  receipts="$data_home/lattice-install"
  units="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
  desktop_file="$data_home/applications/dev.lattice.deck.desktop"
}

# --- Questions: stdin is the curl pipe, so they go through the terminal ---

can_ask() { [ "$yes" = 0 ] && (exec </dev/tty) 2>/dev/null; }

ask() { # $1 = prompt; the answer goes to $answer
  printf '%s' "$1" >/dev/tty
  IFS= read -r answer </dev/tty || answer=""
}

confirm() { # $1 = question, $2 = the answer without a terminal: yes or no
  can_ask || { [ "$2" = yes ]; return; }
  if [ "$2" = yes ]; then ask "$1 [Y/n] "; else ask "$1 [y/N] "; fi
  case "$answer" in [Yy]*) return 0 ;; "") [ "$2" = yes ] ;; *) return 1 ;; esac
}

choose_components() {
  [ -z "$components" ] || return 0
  if [ "$os" = Darwin ]; then components=" deck"; return 0; fi
  can_ask || die "say what to install: deck, worker, or relay (see --help)"
  say "What do you want to install on this computer?"
  if [ -n "$deck_asset" ]; then
    say "  1) Everything: open and run terminals here (recommended)"
    say "  2) Deck only: control other machines from here"
  fi
  say "  3) Worker only: run terminals here, open them from another machine"
  say "  4) Relay: help machines that cannot reach each other"
  while [ -z "$components" ]; do
    if [ -n "$deck_asset" ]; then ask "Choice [1]: "; else ask "Choice [3]: "; fi
    case "$answer/$deck_asset" in
      3/*|/) components=" worker" ;;
      4/*) components=" relay" ;;
      1/?*|/?*) components=" deck worker" ;;
      2/?*) components=" deck" ;;
      *) say "Please type one of the numbers above." ;;
    esac
  done
}

check_components() {
  if has deck && [ -z "$deck_asset" ]; then die "there is no deck build for $os $arch yet"; fi
  if [ "$os" = Darwin ] && { has worker || has relay; }; then
    die "the worker and the relay run on Linux only for now"
  fi
}

valid_relay() {
  printf '%s\n' "$1" | grep -Eq '^udp://([0-9]{1,3}\.){3}[0-9]{1,3}:[1-9][0-9]{0,4}$'
}

ask_relay() {
  while ! valid_relay "$relay"; do
    [ -z "$relay" ] || warn "'$relay' does not look like udp://203.0.113.7:7000"
    can_ask || die "a relay is needed: --relay udp://IP:PORT"
    ask "Relay address (udp://IP:PORT): "
    relay="$answer"
  done
}

choose_reach() {
  has worker || return 0
  [ ! -e "$worker_dir/config.toml" ] || return 0
  if [ -z "$reach" ]; then
    if [ -n "$relay" ]; then reach=relay
    elif has deck; then reach=local
    elif can_ask; then
      say "How will your deck reach this computer?"
      say "  1) Same network, or a VPN (recommended)"
      say "  2) From anywhere, through a relay you run"
      ask "Choice [1]: "
      case "$answer" in 2) reach=relay ;; *) reach=lan ;; esac
    else reach=lan; fi
  fi
  [ "$reach" != relay ] || ask_relay
}

# The newest 10 versions, newest first. Other releases, such as dev, have no v<number> tag.
list_versions() {
  fetch "${LATTICE_RELEASES_API:-https://api.github.com/repos/idnwit/lattice/releases?per_page=100}" "$tmp/releases" || return 1
  tr ',' '\n' <"$tmp/releases" | sed -n 's/.*"tag_name": *"\(v[0-9][0-9A-Za-z.+-]*\)".*/\1/p' | head -n 10
}

# Default: dev stays dev on a later run; otherwise the newest version, or dev while none exists.
choose_version() {
  if [ -z "$channel" ] && [ "$dry_run" = 1 ]; then channel="newest"; return 0; fi
  if [ -z "$channel" ]; then
    if ! versions=$(list_versions); then
      can_ask || die "the list of versions could not be read; name one with --version"
      warn "the list of versions could not be read, so only dev is offered"
      versions=""
    fi
    default=1
    if [ -z "$versions" ] || [ "$(cat "$receipts/version" 2>/dev/null)" = dev ]; then default=0; fi
    if can_ask; then
      say "Which version?"
      say "  0) dev: the newest build of main, updated with every change"
      number=0
      for version in $versions; do number=$((number + 1)); say "  $number) $version"; done
    fi
    while [ -z "$channel" ]; do
      if can_ask; then ask "Choice [$default]: "; else answer=""; fi
      case "${answer:=$default}" in
        0) channel=dev ;;
        0?*|*[!0-9]*|???*) ;;
        *) channel=$(printf '%s\n' "$versions" | sed -n "${answer}p") ;;
      esac
      [ -n "$channel" ] || say "Please type one of the numbers above."
    done
  fi
  base_url="${LATTICE_RELEASES_URL:-https://github.com/idnwit/lattice/releases/download}/$channel"
}

lan_ip() {
  ip=$(ip -4 route get 192.0.2.1 2>/dev/null | sed -n 's/.* src \([0-9.]*\).*/\1/p' | head -n 1)
  [ -n "$ip" ] || ip=$(hostname -I 2>/dev/null | awk '{print $1}')
  [ -n "$ip" ] || die "no network address found; use --reach relay or --reach local"
  say "$ip"
}

show_plan() {
  step "Plan"
  if has deck; then
    if [ "$os" = Darwin ]; then say "  deck    $HOME/Applications/Lattice.app"
    else say "  deck    $bin_dir/lattice-deck, and an entry in your app menu"; fi
  fi
  if has worker; then
    say "  worker  $bin_dir/latticed, $bin_dir/latticed-proc"
    if [ -e "$worker_dir/config.toml" ]; then say "          keeps $worker_dir/config.toml"
    else say "          reached by: $reach"; fi
  fi
  if has relay; then say "  relay   $bin_dir/lattice-relay on UDP port 7000"; fi
  if has worker || has relay; then
    if [ "$service" = 1 ]; then say "  services start now and with the computer, for your user only"
    else say "  no services: you start the programs yourself"; fi
  fi
  say "  version $channel"
}

# --- Download: every asset first, nothing is replaced before all are verified ---

fetch() { # $1 = url, $2 = file
  if command -v curl >/dev/null 2>&1; then curl -fsSL --retry 2 "$1" -o "$2"
  elif command -v wget >/dev/null 2>&1; then wget -q "$1" -O "$2"
  else die "curl or wget is needed"; fi
}

sha256() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1"; else shasum -a 256 "$1"; fi | awk '{print $1}'
}

installed_path() { # $1 = program name
  if [ "$1/$os" = lattice-deck/Darwin ]; then
    say "$HOME/Applications/Lattice.app/Contents/MacOS/lattice-deck"
  else say "$bin_dir/$1"; fi
}

# A receipt holds the checksum of the asset and of the program it installed.
is_current() { # $1 = program, $2 = published checksum
  file=$(installed_path "$1")
  [ -x "$file" ] && [ -f "$receipts/$1" ] && [ "$(cat "$receipts/$1")" = "$2 $(sha256 "$file")" ]
}

stage() { # $1 = program, $2 = asset
  fetch "$base_url/$2.sha256" "$tmp/$1.sha256" || die "download failed: $base_url/$2.sha256"
  want=$(awk '{print $1; exit}' "$tmp/$1.sha256")
  if is_current "$1" "$want"; then say "  $1 is up to date"; return 0; fi
  say "  downloading $1"
  fetch "$base_url/$2" "$tmp/$2" || die "download failed: $base_url/$2"
  [ "$(sha256 "$tmp/$2")" = "$want" ] || die "wrong checksum for $2; nothing was changed, please try again"
  case "$2" in
    *.zip) ditto -x -k "$tmp/$2" "$tmp/new" ;;
    *) tar -xzf "$tmp/$2" -C "$tmp/new" "$1" ;;
  esac
  printf '%s' "$want" >"$tmp/$1.want"
  changed="$changed $1"
}

is_changed() { case " $changed " in *" $1 "*) return 0 ;; *) return 1 ;; esac; }

replace() { # $1 = program
  file=$(installed_path "$1")
  if [ "$1/$os" = lattice-deck/Darwin ]; then
    mkdir -p "$HOME/Applications"
    rm -rf "${HOME:?}/Applications/Lattice.app"
    mv "$tmp/new/Lattice.app" "$HOME/Applications/Lattice.app"
  else
    mkdir -p "$bin_dir"
    # A rename in one directory also replaces a program that is running.
    cp "$tmp/new/$1" "$bin_dir/.$1.new"
    chmod 755 "$bin_dir/.$1.new"
    mv -f "$bin_dir/.$1.new" "$file"
  fi
  mkdir -p "$receipts"
  printf '%s %s' "$(cat "$tmp/$1.want")" "$(sha256 "$file")" >"$receipts/$1"
}

install_programs() {
  step "Programs"
  mkdir "$tmp/new"
  changed=""
  stage lattice "lattice-$target.tar.gz"
  if has worker; then
    stage latticed "latticed-$target.tar.gz"
    stage latticed-proc "latticed-proc-$target.tar.gz"
  fi
  if has relay; then stage lattice-relay "lattice-relay-$target.tar.gz"; fi
  if has deck; then stage lattice-deck "$deck_asset"; fi
  for name in $changed; do replace "$name"; done
  mkdir -p "$receipts"
  printf '%s' "$channel" >"$receipts/version"
}

# --- Configuration and pairing ---

cli() { # $1 = data dir, then the command
  dir="$1"; shift
  "$bin_dir/lattice" --data-dir "$dir" "$@"
}

# Decks show this name; the host part of the machine name always fits PAIR-10.
node_name() { uname -n | cut -d. -f1; }

require_role() { # $1 = data dir, $2 = role
  grep -Eq "^role *= *\"$2\"" "$1/config.toml" || die "$1/config.toml is not a $2 configuration; it was left unchanged"
}

configure_worker() {
  if [ ! -e "$worker_dir/config.toml" ]; then
    case "$reach" in
      local) set -- --chain "/ip4/127.0.0.1/udp/$port" ;;
      lan) lan=$(lan_ip); set -- --chain "/ip4/$lan/udp/$port" ;;
      relay)
        hop=${relay#udp://}
        set -- --chain "/ip4/${hop%:*}/udp/${hop##*:}/relay" ;;
    esac
    (umask 077 && mkdir -p "$worker_dir")
    cli "$worker_dir" init --role worker --name "$(node_name)" "$@"
    if [ "$reach" = relay ]; then cli "$worker_dir" config set relay.addr "$relay" 2>/dev/null; fi
  fi
  require_role "$worker_dir" worker
  # The bind address follows the configured addresses, also on a later run.
  own=$(grep '^chains' "$worker_dir/config.toml" | grep -Eo '/ip4/[0-9.]+/udp/[0-9]+(/relay)?' | grep -v '/relay$' | head -n 1 || true)
  case "$own" in
    /ip4/127.*) bind="127.0.0.1:${own##*/}" ;;
    "") bind="0.0.0.0:$port" ;;
    *) bind="0.0.0.0:${own##*/}" ;;
  esac
}

configure_deck() {
  if [ ! -e "$deck_dir/config.toml" ]; then
    (umask 077 && mkdir -p "$deck_dir")
    cli "$deck_dir" init --role deck --name "$(node_name)"
  fi
  require_role "$deck_dir" deck
}

pin() { # $1 = data dir, $2 = pairing text
  cli "$1" pair add "$2" 2>"$tmp/pair" || die "pairing failed: $(cat "$tmp/pair")"
}

# A relayed worker needs the same relay on the deck; an existing one is kept.
share_relay() {
  hop=$(printf '%s' "$pair_text" | sed -n 's|.*@/ip4/\([0-9.]*\)/udp/\([0-9]*\)/relay".*|udp://\1:\2|p')
  want_relay="${relay:-$hop}"
  [ -n "$want_relay" ] || return 0
  if ! grep -q '^\[relay\]' "$deck_dir/config.toml"; then
    cli "$deck_dir" config set relay.addr "$want_relay" 2>/dev/null || die "the relay $want_relay was refused"
  elif ! grep -qF "\"$want_relay\"" "$deck_dir/config.toml"; then
    warn "this deck keeps another relay; the new worker needs $want_relay"
  fi
}

pair_nodes() {
  if has deck && has worker; then
    pin "$deck_dir" "$(cli "$worker_dir" pair)"
    pin "$worker_dir" "$(cli "$deck_dir" pair)"
    return 0
  fi
  if has deck && [ -z "$pair_text" ] && can_ask; then
    say "Paste the pairing text that the worker's installer printed."
    ask "Pairing text (Enter to do this later): "
    pair_text="$answer"
  fi
  [ -n "$pair_text" ] || return 0
  if has worker; then pin "$worker_dir" "$pair_text"; return 0; fi
  pin "$deck_dir" "$pair_text"
  share_relay
}

# --- Services and the app menu ---

unit() { # $1 = name, $2 = description, $3 = extra [Unit] lines, $4 = extra [Service] lines, then the command
  name="$1" about="$2" unit_extra="$3" service_extra="$4"; shift 4
  command_line=""
  for word in "$@"; do command_line="$command_line \"$(printf '%s' "$word" | sed 's/[%]/%%/g')\""; done
  mkdir -p "$units"
  cat >"$units/$name.service" <<UNIT
[Unit]
Description=$about
StartLimitIntervalSec=60
StartLimitBurst=10
$unit_extra

[Service]
ExecStart=${command_line# }
Restart=on-failure
RestartSec=2
$service_extra

[Install]
WantedBy=default.target
UNIT
}

have_systemd() { command -v systemctl >/dev/null 2>&1 && systemctl --user show-environment >/dev/null 2>&1; }

manual_start() {
  say "Start these yourself, in this order:"
  if has relay; then say "  $bin_dir/lattice-relay --listen 0.0.0.0:7000"; fi
  if has worker; then
    say "  $bin_dir/latticed-proc --data-dir '$worker_dir' serve"
    say "  $bin_dir/latticed --data-dir '$worker_dir' run --bind $bind"
  fi
}

start_unit() { # $1 = unit; starts it, or restarts a running one
  systemctl --user enable --quiet "$1"
  systemctl --user restart "$1" || warn "$1 did not start; see: journalctl --user -u $1"
}

# Restarting latticed-proc ends every program in every terminal, so it needs a yes.
start_proc() {
  if ! systemctl --user is-active --quiet latticed-proc; then start_unit latticed-proc; return 0; fi
  is_changed latticed-proc || return 0
  if confirm "Restart latticed-proc now? This ends every program in your open terminals." no; then
    start_unit latticed-proc
  else
    say "  latticed-proc keeps running the old version. When your terminals are free, run:"
    say "    systemctl --user restart latticed-proc latticed"
  fi
}

start_services() {
  has worker || has relay || return 0
  step "Services"
  if [ "$service" = 0 ]; then manual_start; return 0; fi
  if ! have_systemd; then warn "no systemd user session here, so no services were installed"; manual_start; return 0; fi
  if has relay; then
    unit lattice-relay "Lattice relay" "" "" "$bin_dir/lattice-relay" --listen 0.0.0.0:7000
  fi
  if has worker; then
    # KillMode=process: stopping the daemon leaves programs that detached themselves, such as tmux.
    unit latticed-proc "Lattice process daemon" "" "KillMode=process" \
      "$bin_dir/latticed-proc" --data-dir "$worker_dir" serve
    unit latticed "Lattice worker" "Wants=latticed-proc.service
After=latticed-proc.service" "" "$bin_dir/latticed" --data-dir "$worker_dir" run --bind "$bind"
  fi
  systemctl --user daemon-reload
  if has relay; then start_unit lattice-relay; fi
  if has worker; then start_proc; start_unit latticed; fi
  if [ "$(loginctl show-user "$(id -un)" --property=Linger --value 2>/dev/null)" = yes ] ||
    loginctl enable-linger >/dev/null 2>&1; then say "  running, and will start with the computer"
  else say "  running. To start with the computer, run once: sudo loginctl enable-linger $(id -un)"; fi
}

install_menu_entry() {
  if [ "$os" = Darwin ]; then return 0; fi
  mkdir -p "$(dirname "$desktop_file")"
  cat >"$desktop_file" <<ENTRY
[Desktop Entry]
Type=Application
Name=Lattice
Comment=Peer-to-peer terminal
Exec="$bin_dir/lattice-deck"
Icon=utilities-terminal
Terminal=false
Categories=System;TerminalEmulator;
ENTRY
}

# The deck needs three system libraries and the Vulkan loader.
check_deck_libraries() {
  if [ "$os" = Darwin ]; then return 0; fi
  missing=$(ldd "$bin_dir/lattice-deck" 2>/dev/null | awk '/not found/ {print $1}' | sort -u | tr '\n' ' ')
  # Vulkan is loaded at run time, so ldd does not list it.
  if ! { /sbin/ldconfig -p 2>/dev/null || true; } | grep -q 'libvulkan\.so\.1'; then missing="${missing}libvulkan.so.1 "; fi
  [ -n "$missing" ] || return 0
  say "  The deck needs system libraries that are missing: $missing"
  if command -v apt-get >/dev/null 2>&1; then
    # A new machine may have no package lists yet.
    fix="apt-get update -qq && apt-get install -y -qq libxcb1 libxkbcommon0 libxkbcommon-x11-0 libvulkan1 mesa-vulkan-drivers"
  elif command -v dnf >/dev/null 2>&1; then
    fix="dnf install -y libxcb libxkbcommon libxkbcommon-x11 vulkan-loader mesa-vulkan-drivers"
  elif command -v pacman >/dev/null 2>&1; then
    fix="pacman -S --needed libxcb libxkbcommon libxkbcommon-x11 vulkan-icd-loader"
  else say "  Install them with your package manager."; return 0; fi
  [ "$(id -u)" = 0 ] || fix="sudo sh -c '$fix'"
  say "  This installs them: $fix"
  if can_ask && confirm "  Run it now?" yes; then
    # The command is one of the fixed texts above.
    sh -c "$fix" </dev/tty || warn "that failed; the deck may not start"
  fi
}

# --- The end ---

finish_deck() {
  if [ -z "$pair_text" ]; then
    say "Install a worker on the machine that runs your terminals, then run this script here again"
    say "with the pairing text it prints."
    return 0
  fi
  say "One step is left. Run this on the worker, so that it trusts this deck:"
  say ""
  say "  \"\$HOME/.local/bin/lattice\" --data-dir \"\$HOME/.local/share/lattice-worker\" pair add '$(cli "$deck_dir" pair)' && systemctl --user restart latticed"
  say ""
  say "Then open Lattice."
}

finish() {
  step "Done"
  if has deck && has worker; then
    say "Open Lattice from your app menu, or run: $bin_dir/lattice-deck"
    say "This computer is already paired. If Lattice is open, close it and open it again."
  elif has deck; then finish_deck
  elif has worker && [ -z "$pair_text" ]; then
    say "Next, run this installer on the computer you want to work from, choose the deck,"
    say "and paste this pairing text when it asks:"
    say ""
    cli "$worker_dir" pair
    say ""
  fi
  if has relay; then
    say "Relay address for your other machines: udp://$(lan_ip):7000"
    say "Behind a router, use the public address and forward UDP port 7000."
  fi
  case ":$PATH:" in *":$bin_dir:"*) ;; *) say "To use the commands by name, add $bin_dir to your PATH." ;; esac
}

uninstall() {
  say "This removes the Lattice programs and services, and ends running terminals."
  [ "$yes" = 1 ] || confirm "Continue?" no || die "nothing was removed (use --yes without a terminal)"
  for name in latticed latticed-proc lattice-relay; do
    [ -f "$units/$name.service" ] || continue
    systemctl --user disable --now --quiet "$name" 2>/dev/null || true
    rm -f "${units:?}/${name:?}.service"
  done
  if have_systemd; then systemctl --user daemon-reload; fi
  # Only programs that this script installed have a receipt.
  for name in lattice latticed latticed-proc lattice-relay lattice-deck; do
    [ -f "$receipts/$name" ] || continue
    if [ "$name/$os" = lattice-deck/Darwin ]; then rm -rf "${HOME:?}/Applications/Lattice.app"
    else rm -f "${bin_dir:?}/${name:?}"; fi
    if [ "$name" = lattice-deck ]; then rm -f "${desktop_file:?}"; fi
    rm -f "${receipts:?}/${name:?}"
  done
  rm -f "${receipts:?}/version"
  say "Done. Your configuration and logs are still in $deck_dir and $worker_dir."
}

main() {
  [ -n "${HOME:-}" ] || die "HOME is not set"
  parse_args "$@"
  detect_platform
  if has uninstall; then uninstall; return 0; fi
  tmp=$(mktemp -d)
  trap 'rm -rf "${tmp:?}"' EXIT
  trap 'exit 130' INT TERM
  choose_components
  check_components
  choose_version
  choose_reach
  show_plan
  if [ "$dry_run" = 1 ]; then return 0; fi
  confirm "Continue?" yes || die "nothing was changed"
  install_programs
  if has worker; then configure_worker; fi
  if has deck; then configure_deck; check_deck_libraries; install_menu_entry; fi
  if has worker || has deck; then pair_nodes; fi
  start_services
  finish
}

main "$@"
