#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
IOS_DIR="$ROOT_DIR/ios"

if [ ! -f "$IOS_DIR/LocalSigning.xcconfig" ]; then
  echo "Missing ios/LocalSigning.xcconfig."
  echo "Run: cp ios/LocalSigning.xcconfig.example ios/LocalSigning.xcconfig"
  echo "Then set your DEVELOPMENT_TEAM and PRODUCT_BUNDLE_IDENTIFIER."
  exit 1
fi

MODE="${1:-device}"
BUNDLE_ID="$(awk -F= '/^[[:space:]]*PRODUCT_BUNDLE_IDENTIFIER[[:space:]]*=/{gsub(/[[:space:]]/, "", $2); print $2}' "$IOS_DIR/LocalSigning.xcconfig" | tail -n 1)"

if [ "$MODE" = "archive" ]; then
  echo "Archiving Subcore iOS ($BUNDLE_ID) for App Store Connect / TestFlight..."
  xcodebuild \
    -project "$IOS_DIR/Subcore.xcodeproj" \
    -scheme Subcore \
    -configuration Release \
    -destination "generic/platform=iOS" \
    -archivePath "$IOS_DIR/build/Subcore.xcarchive" \
    -allowProvisioningUpdates \
    archive
  if [ -f "$IOS_DIR/ExportOptions.plist" ]; then
    xcodebuild \
      -exportArchive \
      -archivePath "$IOS_DIR/build/Subcore.xcarchive" \
      -exportOptionsPlist "$IOS_DIR/ExportOptions.plist" \
      -exportPath "$IOS_DIR/build/export" \
      -allowProvisioningUpdates
  else
    echo "Archive created at ios/build/Subcore.xcarchive (add ios/ExportOptions.plist to auto-upload)."
  fi
  exit 0
fi

# Default: build & install onto connected physical iPhone
DEVICE_ID="${2:-}"
if [ -z "$DEVICE_ID" ]; then
  DEVICE_ID="$(xcrun devicectl list devices 2>/dev/null | awk '/connected|available/ && /iPhone/{for(i=1;i<=NF;i++) if($i ~ /^[0-9A-Fa-f-]{24,}$/) {print $i; exit}}' || true)"
fi
if [ -z "$DEVICE_ID" ]; then
  echo "No connected iPhone found. Connect via USB/Wi-Fi or pass device UDID:"
  echo "  ./scripts/deploy-ios.sh device <UDID>"
  exit 1
fi

echo "Building Subcore iOS ($BUNDLE_ID) for device $DEVICE_ID..."
xcodebuild \
  -project "$IOS_DIR/Subcore.xcodeproj" \
  -scheme Subcore \
  -configuration Debug \
  -destination "id=$DEVICE_ID" \
  -derivedDataPath "$IOS_DIR/build/DerivedData" \
  -allowProvisioningUpdates \
  build

APP_PATH="$IOS_DIR/build/DerivedData/Build/Products/Debug-iphoneos/Subcore.app"
xcrun devicectl device install app --device "$DEVICE_ID" "$APP_PATH"
echo "Installed $BUNDLE_ID onto $DEVICE_ID."
