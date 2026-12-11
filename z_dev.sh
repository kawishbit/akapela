#!/usr/bin/env bash
#
# One command to run Akapela locally -- the web app or the desktop app --
# and to clean up a dev server left running behind you.
#
#   ./z_dev.sh               the web app (`pnpm dev`), in this terminal
#   ./z_dev.sh desktop       the desktop window over a hot-reloading dev server
#   ./z_dev.sh stop          stop the dev server (and Dashboard) for this repo
#
# Options:
#   --telemetry            also start the standalone Aspire Dashboard in
#                          Docker and point the app's OpenTelemetry at it:
#                          traces and logs at http://localhost:18888, until
#                          `./z_dev.sh stop`
#   --fresh                stop a dev server already running for this repo
#                          and start a new one
#   --skip-install         skip the `pnpm install` checks
#   --timeout-seconds N    how long `desktop` waits for a dev server it
#                          started to report its port (default 180)
#
# Before starting anything it checks node and pnpm are on PATH, warns about ffmpeg and yt-dlp, runs `pnpm install` only in
# the directories whose package.json or pnpm-lock.yaml changed since their
# last install, and looks for a Nuxt dev server already running for this
# checkout. There can only be one, because they share `.nuxt/`: `web` tells
# you where it is, `desktop` points the window at it, and --fresh replaces it.
#
# `desktop` runs a dev server in the background when none is running and
# stops it when you close the window or press Ctrl+C. Its output goes to a
# log file whose path is printed, and that file is kept.
#
# On Windows (Git Bash) this hands everything to z_dev.ps1, which can see
# Windows processes; Git Bash's own `ps` cannot.

set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

usage() {
  sed -n '3,25p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
}

command="web"
telemetry=0
fresh=0
skip_install=0
timeout_seconds=180

while [[ $# -gt 0 ]]; do
  case "$1" in
    web|desktop|stop) command="$1"; shift ;;
    --telemetry) telemetry=1; shift ;;
    --fresh) fresh=1; shift ;;
    --skip-install) skip_install=1; shift ;;
    --timeout-seconds) timeout_seconds="$2"; shift 2 ;;
    -h|--help) usage; exit 0 ;;
    *) echo "Unknown option: $1" >&2; usage >&2; exit 1 ;;
  esac
done

case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*)
    if ! command -v pwsh >/dev/null 2>&1; then
      echo "On Windows this script needs PowerShell 7 (pwsh): winget install Microsoft.PowerShell" >&2
      exit 1
    fi
    ps_args=("$command")
    [[ $telemetry -eq 1 ]] && ps_args+=(-Telemetry)
    [[ $fresh -eq 1 ]] && ps_args+=(-Fresh)
    [[ $skip_install -eq 1 ]] && ps_args+=(-SkipInstall)
    ps_args+=(-TimeoutSeconds "$timeout_seconds")
    exec pwsh -NoProfile -File "$(cygpath -w "$repo_root/z_dev.ps1")" "${ps_args[@]}"
    ;;
esac

step() { printf '\033[36m==> %s\033[0m\n' "$*"; }
note() { printf '\033[90m    %s\033[0m\n' "$*"; }
warn() { printf '\033[33m    ! %s\033[0m\n' "$*"; }
ok() { printf '\033[32m%s\033[0m\n' "$*"; }
die() { printf '\033[31m%s\033[0m\n' "$*" >&2; exit 1; }

# --- Tools ---------------------------------------------------------------

check_tools() {
  command -v node >/dev/null 2>&1 || die "node is not on PATH. Install Node 22 or later: https://nodejs.org"
  command -v pnpm >/dev/null 2>&1 || die "pnpm is not on PATH. Run \`corepack enable\` (ships with Node), then open a new terminal."
  if [[ $telemetry -eq 1 ]]; then
    command -v docker >/dev/null 2>&1 || die "docker is not on PATH. --telemetry runs the Dashboard in Docker: https://docs.docker.com/get-docker/"
  fi
  # The app starts without these but loses features; only warn.
  command -v ffmpeg >/dev/null 2>&1 || warn "ffmpeg is not on PATH: no Track can be imported and no Mix rendered."
  command -v yt-dlp >/dev/null 2>&1 || warn "yt-dlp is not on PATH: YouTube imports will fail."
}

# --- Installs ------------------------------------------------------------

