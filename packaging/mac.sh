#!/bin/bash
# Builds dist/HarfFlip.app for Apple and Intel Macs, and a zip of it. Run on a Mac.
set -euo pipefail
cd "$(dirname "$0")/.."
export MACOSX_DEPLOYMENT_TARGET=11.0
for target in aarch64-apple-darwin x86_64-apple-darwin; do
  cargo build --release --locked --target $target
done
# Apple only accepts numbers here, so leave out -beta.
version=$(sed -n 's/^version = "\([0-9.]*\).*"/\1/p' Cargo.toml | head -1)
app=dist/HarfFlip.app
rm -rf dist
mkdir -p $app/Contents/MacOS $app/Contents/Resources dist/icon.iconset
lipo -create -output $app/Contents/MacOS/harfflip target/{aarch64,x86_64}-apple-darwin/release/harfflip
for size in 16 32 128 256 512; do
  sips -z $size $size assets/logo.png --out dist/icon.iconset/icon_${size}x$size.png >/dev/null
  sips -z $((size * 2)) $((size * 2)) assets/logo.png --out dist/icon.iconset/icon_${size}x$size@2x.png >/dev/null
done
iconutil -c icns dist/icon.iconset -o $app/Contents/Resources/harfflip.icns
rm -r dist/icon.iconset
cat > $app/Contents/Info.plist <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>io.github.yaseenhamied.harfflip</string>
<key>CFBundleName</key><string>HarfFlip</string>
<key>CFBundleExecutable</key><string>harfflip</string>
<key>CFBundleIconFile</key><string>harfflip</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$version</string>
<key>LSMinimumSystemVersion</key><string>11.0</string>
<key>LSUIElement</key><true/>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
plutil -lint $app/Contents/Info.plist
# No paid certificate: signed without an identity, which Apple chips need to run it at all.
codesign --force --sign - $app
codesign --verify --strict $app
ditto -c -k --keepParent $app dist/HarfFlip-mac.zip
lipo -archs $app/Contents/MacOS/harfflip
ls -l dist
