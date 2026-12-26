Early version for testing. It has not been tried on physical RGB hardware yet.

| System | Download |
|---|---|
| Windows 10/11 | `lumora-*-windows-x86_64.zip`: unpack it, then run `powershell -ExecutionPolicy Bypass -File packaging\windows\install.ps1` in that folder |
| Ubuntu 24.04 or newer | `lumora_*_amd64.deb`: `sudo apt install ./lumora_*_amd64.deb` |
| Bazzite | `lumora-*-bazzite-x86_64.tar.gz`: unpack it, then run `bash install.sh` in that folder, without sudo. It installs into your home folder; no reboot |
| Fedora | `lumora-*.x86_64.rpm`: `sudo dnf install ./lumora-*.x86_64.rpm` |
| Arch and others | `lumora-*-linux-x86_64.tar.gz`: unpack it, then run `sudo packaging/install.sh` in that folder |
| Identify your laptop's lighting controller | `probe-windows.ps1` or `probe-linux.py`; read-only |

- The programs are not code-signed, so Windows SmartScreen may show a warning. `SHA256SUMS` lets you check that a download is intact.
- **Windows:** the service and command line pass an automatic smoke test. The window, tray icon and live modes have not been tried. There is no laptop keyboard driver yet.
- **Linux:** laptop lighting needs `sudo usermod -aG lumora $USER`, then log out and in. The Fedora package and the archive have not been installed on real Fedora or Arch systems yet.
