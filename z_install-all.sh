#!/usr/bin/env bash
#
# Runs `pnpm install` in every location this repo needs it.
#
# There is no pnpm workspace here on purpose (see AGENTS.md / ADR 0009):
# desktop/ carries Electron, a several-hundred-megabyte development-only
# dependency the root install (the one the Dockerfile runs) must never see,
# and site/ is the Website, built on its own by Vercel. That means three
# independent `pnpm install`s instead of one, which is easy to forget after a
# fresh clone or a lockfile change. This runs them all: the repo root, then
# desktop/, then site/.
#
# ./z_dev.sh already installs what it needs when it is out of date; this is
# for installing everything up front.
#
# Usage:
#   ./z_install-all.sh [--skip-desktop] [--skip-site]

set -euo pipefail

skip_desktop=0
skip_site=0

for arg in "$@"; do
  case "$arg" in
    --skip-desktop) skip_desktop=1 ;;
    --skip-site) skip_site=1 ;;
    *)
      echo "Unknown option: $arg" >&2
      echo "Usage: $0 [--skip-desktop] [--skip-site]" >&2
      exit 1
      ;;
  esac
done

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

install_in() {
  echo "==> pnpm install ($1)"
  (cd "$2" && pnpm install)
}

install_in "root" "$repo_root"

if [[ "$skip_desktop" -eq 0 ]]; then
  install_in "desktop/" "$repo_root/desktop"
else
  echo "==> Skipping desktop/ (--skip-desktop)"
fi

if [[ "$skip_site" -eq 0 ]]; then
  install_in "site/" "$repo_root/site"
else
  echo "==> Skipping site/ (--skip-site)"
fi

echo "All installs complete."
