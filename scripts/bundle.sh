#!/bin/bash
# Build "MX Driver.app" into ./dist, for the kind of Mac it is run on.
#
#   MX_TARGET=...         build for another kind of Mac, e.g. aarch64-apple-darwin
#   MX_SIGN_IDENTITY=...  certificate to sign with (see the end of this file)
#   MX_HARDENED=1         sign the way notarization needs: hardened runtime, timestamp
set -euo pipefail
cd "$(dirname "$0")/.."

APP="dist/MX Driver.app"
WORK=target/bundle
rm -rf "$APP" "$WORK"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$WORK/AppIcon.iconset"

# On a build server (CI is set there) the dependency versions must match Cargo.lock.
if [ -n "${MX_TARGET:-}" ]; then
  cargo build --release ${CI:+--locked} --target "$MX_TARGET"
  BIN="target/$MX_TARGET/release/mx-driver"
else
  cargo build --release ${CI:+--locked}
  BIN=target/release/mx-driver
fi

cp "$BIN" "$APP/Contents/MacOS/MX Driver"

# The icon is a render of the same 3D model the app shows. A machine that
# can't run the app (no usable graphics card, or built for another kind of
# Mac) falls back to the saved copy.
"$BIN" --icon "$WORK/icon.png" 2>/dev/null || cp assets/icon.png "$WORK/icon.png"
for size in 16 32 128 256 512; do
  sips -z $size $size "$WORK/icon.png" --out "$WORK/AppIcon.iconset/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -z $double $double "$WORK/icon.png" --out "$WORK/AppIcon.iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$WORK/AppIcon.iconset" -o "$APP/Contents/Resources/AppIcon.icns"

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>MX Driver</string>
  <key>CFBundleDisplayName</key><string>MX Driver</string>
  <key>CFBundleIdentifier</key><string>app.mxdriver.MXDriver</string>
  <key>CFBundleExecutable</key><string>MX Driver</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleVersion</key><string>${VERSION}</string>
  <key>LSMinimumSystemVersion</key><string>12.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSAppSleepDisabled</key><true/>
  <key>LSUIElement</key><true/>
</dict>
</plist>
PLIST

# macOS ties the Accessibility permission to the signature. An ad hoc one ("-")
# changes with every build, so the permission has to be given again each time.
# Set MX_SIGN_IDENTITY to a certificate from `security find-identity -p codesigning`
# and the permission survives rebuilds.
# A .signing-identity file (kept out of git) can hold the certificate's hash.
IDENTITY="${MX_SIGN_IDENTITY:-}"
if [ -z "$IDENTITY" ] && [ -f .signing-identity ]; then
  IDENTITY=$(tr -d '[:space:]' < .signing-identity)
fi
SIGN=(--force --sign "${IDENTITY:--}")
if [ "${MX_HARDENED:-}" = 1 ]; then
  SIGN+=(--options runtime --timestamp)
fi
codesign "${SIGN[@]}" "$APP"
echo "Built $APP"
