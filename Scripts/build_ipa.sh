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
python3 Scripts/package_ipa.py
