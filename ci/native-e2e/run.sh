#!/usr/bin/env bash
# Isolated source-level integration, not a desktop installation or hardware qualification.
set -euo pipefail
: "${DOCK_SOURCE:?}" "${COMPOSITOR_SOURCE:?}" "${LAWN_TOOLKIT_CHECKOUT:?}" "${EVIDENCE_DIR:?}"
: "${LAWN_COMPOSITOR_REV:?}" "${LAWN_COMPOSITOR_TOOLKIT_REV:?}"
fixture="$DOCK_SOURCE/ci/native-e2e"
mkdir -p "$EVIDENCE_DIR"
[[ "$(git -C "$COMPOSITOR_SOURCE" rev-parse HEAD)" == "$LAWN_COMPOSITOR_REV" ]]
[[ "$(git -C "$COMPOSITOR_SOURCE" rev-parse HEAD^{tree})" == 45eb80815e901617856f33a1dea3e5980858a0f3 ]]
[[ "$(git -C "$LAWN_TOOLKIT_CHECKOUT" rev-parse HEAD)" == "$LAWN_COMPOSITOR_TOOLKIT_REV" ]]
[[ "$(git -C "$LAWN_TOOLKIT_CHECKOUT" rev-parse HEAD^{tree})" == 5832c79c7e534a72a787861ed41cee32886835b0 ]]
git -C "$COMPOSITOR_SOURCE" diff --quiet HEAD --
(
  cd "$fixture"
  sha256sum --check patches.sha256
)
# These are local fixture patches applied only in the
# exact pinned disposable compositor checkout; never an upstream write.
while IFS= read -r patch; do
  [[ "$patch" =~ ^[[:alnum:]_.-]+\.patch$ ]]
  git -C "$COMPOSITOR_SOURCE" apply --check "$fixture/$patch"
  git -C "$COMPOSITOR_SOURCE" apply "$fixture/$patch"
done < "$fixture/patches.txt"
git -C "$COMPOSITOR_SOURCE" diff --exit-code HEAD -- Cargo.lock Cargo.toml
(
  cd "$DOCK_SOURCE"
  bash scripts/prepare-deps.sh
  cargo generate-lockfile
  cargo build --locked --bin lawn-dock
) 2>&1 | tee "$EVIDENCE_DIR/dock-build.log"
dock_bin="$DOCK_SOURCE/target/debug/lawn-dock"
[[ -x "$dock_bin" ]]
(
  cd "$COMPOSITOR_SOURCE"
  bash ci/with-toolkit-source.sh test --locked --lib --no-run --message-format=json
) 2> >(tee "$EVIDENCE_DIR/compositor-build.stderr" >&2) | tee "$EVIDENCE_DIR/compositor-build.jsonl"
# Select the exact compiled library test executable from Cargo's artifact
# metadata, never guessing or accepting a different test binary.
compositor_test=$(python3 - "$EVIDENCE_DIR/compositor-build.jsonl" <<'PY'
import json,sys
executables=[]
for line in open(sys.argv[1]):
    try: m=json.loads(line)
    except json.JSONDecodeError: continue
    if (m.get('reason')=='compiler-artifact' and m.get('target',{}).get('name')=='lawn_compositor'
            and m.get('profile',{}).get('test') and m.get('executable')):
        executables.append(m['executable'])
assert len(executables)==1,executables
print(executables[0])
PY
)
[[ -x "$compositor_test" ]]
icd=$(find /usr/share/vulkan/icd.d -maxdepth 1 -name 'lvp_icd*.json' -print -quit)
[[ -n "$icd" && -f "$icd" ]]
grep -F vulkan_lvp "$icd"
{
  printf 'Dock source: '; git -C "$DOCK_SOURCE" rev-parse HEAD
  printf 'Dock source tree: '; git -C "$DOCK_SOURCE" rev-parse 'HEAD^{tree}'
  printf 'Dock Toolkit: '; git -C "$DOCK_SOURCE/deps/lawn-toolkit" rev-parse HEAD
  printf 'Dock Toolkit tree: '; git -C "$DOCK_SOURCE/deps/lawn-toolkit" rev-parse 'HEAD^{tree}'
  printf 'Dock Framework: '; git -C "$DOCK_SOURCE/deps/lawn-framework" rev-parse HEAD
  sha256sum "$DOCK_SOURCE/Cargo.lock"
  printf 'Compositor source: '; git -C "$COMPOSITOR_SOURCE" rev-parse HEAD
  printf 'Compositor Toolkit: '; git -C "$LAWN_TOOLKIT_CHECKOUT" rev-parse HEAD
  rustc --version
  sha256sum "$dock_bin" "$compositor_test" "$icd"
  cat "$fixture/patches.sha256"
} > "$EVIDENCE_DIR/inputs.txt"
# The fresh hosted container has no host Wayland/session bus or device
# mounts. Drop every process capability before the test. The Dock child
# receives one inherited private Unix socket, never a named connection.
private=$(mktemp -d)
trap 'rm -rf -- "$private"' EXIT
mkdir -m 700 "$private"/{home,run,config,cache,data,state}
chown -R 65534:65534 "$private"
runner=(setpriv --reuid=65534 --regid=65534 --clear-groups --bounding-set=-all --inh-caps=-all --ambient-caps=-all --no-new-privs env -i
  PATH=/usr/bin:/bin "HOME=$private/home" "XDG_RUNTIME_DIR=$private/run" "XDG_CONFIG_HOME=$private/config"
  "XDG_CACHE_HOME=$private/cache" "XDG_DATA_HOME=$private/data" "XDG_STATE_HOME=$private/state" LANG=C.UTF-8
  "DBUS_SESSION_BUS_ADDRESS=unix:path=$private/run/no-session-bus" "DBUS_SYSTEM_BUS_ADDRESS=unix:path=$private/run/no-system-bus"
  WAYLAND_DEBUG=server LIBGL_ALWAYS_SOFTWARE=1 WGPU_BACKEND=vulkan "VK_DRIVER_FILES=$icd" "VK_ICD_FILENAMES=$icd"
  "LAWN_DOCK_E2E_BIN=$dock_bin" "LAWN_DOCK_E2E_ICD=$icd")
"${runner[@]}" "$compositor_test" --list > "$EVIDENCE_DIR/test-list.txt"
while read -r mode name; do
  [[ "$name" =~ ^[[:alnum:]_]+(::[[:alnum:]_]+)*$ ]]
  grep -Fx "$name: test" "$EVIDENCE_DIR/test-list.txt"
  extra=()
  case "$mode" in
    normal) ;;
    ignored) extra+=(--ignored) ;;
    *) echo "invalid fixture mode: $mode" >&2; exit 1 ;;
  esac
  log="$EVIDENCE_DIR/${name##*::}.log"
  timeout --foreground --kill-after=10s 180 "${runner[@]}" "$compositor_test" --exact "$name" --nocapture "${extra[@]}" 2>&1 | tee "$log"
  grep -F 'test result: ok. 1 passed; 0 failed;' "$log"
done < "$fixture/tests.txt"
