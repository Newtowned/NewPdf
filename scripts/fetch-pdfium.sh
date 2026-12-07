#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TARGET_DIR="$ROOT_DIR/vendor/pdfium"

mkdir -p "$TARGET_DIR"
curl -fsSL "https://github.com/bblanchon/pdfium-binaries/releases/latest/download/pdfium-mac-arm64.tgz" | tar -xz -C "$TARGET_DIR"

echo "PDFium installé dans $TARGET_DIR/lib/libpdfium.dylib"
