#!/usr/bin/env bash
# Downloads the PDFium build the app ships, checks it, and puts the shared
# library and its licenses into OUT_DIR. The builds come from
# github.com/bblanchon/pdfium-binaries; a new version needs new checksums.
#   packaging/fetch-pdfium.sh macos|linux|windows OUT_DIR
# OUT_DIR gets libpdfium.dylib, libpdfium.so, or pdfium.dll, and a
# licenses/ folder with the PDFium license, those of its parts, and those
# of the fonts the app carries.
set -euo pipefail

platform="$1"
out="$2"
version="8179"
case "$platform" in
  macos) archive=pdfium-mac-arm64.tgz library=lib/libpdfium.dylib
    sha256=44b7c6f55dd33454d0909728bd0adf6c86a8e141b36f07a6b6f50e228e1dfb46 ;;
  linux) archive=pdfium-linux-x64.tgz library=lib/libpdfium.so
    sha256=b4766a6bf2856efbcc6c3cc7d6ae9022bdc6bb36ddc1acdd92d1f1873f773f4b ;;
  windows) archive=pdfium-win-x64.tgz library=bin/pdfium.dll
    sha256=836a77c9053f624839c66010cddea7b675628a36b8831d2330178bb169d241b6 ;;
  *) echo "usage: $0 macos|linux|windows OUT_DIR" >&2; exit 2 ;;
esac

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
curl -sSfL -o "$work/$archive" \
  "https://github.com/bblanchon/pdfium-binaries/releases/download/chromium/$version/$archive"
if command -v sha256sum > /dev/null; then
  echo "$sha256  $work/$archive" | sha256sum -c -
else
  echo "$sha256  $work/$archive" | shasum -a 256 -c -
fi
mkdir -p "$work/x" "$out/licenses"
tar -xzf "$work/$archive" -C "$work/x"
cp "$work/x/$library" "$out/"
cp "$work/x/LICENSE" "$out/licenses/PDFium.txt"
cp -R "$work/x/licenses/." "$out/licenses/"
# The fonts of text boxes, which are in the app's binary.
cp "$(dirname "$0")/licenses/"*.txt "$out/licenses/"
echo "PDFium $version for $platform in $out"
