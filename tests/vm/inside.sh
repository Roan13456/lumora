#!/bin/bash
# Runs inside the Fedora test machine as the normal user "tester".
#   inside.sh setup | after-reboot
set -euo pipefail
export XDG_RUNTIME_DIR=/run/user/$(id -u)
export DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus
L=$HOME/.local/bin/lumora
leds=/sys/class/leds/rgb:kbd_backlight
step() { echo; echo "=== $*"; }
die() {
  echo "FAILED: $*"
  sudo journalctl -b --no-pager -u 'lumora*' | tail -40
  systemctl --user --no-pager status lumora.service || true
  sudo ausearch -m avc,user_avc -ts boot 2>/dev/null | tail -30 || true
  exit 1
}
trap 'die "line $LINENO"' ERR

keyboard_checks() {
  step "keyboard found and controllable"
  systemctl --user start lumora.service; sleep 2
  lsmod | grep lumora_clevo
  $L devices | tee /dev/stderr | grep -q "Laptop keyboard"
  $L set ff0000; sleep 1
  for z in "" _1 _2; do [ "$(cat "$leds$z/multi_intensity")" = "255 0 0" ] || die "zone '$z'"; done
}

key_checks() {
  step "key effects without access to the keyboard itself"
  sudo python3 - <<'PY' &
import time
from evdev import UInput, ecodes as e
ui = UInput(name="test keyboard")
end = time.time() + 14
while time.time() < end:
    time.sleep(1)
    for k in (e.KEY_Q, e.KEY_P, e.KEY_KP7):
        ui.write(e.EV_KEY, k, 1); ui.write(e.EV_KEY, k, 0); ui.syn(); time.sleep(.15)
PY
  sleep 1
  if cat /dev/input/event* >/dev/null 2>&1; then die "the user can read the keyboard"; fi
  python3 - <<'PY'
import socket
s = socket.socket(socket.AF_UNIX); s.settimeout(6); s.connect("/run/lumora-keys.sock")
got = b""
while len(got) < 6: got += s.recv(1)
print("helper said", got)
assert b"\0\1\2" in got and set(got) <= {0, 1, 2}
PY
  if sudo -u nobody python3 -c 'import socket;socket.socket(socket.AF_UNIX).connect("/run/lumora-keys.sock")' 2>/dev/null; then
    die "another user can connect"
  fi
  $L config allow-key-input on
  $L set key-ripple
  seen=$(for _ in $(seq 60); do cat "$leds"/multi_intensity; sleep .05; done | sort -u | wc -l)
  echo "brightness levels seen while typing: $seen"
  [ "$seen" -gt 2 ] || die "key ripple does not react"
  $L status --json | python3 -c 'import json,sys;w=json.load(sys.stdin)["warnings"];print("warnings:",w);assert not any("key" in x for x in w)'
  wait
  $L set 0000ff; sleep 1
  [ -z "$(pgrep -x lumora-keys || true)" ] || die "the helper keeps running"
}

case "$1" in
setup)
  step "system: $(. /etc/os-release; echo "$PRETTY_NAME"), kernel $(uname -r), SELinux $(getenforce)"
  [ "$(getenforce)" = Enforcing ]
  tar xzf lumora-*-bazzite-x86_64.tar.gz
  cd lumora-*-bazzite-x86_64
  bash Install-Lumora.sh --no-window
  step "administrator part"
  time sudo bash "$HOME/.local/share/lumora/setup/setup.sh" install
  systemctl is-active lumora-driver.service lumora-keys.socket
  keyboard_checks
  key_checks
  step "a new kernel, and no compiler: rebuilt by the boot service in a container"
  sudo mv /usr/bin/gcc /usr/bin/gcc.away
  sudo rm -rf /var/lib/lumora/driver /run/lumora-driver.loaded
  sudo systemctl restart lumora-driver.service
  sudo mv /usr/bin/gcc.away /usr/bin/gcc
  sudo journalctl -b --no-pager -o cat -u lumora-driver.service | grep "temporary container"
  sudo ls -Z "/var/lib/lumora/driver/$(uname -r)"
  sleep 2
  $L devices | grep -q "Laptop keyboard"
  ;;
after-reboot)
  step "after a reboot, nothing done by hand"
  for _ in $(seq 30); do [ -e $leds ] && break; sleep 1; done
  systemctl is-active lumora-driver.service lumora-keys.socket
  sudo journalctl -b --no-pager -o cat -u lumora-driver.service
  if sudo journalctl -b --no-pager -u lumora-driver.service | grep -q Building; then die "built again without need"; fi
  keyboard_checks
  [ "$(cat $leds/multi_intensity)" = "255 0 0" ]
  key_checks
  step "uninstall"
  sudo bash "$HOME/.local/share/lumora/setup/setup.sh" remove
  left=$(compgen -G "/usr/local/bin/lumora*"; compgen -G "/etc/systemd/system/*/lumora*"; compgen -G "/etc/systemd/system/lumora*"
    for f in /run/lumora-keys.sock /usr/local/share/lumora /var/lib/lumora /etc/udev/rules.d/60-lumora.rules $leds; do [ -e "$f" ] && echo "$f"; done || true)
  [ -z "$left" ] || die "leftovers: $left"
  ;;
esac
step "SELinux denials for Lumora"
sudo ausearch -m avc -ts boot 2>/dev/null | grep -i lumora || echo none
echo "PASSED: $1"
