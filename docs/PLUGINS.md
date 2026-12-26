# Writing a device plugin

A plugin finds devices and writes colors to them. Effects, zones, brightness,
profiles and wake-up are handled by the service.

## Any language: a separate program

Put an executable (`.exe` on Windows) in `~/.config/lumora/plugins/`
(`%APPDATA%\lumora\plugins`) and run `lumora rescan`. It gets one JSON object
per line on stdin and answers on stdout. Use stderr for logs.
Working example: [`examples/plugins/demo-strip.py`](../examples/plugins/demo-strip.py).

| Service sends | Plugin does |
|---|---|
| `{"op":"detect"}` | answers within 5 s: `{"devices":[...]}` or `{"error":"text for the user"}` |
| `{"op":"write","device":"id","colors":["#ff0000",...]}` | sets all LEDs, zones in order. No answer |
| `{"op":"resume"}` | the computer woke up; reinitialize if needed. No answer |

A plugin can send `{"event":"devices_changed"}` at any time to be asked again.

    {"id": "my-strip",          lowercase, digits, "-", ".", ":"; keep it stable, profiles use it
     "name": "My strip",
     "kind": "strip",           keyboard light_bar mouse motherboard ram gpu cooler strip other
     "max_fps": 30,             0 = never animate, e.g. if writes wear flash memory
     "zones": [{"name": "LEDs", "leds": 10, "layout": "line", "span": [0, 1]}]}

For keys use `"layout": {"matrix": {"width": W, "height": H, "map": [...]}}`, where
`map` holds W*H LED numbers, row by row, and -1 for gaps. `span` is the
horizontal part of the device a zone covers.

Plugins run with your user's rights. Only install ones you trust.

## Rust: built in

Implement `lumora_core::plugin::Plugin` in a new file in `crates/plugins/src/`
and add it to `builtin()`. `linux_leds.rs` is a short example.

## Rules

- Check with OpenRGB and the Linux kernel first. Only write drivers for what neither supports.
- Do not poll. Report changes with events.
- Never write to a device you have not identified for certain.
