#!/usr/bin/env bash
set -euo pipefail

REPO_DIR="$(cd "$(dirname "$0")" && pwd)"
BIN_DIR="${HOME}/.local/bin"
mkdir -p "$BIN_DIR"

echo "Building OpenZebra pure-Rust single-file engine (--release)..."
(cd "$REPO_DIR" && cargo build --release)

install -m 755 "${REPO_DIR}/target/release/open-zebra" "${BIN_DIR}/open-zebra"
echo "Installed native Rust binary -> ${BIN_DIR}/open-zebra ($("${BIN_DIR}/open-zebra" --version))"