# pnpm writes node_modules/.modules.yaml on every install, so a manifest or
# lockfile newer than it means the install is out of date.
update_install() {
  local label="$1" dir="$2"
  [[ $skip_install -eq 1 ]] && return 0
  local marker="$dir/node_modules/.modules.yaml"
  if [[ -f "$marker" && ! "$dir/package.json" -nt "$marker" && ! "$dir/pnpm-lock.yaml" -nt "$marker" ]]; then
    return 0
  fi
  step "pnpm install ($label)"
  (cd "$dir" && pnpm install) || die "pnpm install failed in $dir."
  # An install with nothing to do leaves the marker alone; touch it so the
  # next run does not install again.
  [[ -f "$marker" ]] && touch "$marker"
  return 0
}

# --- Telemetry -----------------------------------------------------------

# The standalone Aspire Dashboard: an OTLP collector with a UI, no AppHost.
dashboard_name="akapela-dashboard"
dashboard_image="mcr.microsoft.com/dotnet/aspire-dashboard:13.5"
dashboard_url="http://localhost:18888"

dashboard_running() {
  [[ -n "$(docker ps --filter "name=^${dashboard_name}$" --format '{{.Names}}' 2>/dev/null)" ]]
}

start_dashboard() {
  if ! dashboard_running; then
    step "Starting the Aspire Dashboard in Docker"
    # Anonymous access is fine: it listens on this machine only.
    docker run -d --rm --name "$dashboard_name" \
      -p 127.0.0.1:18888:18888 -p 127.0.0.1:18889:18889 \
      -e ASPIRE_DASHBOARD_UNSECURED_ALLOW_ANONYMOUS=true \
      -e DOTNET_DASHBOARD_UNSECURED_ALLOW_ANONYMOUS=true \
      "$dashboard_image" >/dev/null || die "Could not start the Dashboard container. Is Docker running?"
  fi
  # Docker can fail to bind a host port without failing the run, which would
  # mean traces with nowhere to go.
  if [[ -z "$(docker port "$dashboard_name" 18889/tcp 2>/dev/null)" ]]; then
    docker stop "$dashboard_name" >/dev/null
    die "The Dashboard could not bind port 18889 on this machine; something else holds it."
  fi
  ok "Dashboard: $dashboard_url"
}

stop_dashboard() {
  if command -v docker >/dev/null 2>&1 && dashboard_running; then
    step "Stopping the Aspire Dashboard"
    docker stop "$dashboard_name" >/dev/null
  fi
}

# Everything the app needs to start exporting; unset, it exports nothing.
telemetry_env() {
  if [[ $telemetry -eq 1 ]]; then
    echo "OTEL_EXPORTER_OTLP_ENDPOINT=http://localhost:18889 OTEL_SERVICE_NAME=akapela-app"
  fi
}

# --- Finding a dev server that is already running ------------------------

server_pid=""
server_port=""

listening_ports() {
  local pid="$1"
  if command -v lsof >/dev/null 2>&1; then
    lsof -nP -a -p "$pid" -iTCP -sTCP:LISTEN 2>/dev/null | sed -nE 's/.*:([0-9]+) \(LISTEN\).*/\1/p' | sort -u
  elif command -v ss >/dev/null 2>&1; then
    ss -ltnpH 2>/dev/null | grep "pid=$pid," | sed -nE 's/.*:([0-9]+)[[:space:]].*/\1/p' | sort -u
  fi
}

# Sets server_pid/server_port for a Nuxt dev server running out
# of this checkout, whoever started it. Returns 1 if there is none.
find_dev_server() {
  server_pid="" server_port=""
  local pid args port
  while read -r pid args; do
    [[ "$args" == *"$repo_root/node_modules/"* ]] || continue
    [[ "$args" =~ nuxt(\.mjs)?[[:space:]]+dev([[:space:]]|$) ]] || continue
    server_pid="$pid"
    if [[ "$args" =~ --port[[:space:]]+([0-9]+) ]]; then
      server_port="${BASH_REMATCH[1]}"
    else
      for port in $(listening_ports "$pid"); do
        # A cold Nuxt can be slow to answer; any answer at all will do.
        if curl -s -o /dev/null --max-time 3 "http://localhost:$port/"; then server_port="$port"; break; fi
        [[ -z "$server_port" ]] && server_port="$port"
      done
    fi
    return 0
  done < <(ps -eo pid=,args= 2>/dev/null)
  return 1
}

kill_tree() {
  local pid="$1" child
  for child in $(pgrep -P "$pid" 2>/dev/null || true); do
    kill_tree "$child"
  done
  kill -TERM "$pid" 2>/dev/null || true
}

