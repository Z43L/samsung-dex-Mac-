#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP_NAME="DeXMonitor"
DIST_DIR="$ROOT_DIR/dist"
APP_BUNDLE="$DIST_DIR/$APP_NAME.app"

echo "==> 1/3 Building Android server (dex-server.dex)..."
"$ROOT_DIR/scripts/build-server.sh"

echo "==> 2/3 Building macOS release executable ($APP_NAME)..."
cd "$ROOT_DIR/macOS"
swift build -c release

BIN_PATH="$(swift build -c release --show-bin-path)/$APP_NAME"
if [[ ! -x "$BIN_PATH" ]]; then
  echo "Error: Built executable not found at $BIN_PATH" >&2
  exit 1
fi

echo "==> 3/3 Creating standalone macOS app bundle: $APP_BUNDLE"
rm -rf "$APP_BUNDLE"
mkdir -p "$APP_BUNDLE/Contents/MacOS" "$APP_BUNDLE/Contents/Resources"

cp "$BIN_PATH" "$APP_BUNDLE/Contents/MacOS/$APP_NAME"
cp "$ROOT_DIR/android-server/build/dex-server.dex" "$APP_BUNDLE/Contents/Resources/dex-server.dex"
if [[ -f "$ROOT_DIR/assets/AppIcon.icns" ]]; then
  cp "$ROOT_DIR/assets/AppIcon.icns" "$APP_BUNDLE/Contents/Resources/AppIcon.icns"
fi

# Embed adb binary if present so the .app is self-contained
for ADB_CANDIDATE in \
  "/opt/homebrew/share/android-commandlinetools/platform-tools/adb" \
  "/opt/homebrew/bin/adb" \
  "/usr/local/bin/adb" \
  "$HOME/Library/Android/sdk/platform-tools/adb"; do
  if [[ -x "$ADB_CANDIDATE" ]]; then
    cp -L "$ADB_CANDIDATE" "$APP_BUNDLE/Contents/Resources/adb"
    chmod +x "$APP_BUNDLE/Contents/Resources/adb"
    break
  fi
done

cat > "$APP_BUNDLE/Contents/Info.plist" << 'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>es</string>
    <key>CFBundleExecutable</key>
    <string>DeXMonitor</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>CFBundleIdentifier</key>
    <string>com.dexmonitor.macos</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>DeXMonitor</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>1.0.0</string>
    <key>CFBundleVersion</key>
    <string>1</string>
    <key>LSMinimumSystemVersion</key>
    <string>15.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSLocalNetworkUsageDescription</key>
    <string>DeXMonitor usa la red local Wi-Fi para descubrir y conectarse de forma inalámbrica a tu Samsung Galaxy S24 Ultra.</string>
    <key>NSBonjourServices</key>
    <array>
        <string>_adb-tls-connect._tcp</string>
        <string>_adb-tls-pairing._tcp</string>
    </array>
</dict>
</plist>
EOF

codesign --force --deep --sign - "$APP_BUNDLE" >/dev/null 2>&1 || true
echo "==> Done! App bundle ready at: $APP_BUNDLE"
