#!/bin/bash
# Pack dist/MX Driver.app into dist/MX-Driver.dmg, the file people download.
# Signs the disk image with the same certificate as scripts/bundle.sh, if there is one.
set -euo pipefail
cd "$(dirname "$0")/.."

APP="dist/MX Driver.app"
DMG="dist/MX-Driver.dmg"
STAGE=target/dmg
if [ ! -d "$APP" ]; then
  echo "Build the app first: ./scripts/bundle.sh" >&2
  exit 1
fi

# What the window shows when the disk image is opened: the app, and a
# shortcut to the Applications folder to drag it onto.
rm -rf "$STAGE" "$DMG"
mkdir -p "$STAGE"
ditto "$APP" "$STAGE/MX Driver.app"
ln -s /Applications "$STAGE/Applications"

# On build servers hdiutil now and then reports "Resource busy". Try again.
for attempt in 1 2 3 4 5; do
  if hdiutil create -volname "MX Driver" -srcfolder "$STAGE" -fs HFS+ -format UDZO -ov "$DMG" > /dev/null; then
    break
  fi
  if [ "$attempt" = 5 ]; then
    echo "Could not create the disk image" >&2
    exit 1
  fi
  sleep 5
done
rm -rf "$STAGE"

IDENTITY="${MX_SIGN_IDENTITY:-}"
if [ -z "$IDENTITY" ] && [ -f .signing-identity ]; then
  IDENTITY=$(tr -d '[:space:]' < .signing-identity)
fi
if [ -n "$IDENTITY" ]; then
  codesign --force --sign "$IDENTITY" --timestamp "$DMG"
fi
echo "Built $DMG"
