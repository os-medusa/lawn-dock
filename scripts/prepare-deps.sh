#!/usr/bin/env bash
# The source trees remain ignored build inputs, never vendored. Resolve the
# Toolkit main snapshot once per run unless an exact build revision is supplied.
set -euo pipefail
cd "$(dirname "$0")/.."
framework=c1768ac16334df87ec2178bd0c3f8111151603a0
toolkit_ref=refs/heads/main
toolkit_url=https://github.com/os-medusa/lawn-toolkit.git
toolkit_path=deps/lawn-toolkit
toolkit=${LAWN_DOCK_TOOLKIT_REV:-}
if [[ -n "$toolkit" && ! "$toolkit" =~ ^[0-9a-f]{40}$ ]]; then
  echo "LAWN_DOCK_TOOLKIT_REV must be an exact commit SHA" >&2; exit 1
fi
mkdir -p deps
prepare_one() {
  local repo=$1 sha=$2 path="deps/$1"
  if [[ ! -e "$path" ]]; then
    git clone --no-checkout "https://github.com/os-medusa/$repo.git" "$path"
    git -C "$path" checkout --detach "$sha"
  fi
  [[ "$(git -C "$path" rev-parse HEAD)" == "$sha" ]] || {
    echo "Refusing unexpected dependency revision: $path" >&2; exit 1;
  }
}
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
prepare_one lawn-framework "$framework"
# Refuse all unexpected changes in the prepared copies. Allow only the exact
# already-prepared manifest rewrite to remain in a previous local build.
git -C deps/lawn-toolkit diff --quiet HEAD --
git -C deps/lawn-framework diff --quiet HEAD -- . ':!Cargo.toml'
python3 - <<'PY'
from pathlib import Path
import subprocess
p=Path("deps/lawn-framework/Cargo.toml")
original=subprocess.check_output(["git","-C","deps/lawn-framework","show","HEAD:Cargo.toml"],text=True)
old='git = "https://github.com/os-medusa/lawn-toolkit", rev = "edbce85d17a9bae34b53ed2b3a364877daac7b46"'
assert original.count(old)==1, "Unexpected Framework Toolkit pin"
prepared=original.replace(old,'path = "../lawn-toolkit"')
if p.read_text() not in (original,prepared):
    raise SystemExit("Refusing unrelated Framework Cargo.toml edits")
p.write_text(prepared)
PY

bash scripts/prepare-gpui-native.sh
