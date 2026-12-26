#!/usr/bin/env bash
# Screenshots a page of the Nuxt app and the same page of the Web App, at
# desktop (1280 px) and phone (390 px) width, in Dark and Light, so a slice's
# PR can show the two side by side.
#
#   rs/scripts/screenshots.sh <path> [nuxt origin] [rust origin]
#   rs/scripts/screenshots.sh /library http://localhost:3000 http://localhost:3001
#
# Writes rs/target/screenshots/<page>-<nuxt|rust>-<width>-<dark|light>.png.
# Needs Chrome or Chromium; CHROME names it when it isn't found.
set -euo pipefail
cd "$(dirname "$0")/.."

path="${1:?usage: screenshots.sh <path> [nuxt origin] [rust origin]}"
nuxt="${2:-http://localhost:3000}"
rust="${3:-http://localhost:3001}"

chrome="${CHROME:-}"
if [ -z "$chrome" ]; then
  for candidate in google-chrome chromium chromium-browser \
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" \
    "/c/Program Files/Google/Chrome/Application/chrome.exe" \
    "/c/Program Files (x86)/Microsoft/Edge/Application/msedge.exe"; do
    if command -v "$candidate" >/dev/null 2>&1 || [ -x "$candidate" ]; then chrome="$candidate"; break; fi
  done
fi
[ -n "$chrome" ] || { echo "No Chrome found; set CHROME" >&2; exit 1; }

out="$(pwd)/target/screenshots"
mkdir -p "$out"
page="$(echo "$path" | sed 's#^/##; s#[/?=&]#-#g')"
page="${page:-home}"

# Blink's preferred colour scheme: 0 is Dark, 1 is Light.
for side in nuxt rust; do
  origin="$nuxt"; [ "$side" = rust ] && origin="$rust"
  for size in 1280x800 390x844; do
    for scheme in dark light; do
      setting=0; [ "$scheme" = light ] && setting=1
      file="$out/$page-$side-${size%x*}-$scheme.png"
      "$chrome" --headless=new --hide-scrollbars --disable-gpu --virtual-time-budget=4000 \
        --window-size="${size/x/,}" --blink-settings=preferredColorScheme=$setting \
        --screenshot="$file" "$origin$path" >/dev/null 2>&1 || echo "could not capture $origin$path" >&2
      echo "$file"
    done
  done
done
