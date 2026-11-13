#!/usr/bin/env bash
# Toggle the persistent picker through IPC. No process spawn on every press.
# Usage: run.sh [toggle|open|close]
set -euo pipefail

action="${1:-toggle}"
case "$action" in
  toggle | open | close) ;;
  *)
    echo "usage: run.sh [toggle|open|close]" >&2
    exit 2
    ;;
esac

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

if ! "$qs_bin" list --all 2>/dev/null | grep -qF "Config path: $dir/shell.qml"; then
  "$dir/run-daemon.sh"
fi

for _ in $(seq 1 40); do
  if "$qs_bin" ipc -p "$dir/shell.qml" call wallpaper-picker ping >/dev/null 2>&1; then
    break
  fi
  sleep 0.05
done

exec "$qs_bin" ipc -p "$dir/shell.qml" call wallpaper-picker "$action"
