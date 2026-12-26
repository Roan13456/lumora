// SPDX-License-Identifier: GPL-2.0-or-later
/*
 * RGB keyboard lighting of Clevo-built laptops, as standard multicolor LEDs.
 *
 * Lighting only: no fans, no power settings, no key handling. Loading the
 * driver asks the firmware which keyboard it has and changes nothing; the
 * first color written switches the lighting on.
 *
 * The firmware commands come from tuxedo-drivers,
 * Copyright (c) 2018-2026 TUXEDO Computers GmbH <tux@tuxedocomputers.com>.
 */
#define pr_fmt(fmt) KBUILD_MODNAME ": " fmt

#include <linux/acpi.h>
#include <linux/delay.h>
#include <linux/dmi.h>
#include <linux/led-class-multicolor.h>
#include <linux/module.h>
#include <linux/mutex.h>
#include <linux/platform_device.h>
#include <linux/version.h>

#define CMD_GET_SPECS	0x0d
#define CMD_SET_KB_RGB	0x67

#define SPECS_KB_TYPE	0x0f	/* byte in the CMD_GET_SPECS answer */
#define KB_3_ZONES	0x02
#define KB_1_ZONE	0x06

#define KB_ENABLE	0xe007f001
#define KB_BRIGHTNESS	0xf4000000
#define KB_ZONE(n)	(0xf0000000 + ((u32)(n) << 24))

static bool force;
module_param(force, bool, 0444);
MODULE_PARM_DESC(force, "Load on laptops that have not been tested");

static const guid_t clevo_guid =
	GUID_INIT(0x93f224e4, 0xfbdc, 0x4bbf,
		  0xad, 0xd6, 0xdb, 0x71, 0xbd, 0xc0, 0xaf, 0xad);

static const struct dmi_system_id tested[] = {
	{
		.matches = {
			DMI_MATCH(DMI_SYS_VENDOR, "GIGABYTE"),
			DMI_EXACT_MATCH(DMI_PRODUCT_NAME, "G6 KF"),
		},
	},
	{ }
};

struct clevo_zone {
	struct clevo_kbd *kbd;
	struct led_classdev_mc mc;
	struct mc_subled sub[3];
	u32 command;
};

struct clevo_kbd {
	acpi_handle handle;
	struct mutex lock;	/* one firmware sequence at a time */
	bool on;
	bool one_zone;
	struct clevo_zone zone[3];
};

static union acpi_object *clevo_call(acpi_handle handle, u8 cmd, u32 arg)
{
	union acpi_object value = {
		.integer = { .type = ACPI_TYPE_INTEGER, .value = arg },
	};
	union acpi_object package = {
		.package = {
			.type = ACPI_TYPE_PACKAGE,
			.count = 1,
			.elements = &value,
		},
	};

	return acpi_evaluate_dsm(handle, &clevo_guid, 0, cmd, &package);
}

static int clevo_set(struct clevo_kbd *kbd, u32 arg)
{
	union acpi_object *out = clevo_call(kbd->handle, CMD_SET_KB_RGB, arg);

	if (!out)
		return -EIO;
	ACPI_FREE(out);
	return 0;
}

static int clevo_zone_set(struct led_classdev *cdev, enum led_brightness level)
{
	struct led_classdev_mc *mc = lcdev_to_mccdev(cdev);
	struct clevo_zone *zone = container_of(mc, struct clevo_zone, mc);
	struct clevo_kbd *kbd = zone->kbd;
	u32 r, g, b;
	int err = 0;

	led_mc_calc_color_components(mc, level);
	r = min(zone->sub[0].brightness, 255U);
	g = min(zone->sub[1].brightness, 255U);
	b = min(zone->sub[2].brightness, 255U);
	/* White balance tuxedo-drivers uses for keyboards with one zone. */
	if (kbd->one_zone) {
		r = r * 180 / 255;
		b = b * 200 / 255;
	}

	mutex_lock(&kbd->lock);
	if (!kbd->on) {
		err = clevo_set(kbd, KB_ENABLE);
		if (!err)
			err = clevo_set(kbd, KB_BRIGHTNESS | 0xff);
		kbd->on = !err;
	}
	if (!err)
		err = clevo_set(kbd, zone->command | b << 16 | r << 8 | g);
	mutex_unlock(&kbd->lock);
	return err;
}

