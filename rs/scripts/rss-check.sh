#!/usr/bin/env bash
# Read-only RSS check for the live wallpaper-picker daemon (systemd user unit).
# Thresholds are deliberately generous; they guard against arena leaks like 424 MB.
set -euo pipefail

hidden_limit_mb="${HIDDEN_LIMIT_MB:-64}"
open_limit_mb="${OPEN_LIMIT_MB:-180}"
pid="$(systemctl --user show -p MainPID --value wallpaper-picker.service 2>/dev/null || true)"
if [[ -z "$pid" || "$pid" == "0" || ! -r "/proc/$pid/status" ]]; then
  echo "rss-check: wallpaper-picker.service is not running (skipped)"
  exit 0
fi
read_rss_kb() {
  awk '/^VmRSS:/ {print $2}' "/proc/$1/status" 2>/dev/null || echo 0
}
rss_kb="$(read_rss_kb "$pid")"
rss_mb=$(( (rss_kb + 1023) / 1024 ))
bin="${WALLPAPER_PICKER_BIN:-$(command -v wallpaper-picker || true)}"
if [[ -z "$bin" ]]; then
  bin="/etc/profiles/per-user/$(id -un)/bin/wallpaper-picker"
fi
visible="$("$bin" status 2>/dev/null | sed -n 's/.* visible=\([^ ]*\).*/\1/p' || echo unknown)"
echo "rss-check: pid=$pid visible=${visible:-unknown} rss=${rss_mb}MB limit_hidden=${hidden_limit_mb}MB"
if [[ "$visible" != "true" && "$rss_mb" -gt "$hidden_limit_mb" ]]; then
  echo "rss-check: FAIL hidden RSS ${rss_mb}MB > ${hidden_limit_mb}MB" >&2
  exit 1
fi
if [[ "$visible" == "true" && "$rss_mb" -gt "$open_limit_mb" ]]; then
  echo "rss-check: FAIL open RSS ${rss_mb}MB > ${open_limit_mb}MB" >&2
  exit 1
fi
echo "rss-check: OK"
