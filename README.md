# Lumora

One lightweight program for the RGB lighting of laptops and desktops, on Linux
(Fedora, Ubuntu, Arch) and Windows 10/11. Offline: no telemetry, no accounts,
no update checks. "Lumora" is a working name.

**Status: early.** The service, command line and window work on Linux and are
tested against a real OpenRGB server with simulated devices. On Windows the
service and command line pass an automatic smoke test; the window, tray icon
and live modes have not been tried there. The Gigabyte G6 KF keyboard is the only physical device tried so far.

Downloads for each system are under
[Releases](https://github.com/Roan13456/lumora/releases).

| Program | What it is |
|---|---|
| `lumorad` | Background service (Rust) with the tray icon. Runs as your user, not as root |
| `lumora` | Command-line tool |
| `lumora-gui` | Settings window. Ends completely when closed |
| `probe/` | Read-only scripts that identify a laptop's lighting controller |

## Which lighting controller does my laptop have?

    python3 probe/probe-linux.py          # add sudo to include the ACPI tables
    powershell -ExecutionPolicy Bypass -File probe\probe-windows.ps1

The scripts change nothing and leave out serial numbers. See
[docs/HARDWARE.md](docs/HARDWARE.md) for what the result means.

## Build and install

Needs a current Rust toolchain. On Linux the build itself needs only a C linker.

    cargo build --release
    sudo packaging/install.sh                 # any distribution
    packaging/build-deb.sh                    # Ubuntu package
    cd packaging/arch && makepkg -si          # Arch
    packaging/fedora/lumora.spec              # Fedora, see the comment inside
    packaging/build-bazzite.sh                # Bazzite, see "Bazzite" below
    packaging\windows\install.ps1             # Windows, no administrator needed

On Linux, laptop lighting needs membership in the `lumora` group:
`sudo usermod -aG lumora $USER`, then log out and in.
On GNOME (default on Fedora) tray icons need the AppIndicator extension;
everything else works without it.

### Bazzite

Unpack the download, double-click `Install-Lumora.sh` and choose "Execute". The
program goes into your home folder. Its window then asks for your password once
to set up key effects and, on tested laptops (Gigabyte G6 KF), the keyboard
driver, which is rebuilt by itself after system updates. To uninstall, run
`bash Install-Lumora.sh --remove`.

## Use

    lumora autostart on && lumora start
    lumora devices
    lumora set red
    lumora set wave -c 00aaff,9600ff --direction center-out
    lumora set fire -d case-fans/0
    lumora profile save Evening
    lumora help

### Desktop hardware

Lumora uses [OpenRGB](https://openrgb.org) for motherboards, RAM, graphics
cards, coolers, fans, strips, keyboards and mice. Either run
`openrgb --server` yourself, or let Lumora start it when needed:

    lumora config openrgb-launch /usr/bin/openrgb

OpenRGB takes about 30 MB of memory and 1-2 % CPU even when idle. Therefore
Lumora stops the copy it started 20 seconds after the last change and starts it
again for the next one. If a device forgets its color without OpenRGB, use
`lumora config openrgb-stop-when-idle off`. ARGB headers need their LED count
set once in OpenRGB.

Animations are only used on devices with OpenRGB's "Direct" mode. Other devices
get a static color, because their modes may be stored in flash memory that
wears out.

### Key-reactive modes

Key ripple, key fade and the heatmap have to see key presses, so they are off
until you allow them. Lumora uses only key positions and keeps them in memory.

On Linux with the Bazzite download, a small system helper (`lumora-keys`) reads
the keyboard and tells Lumora only whether a key was in the left, middle or
right third, never which one. The "Set up" button in the window installs it.
Other installs must be able to read `/dev/input`, usually through the `input`
group. **Think before joining it: afterwards every program you run can see
everything you type, including passwords.**

### Flashing lights

Strobe is off until you accept a warning and is limited to 3 flashes per second
(the [WCAG 2.3.1](https://www.w3.org/WAI/WCAG22/Understanding/three-flashes-or-below-threshold.html)
limit). Tests hold all other animations to the same limit. The music and screen modes
follow their source and can flicker if it does.

## Not done yet

- Native laptop driver for Windows: waits for the probe result
- Screen color match on Wayland (works on X11 and is written for Windows)
- CPU temperature on Windows, which has no interface for normal programs
- Tests on physical hardware

## Develop

    cargo test
    cargo build && python3 tests/e2e.py target/debug
    python3 -m unittest probe/test_probe.py

New device types are plugins, in Rust or any other language:
[docs/PLUGINS.md](docs/PLUGINS.md). License: GPL-2.0-or-later, like OpenRGB and
tuxedo-drivers, so code can be shared with them.
