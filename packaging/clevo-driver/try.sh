#!/bin/bash
# Builds the Clevo keyboard driver and loads it UNTIL THE NEXT RESTART.
# Nothing is installed: restarting the computer undoes it completely.
#   bash try.sh               build and load
#   bash try.sh --unload      unload without restarting
#   bash try.sh --build-only  build, do not load
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
kernel="${KERNEL:-$(uname -r)}"
headers="/usr/src/kernels/$kernel"
[ -d "$headers" ] || headers="/usr/src/linux-headers-$kernel"
work="$HOME/.cache/lumora/clevo-driver"
mode="${1:-}"
fail() { printf '\nSTOPPED: %s\n' "$*" >&2; exit 1; }

case "$mode" in "" | --unload | --build-only) ;; *) sed -n '2,6s/^# \{0,1\}//p' "$0"; exit 1 ;; esac
[ "$(id -u)" != 0 ] || [ "$mode" = --build-only ] || fail "run this as your normal user, without sudo."

if [ "$mode" = --unload ]; then
  sudo rmmod lumora_clevo
  echo "The driver is unloaded."
  exit 0
fi

if [ -z "$mode" ] && command -v mokutil >/dev/null && mokutil --sb-state 2>/dev/null | grep -q "SecureBoot enabled"; then
  fail "Secure Boot is on, so Linux only accepts signed drivers. Nothing was changed.
Please report this message; do not switch Secure Boot off just for this yet."
fi
[ -d "$headers" ] || fail "no kernel headers found for $kernel."

echo "1/3  Building the driver for kernel $kernel ..."
rm -rf "$work"
mkdir -p "$work"
cp "$here/lumora_clevo.c" "$here/Kbuild" "$work/"
if [ "${BUILDER:-}" != podman ] && command -v gcc >/dev/null && command -v make >/dev/null; then
  make -C "$headers" M="$work" modules >"$work/build.log" 2>&1 || { tail -20 "$work/build.log"; fail "the build failed."; }
elif command -v podman >/dev/null; then
  fedora="${FEDORA:-$(. /etc/os-release && echo "$VERSION_ID")}"
  echo "     (in a temporary Fedora $fedora container; the first time downloads a few hundred MB)"
  podman run --rm --security-opt label=disable -v /usr/src/kernels:/usr/src/kernels:ro -v "$work:/work" \
    "registry.fedoraproject.org/fedora:$fedora" bash -c "
      dnf -y -q install gcc make elfutils-libelf openssl-libs zlib diffutils &&
      make -C '$headers' M=/work modules" >"$work/build.log" 2>&1 ||
    { tail -20 "$work/build.log"; fail "the build failed."; }
else
  fail "neither gcc nor podman is available."
fi
[ -f "$work/lumora_clevo.ko" ] || fail "the build made no driver file."
echo "     done"
[ "$mode" != --build-only ] || exit 0

echo "2/3  Loading it until the next restart (asks for your password) ..."
if [ -d /sys/module/lumora_clevo ]; then sudo rmmod lumora_clevo; fi
sudo modprobe led-class-multicolor
since=$(date '+%Y-%m-%d %H:%M:%S')
sudo insmod "$work/lumora_clevo.ko" || {
  sudo journalctl -k --no-pager -o cat --since "$since" | tail -5
  fail "the kernel did not accept the driver."
}
sleep 1
sudo journalctl -k --no-pager -o cat --since "$since" | grep "keyboard" || true

echo "3/3  Letting your user change the colors, also until the next restart ..."
found=0
for led in /sys/class/leds/rgb:kbd_backlight*; do
  [ -e "$led/multi_intensity" ] || continue
  sudo chown "$(id -un)" "$led/multi_intensity" "$led/brightness"
  found=$((found + 1))
done
[ "$found" -gt 0 ] || fail "the driver found no RGB keyboard. Please report the \"keyboard type\" line above."
systemctl --user restart lumora.service 2>/dev/null || true
printf '\nThe keyboard has %s lighting zone(s). Try these:\n' "$found"
echo "  ~/.local/bin/lumora set red"
echo "  ~/.local/bin/lumora set blue"
echo "  ~/.local/bin/lumora set rainbow-wave"
