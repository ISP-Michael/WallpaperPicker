#!/usr/bin/env bash
# Local/CI gate for the Rust wallpaper picker.
# Run inside the project devShell: nix develop . --command bash rs/scripts/ci.sh
set -euo pipefail
cd "$(dirname "$0")/.."
cargo fmt -- --check
cargo-clippy --all-targets -- -D warnings
cargo test
