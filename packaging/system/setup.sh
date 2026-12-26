#!/bin/bash
# The parts of Lumora that need administrator rights. The "Set up" button in
# the Lumora window runs this through the system's password dialog.
#   setup.sh install    key effects helper and, where needed, the keyboard driver
#   setup.sh remove
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
share=/usr/local/share/lumora
units=/etc/systemd/system
rule=/etc/udev/rules.d/60-lumora.rules
fail() { echo "$*" >&2; exit 1; }
[ "$(id -u)" = 0 ] || fail "This needs administrator rights."

case "${1:-}" in
install)
  uid="${PKEXEC_UID:-${SUDO_UID:-}}"
  if [ -z "$uid" ] || [ "$uid" = 0 ]; then fail "Cannot tell which user to set up."; fi
  user=$(id -un "$uid")
  group=$(id -gn "$uid")
  mkdir -p "$share" /usr/local/bin "$units" "$(dirname "$rule")"
  rm -f "$share/setup-version"
  echo "$user" >"$share/user"

  install -m755 "$here/lumora-keys" "$here/lumora-driver" /usr/local/bin/
  install -m644 "$here/lumora_clevo.c" "$here/Kbuild" "$share/"
  install -m644 "$here/lumora-keys@.service" "$here/lumora-driver.service" "$units/"
  sed "s/@USER@/$user/" "$here/lumora-keys.socket" >"$units/lumora-keys.socket"
  # This user may change the colors of laptop keyboards and light bars.
  sed "s/chgrp lumora/chgrp $group/; s/^# .*/# Lets $user change keyboard and light bar colors./" "$here/60-lumora.rules" >"$rule"
  chmod 644 "$rule" "$units/lumora-keys.socket"
  if command -v restorecon >/dev/null; then
    restorecon -F /usr/local/bin /usr/local/share || true
    restorecon -RF /usr/local/bin/lumora-keys /usr/local/bin/lumora-driver "$share" "$rule" "$units"/lumora-* || true
  fi

  udevadm control --reload
  udevadm trigger --action=add --subsystem-match=leds
  systemctl daemon-reload
  systemctl enable lumora-keys.socket
  systemctl restart lumora-keys.socket

  vendor=$(cat /sys/class/dmi/id/sys_vendor 2>/dev/null || true)
  model=$(cat /sys/class/dmi/id/product_name 2>/dev/null || true)
  if [ "$vendor/$model" = "GIGABYTE/G6 KF" ]; then
    systemctl enable lumora-driver.service
    systemctl stop lumora-driver.service
    # Once directly, so that an error message reaches the person setting it up.
    HOME=/root /usr/local/bin/lumora-driver load
    systemctl start lumora-driver.service
    udevadm settle || true
  fi
  cat "$here/setup-version" >"$share/setup-version"
  echo "Done."
  ;;
remove)
  systemctl disable --now lumora-keys.socket lumora-driver.service 2>/dev/null || true
  if [ -d /sys/module/lumora_clevo ]; then rmmod lumora_clevo || true; fi
  rm -f "$units/lumora-keys.socket" "$units/lumora-keys@.service" "$units/lumora-driver.service" "$rule" \
    /usr/local/bin/lumora-keys /usr/local/bin/lumora-driver
  rm -rf "$share" /var/lib/lumora /run/lumora-driver.loaded
  systemctl daemon-reload
  udevadm control --reload
  echo "Removed."
  ;;
*) fail "usage: setup.sh install | remove" ;;
esac
