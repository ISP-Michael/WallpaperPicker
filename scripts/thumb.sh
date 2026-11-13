#!/usr/bin/env bash
# Generate one 900x900 JPEG thumbnail. The QML passes the exact destination,
# which already contains the source mtime, so the cache invalidates itself.
# A warm cache exits immediately without starting ImageMagick.

set -u

src="${1:-}"
dest="${2:-}"

if [[ -z "$src" || -z "$dest" ]]; then
  echo "usage: thumb.sh <source> <destination>" >&2
  exit 2
fi

if [[ -s "$dest" && "$dest" -nt "$src" ]]; then
  exit 0
fi

if ! command -v magick >/dev/null 2>&1; then
  echo "ImageMagick is not installed (magick not found)" >&2
  exit 127
fi

mkdir -p "$(dirname "$dest")" || exit 1

magick "$src[0]" \
  -auto-orient \
  -thumbnail '900x900^' \
  -gravity center \
  -extent 900x900 \
  -background '#101014' \
  -alpha remove \
  -alpha off \
  -strip \
  -quality 86 \
  "$dest"
