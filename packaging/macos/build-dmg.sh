#!/bin/bash
# Builds Volna.app and a DMG: build-dmg.sh <binary> <output directory>
set -euo pipefail
cd "$(dirname "$0")/../.."
binary=$1
out=$2
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
contents="$stage/Volna.app/Contents"
mkdir -p "$contents/MacOS" "$contents/Resources" "$out"
cp "$binary" "$contents/MacOS/volna"
cp packaging/macos/Volna.icns "$contents/Resources/"
cat > "$contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Volna</string>
    <key>CFBundleDisplayName</key><string>Volna</string>
    <key>CFBundleIdentifier</key><string>io.github.sharapajura-beep.volna</string>
    <key>CFBundleExecutable</key><string>volna</string>
    <key>CFBundleIconFile</key><string>Volna</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>CFBundleDevelopmentRegion</key><string>ru</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.music</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
plutil -lint "$contents/Info.plist"

# Ad-hoc signature: Apple Silicon refuses to run unsigned code.
codesign --force --sign - "$stage/Volna.app"
codesign --verify --strict "$stage/Volna.app"

ln -s /Applications "$stage/Applications"
# hdiutil sometimes fails with "Resource busy" on CI runners, so retry.
for attempt in 1 2 3; do
    hdiutil create -volname Volna -srcfolder "$stage" -format UDZO -ov "$out/Volna-macOS.dmg" && break
    [ "$attempt" -lt 3 ] || exit 1
    sleep 5
done