server_url() { [[ -n "$server_port" ]] && echo "http://localhost:$server_port" || echo "(port not known yet)"; }

stop_dev_server() {
  step "Stopping the dev server on $(server_url) (pid $server_pid)"
  kill_tree "$server_pid"
  # Nuxt's lock would otherwise outlive the process it names.
  rm -f "$repo_root/.nuxt/nuxt.lock"
}

# Returns 0 (and leaves server_* set) if a dev server is still running.
resolve_existing() {
  find_dev_server || return 1
  if [[ $fresh -eq 1 ]]; then
    stop_dev_server
    sleep 1
    return 1
  fi
  return 0
}

existing_hint() {
  ok "A dev server is already running for this repo on $(server_url) (pid $server_pid)."
  note "Only one can run at a time. To replace it: ./z_dev.sh <command> --fresh, or ./z_dev.sh stop"
  [[ $telemetry -eq 1 ]] && warn "Telemetry follows however that server was started; add --fresh to restart it exporting."
  return 0
}

# --- Commands ------------------------------------------------------------

run_web() {
  if resolve_existing; then existing_hint; return 0; fi
  update_install "root" "$repo_root"
  [[ $telemetry -eq 1 ]] && start_dashboard
  step "Starting the web app (Ctrl+C to stop)"
  cd "$repo_root"
  # shellcheck disable=SC2046
  exec env NUXT_LOCK=1 $(telemetry_env) pnpm dev
}

dev_pid=""

cleanup_desktop() {
  if [[ -n "$dev_pid" ]] && kill -0 "$dev_pid" 2>/dev/null; then
    step "Stopping the background dev server (pid $dev_pid)"
    kill_tree "$dev_pid"
    rm -f "$repo_root/.nuxt/nuxt.lock"
  fi
}

run_desktop() {
  update_install "desktop/" "$repo_root/desktop"

  local url
  if resolve_existing; then
    [[ -n "$server_port" ]] || die "A dev server is starting for this repo (pid $server_pid) but has not opened its port yet. Run this again in a moment."
    url="$(server_url)"
    step "Using the dev server already running on $url"
    note "It keeps running after the window closes."
    [[ $telemetry -eq 1 ]] && warn "Telemetry follows however that server was started; --fresh restarts it exporting."
  else
    update_install "root" "$repo_root"
    [[ $telemetry -eq 1 ]] && start_dashboard
    local log="${TMPDIR:-/tmp}"
    log="${log%/}/akapela-dev-server-$(date +%Y%m%d-%H%M%S).log"
    step "Starting the web app in the background"
    note "Its output: $log"
    trap cleanup_desktop EXIT
    trap 'exit 130' INT TERM
    # shellcheck disable=SC2046
    (cd "$repo_root" && exec env NUXT_LOCK=1 $(telemetry_env) pnpm dev) >"$log" 2>&1 &
    dev_pid=$!

    local port="" deadline=$((SECONDS + timeout_seconds)) content
    while [[ $SECONDS -lt $deadline ]]; do
      # Nuxt colours its output, and the escape codes can land inside the URL.
      content="$(sed -E $'s/\x1b\\[[0-9;]*[A-Za-z]//g' "$log" 2>/dev/null || true)"
      if [[ "$content" =~ https?://(localhost|127\.0\.0\.1|\[::1\]):([0-9]+) ]]; then
        port="${BASH_REMATCH[2]}"
        break
      fi
      if ! kill -0 "$dev_pid" 2>/dev/null; then
        cat "$log" >&2
        die "The dev server exited before it started listening (output above)."
      fi
      sleep 0.3
    done
    if [[ -z "$port" ]]; then
      cat "$log" >&2
      die "The dev server did not report a port within ${timeout_seconds}s (output above). Try --timeout-seconds 300 for a cold first start."
    fi
    url="http://localhost:$port"
    ok "Web app is up on $url"
  fi

  step "Starting the desktop window"
  (cd "$repo_root/desktop" && AKAPELA_SERVER_URL="$url" pnpm run dev)
}

run_stop() {
  if find_dev_server; then
    stop_dev_server
  else
    ok "No dev server is running for this repo."
  fi
  stop_dashboard
}

# --- Main ----------------------------------------------------------------

[[ "$command" == "stop" ]] || check_tools

case "$command" in
  web) run_web ;;
  desktop) run_desktop ;;
  stop) run_stop ;;
esac
