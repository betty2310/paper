#!/usr/bin/env bash
# Packs the release builds for Apple Silicon and Intel into one universal
# Paper.app, with PDFium in its Frameworks folder, inside a disk image.
#   packaging/macos/package.sh VERSION OUT_DIR
# Build both targets first:
#   MACOSX_DEPLOYMENT_TARGET=11.0 cargo build --release -p paper-app \
#     --target aarch64-apple-darwin --target x86_64-apple-darwin
set -euo pipefail

version="$1"
out="$2"
root="$(cd "$(dirname "$0")/../.." && pwd)"
target="${CARGO_TARGET_DIR:-$root/target}"

stage="$(mktemp -d)"
app="$stage/Paper.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Frameworks" "$app/Contents/Resources" "$out"

lipo -create -output "$app/Contents/MacOS/Paper" \
  "$target/aarch64-apple-darwin/release/paper-app" \
  "$target/x86_64-apple-darwin/release/paper-app"
# The app looks for PDFium in ../Frameworks from its executable.
"$root/packaging/fetch-pdfium.sh" macos "$stage/pdfium"
cp "$stage/pdfium/libpdfium.dylib" "$app/Contents/Frameworks/"
cp -R "$stage/pdfium/licenses" "$app/Contents/Resources/licenses"
rm -rf "$stage/pdfium"
cp "$root/LICENSE" "$app/Contents/Resources/LICENSE"
cp "$root/apps/macos/Paper/Resources/AppIcon.icns" "$app/Contents/Resources/"
sed "s/@VERSION@/$version/g" "$root/packaging/macos/Info.plist" > "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"

# An ad-hoc signature, not a Developer ID: Apple Silicon runs only signed
# code. Sign inside out, PDFium first, so the app's seal covers it.
codesign --force --sign - "$app/Contents/Frameworks/libpdfium.dylib"
codesign --force --sign - "$app"
codesign --verify --strict "$app"

# The window that opens from the disk image shows the app next to a link to
# Applications, so the user drags one onto the other.
ln -s /Applications "$stage/Applications"
dmg="$out/paper-$version-macos-universal.dmg"
# On GitHub's macOS runners, a scan of the new files can keep them busy for
# a short time, and hdiutil then fails with "Resource busy". Try again.
for attempt in 1 2 3 4 5; do
  hdiutil create -volname "Paper $version" -srcfolder "$stage" -fs HFS+ -format UDZO -ov "$dmg" && break
  [ "$attempt" = 5 ] && exit 1
  sleep $((attempt * 5))
done
rm -rf "$stage"
echo "$dmg"
