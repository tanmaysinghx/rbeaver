#!/usr/bin/env bash
# Makes RBeaver.app and the .dmg from release binaries (one per architecture, joined into one).
# Usage: package.sh <version> <output dir> <rbeaver binary>...; rbeaver-cli is taken from the same folders
set -euo pipefail
version=$1 out=$2; shift 2
mkdir -p "$out"
root=$(cd "$(dirname "$0")/../.." && pwd)
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT

app=$work/dmg/RBeaver.app/Contents
mkdir -p "$app/MacOS" "$app/Resources"
lipo -create -output "$app/MacOS/rbeaver" "$@"
lipo -create -output "$app/MacOS/rbeaver-cli" "${@/%/-cli}"
cp "$root"/LICENSE-* "$root/assets/fonts/Noto-LICENSE.txt" "$app/Resources/"

set=$work/rbeaver.iconset; mkdir "$set"
for n in 16 32 128 256 512; do
  cp "$root/assets/icon/png/rbeaver-$n.png" "$set/icon_${n}x${n}.png"
  cp "$root/assets/icon/png/rbeaver-$((n * 2)).png" "$set/icon_${n}x${n}@2x.png"
done
iconutil -c icns -o "$app/Resources/rbeaver.icns" "$set"

cat > "$app/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>RBeaver</string>
  <key>CFBundleDisplayName</key><string>RBeaver</string>
  <key>CFBundleIdentifier</key><string>dev.artcraft.rbeaver</string>
  <key>CFBundleExecutable</key><string>rbeaver</string>
  <key>CFBundleIconFile</key><string>rbeaver</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>${version%%-*}</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
  <key>LSMinimumSystemVersion</key><string>${MACOSX_DEPLOYMENT_TARGET:-11.0}</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
EOF
plutil -lint "$app/Info.plist"

# ad-hoc signature: Apple silicon refuses to start unsigned code. It is not a Developer ID,
# so macOS still asks the user to allow the first start.
codesign --force --sign - "$app/MacOS/rbeaver-cli"
codesign --force --sign - "$work/dmg/RBeaver.app"
codesign --verify --strict "$work/dmg/RBeaver.app"
[ "$("$app/MacOS/rbeaver" --version)" = "rbeaver $version" ]
[ "$("$app/MacOS/rbeaver-cli" --version)" = "rbeaver-cli $version" ]

ln -s /Applications "$work/dmg/Applications"
# hdiutil sometimes reports "Resource busy" on build machines
for try in 1 2 3 4; do
  hdiutil create -volname RBeaver -srcfolder "$work/dmg" -format UDZO -ov "$out/RBeaver-macos-universal.dmg" && break
  [ "$try" -lt 4 ] || exit 1
  sleep 5
done
