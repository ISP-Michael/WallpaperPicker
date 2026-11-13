#!/usr/bin/env bash
# Reapply Noctalia's template set from the current wallpaper palette.
# Theme mode is dark/light; the palette source is always the wallpaper.
set -euo pipefail

mode="${1:-}"
scheme="${2:-m3-content}"

case "$mode" in
  get)
    noctalia msg theme-mode-get
    ;;
  wallpaper)
    noctalia msg color-scheme-set wallpaper "$scheme" >/dev/null
    noctalia msg templates-apply >/dev/null
    ;;
  dark | light)
    noctalia msg theme-mode-set "$mode" >/dev/null
    noctalia msg color-scheme-set wallpaper "$scheme" >/dev/null
    noctalia msg templates-apply >/dev/null
    ;;
  *)
    echo "usage: theme.sh <wallpaper|dark|light|get> [wallpaper-scheme]" >&2
    exit 2
    ;;
esac
