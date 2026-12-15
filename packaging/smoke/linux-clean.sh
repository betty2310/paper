#!/usr/bin/env bash
# Runs the app on a clean Ubuntu with only the runtime packages it needs,
# under a virtual X display with Mesa's software Vulkan.
#   docker run --rm -e PDF_SHA -v "$PWD/work:/work" ubuntu:24.04 bash /work/linux-clean.sh <mode>
# release: /work holds pkg/ (the tar.gz) and lib/ (a seeded library).
# driver:  /work holds paper-app (a debug build with the driver), pdfium/,
#          driver-lib/ (a seeded library), and the *.driver scripts.
# Screenshots and logs go to /work/out.
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive
mode="$1"
out=/work/out
mkdir -p "$out"
runtime="libxkbcommon-x11-0 libvulkan1 mesa-vulkan-drivers libfontconfig1 libx11-xcb1 libwayland-client0 fonts-dejavu-core"

apt-get update -qq
apt-get install -y -qq --no-install-recommends xvfb imagemagick python3 > /dev/null
Xvfb :99 -screen 0 1600x1000x24 &
export DISPLAY=:99
sleep 2

if [ "$mode" = release ]; then
  mkdir -p ~/.local
  tar -xzf /work/pkg/paper-*-linux-x86_64.tar.gz -C ~/.local --strip-components=1
  echo "== shared libraries not found before the runtime packages"
  ldd ~/.local/bin/paper | grep "not found" || echo none
  apt-get install -y -qq --no-install-recommends $runtime > /dev/null
  echo "== shared libraries not found after"
  ldd ~/.local/bin/paper | grep "not found" || echo none

  PAPER_LIBRARY=/work/lib PAPER_SETTINGS_DIR=/work/settings ~/.local/bin/paper > "$out/linux-release.log" 2>&1 &
  pid=$!
  sleep 25
  kill -0 "$pid"
  echo "== the app is running after 25 s"
  import -window root "$out/linux-release.png"
  kill "$pid"
  python3 /work/check.py /work/lib /work/settings "$PDF_SHA"
else
  apt-get install -y -qq --no-install-recommends $runtime > /dev/null
  export GPUI_KIT_DRIVER=stdin GPUI_KIT_DRIVER_SIZE=1280x800
  export PAPER_PDFIUM_DIR=/work/pdfium PAPER_SETTINGS_DIR=/work/driver-settings
  for script in reader reopen; do
    # The driver has no screenshots on Linux: the display is taken instead.
    grep -v '^screenshot' "/work/$script.driver" | sed -e "s|@HOLD@|20000|" > "/tmp/$script.txt"
    /work/paper-app /work/driver-lib < "/tmp/$script.txt" > "$out/$script.log" 2>&1 &
    pid=$!
    sleep 15
    import -window root "$out/$script-desktop.png"
    wait "$pid"
    cat "$out/$script.log"
  done
  python3 /work/check.py /work/driver-lib /work/driver-settings "$PDF_SHA" highlights
fi
