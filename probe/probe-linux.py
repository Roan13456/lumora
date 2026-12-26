#!/usr/bin/env python3
"""Lumora hardware probe (Linux) - identifies the laptop's RGB controller.

READ-ONLY. It opens files in /sys, /proc and /etc for
reading only. It never writes to a device, never sends a USB/HID/WMI/ACPI
command, never loads a kernel module and never uses the network.
Serial numbers and UUIDs are not collected.

    python3 probe-linux.py                 # normal run, no root needed
    sudo python3 probe-linux.py            # also scans the ACPI tables
    python3 probe-linux.py -o report.json  # choose where the report goes
"""
import argparse
import glob
import json
import os
import re
import sys

CLEVO_GUIDS = {
    "ABBC0F6B-8EA1-11D1-00A0-C90629100000": "Clevo WMI event",
    "ABBC0F6C-8EA1-11D1-00A0-C90629100000": "Clevo WMI e-mail LED",
    "ABBC0F6D-8EA1-11D1-00A0-C90629100000": "Clevo WMI method (keyboard, fans)",
}
CLEVO_ACPI_HID = "CLV0001"
CLEVO_DSM_UUID = "93f224e4-fbdc-4bbf-add6-db71bdc0afad"

# (vid, pid) -> (description, zone hint, who drives it).
# Sources: tuxedo-drivers src/ite_*, OpenRGB Controllers/{Clevo*,GigabyteAorusLaptop*}.
KNOWN_USB = {
    (0x048D, 0xCE00): ("ITE 8291 keyboard", "bcdDevice 0002: 4 zones, otherwise per-key", "tuxedo-drivers ite_8291"),
    (0x048D, 0x6004): ("ITE 8291 keyboard", "per-key", "tuxedo-drivers ite_8291"),
    (0x048D, 0x600A): ("ITE 8291 keyboard", "per-key", "tuxedo-drivers ite_8291"),
    (0x048D, 0x600B): ("ITE 8291 keyboard", "per-key", "OpenRGB and tuxedo-drivers ite_8291"),
    (0x048D, 0x6010): ("ITE 8291 light bar", "light bar", "tuxedo-drivers ite_8291_lb"),
    (0x048D, 0x7000): ("ITE 8291 light bar", "light bar", "tuxedo-drivers ite_8291_lb"),
    (0x048D, 0x7001): ("ITE 8291 light bar", "light bar", "OpenRGB and tuxedo-drivers ite_8291_lb"),
    (0x048D, 0x8297): ("ITE 8297 controller", "1 zone", "tuxedo-drivers ite_8297"),
    (0x048D, 0x8910): ("ITE 829x keyboard", "per-key", "OpenRGB and tuxedo-drivers ite_829x"),
    (0x0414, 0x7A3F): ("Aorus 17X keyboard", "per-key", "OpenRGB"),
    (0x0414, 0x7A42): ("Aorus 17X backlight", "unknown", "OpenRGB"),
    (0x0414, 0x7A43): ("Aorus 15BKF keyboard", "per-key", "OpenRGB"),
    (0x0414, 0x7A44): ("Aorus 15BKF backlight", "unknown", "OpenRGB"),
    (0x0414, 0x8005): ("Aorus 16X keyboard", "per-key", "OpenRGB"),
    (0x0414, 0x8012): ("Aorus 16X backlight", "unknown", "OpenRGB"),
}
SUSPECT_VIDS = {0x048D: "ITE Tech", 0x0414: "Gigabyte", 0x1044: "Chu Yuen (Gigabyte keyboards)"}


