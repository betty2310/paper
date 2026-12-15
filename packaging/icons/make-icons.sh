#!/usr/bin/env bash
# Makes the GPUI app's Linux and Windows icons from the Swift app's iconset,
# so both apps show the same icon. Run on a Mac after the icon changes, and
# commit the results. macOS uses apps/macos/Paper/Resources/AppIcon.icns.
#   packaging/icons/make-icons.sh
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
iconset="$root/apps/macos/Paper/Resources/AppIcon.iconset"
out="$root/packaging/icons"

cp "$iconset/icon_512x512.png" "$out/paper-512.png"

# Windows draws 16, 24, 32, and 48 px in Explorer and the taskbar, and 256 px
# in large views. An .ico entry can hold a PNG (Windows Vista and later).
work="$(mktemp -d)"
for size in 16 24 32 48 256; do
  sips -z "$size" "$size" "$iconset/icon_512x512@2x.png" --out "$work/$size.png" > /dev/null
done
python3 - "$work" "$out/paper.ico" <<'EOF'
import struct, sys
from pathlib import Path

work, target = Path(sys.argv[1]), Path(sys.argv[2])
sizes = [16, 24, 32, 48, 256]
images = [(work / f"{size}.png").read_bytes() for size in sizes]
header = struct.pack("<HHH", 0, 1, len(images))
offset = len(header) + 16 * len(images)
entries = b""
for size, image in zip(sizes, images):
    # Width and height 0 mean 256.
    side = 0 if size == 256 else size
    entries += struct.pack("<BBBBHHII", side, side, 0, 0, 1, 32, len(image), offset)
    offset += len(image)
target.write_bytes(header + entries + b"".join(images))
EOF
rm -rf "$work"
echo "wrote $out/paper-512.png and $out/paper.ico"
