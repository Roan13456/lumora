"""Runs the Linux probe against fake sysfs trees. python3 -m unittest probe/test_probe.py"""
import importlib.util
import os
import tempfile
import unittest

spec = importlib.util.spec_from_file_location("p", os.path.join(os.path.dirname(__file__), "probe-linux.py"))
p = importlib.util.module_from_spec(spec)
spec.loader.exec_module(p)
RAPTOR = "vendor_id\t: GenuineIntel\ncpu family\t: 6\nmodel\t\t: 186\nmodel name\t: test\n"


def tree(files):
    root = tempfile.mkdtemp()
    base = {"/sys/class/dmi/id/sys_vendor": "GIGABYTE\n", "/proc/cpuinfo": RAPTOR}
    for k, v in {**base, **files}.items():
        f = root + k
        os.makedirs(os.path.dirname(f), exist_ok=True)
        with open(f, "wb") as h:
            h.write(v if isinstance(v, bytes) else v.encode())
    return p.Probe(root).run()


class T(unittest.TestCase):
    def test_nothing(self):
        r = tree({})
        self.assertEqual(r["verdict"]["confidence"], "none")
        self.assertIsNone(r["verdict"]["zones"])

    def test_clevo_firmware_gated(self):
        r = tree({"/sys/bus/acpi/devices/CLV0001:00/hid": "CLV0001\n",
                  "/sys/bus/wmi/devices/ABBC0F6D-8EA1-11D1-00A0-C90629100000/object_id": "BB\n"})
        self.assertEqual(r["verdict"]["confidence"], "high")
        self.assertIsNone(r["verdict"]["zones"])  # must not guess
        self.assertIs(r["verdict"]["tuxedo_drivers_accepts_machine"], False)
        self.assertIn("refuses", r["verdict"]["next_step"])

    def test_wmi_guid_suffix(self):
        r = tree({"/sys/bus/wmi/devices/ABBC0F6D-8EA1-11D1-00A0-C90629100000-1/object_id": "BB"})
        self.assertEqual(r["verdict"]["confidence"], "medium")

    def test_zones_from_driver(self):
        f = {}
        for n in ("rgb:kbd_backlight", "rgb:kbd_backlight_1", "rgb:kbd_backlight_2"):
            f["/sys/class/leds/%s/multi_index" % n] = "red green blue\n"
        self.assertEqual(tree(f)["verdict"]["zones"], "3 zones")

    def test_ite_revision(self):
        d = "/sys/bus/usb/devices/1-8/"
        for bcd, want in (("0002", "4 zones"), ("0003", "per-key")):
            r = tree({d + "idVendor": "048d", d + "idProduct": "ce00", d + "bcdDevice": bcd})
            self.assertEqual(r["verdict"]["zones"], want)

    def test_acpi_table_guid(self):
        blob = b"xx" + p.uuid_bytes("ABBC0F6D-8EA1-11D1-00A0-C90629100000") + b"yy"
        r = tree({"/sys/firmware/acpi/tables/DSDT": blob})
        self.assertEqual(r["verdict"]["controllers"][0]["kind"], "clevo-acpi")

    def test_lamparray_descriptor(self):
        d = "/sys/bus/hid/devices/0003:048D:1234.0001/"
        r = tree({d + "report_descriptor": bytes.fromhex("05590901a101c0"), d + "uevent": "HID_NAME=x\n"})
        self.assertTrue(r["hid"][0]["lamp_array"])
        self.assertEqual(p.usage_pages(bytes.fromhex("0600ff0901a101c0")), [0xFF00])


if __name__ == "__main__":
    unittest.main()
