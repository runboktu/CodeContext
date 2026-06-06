#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PREFIX="${ACE_INSTALL_PREFIX:-$HOME/.local/bin}"

cd "$ROOT"
cargo build --release
mkdir -p "$PREFIX"
cp "$ROOT/target/release/ace" "$PREFIX/ace"
echo "Installed ace to $PREFIX/ace"

