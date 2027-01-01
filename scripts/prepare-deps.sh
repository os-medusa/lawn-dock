#!/usr/bin/env bash
# The source trees remain ignored build inputs, never vendored. Resolve the
# Toolkit main snapshot once per run unless an exact build revision is supplied.
set -euo pipefail
cd "$(dirname "$0")/.."
framework_ref=refs/heads/main
framework_url=https://github.com/os-medusa/lawn-framework.git
framework=${LAWN_DOCK_FRAMEWORK_REV:-}
if [[ -z "$framework" ]]; then
  framework=$(git ls-remote --exit-code "$framework_url" "$framework_ref" | cut -f1)
fi
[[ "$framework" =~ ^[0-9a-f]{40}$ ]] || {
  echo "Framework revision must be a full Git SHA" >&2; exit 1;
}
toolkit_ref=refs/heads/main
toolkit_url=https://github.com/os-medusa/lawn-toolkit.git
toolkit_path=deps/lawn-toolkit
toolkit=${LAWN_DOCK_TOOLKIT_REV:-}
if [[ -n "$toolkit" && ! "$toolkit" =~ ^[0-9a-f]{40}$ ]]; then
  echo "LAWN_DOCK_TOOLKIT_REV must be an exact commit SHA" >&2; exit 1
fi
mkdir -p deps

if [[ -L "$toolkit_path" ]]; then
  echo "Refusing symlink at $toolkit_path" >&2; exit 1
elif [[ ! -e "$toolkit_path" ]]; then
  git clone --single-branch --branch main "$toolkit_url" "$toolkit_path"
else
  [[ "$(git -C "$toolkit_path" remote get-url origin)" == "$toolkit_url" ]]
  [[ -z "$(git -C "$toolkit_path" status --porcelain=v1 --untracked-files=all)" ]] || {
    echo "Refusing to replace a modified Toolkit checkout" >&2; exit 1;
  }
fi
if [[ -z "$toolkit" ]]; then
  git -C "$toolkit_path" fetch --no-tags origin "$toolkit_ref"
  toolkit=$(git -C "$toolkit_path" rev-parse FETCH_HEAD^{commit})
elif ! git -C "$toolkit_path" cat-file -e "$toolkit^{commit}" 2>/dev/null; then
  git -C "$toolkit_path" fetch --no-tags origin "$toolkit"
fi
git -C "$toolkit_path" checkout --detach "$toolkit"
[[ "$(git -C "$toolkit_path" rev-parse HEAD)" == "$toolkit" ]]
printf 'Dock Toolkit: %s\n' "$toolkit"
# The helper permits only the exact generated sibling Toolkit manifest.
python3 scripts/prepare-framework.py "$framework"
git -C deps/lawn-toolkit diff --quiet HEAD --

bash scripts/prepare-gpui-native.sh
