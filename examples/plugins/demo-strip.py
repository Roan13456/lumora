#!/usr/bin/env python3
"""Example Lumora plugin: a pretend 10-LED strip.

Copy it to ~/.config/lumora/plugins/, make it executable, run `lumora rescan`.
Set DEMO_STRIP_LOG to a file name to see the colors it receives.
"""
import json
import os
import sys

log = os.environ.get("DEMO_STRIP_LOG")

for line in sys.stdin:
    msg = json.loads(line)
    if msg["op"] == "detect":
        strip = {"id": "demo-strip", "name": "Demo strip", "kind": "strip", "max_fps": 30,
                 "zones": [{"name": "LEDs", "leds": 10, "layout": "line"}]}
        print(json.dumps({"devices": [strip]}), flush=True)
    elif log:  # "write" or "resume"
        with open(log, "a") as f:
            f.write(line)