class Probe:
    def __init__(self, root="/"):
        self.root = root
        self.notes = []

    def path(self, p):
        return os.path.join(self.root, p.lstrip("/"))

    def glob(self, p):
        return sorted(glob.glob(self.path(p)))

    def read(self, p, binary=False, absolute=False):
        """Open strictly read-only; None when missing or not permitted."""
        try:
            fd = os.open(p if absolute else self.path(p), os.O_RDONLY | os.O_NONBLOCK)
            with os.fdopen(fd, "rb") as f:
                data = f.read()
            return data if binary else data.decode("utf-8", "replace").strip("\0\n ")
        except OSError:
            return None

    def dmi(self):
        keys = ("sys_vendor product_name product_version product_sku product_family board_vendor "
                "board_name board_version bios_vendor bios_version bios_date chassis_vendor chassis_type").split()
        return {k: self.read("/sys/class/dmi/id/" + k) for k in keys}

    def cpu(self):
        info = {}
        for line in (self.read("/proc/cpuinfo") or "").splitlines():
            k, _, v = line.partition(":")
            k = k.strip()
            if k in ("vendor_id", "cpu family", "model", "model name") and k not in info:
                info[k] = v.strip()
        return info

    def usb(self):
        out = []
        for d in self.glob("/sys/bus/usb/devices/*"):
            vid = self.read(d + "/idVendor", absolute=True)
            pid = self.read(d + "/idProduct", absolute=True)
            if not vid or not pid:
                continue
            v, p = int(vid, 16), int(pid, 16)
            e = {"id": "%04x:%04x" % (v, p), "port": os.path.basename(d),
                 "bcdDevice": self.read(d + "/bcdDevice", absolute=True),
                 "manufacturer": self.read(d + "/manufacturer", absolute=True),
                 "product": self.read(d + "/product", absolute=True)}
            if (v, p) in KNOWN_USB:
                e["known_as"], e["zone_hint"], e["driver"] = KNOWN_USB[(v, p)]
            elif v in SUSPECT_VIDS:
                e["suspect_vendor"] = SUSPECT_VIDS[v]
            out.append(e)
        return out

    def hid(self):
        out = []
        for d in self.glob("/sys/bus/hid/devices/*"):
            m = re.match(r"([0-9A-F]{4}):([0-9A-F]{4}):([0-9A-F]{4})\.", os.path.basename(d), re.I)
            if not m:
                continue
            uevent = self.read(d + "/uevent", absolute=True) or ""
            name = re.search(r"^HID_NAME=(.*)$", uevent, re.M)
            desc = self.read(d + "/report_descriptor", binary=True, absolute=True) or b""
            drv = d + "/driver"
            pages = usage_pages(desc)
            out.append({
                "bus": {"0003": "usb", "0018": "i2c", "0005": "bluetooth"}.get(m[1].lower(), m[1]),
                "id": (m[2] + ":" + m[3]).lower(),
                "name": name[1] if name else None,
                "driver": os.path.basename(os.path.realpath(drv)) if os.path.exists(drv) else None,
                "usage_pages": ["%04x" % p for p in pages],
                # HID usage page 0x59 = standard LampArray (Windows Dynamic Lighting).
                "lamp_array": 0x59 in pages,
                "vendor_defined": any(p >= 0xFF00 for p in pages),
                "report_descriptor": desc.hex(),
            })
        return out

    def wmi(self):
        out = []
        for d in self.glob("/sys/bus/wmi/devices/*"):
            guid = re.sub(r"-\d+$", "", os.path.basename(d)) if os.path.basename(d).count("-") > 4 \
                else os.path.basename(d)
            if not re.fullmatch(r"[0-9A-Fa-f-]{36}", guid):
                continue
            guid = guid.upper()
            drv = d + "/driver"
            out.append({"guid": guid, "known_as": CLEVO_GUIDS.get(guid),
                        "object_id": self.read(d + "/object_id", absolute=True),
                        "driver": os.path.basename(os.path.realpath(drv)) if os.path.exists(drv) else None})
        return out

    def acpi(self):
        hids = []
        for d in self.glob("/sys/bus/acpi/devices/*"):
            hid = self.read(d + "/hid", absolute=True)
            if hid and (hid.startswith(("CLV", "ITE", "GIGA", "TUX", "UNIW", "INOU")) or hid == CLEVO_ACPI_HID):
                hids.append({"hid": hid, "status": self.read(d + "/status", absolute=True),
                             "path": self.read(d + "/path", absolute=True)})
        tables, denied = {}, False
        paths = self.glob("/sys/firmware/acpi/tables/DSDT") + self.glob("/sys/firmware/acpi/tables/SSDT*")
        for t in paths:
            data = self.read(t, binary=True, absolute=True)
            if data is None:
                denied = True
                continue
            hits = []
            if CLEVO_ACPI_HID.encode() in data:
                hits.append(CLEVO_ACPI_HID)
            if uuid_bytes(CLEVO_DSM_UUID) in data:
                hits.append("Clevo _DSM")
            hits += [n for g, n in CLEVO_GUIDS.items() if uuid_bytes(g) in data]
            if hits:
                tables[os.path.basename(t)] = hits
        if denied:
            self.notes.append("ACPI tables need root to read; run again with sudo for a more certain answer.")
        return {"devices": hids, "table_matches": tables, "tables_readable": bool(paths) and not denied}

    def leds(self):
        out = []
        for d in self.glob("/sys/class/leds/*"):
            name = os.path.basename(d)
            idx = self.read(d + "/multi_index", absolute=True)
            if idx is None and "kbd" not in name and "rgb" not in name and "lightbar" not in name:
                continue
            out.append({"name": name, "channels": idx.split() if idx else None,
                        "max_brightness": self.read(d + "/max_brightness", absolute=True),
                        "driver_device": os.path.basename(os.path.realpath(d + "/device"))
                        if os.path.exists(d + "/device") else None})
        return out

    def modules(self):
        want = re.compile(r"^(tuxedo|clevo|ite_|uniwill|gigabyte|aorus|hid_lamp|wmi$|led_class_multicolor)")
        return sorted(l.split()[0] for l in (self.read("/proc/modules") or "").splitlines()
                      if l and want.match(l))

    def run(self):
        r = {"probe_version": 1, "os": self.read("/etc/os-release"),
             "kernel": (self.read("/proc/sys/kernel/osrelease")), "dmi": self.dmi(), "cpu": self.cpu(),
             "usb": self.usb(), "hid": self.hid(), "wmi": self.wmi(), "acpi": self.acpi(),
             "leds": self.leds(), "modules": self.modules()}
        r["verdict"] = verdict(r)
        r["notes"] = self.notes
        return r


