#!/usr/bin/env bash
# The everyday commands, for Git Bash, WSL, Linux and macOS. dev.ps1 is the
# same for PowerShell. Settings come from rs/.env (copy rs/.env.example).
#
#   rs/scripts/dev.sh app                      the desktop App
#   rs/scripts/dev.sh server                   the Server, with the Web App if it is built
#   rs/scripts/dev.sh web                      build the Web App, then serve it
#   rs/scripts/dev.sh tools                    fetch the pinned yt-dlp and Deno
#   rs/scripts/dev.sh listen <wav> [s]         stretch listening test
#   rs/scripts/dev.sh listen-effects <wav> [s] Effects listening test
#   rs/scripts/dev.sh check                    fmt, clippy and tests, as CI runs them
set -euo pipefail
rs="$(cd "$(dirname "$0")/.." && pwd)"
root="$(dirname "$rs")"

case "$(uname -s)" in
  Linux) os=linux ;;
  Darwin) os=macos ;;
  MINGW* | MSYS* | CYGWIN*) os=windows ;;
  *) os=unknown ;;
esac
case "$(uname -m)" in
  x86_64 | amd64) arch=x86_64 ;;
  arm64 | aarch64) arch=aarch64 ;;
  *) arch=unknown ;;
esac
platform="$os-$arch"
exe=""
if [ "$os" = windows ]; then
  exe=".exe"
  # E:/... rather than /e/...: what Windows programs such as cargo and yt-dlp read.
  rs="$(cd "$rs" && pwd -W)"; root="$(dirname "$rs")"
fi

# Under WSL the repo sits on a Windows drive; building Linux artifacts into the
# same target/ would double its size there, so they go to WSL's own disk.
if [ "$os" = linux ] && grep -qi microsoft /proc/version 2>/dev/null && [ -z "${CARGO_TARGET_DIR:-}" ]; then
  export CARGO_TARGET_DIR="$HOME/.cache/akapela-target"
fi

# Whether rs/.env (or the shell) already says where a variable points.
configured() {
  [ -n "${!1:-}" ] || { [ -f "$rs/.env" ] && grep -Eq "^[[:space:]]*(export[[:space:]]+)?$1=." "$rs/.env"; }
}

tools_dir="$rs/target/dev-tools/$platform"
fetch_tools() {
  if [ ! -x "$tools_dir/yt-dlp$exe" ] || [ ! -x "$tools_dir/deno$exe" ]; then
    (cd "$rs" && cargo run --quiet -p akapela-server --bin fetch-binaries -- "$tools_dir")
  fi
}

absolute() {
  [ -f "$1" ] || { echo "No such file: $1" >&2; exit 1; }
  echo "$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
}

command="${1:-help}"; shift || true
case "$command" in
  app)
    cd "$rs" && exec cargo run -p akapela-app "$@"
    ;;
  server)
    if ! configured AKAPELA_YTDLP; then
      fetch_tools
      export AKAPELA_YTDLP="$tools_dir/yt-dlp$exe"
      configured AKAPELA_JS_RUNTIME || export AKAPELA_JS_RUNTIME="$tools_dir/deno$exe"
    fi
    web=()
    [ -f "$rs/target/web/index.html" ] && web=(--web target/web)
    cd "$rs" && exec cargo run -p akapela-server -- ${web[@]+"${web[@]}"} "$@"
    ;;
  web)
    "$rs/scripts/build-web.sh" "$@"
    exec "$0" server
    ;;
  tools)
    fetch_tools
    echo "yt-dlp and Deno are in $tools_dir"
    ;;
  listen | listen-effects)
    [ $# -ge 1 ] || { echo "usage: dev.sh $command <backing.wav> [seconds]" >&2; exit 2; }
    wav="$(absolute "$1")"; shift
    script=listening-test.sh; [ "$command" = listen-effects ] && script=effects-listening-test.sh
    cd "$root" && exec "$rs/scripts/$script" "$wav" "$@"
    ;;
  check)
    cd "$rs"
    cargo fmt --all --check
    cargo clippy --workspace --all-targets -- -D warnings
    cargo test --workspace
    ;;
  help | -h | --help)
    sed -n '2,11p' "$0" | sed 's/^# \{0,1\}//'
    ;;
  *)
    echo "Unknown command: $command (try: dev.sh help)" >&2
    exit 2
    ;;
esac
