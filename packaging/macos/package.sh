#!/usr/bin/env bash
# Packs the Apple Silicon release build into Paper.app, with PDFium in its
# Frameworks folder and the MCP server next to the app's executable. Paper
# does not support Intel Macs. Writes to OUT_DIR:
#   paper-VERSION-macos-arm64.dmg   for people to download
#   Paper-VERSION.zip               the Sparkle update, at the URL the
#                                   Swift releases used
#   appcast.xml                     only with SPARKLE_PRIVATE_KEY
#
#   packaging/macos/package.sh VERSION OUT_DIR
# Build first:
#   MACOSX_DEPLOYMENT_TARGET=11.0 cargo build --release -p paper-app -p paper-mcp \
#     --target aarch64-apple-darwin
#
# Environment:
#   MACOS_SIGN_IDENTITY  codesign identity, such as the SHA-1 of the
#                        self-signed certificate. Default "-" (ad hoc).
#   SPARKLE_PUBLIC_KEY   EdDSA public key, written to SUPublicEDKey. The Swift
#                        app's Sparkle refuses an update that drops the key.
#   SPARKLE_PRIVATE_KEY  EdDSA private key (from `generate_keys -x`). Signs
#                        the zip and writes the appcast.
set -euo pipefail

version="$1"
out="$2"
identity="${MACOS_SIGN_IDENTITY:--}"
root="$(cd "$(dirname "$0")/../.." && pwd)"
target="${CARGO_TARGET_DIR:-$root/target}"
mkdir -p "$out"
out="$(cd "$out" && pwd)"

stage="$(mktemp -d)"
app="$stage/Paper.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Frameworks" "$app/Contents/Resources"

cp "$target/aarch64-apple-darwin/release/paper-app" "$app/Contents/MacOS/Paper"
cp "$target/aarch64-apple-darwin/release/paper-mcp" "$app/Contents/MacOS/paper-mcp"
# The app looks for PDFium in ../Frameworks from its executable.
"$root/packaging/fetch-pdfium.sh" macos "$stage/pdfium"
cp "$stage/pdfium/libpdfium.dylib" "$app/Contents/Frameworks/"
cp -R "$stage/pdfium/licenses" "$app/Contents/Resources/licenses"
rm -rf "$stage/pdfium"
cp "$root/LICENSE" "$app/Contents/Resources/LICENSE"
cp "$root/packaging/icons/AppIcon.icns" "$app/Contents/Resources/"
plist="$app/Contents/Info.plist"
sed "s/@VERSION@/$version/g" "$root/packaging/macos/Info.plist" > "$plist"
if [[ -n "${SPARKLE_PUBLIC_KEY:-}" ]]; then
  plutil -insert SUPublicEDKey -string "$SPARKLE_PUBLIC_KEY" "$plist"
fi
plutil -lint "$plist"

# A self-signed or ad hoc signature, not a Developer ID: Apple Silicon runs
# only signed code. Sign inside out, so the app's seal covers the rest.
sign() { codesign --force --sign "$identity" "$@"; }
sign "$app/Contents/Frameworks/libpdfium.dylib"
sign "$app/Contents/MacOS/paper-mcp"
sign "$app"
codesign --verify --deep --strict "$app"

zip="$out/Paper-$version.zip"
ditto -c -k --sequesterRsrc --keepParent "$app" "$zip"

if [[ -n "${SPARKLE_PRIVATE_KEY:-}" ]]; then
  # sign_update from the Sparkle release the Swift app shipped, checked.
  sparkle="$(mktemp -d)"
  curl -sSfL -o "$sparkle/sparkle.tar.xz" \
    https://github.com/sparkle-project/Sparkle/releases/download/2.10.1/Sparkle-2.10.1.tar.xz
  echo "1a856d2a9edb8e628de88121d7be04cf0e2167f8641650b78fca00b14244cf27  $sparkle/sparkle.tar.xz" \
    | shasum -a 256 -c -
  tar -xf "$sparkle/sparkle.tar.xz" -C "$sparkle" bin/sign_update
  # Prints: sparkle:edSignature="…" length="…"
  signature="$(printf '%s' "$SPARKLE_PRIVATE_KEY" | "$sparkle/bin/sign_update" --ed-key-file - "$zip")"
  rm -rf "$sparkle"
  minimum="$(plutil -extract LSMinimumSystemVersion raw "$plist")"
  pub_date="$(LC_ALL=C date -u '+%a, %d %b %Y %H:%M:%S +0000')"
  url="https://github.com/betty2310/paper/releases/download/v$version/Paper-$version.zip"
  cat > "$out/appcast.xml" <<EOF
<?xml version="1.0" encoding="utf-8"?>
<rss version="2.0" xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle">
  <channel>
    <title>Paper</title>
    <item>
      <title>Paper $version</title>
      <link>https://github.com/betty2310/paper/releases/tag/v$version</link>
      <description><![CDATA[<p>Paper is now a native Rust app. It opens your library and settings as before.</p>
<p>This version has no update checker yet: download later versions from the GitHub releases page.</p>]]></description>
      <pubDate>$pub_date</pubDate>
      <sparkle:version>$version</sparkle:version>
      <sparkle:shortVersionString>$version</sparkle:shortVersionString>
      <sparkle:minimumSystemVersion>$minimum</sparkle:minimumSystemVersion>
      <!-- The app runs only on Apple Silicon. The Swift app's Sparkle
           (2.10) skips this update on an Intel Mac. -->
      <sparkle:hardwareRequirements>arm64</sparkle:hardwareRequirements>
      <enclosure url="$url" type="application/octet-stream" $signature />
    </item>
  </channel>
</rss>
EOF
  echo "$out/appcast.xml"
fi

# The window that opens from the disk image shows the app next to a link to
# Applications, so the user drags one onto the other.
ln -s /Applications "$stage/Applications"
dmg="$out/paper-$version-macos-arm64.dmg"
# On GitHub's macOS runners, a scan of the new files can keep them busy for
# a short time, and hdiutil then fails with "Resource busy". Try again.
for attempt in 1 2 3 4 5; do
  hdiutil create -volname "Paper $version" -srcfolder "$stage" -fs HFS+ -format UDZO -ov "$dmg" && break
  [ "$attempt" = 5 ] && exit 1
  sleep $((attempt * 5))
done
rm -rf "$stage"
echo "$zip"
echo "$dmg"
