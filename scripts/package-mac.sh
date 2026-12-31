#!/usr/bin/env bash
# Turns the folder made by scripts/release.sh into dist/slimllm-<version>-macos.dmg: SlimLLM.app,
# a link to Applications, and the guides and licences. Run on the Mac, after release.sh.
# The app is signed "ad-hoc" (no paid Apple account), so macOS asks the person to allow it once.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
[ "$(uname -s)" = Darwin ] || { echo "run this on a Mac" >&2; exit 1; }
TARGET_DIR="${CARGO_TARGET_DIR:-target}"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
NAME="slimllm-${VERSION}-macos"
SRC="dist/${NAME}"
DMG="dist/${NAME}.dmg"
[ -x "$SRC/slimllm" ] || { echo "run bash scripts/release.sh first" >&2; exit 1; }

STAGE=$(mktemp -d)
trap 'rm -rf "$STAGE"' EXIT
APP="$STAGE/SlimLLM.app"
mkdir -p "$APP/Contents/MacOS" "$STAGE/Guides and licences"
cp "$SRC/slimllm" "${TARGET_DIR%/}/release/slimllm-app" "$APP/Contents/MacOS/"
ICONSET="$STAGE/SlimLLM.iconset"
cargo run --release -p slimllm-gui --example export_macos_icon -- "$ICONSET"
mkdir -p "$APP/Contents/Resources"
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/AppIcon.icns"
if [ -d "$SRC/narrators" ]; then
  cp -R "$SRC/narrators" "$APP/Contents/Resources/narrators"
fi
if [ -d "$SRC/avatars" ]; then
  cp -R "$SRC/avatars" "$APP/Contents/Resources/avatars"
fi
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>SlimLLM</string>
  <key>CFBundleIdentifier</key><string>app.slimllm.desktop</string>
  <key>CFBundleExecutable</key><string>slimllm-app</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleVersion</key><string>${VERSION}</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSMicrophoneUsageDescription</key><string>SlimLLM listens only while you record your voice.</string>
</dict>
</plist>
PLIST
codesign --force --sign - "$APP/Contents/MacOS/slimllm"
codesign --force --sign - "$APP"
codesign --verify --deep --strict "$APP"

# What "Update and restart" downloads: the same app, whole (crates/slimllm-core/src/updates_app.rs).
UPDATE="$PWD/dist/${NAME}-update.zip"
rm -f "$UPDATE"
(cd "$STAGE" && zip -q -r -X "$UPDATE" SlimLLM.app)
echo "Mac update: $UPDATE"

for item in "$SRC"/*; do
  case "$(basename "$item")" in slimllm|INSTALL.txt|narrators|avatars) ;; *) cp -R "$item" "$STAGE/Guides and licences/" ;; esac
done
cat > "$STAGE/READ ME FIRST.txt" <<NOTE
SlimLLM ${VERSION} for Mac (Apple Silicon) - beta

1. Drag SlimLLM onto Applications.
   If you are updating an existing copy, choose Replace. SlimLLM keeps downloaded models,
   engines and your chats, pictures and settings outside the app bundle, in
   ~/Library/Application Support/slimllm or the folders you chose. Replacing the app leaves
   those data folders in place.
2. Open it from Applications. macOS will say it cannot check it for malware. Press Done.
3. Open System Settings > Privacy & Security, scroll down, and press "Open Anyway".

You only do this once. It is needed because this beta is not registered with Apple.
NOTE
ln -s /Applications "$STAGE/Applications"
rm -f "$DMG"
hdiutil create -volname SlimLLM -srcfolder "$STAGE" -ov -format UDZO "$DMG"
echo "Mac installer: $DMG"
