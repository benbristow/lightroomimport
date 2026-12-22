#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
APP_NAME="Lightroom Import"
BUNDLE_NAME="LightroomImport.app"
BIN_NAME="lightroomimport"
CARGO_VERSION="$(awk -F'"' '/^version = / {print $2; exit}' "$ROOT_DIR/Cargo.toml")"
VERSION="${VERSION:-$CARGO_VERSION}"
DMG_NAME="${DMG_NAME:-LightroomImport.dmg}"
DIST_DIR="$ROOT_DIR/dist"
ASSETS_DIR="$ROOT_DIR/assets"
ICONSET_DIR="$DIST_DIR/AppIcon.iconset"
APP_DIR="$DIST_DIR/$BUNDLE_NAME"
STAGING_DIR="$DIST_DIR/dmg_staging"
RW_DMG="$DIST_DIR/LightroomImport_rw.dmg"
FINAL_DMG="$DIST_DIR/$DMG_NAME"

cd "$ROOT_DIR"

echo "==> Generating app icon & DMG background..."
mkdir -p "$DIST_DIR" "$ASSETS_DIR"
swift "$ROOT_DIR/scripts/generate_assets.swift" "$ASSETS_DIR"

echo "==> Building AppIcon.icns..."
rm -rf "$ICONSET_DIR"
mkdir -p "$ICONSET_DIR"
for sz in 16 32 128 256 512; do
  sips -z "$sz" "$sz" "$ASSETS_DIR/AppIcon_1024.png" --out "$ICONSET_DIR/icon_${sz}x${sz}.png" >/dev/null
  dbl=$((sz * 2))
  sips -z "$dbl" "$dbl" "$ASSETS_DIR/AppIcon_1024.png" --out "$ICONSET_DIR/icon_${sz}x${sz}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET_DIR" -o "$ASSETS_DIR/AppIcon.icns"

echo "==> Compiling release binary..."
cargo build --release

echo "==> Assembling $BUNDLE_NAME..."
rm -rf "$APP_DIR"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"
cp "$ROOT_DIR/target/release/$BIN_NAME" "$APP_DIR/Contents/MacOS/$BIN_NAME"
chmod +x "$APP_DIR/Contents/MacOS/$BIN_NAME"
cp "$ASSETS_DIR/AppIcon.icns" "$APP_DIR/Contents/Resources/AppIcon.icns"

cat > "$APP_DIR/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>${APP_NAME}</string>
  <key>CFBundleExecutable</key>
  <string>${BIN_NAME}</string>
  <key>CFBundleIconFile</key>
  <string>AppIcon</string>
  <key>CFBundleIdentifier</key>
  <string>me.bristow.lightroomimport</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>${APP_NAME}</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>${VERSION}</string>
  <key>CFBundleVersion</key>
  <string>${VERSION}</string>
  <key>LSMinimumSystemVersion</key>
  <string>12.0</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSHumanReadableCopyright</key>
  <string>Copyright © 2026 Ben Bristow (ben.bristow.me)</string>
</dict>
</plist>
PLIST

echo "==> Ad-hoc signing app bundle..."
codesign --force --deep --sign - "$APP_DIR" >/dev/null 2>&1 || true

echo "==> Creating DMG staging folder..."
rm -rf "$STAGING_DIR" "$RW_DMG" "$FINAL_DMG"
mkdir -p "$STAGING_DIR/.background"
cp -R "$APP_DIR" "$STAGING_DIR/"
ln -s /Applications "$STAGING_DIR/Applications"
cp "$ASSETS_DIR/dmg_background.png" "$STAGING_DIR/.background/background.png"

echo "==> Creating writable DMG..."
hdiutil create \
  -volname "$APP_NAME" \
  -srcfolder "$STAGING_DIR" \
  -ov \
  -format UDRW \
  "$RW_DMG" >/dev/null

echo "==> Configuring Finder DMG window layout..."
ATTACH_OUTPUT="$(hdiutil attach -readwrite -noverify -noautoopen "$RW_DMG")"
MOUNT_DIR="$(echo "$ATTACH_OUTPUT" | grep -o '/Volumes/.*' | head -n 1)"
VOLUME_NAME="$(basename "$MOUNT_DIR")"

# Hide macOS metadata and background folder using both BSD hidden flag and HFS+ invisible bit
chflags hidden "$MOUNT_DIR/.background" "$MOUNT_DIR/.background/background.png" || true
if command -v SetFile >/dev/null 2>&1; then
  SetFile -a V "$MOUNT_DIR/.background" "$MOUNT_DIR/.background/background.png" || true
fi
mkdir -p "$MOUNT_DIR/.fseventsd"
touch "$MOUNT_DIR/.fseventsd/no_log"
chflags hidden "$MOUNT_DIR/.fseventsd" || true
if command -v SetFile >/dev/null 2>&1; then
  SetFile -a V "$MOUNT_DIR/.fseventsd" || true
fi

# Best-effort Finder layout (positions app on left, Applications on right, custom background)
osascript <<APPLESCRIPT || echo "Warning: Finder layout step skipped (headless session)."
tell application "Finder"
  tell disk "${VOLUME_NAME}"
    open
    set current view of container window to icon view
    set toolbar visible of container window to false
    set statusbar visible of container window to false
    set the bounds of container window to {200, 140, 860, 560}
    set viewOptions to the icon view options of container window
    set arrangement of viewOptions to not arranged
    set icon size of viewOptions to 108
    set background picture of viewOptions to file ".background:background.png"
    set position of item "${BUNDLE_NAME}" of container window to {175, 215}
    set position of item "Applications" of container window to {485, 215}
    close
    open
    update without registering applications
    delay 1
  end tell
end tell
APPLESCRIPT

# Also push hidden metadata folders off-screen in case Finder has "Show Hidden Files" enabled
osascript <<APPLESCRIPT >/dev/null 2>&1 || true
tell application "Finder"
  tell disk "${VOLUME_NAME}"
    try
      set position of item ".background" of container window to {2000, 2000}
    end try
    try
      set position of item ".fseventsd" of container window to {2000, 2000}
    end try
  end tell
end tell
APPLESCRIPT

# Clear fsevents logs and re-apply invisible attributes before detaching
rm -rf "$MOUNT_DIR/.fseventsd"/* 2>/dev/null || true
if [[ -d "$MOUNT_DIR/.fseventsd" ]]; then
  chflags hidden "$MOUNT_DIR/.fseventsd" || true
  if command -v SetFile >/dev/null 2>&1; then
    SetFile -a V "$MOUNT_DIR/.fseventsd" || true
  fi
fi

sync
sleep 1
hdiutil detach "$MOUNT_DIR" >/dev/null

echo "==> Converting to compressed read-only DMG..."
hdiutil convert "$RW_DMG" -format UDZO -imagekey zlib-level=9 -o "$FINAL_DMG" >/dev/null
rm -f "$RW_DMG"
rm -rf "$STAGING_DIR" "$ICONSET_DIR"

echo "==> Done!"
ls -lh "$FINAL_DMG"
