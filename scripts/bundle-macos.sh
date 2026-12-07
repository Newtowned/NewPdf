#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP_NAME="NewPdf"
APP_DIR="$ROOT_DIR/dist/${APP_NAME}.app"
CONTENTS_DIR="$APP_DIR/Contents"
MACOS_DIR="$CONTENTS_DIR/MacOS"
RESOURCES_DIR="$CONTENTS_DIR/Resources"
LIB_DIR="$RESOURCES_DIR/lib"

if ! [ -f "$ROOT_DIR/vendor/pdfium/lib/libpdfium.dylib" ]; then
  echo "Missing vendor/pdfium/lib/libpdfium.dylib; run ./scripts/fetch-pdfium.sh first." >&2
  exit 1
fi

cd "$ROOT_DIR"
if ! cargo build --release --offline; then
  cargo build --release
fi

rm -rf "$APP_DIR"
mkdir -p "$MACOS_DIR" "$LIB_DIR"

cp "$ROOT_DIR/target/release/newpdf" "$MACOS_DIR/$APP_NAME"
chmod +x "$MACOS_DIR/$APP_NAME"
cp "$ROOT_DIR/assets/NewPdf.icns" "$RESOURCES_DIR/NewPdf.icns"
cp "$ROOT_DIR/vendor/pdfium/lib/libpdfium.dylib" "$LIB_DIR/libpdfium.dylib"

cat > "$CONTENTS_DIR/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>NewPdf</string>
  <key>CFBundleExecutable</key>
  <string>NewPdf</string>
  <key>CFBundleIconFile</key>
  <string>NewPdf</string>
  <key>CFBundleIdentifier</key>
  <string>com.oli.newpdf</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>NewPdf</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>0.1.0</string>
  <key>CFBundleVersion</key>
  <string>1</string>
  <key>LSMinimumSystemVersion</key>
  <string>13.0</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>CFBundleDocumentTypes</key>
  <array>
    <dict>
      <key>CFBundleTypeName</key>
      <string>PDF Document</string>
      <key>CFBundleTypeRole</key>
      <string>Viewer</string>
      <key>LSHandlerRank</key>
      <string>Alternate</string>
      <key>LSItemContentTypes</key>
      <array>
        <string>com.adobe.pdf</string>
      </array>
      <key>CFBundleTypeExtensions</key>
      <array>
        <string>pdf</string>
      </array>
    </dict>
  </array>
</dict>
</plist>
PLIST

codesign --force --deep --sign - "$APP_DIR"
echo "Built $APP_DIR"
