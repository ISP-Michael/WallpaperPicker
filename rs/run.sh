#!/usr/bin/env bash
# Toggle the native picker through its Unix socket. Builds on first use.
set -euo pipefail

dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
action="${1:-toggle}"

bin="$dir/target/release/wallpaper-picker"
if [[ ! -x "$bin" ]]; then
  bin="$dir/target/debug/wallpaper-picker"
fi

if [[ ! -x "$bin" ]]; then
  export PATH="/etc/profiles/per-user/$(id -un)/bin:$PATH"
  (cd "$dir" && nix develop .. --command cargo build)
  bin="$dir/target/debug/wallpaper-picker"
fi

exec "$bin" "$action"