def uuid_bytes(u):
    """ACPI/WMI mixed-endian encoding."""
    a, b, c, d, e = u.split("-")
    return (bytes.fromhex(a)[::-1] + bytes.fromhex(b)[::-1] + bytes.fromhex(c)[::-1]
            + bytes.fromhex(d) + bytes.fromhex(e))


def usage_pages(desc):
    """Walk HID short items and collect Usage Page globals."""
    pages, i = [], 0
    while i < len(desc):
        b = desc[i]
        if b == 0xFE:  # long item
            i += 3 + (desc[i + 1] if i + 1 < len(desc) else 0)
            continue
        size = (0, 1, 2, 4)[b & 3]
        if b & 0xFC == 0x04:
            p = int.from_bytes(desc[i + 1:i + 1 + size], "little")
            if p not in pages:
                pages.append(p)
        i += 1 + size
    return pages


def tuxedo_gate(r):
    """Would unmodified tuxedo-drivers accept this machine?

    It accepts TUXEDO DMI strings, or CPUs up to Intel 12th gen / most of Zen 3.
    None = cannot tell.
    """
    d = r["dmi"]
    if any("TUXEDO" in (d.get(k) or "") for k in ("sys_vendor", "board_vendor", "chassis_vendor")):
        return True
    try:
        fam, model = int(r["cpu"]["cpu family"]), int(r["cpu"]["model"])
    except (KeyError, ValueError):
        return None
    if r["cpu"].get("vendor_id") == "GenuineIntel" and fam == 6:
        # Raptor Lake, -P, -S; Meteor Lake; Arrow Lake; Lunar Lake
        if model in (0xB7, 0xBA, 0xBF, 0xAA, 0xAC, 0xB5, 0xC5, 0xC6, 0xBD):
            return False
        if model in (0x97, 0x9A, 0x8C, 0x8D, 0xA5, 0xA6, 0xA7, 0x8E, 0x9E):
            return True
    if r["cpu"].get("vendor_id") == "AuthenticAMD":
        if fam < 25:
            return True
        return model in (0x01, 0x08, 0x21, 0x40, 0x44, 0x50) if fam == 25 else False
    return None


