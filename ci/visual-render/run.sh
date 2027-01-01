#!/usr/bin/env bash
# Run the actual opt-in GPUI capture binary against the exact icon/font
# bytes extracted from the same verified source-reference Docker image.
set -euo pipefail
: "${DOCK_VISUAL_ASSETS:?}" "${DOCK_VISUAL_ORIGINAL:?}" "${DOCK_VISUAL_EVIDENCE:?}"
root=$(cd "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)
assets=$(realpath "$DOCK_VISUAL_ASSETS")
original=$(realpath "$DOCK_VISUAL_ORIGINAL")
mkdir -p "$DOCK_VISUAL_EVIDENCE"
evidence=$(realpath "$DOCK_VISUAL_EVIDENCE")
cd "$root"
test -f "$assets/usr/share/icons/Cutefish/index.theme"
test -f "$assets/usr/share/icons/breeze/index.theme"
test -f "$assets/usr/share/icons/hicolor/index.theme"
test -f "$assets/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf"
private=$(mktemp -d)
trap 'rm -rf -- "$private"' EXIT
mkdir -m700 "$private"/{home,run,config,cache,data,state}
# The pinned Toolkit looks up user themes in HOME/.local/share/icons.
# Link only the authenticated source-reference fixture's theme tree there.
mkdir -p "$private/home/.local/share"
ln -s "$assets/usr/share/icons" "$private/home/.local/share/icons"
fontconf="$private/fonts.conf"
python3 - "$root/ci/reference-render/fonts.conf" "$fontconf" "$assets" <<'PY'
import sys,xml.etree.ElementTree as ET
from pathlib import Path
source,out,assets=map(Path,sys.argv[1:])
tree=ET.parse(source)
nodes=tree.getroot().findall("dir")
assert len(nodes)==1
nodes[0].text=str(assets/"usr/share/fonts")
tree.write(out, encoding="utf-8", xml_declaration=True)
PY
font=$(FONTCONFIG_FILE="$fontconf" XDG_CACHE_HOME="$private/cache" fc-match -f '%{file}' 'Noto Sans')
test "$font" = "$assets/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf"
printf '%s  %s\n' 89c3c497f618fdaa0b2d1e98fef93582f28c71debd2c4a8cdf41f190ced2909d "$font" | sha256sum --check --strict
icd=$(find /usr/share/vulkan/icd.d -maxdepth 1 -name 'lvp_icd*.json' -print -quit)
test -f "$icd"
grep -F vulkan_lvp "$icd"
cargo generate-lockfile
cargo build --locked --example visual-capture --features visual-capture 2>&1 | tee "$evidence/build.log"
binary="$root/target/debug/examples/visual-capture"
test -x "$binary"
sha256sum "$binary" "$font" "$icd" > "$evidence/inputs.sha256"
env -i PATH=/usr/bin:/bin HOME="$private/home" XDG_RUNTIME_DIR="$private/run" \
  XDG_CONFIG_HOME="$private/config" XDG_CACHE_HOME="$private/cache" XDG_DATA_HOME="$private/data" \
  XDG_STATE_HOME="$private/state" XDG_DATA_DIRS="$assets/usr/share" FONTCONFIG_FILE="$fontconf" \
  LANG=C.UTF-8 LC_ALL=C.UTF-8 TZ=UTC LIBGL_ALWAYS_SOFTWARE=1 EGL_PLATFORM=surfaceless \
  VK_DRIVER_FILES="$icd" VK_ICD_FILENAMES="$icd" WGPU_BACKEND=vulkan \
  DBUS_SESSION_BUS_ADDRESS="unix:path=$private/run/no-session-bus" \
  DBUS_SYSTEM_BUS_ADDRESS="unix:path=$private/run/no-system-bus" \
  timeout --kill-after=10s 480s "$binary" "$evidence/captures" 2>&1 | tee "$evidence/render.log"
python3 scripts/compare-dock.py "$original" "$evidence/captures" "$evidence/comparison.json" \
  2>&1 | tee "$evidence/comparison.log"
