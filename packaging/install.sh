#!/bin/sh
# Installs a finished `cargo build --release`. Also used by the packages, with DESTDIR set.
#   sudo packaging/install.sh            install
#   sudo packaging/install.sh --remove   uninstall (settings in ~/.config/lumora stay)
set -eu
cd "$(dirname "$0")/.."
D="${DESTDIR:-}"
BIN="${CARGO_TARGET_DIR:-target}/release"
if [ "${1:-}" = "--remove" ]; then
  rm -f "$D/usr/bin/lumora" "$D/usr/bin/lumorad" "$D/usr/bin/lumora-gui" \
    "$D/usr/lib/systemd/user/lumora.service" "$D/usr/lib/udev/rules.d/60-lumora.rules" \
    "$D/usr/lib/sysusers.d/lumora.conf" "$D/usr/share/applications/lumora.desktop"
  exit 0
fi
for b in lumora lumorad lumora-gui; do install -Dm755 "$BIN/$b" "$D/usr/bin/$b"; done
install -Dm644 packaging/lumora.service "$D/usr/lib/systemd/user/lumora.service"
install -Dm644 packaging/60-lumora.rules "$D/usr/lib/udev/rules.d/60-lumora.rules"
install -Dm644 packaging/lumora.sysusers "$D/usr/lib/sysusers.d/lumora.conf"
install -Dm644 packaging/lumora.desktop "$D/usr/share/applications/lumora.desktop"
if [ -z "$D" ]; then
  systemd-sysusers
  udevadm control --reload
  udevadm trigger --action=add --subsystem-match=leds
  echo "Installed. As your normal user, run:"
  echo "  sudo usermod -aG lumora \$USER     # then log out and in"
  echo "  lumora autostart on && lumora start"
fi