def verdict(r):
    v = {"controllers": [], "zones": None, "zones_source": None, "confidence": "none", "next_step": None}

    def add(kind, detail, confidence):
        v["controllers"].append({"kind": kind, "detail": detail, "confidence": confidence})

    rgb = [l for l in r["leds"] if l["channels"]]
    kbd = [l for l in rgb if "kbd" in l["name"]]
    for u in r["usb"]:
        if "known_as" in u:
            hint = u["zone_hint"]
            if u["id"] == "048d:ce00":
                hint = "4 zones" if u["bcdDevice"] == "0002" else "per-key"
            add("usb-hid", "%s (%s): %s; driver: %s" % (u["known_as"], u["id"], hint, u["driver"]), "high")
            if "light bar" not in hint and v["zones"] is None:
                v["zones"], v["zones_source"] = hint, "USB ID"
        elif "suspect_vendor" in u:
            add("usb-hid", "%s device %s is not in the known list; its HID report descriptor is in the report"
                % (u["suspect_vendor"], u["id"]), "low")
    for h in r["hid"]:
        if h["lamp_array"]:
            add("hid-lamparray", "%s %s implements standard HID LampArray" % (h["id"], h["name"]), "high")

    wmi_method = any(w["guid"].startswith("ABBC0F6D") for w in r["wmi"])
    clevo_acpi = any(a["hid"] == CLEVO_ACPI_HID for a in r["acpi"]["devices"])
    in_tables = bool(r["acpi"]["table_matches"])
    if clevo_acpi:
        add("clevo-acpi", "ACPI device CLV0001 present: keyboard controlled through Clevo firmware (_DSM)", "high")
    if wmi_method:
        add("clevo-wmi", "Clevo WMI method GUID present (note: these GUIDs are not unique to Clevo)",
            "high" if clevo_acpi or in_tables else "medium")
    if in_tables and not (clevo_acpi or wmi_method):
        add("clevo-acpi", "Clevo identifiers in ACPI tables, but no active device", "medium")

    if kbd:
        per_key = len(kbd) > 8
        v["zones"] = "per-key (%d LEDs)" % len(kbd) if per_key else "%d zone%s" % (len(kbd), "" if len(kbd) == 1 else "s")
        v["zones_source"] = "loaded kernel driver"
    ranks = [c["confidence"] for c in v["controllers"]]
    v["confidence"] = next((x for x in ("high", "medium", "low") if x in ranks), "none")

    clevo = clevo_acpi or wmi_method or in_tables
    gate = tuxedo_gate(r)
    if kbd:
        v["next_step"] = "Ready: Lumora's linux-leds plugin can drive this keyboard."
    elif clevo:
        v["next_step"] = ("Firmware-controlled Clevo keyboard. The zone count can only be read by a kernel driver "
                          "(firmware query 0x0D: 0x02 = 3 zones, 0x06 = 1 zone, 0xf3 = per-key). ")
        if gate is False:
            v["next_step"] += ("Unmodified tuxedo-drivers refuses this vendor + CPU combination, so a patched build "
                               "or community fork is needed. Send the report before installing anything.")
        else:
            v["next_step"] += "Install tuxedo-drivers, reboot, and run this probe again."
    elif v["controllers"]:
        v["next_step"] = "USB/HID controller found. If OpenRGB lists it, Lumora can use it now; otherwise send the report."
    else:
        v["next_step"] = "No known controller found. Send the report so a driver can be worked out."
    v["tuxedo_drivers_accepts_machine"] = gate
    return v


def summary(r):
    d, v = r["dmi"], r["verdict"]
    print("Lumora hardware probe (read-only)\n")
    print("Machine : %s %s (board %s, BIOS %s)" % (d["sys_vendor"], d["product_name"], d["board_name"], d["bios_version"]))
    print("CPU     : %s" % r["cpu"].get("model name"))
    print("Modules : %s" % (", ".join(r["modules"]) or "none relevant"))
    print("LEDs    : %s\n" % (", ".join(l["name"] for l in r["leds"]) or "no keyboard/RGB LEDs exposed"))
    print("Lighting controllers:")
    for c in v["controllers"] or [{"confidence": "-", "detail": "none identified"}]:
        print("  [%s] %s" % (c["confidence"], c["detail"]))
    print("\nZones   : %s" % ("%s (from %s)" % (v["zones"], v["zones_source"]) if v["zones"] else "not known yet"))
    print("Next    : %s" % v["next_step"])
    for n in r["notes"]:
        print("Note    : %s" % n)


def main():
    ap = argparse.ArgumentParser(description="Read-only RGB controller probe")
    ap.add_argument("-o", "--output", default="lumora-probe.json", help="report file ('-' for none)")
    ap.add_argument("--root", default="/", help=argparse.SUPPRESS)  # fake sysfs, for tests
    a = ap.parse_args()
    if not sys.platform.startswith("linux"):
        sys.exit("This probe is for Linux. On Windows run probe-windows.ps1.")
    r = Probe(a.root).run()
    summary(r)
    if a.output != "-":
        with open(a.output, "w", encoding="utf-8") as f:
            json.dump(r, f, indent=2)
        print("\nFull report: %s (no serial numbers included)" % os.path.abspath(a.output))


if __name__ == "__main__":
    main()
