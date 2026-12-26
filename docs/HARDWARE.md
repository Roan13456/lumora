# Laptop lighting controllers

State of the sources: December 2026.

## Gigabyte G6 KF (2024) - test device

Probed on Bazzite (BIOS FD12, Core i7-13620H): the ACPI device `CLV0001` is
present, so **Clevo firmware controls the keyboard**. No USB controller was
found. The number of zones is not known yet.

- `packaging/clevo-driver` is a small Linux driver for exactly this: lighting
  only, no fans or power settings. `try.sh` builds it and loads it until the
  next restart. It passed tests in a virtual machine with simulated firmware
  but **has not run on a real laptop yet**.
- OpenRGB's Gigabyte laptop driver covers only Aorus 15BKF, 16X and 17X.
- On Linux, unmodified [tuxedo-drivers](https://github.com/tuxedocomputers/tuxedo-drivers)
  refuses to load on non-TUXEDO machines unless the CPU is on a list that ends
  at Intel's 12th generation (`src/tuxedo_compatibility_check`). A 13th
  generation CPU would need a patched build or a community fork.

## What the probe looks for

| Finding | Meaning | Linux | Windows |
|---|---|---|---|
| `CLV0001`, GUID `ABBC0F6D-...` | Clevo firmware controls the keyboard | `packaging/clevo-driver` or tuxedo-drivers, then the `linux-leds` plugin | needs a new plugin |
| USB `048d:600b`, `8910`, `7001` | ITE controller | OpenRGB | OpenRGB |
| USB `048d:ce00`, `6004`, `600a`, `6010`, `7000`, `8297` | ITE controller | tuxedo-drivers | needs a new plugin |
| USB `0414:....` | Gigabyte/Aorus controller | OpenRGB if listed there | same |
| HID usage page `0059` | Standard LampArray | needs a new plugin | needs a new plugin |

On Clevo firmware the number of zones comes from command `0x0D`, byte 15:
`02` = 3 zones, `06` = 1 zone, `f3` = per-key, `01` = one fixed color (no RGB).
On Linux only a kernel driver can ask for it. On Windows the probe does with
`-QueryFirmware`, as administrator.

Row order of per-key ITE keyboards in the `linux-leds` plugin is taken from the
driver's numbering and has not been checked on a device.
