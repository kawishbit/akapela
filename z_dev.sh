#!/usr/bin/env bash
#
# Runs Akapela locally.
#
#   ./z_dev.sh               the web app        http://localhost:3000
#   ./z_dev.sh desktop       the desktop window over the web app
#   ./z_dev.sh site          the landing page   http://localhost:3001
#   ./z_dev.sh stop          stop whatever is on 3000 and 3001 (and the Dashboard)
#
#   --telemetry   also run the standalone Aspire Dashboard in Docker
#                 (http://localhost:18888) and send the app's traces to it
#   --preview     with `site`: build the page and serve the result
#
# The ports are fixed in nuxt.config.ts and site/astro.config.mjs, so plain
# `pnpm dev` uses them too. If something is already on the port, it is used
# rather than started again. `pnpm install` runs first wherever package.json
# or pnpm-lock.yaml changed since the last install.
#
# On Windows (Git Bash) this runs z_dev.ps1.

set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
command="web" telemetry=0 preview=0

for arg in "$@"; do
  case "$arg" in
    web|desktop|site|stop) command="$arg" ;;
    --telemetry) telemetry=1 ;;
    --preview) preview=1 ;;
    -h|--help) sed -n '3,19p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "Unknown option: $arg (see --help)" >&2; exit 1 ;;
  esac
done

case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*)
    ps_args=("$command")
    [[ $telemetry -eq 1 ]] && ps_args+=(-Telemetry)
    [[ $preview -eq 1 ]] && ps_args+=(-Preview)
    exec pwsh -NoProfile -File "$(cygpath -w "$repo_root/z_dev.ps1")" "${ps_args[@]}"
    ;;
esac

app_port=3000
site_port=3001
dashboard=akapela-dashboard

step() { printf '\033[36m==> %s\033[0m\n' "$*"; }

for tool in node pnpm; do
  command -v "$tool" >/dev/null || { echo "$tool is not on PATH." >&2; exit 1; }
done

# pnpm writes node_modules/.modules.yaml on every install, so a newer manifest
# or lockfile means the install is out of date.
update_install() {
  local dir="$1" marker="$1/node_modules/.modules.yaml"
  if [[ -f "$marker" && ! "$dir/package.json" -nt "$marker" && ! "$dir/pnpm-lock.yaml" -nt "$marker" ]]; then
    return 0
  fi
  step "pnpm install in $dir"
  (cd "$dir" && pnpm install)
  # A no-op install leaves the marker alone; touch it so this does not repeat.
  touch "$marker"
}

listener() { lsof -ti "tcp:$1" -sTCP:LISTEN 2>/dev/null | head -1; }

stop_port() {
  local pid
  pid="$(listener "$1")"
  [[ -z "$pid" ]] && return 0
  step "Stopping what is on port $1 (pid $pid)"
  kill "$pid"
}

start_dashboard() {
  if [[ -z "$(docker ps -q --filter "name=^${dashboard}$")" ]]; then
    step "Starting the Aspire Dashboard"
    docker run -d --rm --name "$dashboard" -p 127.0.0.1:18888:18888 -p 127.0.0.1:18889:18889 \
      -e ASPIRE_DASHBOARD_UNSECURED_ALLOW_ANONYMOUS=true \
      mcr.microsoft.com/dotnet/aspire-dashboard:13.5 >/dev/null
  fi
  echo "Dashboard: http://localhost:18888"
  export OTEL_EXPORTER_OTLP_ENDPOINT=http://localhost:18889 OTEL_SERVICE_NAME=akapela-app
}

case "$command" in
  web)
    if [[ -n "$(listener $app_port)" ]]; then echo "The web app is already running: http://localhost:$app_port"; exit 0; fi
    update_install "$repo_root"
    [[ $telemetry -eq 1 ]] && start_dashboard
    cd "$repo_root" && exec pnpm dev
    ;;

  desktop)
    update_install "$repo_root/desktop"
    server_pid=""
    if [[ -z "$(listener $app_port)" ]]; then
      update_install "$repo_root"
      [[ $telemetry -eq 1 ]] && start_dashboard
      step "Starting the web app in the background on http://localhost:$app_port"
      (cd "$repo_root" && exec pnpm dev) >/dev/null 2>&1 &
      server_pid=$!
      trap '[[ -n "$server_pid" ]] && pkill -P "$server_pid"; kill "$server_pid" 2>/dev/null || true' EXIT
    fi
    # The window waits for the web app on its own and opens it once it answers.
    cd "$repo_root/desktop" && AKAPELA_SERVER_URL="http://localhost:$app_port" pnpm run dev
    ;;

  site)
    if [[ -n "$(listener $site_port)" ]]; then echo "The landing page is already running: http://localhost:$site_port"; exit 0; fi
    update_install "$repo_root/site"
    cd "$repo_root/site"
    if [[ $preview -eq 1 ]]; then pnpm build && exec pnpm preview; fi
    exec pnpm dev
    ;;

  stop)
    stop_port $app_port
    stop_port $site_port
    if command -v docker >/dev/null && [[ -n "$(docker ps -q --filter "name=^${dashboard}$")" ]]; then
      step "Stopping the Aspire Dashboard"
      docker stop "$dashboard" >/dev/null
    fi
    ;;
esac
