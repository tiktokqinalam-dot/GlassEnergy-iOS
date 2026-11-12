#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
if ! command -v xcodebuild >/dev/null; then
  echo "Нужен macOS с полным Xcode и iOS SDK. Эта команда не работает на Windows/Linux." >&2
  exit 1
fi
swift test
xcodebuild -project GlassEnergy.xcodeproj -scheme GlassEnergy -configuration Release \
  -sdk iphoneos -destination 'generic/platform=iOS' -derivedDataPath build \
  CODE_SIGNING_ALLOWED=NO build
# Ad-hoc signatures preserve App Group entitlements for AltStore to inspect and
# rewrite. They are not Apple device signatures and cannot install by themselves.
APP="build/Build/Products/Release-iphoneos/GlassEnergy.app"
codesign --force --sign - --entitlements Widget/GlassEnergy.entitlements --generate-entitlement-der "$APP/PlugIns/GlassEnergyWidget.appex"
codesign --force --sign - --entitlements App/GlassEnergy.entitlements --generate-entitlement-der "$APP"
codesign --verify --deep --strict "$APP"
python3 Scripts/package_ipa.py
