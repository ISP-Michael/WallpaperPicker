#!/usr/bin/env bash
# Start the persistent Quickshell picker hidden. The keybind only toggles it.
set -euo pipefail

dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"

export PATH="$HOME/.local/state/nix/profile/bin:/etc/profiles/per-user/$(id -un)/bin:$PATH"

qs_bin="$(command -v qs || true)"
if [[ -z "$qs_bin" ]]; then
  qs_bin="$HOME/.local/state/nix/profile/bin/qs"
fi

if [[ ! -x "$qs_bin" ]]; then
  echo "quickshell is not installed" >&2
  exit 1
fi

if "$qs_bin" list --all 2>/dev/null | grep -qF "Config path: $dir/shell.qml"; then
  exit 0
fi

"$qs_bin" -d -p "$dir/shell.qml"
