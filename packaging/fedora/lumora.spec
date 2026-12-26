# From the repository root, after `cargo build --release`:
#   rpmbuild -bb packaging/fedora/lumora.spec --define "_src $PWD"
Name:           lumora
Version:        0.1.4
Release:        1%{?dist}
Summary:        Lightweight RGB lighting control for laptops and desktops
License:        GPL-2.0-or-later
Requires:       libglvnd-egl, libxkbcommon, systemd-udev
Recommends:     pulseaudio-utils
Suggests:       openrgb
%global debug_package %{nil}

%description
Controls laptop and desktop RGB lighting with a small background service.

%install
cd %{_src} && DESTDIR=%{buildroot} sh packaging/install.sh

%post
systemd-sysusers lumora.conf || :
udevadm control --reload || :
udevadm trigger --action=add --subsystem-match=leds || :

%files
/usr/bin/lumora
/usr/bin/lumorad
/usr/bin/lumora-gui
/usr/lib/systemd/user/lumora.service
/usr/lib/udev/rules.d/60-lumora.rules
/usr/lib/sysusers.d/lumora.conf
/usr/share/applications/lumora.desktop
