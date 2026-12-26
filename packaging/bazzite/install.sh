#!/bin/bash
# Installs or updates Lumora: double-click this file and choose "Execute" or
# "Run". For Bazzite and other systems whose system files are read-only.
# The program goes into your home folder; the Lumora window then asks for your
# password once to set up the keyboard driver and key effects.
#   --no-window   do not open the Lumora window afterwards
#   --remove      uninstall (settings in ~/.config/lumora stay)
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
bin="$HOME/.local/bin"
unit="$HOME/.config/systemd/user/lumora.service"
app="$HOME/.local/share/applications/lumora.desktop"
setup="$HOME/.local/share/lumora/setup"

# Started by double-click there is no terminal, so problems need a dialog.
fail() {
  echo "$*" >&2
  if [ ! -t 2 ]; then
    kdialog --error "$*" 2>/dev/null || zenity --error --text "$*" 2>/dev/null || true
  fi
  exit 1
}
trap 'fail "Installing Lumora failed (line $LINENO)."' ERR

[ "$(id -u)" != 0 ] || fail "Run this as your normal user, without sudo."

case "${1:-}" in
--remove)
  systemctl --user disable --now lumora.service 2>/dev/null || true
  if [ -e /usr/local/share/lumora/user ]; then
    pkexec /bin/bash "$here/setup/setup.sh" remove || fail "The system parts were not removed."
  fi
  rm -f "$bin/lumora" "$bin/lumorad" "$bin/lumora-gui" "$unit" "$app"
  rm -rf "$setup"
  systemctl --user daemon-reload || true
  echo "Lumora is removed. Your settings are still in ~/.config/lumora."
  exit 0
  ;;
--no-window | "") ;;
*)
  sed -n '2,7s/^# \{0,1\}//p' "$0"
  exit 1
  ;;
esac

# Run the new program once before replacing anything.
"$here/bin/lumorad" --version || fail "This build does not run on your system; nothing was changed."

mkdir -p "$bin" "$(dirname "$unit")" "$(dirname "$app")" "$setup"
systemctl --user stop lumora.service 2>/dev/null || true
for b in lumora lumorad lumora-gui; do install -m755 "$here/bin/$b" "$bin/$b"; done
cp "$here"/setup/* "$setup/"
sed 's|^ExecStart=.*|ExecStart=%h/.local/bin/lumorad|' "$here/lumora.service" >"$unit"
sed "s|^Exec=.*|Exec=\"$bin/lumora-gui\"|" "$here/lumora.desktop" >"$app"
systemctl --user daemon-reload
systemctl --user enable lumora.service
systemctl --user restart lumora.service

echo
echo "Lumora is installed and starts when you log in."
if [ "${1:-}" != --no-window ] && [ -n "${WAYLAND_DISPLAY:-}${DISPLAY:-}" ]; then
  setsid "$bin/lumora-gui" --setup >/dev/null 2>&1 &
else
  echo "Open \"Lumora\" from the app menu and press \"Set up\"."
fi
