#!/usr/bin/env bash
# Builds the app's stylesheet, crates/akapela-app/assets/app.gen.css, from
# assets/app.css and the classes the Rust sources use, with the pinned
# Tailwind standalone binary (no Node). The fonts are inlined, so the one file
# works in every App and the Web App. The output is committed; CI rebuilds it
# and fails if it differs.
#
#   rs/scripts/build-css.sh
set -euo pipefail
cd "$(dirname "$0")/.."

version="$(cat tailwind-version)"
case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) asset=tailwindcss-linux-x64 ;;
  Linux-aarch64) asset=tailwindcss-linux-arm64 ;;
  Darwin-arm64) asset=tailwindcss-macos-arm64 ;;
  MINGW*|MSYS*|CYGWIN*) asset=tailwindcss-windows-x64.exe ;;
  *) echo "No Tailwind binary for $(uname -s)-$(uname -m)" >&2; exit 1 ;;
esac
tool="target/tools/tailwindcss-$version-$asset"
if [ ! -x "$tool" ]; then
  mkdir -p target/tools
  curl -sSfL -o "$tool.part" "https://github.com/tailwindlabs/tailwindcss/releases/download/v$version/$asset"
  chmod +x "$tool.part"
  mv "$tool.part" "$tool"
fi

app=crates/akapela-app/assets
"$tool" --input "$app/app.css" --output "$app/app.tailwind.css" --minify 2>/dev/null

# Inline each font as a data URL.
python="$(command -v python3 || command -v python)"
"$python" - "$app" <<'PY'
import base64, re, sys
from pathlib import Path
app = Path(sys.argv[1])
css = (app / "app.tailwind.css").read_text(encoding="utf-8")
def inline(match):
    data = base64.b64encode((app / match.group(1)).read_bytes()).decode()
    return f"url(data:font/woff2;base64,{data})"
css = re.sub(r"url\(['\"]?\./(fonts/[^'\")]+)['\"]?\)", inline, css)
(app / "app.gen.css").write_text(css.rstrip("\n") + "\n", encoding="utf-8", newline="\n")
(app / "app.tailwind.css").unlink()
PY
echo "wrote $app/app.gen.css"
