#!/usr/bin/env bash
# Client wrapper for the native Rust wallpaper picker.
set -euo pipefail

dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
bin="$dir/target/release/wallpaper-picker"
if [[ ! -x "$bin" ]]; then
  bin="$dir/target/debug/wallpaper-picker"
fi
if [[ ! -x "$bin" ]]; then
  echo "wallpaper-picker: build first: cd $dir && nix develop .. --command cargo build --release" >&2
  exit 1
fi

if [[ $# -eq 0 ]]; then
  exec "$bin" toggle
fi
exec "$bin" "$@"