/* Returns the keyboard type or a negative error. */
static int clevo_keyboard_type(struct device *dev, acpi_handle handle)
{
	int type = -ENODEV;
	int try;

	/* The firmware sometimes answers 0 at first. */
	for (try = 0; try < 3 && type <= 0; try++) {
		union acpi_object *out;

		if (try)
			msleep(50);
		out = clevo_call(handle, CMD_GET_SPECS, 0);
		if (!out)
			continue;
		if (out->type == ACPI_TYPE_BUFFER &&
		    out->buffer.length > SPECS_KB_TYPE)
			type = out->buffer.pointer[SPECS_KB_TYPE];
		else
			dev_info(dev, "unexpected answer: ACPI type %u\n", out->type);
		ACPI_FREE(out);
	}
	return type;
}

static int clevo_probe(struct platform_device *pdev)
{
	static const u32 colors[3] = {
		LED_COLOR_ID_RED, LED_COLOR_ID_GREEN, LED_COLOR_ID_BLUE
	};
	struct device *dev = &pdev->dev;
	acpi_handle handle = ACPI_HANDLE(dev);
	struct clevo_kbd *kbd;
	int type, zones, i, c, err;

	if (!handle)
		return -ENODEV;

	type = clevo_keyboard_type(dev, handle);
	if (type < 0) {
		dev_info(dev, "keyboard type: no answer from the firmware\n");
		return -ENODEV;
	}
	dev_info(dev, "keyboard type: 0x%02x\n", type);
	if (type == KB_3_ZONES)
		zones = 3;
	else if (type == KB_1_ZONE)
		zones = 1;
	else
		return -ENODEV;

	kbd = devm_kzalloc(dev, sizeof(*kbd), GFP_KERNEL);
	if (!kbd)
		return -ENOMEM;
	kbd->handle = handle;
	kbd->one_zone = zones == 1;
	err = devm_mutex_init(dev, &kbd->lock);
	if (err)
		return err;

	for (i = 0; i < zones; i++) {
		struct clevo_zone *zone = &kbd->zone[i];

		zone->kbd = kbd;
		zone->command = KB_ZONE(i);
		for (c = 0; c < 3; c++) {
			zone->sub[c].color_index = colors[c];
			zone->sub[c].intensity = 255;
#if LINUX_VERSION_CODE >= KERNEL_VERSION(7, 2, 0)
			zone->sub[c].max_intensity = 255;
#endif
		}
		zone->mc.num_colors = 3;
		zone->mc.subled_info = zone->sub;
		/* The kernel appends _1 and _2 for the other zones. */
		zone->mc.led_cdev.name = "rgb:" LED_FUNCTION_KBD_BACKLIGHT;
		zone->mc.led_cdev.max_brightness = 255;
		zone->mc.led_cdev.brightness_set_blocking = clevo_zone_set;
		/* Unloading must not switch the keyboard off. */
		zone->mc.led_cdev.flags = LED_RETAIN_AT_SHUTDOWN;
		err = devm_led_classdev_multicolor_register(dev, &zone->mc);
		if (err)
			return err;
	}
	platform_set_drvdata(pdev, kbd);
	dev_info(dev, "keyboard ready, zones: %d\n", zones);
	return 0;
}

static int clevo_resume(struct device *dev)
{
	struct clevo_kbd *kbd = dev_get_drvdata(dev);
	int i;

	mutex_lock(&kbd->lock);
	if (!kbd->on) {
		mutex_unlock(&kbd->lock);
		return 0;	/* never used, so nothing to restore */
	}
	kbd->on = false;	/* the firmware may have forgotten everything */
	mutex_unlock(&kbd->lock);

	for (i = 0; i < 3 && kbd->zone[i].kbd; i++) {
		struct led_classdev *cdev = &kbd->zone[i].mc.led_cdev;

		clevo_zone_set(cdev, cdev->brightness);
	}
	return 0;
}

static DEFINE_SIMPLE_DEV_PM_OPS(clevo_pm, NULL, clevo_resume);

static const struct acpi_device_id clevo_ids[] = {
	{ "CLV0001" },
	{ }
};
MODULE_DEVICE_TABLE(acpi, clevo_ids);

static struct platform_driver clevo_driver = {
	.driver = {
		.name = "lumora_clevo",
		.acpi_match_table = clevo_ids,
		.pm = pm_sleep_ptr(&clevo_pm),
	},
	.probe = clevo_probe,
};

static int __init clevo_init(void)
{
	if (!force && !dmi_check_system(tested)) {
		pr_info("this laptop has not been tested; not loading\n");
		return -ENODEV;
	}
	return platform_driver_register(&clevo_driver);
}
module_init(clevo_init);

static void __exit clevo_exit(void)
{
	platform_driver_unregister(&clevo_driver);
}
module_exit(clevo_exit);

MODULE_AUTHOR("Lumora contributors");
MODULE_DESCRIPTION("RGB keyboard lighting of Clevo-built laptops");
MODULE_LICENSE("GPL");
