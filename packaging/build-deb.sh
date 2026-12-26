#!/bin/sh
# Builds lumora_<version>_amd64.deb from target/release (Ubuntu, Debian).
set -eu
cd "$(dirname "$0")/.."
V=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
R=$(mktemp -d)
trap 'rm -rf "$R"' EXIT
chmod 755 "$R"
DESTDIR="$R" sh packaging/install.sh
mkdir "$R/DEBIAN"
cat > "$R/DEBIAN/control" <<C
Package: lumora
Version: $V
Architecture: amd64
Maintainer: Lumora contributors <noreply@example.invalid>
Depends: libc6 (>= 2.39), libegl1, libxkbcommon0, udev, systemd
Recommends: pulseaudio-utils
Suggests: openrgb
Section: utils
Priority: optional
Description: Lightweight RGB lighting control for laptops and desktops
C
cat > "$R/DEBIAN/postinst" <<'C'
#!/bin/sh
set -e
systemd-sysusers lumora.conf || true
udevadm control --reload || true
udevadm trigger --action=add --subsystem-match=leds || true
C
chmod 755 "$R/DEBIAN/postinst"
dpkg-deb --root-owner-group --build "$R" "lumora_${V}_amd64.deb"
