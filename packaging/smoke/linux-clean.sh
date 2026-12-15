#!/usr/bin/env bash
# Runs the Linux package on a clean Ubuntu with only the runtime packages the
# app needs, under a virtual X display with Mesa's software Vulkan.
#   docker run --rm -v "$PWD/work:/work" ubuntu:24.04 bash /work/linux-clean.sh
# /work holds pkg/ (the tar.gz), lib/ (a seeded library), and gets out/.
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive
out=/work/out
mkdir -p "$out"

apt-get update -qq
apt-get install -y -qq --no-install-recommends xvfb imagemagick python3 > /dev/null
mkdir -p ~/.local
tar -xzf /work/pkg/paper-*-linux-x86_64.tar.gz -C ~/.local --strip-components=1

echo "== shared libraries not found before the runtime packages"
ldd ~/.local/bin/paper | grep "not found" || echo none
apt-get install -y -qq --no-install-recommends libxkbcommon-x11-0 libvulkan1 \
  mesa-vulkan-drivers libfontconfig1 libx11-xcb1 libwayland-client0 fonts-dejavu-core > /dev/null
echo "== shared libraries not found after"
ldd ~/.local/bin/paper | grep "not found" || echo none

Xvfb :99 -screen 0 1600x1000x24 &
sleep 2
DISPLAY=:99 PAPER_LIBRARY=/work/lib PAPER_SETTINGS_DIR=/work/settings \
  ~/.local/bin/paper > "$out/linux-release.log" 2>&1 &
pid=$!
sleep 25
kill -0 "$pid"
echo "== the app is running after 25 s"
DISPLAY=:99 import -window root "$out/linux-release.png"
kill "$pid"
python3 /work/check.py /work/lib /work/settings "$PDF_SHA"
