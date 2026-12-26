#!/bin/bash
# Installs Lumora into your home folder. For Bazzite and other systems whose
# system files are read-only. No administrator rights and no reboot needed.
#   bash install.sh                     install or update, and start on login
#   bash install.sh --keyboard-access   also let your user change laptop keyboard
#                                       colors through a kernel driver (uses sudo)
#   bash install.sh --remove            uninstall (settings in ~/.config/lumora stay)
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
bin="$HOME/.local/bin"
unit="$HOME/.config/systemd/user/lumora.service"
app="$HOME/.local/share/applications/lumora.desktop"
rule=/etc/udev/rules.d/60-lumora.rules

if [ "$(id -u)" = 0 ]; then
  echo "Run this as your normal user, without sudo." >&2
  exit 1
fi

case "${1:-}" in
--remove)
  systemctl --user disable --now lumora.service 2>/dev/null || true
  rm -f "$bin/lumora" "$bin/lumorad" "$bin/lumora-gui" "$unit" "$app"
  systemctl --user daemon-reload || true
  echo "Lumora is removed. Your settings are still in ~/.config/lumora."
  if [ -e "$rule" ]; then
    echo "To undo --keyboard-access as well: sudo rm $rule && sudo groupdel lumora"
  fi
  exit 0
  ;;
--keyboard-access | "") ;;
*)
  sed -n '2,8s/^# \{0,1\}//p' "$0"
  exit 1
  ;;
esac

# Run the new program once before replacing anything.
if ! "$here/bin/lumorad" --version; then
  echo "This build does not run on your system; nothing was changed." >&2
  exit 1
fi

mkdir -p "$bin" "$(dirname "$unit")" "$(dirname "$app")"
systemctl --user stop lumora.service 2>/dev/null || true
for b in lumora lumorad lumora-gui; do install -m755 "$here/bin/$b" "$bin/$b"; done
sed 's|^ExecStart=.*|ExecStart=%h/.local/bin/lumorad|' "$here/lumora.service" >"$unit"
sed "s|^Exec=.*|Exec=\"$bin/lumora-gui\"|" "$here/lumora.desktop" >"$app"
systemctl --user daemon-reload
systemctl --user enable lumora.service
systemctl --user restart lumora.service

if [ "${1:-}" = "--keyboard-access" ]; then
  echo "Allowing your user to change keyboard colors (asks for your password):"
  getent group lumora >/dev/null || sudo groupadd --system lumora
  sudo usermod -aG lumora "$(id -un)"
  sudo install -m644 "$here/60-lumora.rules" "$rule"
  sudo udevadm control --reload
  sudo udevadm trigger --action=add --subsystem-match=leds
  echo "Restart the computer once for this to take effect."
fi

echo
echo "Lumora is installed and starts when you log in."
echo "Open \"Lumora\" from the app menu, or run: $bin/lumora devices"
