#!/usr/bin/env python3
"""End-to-end test: runs the real service and CLI with the example plugin.

    cargo build && python3 tests/e2e.py target/debug
"""
import json
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import time

BIN = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else "target/debug")
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
tmp = tempfile.mkdtemp(prefix="lumora-e2e-")
log = tmp + "/writes"
os.makedirs(tmp + "/plugins")
shutil.copy(ROOT + "/examples/plugins/demo-strip.py", tmp + "/plugins/")
with open(tmp + "/config.json", "w") as f:  # a port nobody listens on
    json.dump({"openrgb": {"port": 1}}, f)
env = dict(os.environ, LUMORA_CONFIG_DIR=tmp, LUMORA_SOCKET=tmp + "/sock", DEMO_STRIP_LOG=log)


def cli(*args, ok=True):
    r = subprocess.run([BIN + "/lumora", *args], env=env, capture_output=True, text=True, timeout=15)
    assert (r.returncode == 0) == ok, (args, r.stdout, r.stderr)
    return r.stdout if ok else r.stderr


def start():
    p = subprocess.Popen([BIN + "/lumorad", "--no-tray"], env=env)
    for _ in range(50):
        if subprocess.run([BIN + "/lumora", "devices"], env=env, capture_output=True).returncode == 0:
            return p
        time.sleep(0.1)
    raise SystemExit("service did not start")


def writes():
    time.sleep(0.25)
    if not os.path.exists(log):
        return []
    with open(log) as f:
        return [json.loads(x) for x in f if '"write"' in x]


def cpu_seconds(pid):
    f = open("/proc/%d/stat" % pid).read().rsplit(")", 1)[1].split()
    return (int(f[11]) + int(f[12])) / os.sysconf("SC_CLK_TCK")


d = start()
try:
    # Untouched lights stay untouched until the user picks something.
    assert "demo-strip" in cli("devices")
    assert writes() == []

    cli("set", "ff0000")
    assert writes()[-1]["colors"] == ["#ff0000"] * 10

    # Static = asleep: no writes and no CPU time.
    n, c = len(writes()), cpu_seconds(d.pid)
    time.sleep(3)
    assert len(writes()) == n and cpu_seconds(d.pid) - c <= 0.01
    assert json.loads(cli("status", "--json"))["fps"] == 0

    # Zone override, brightness and clearing.
    cli("set", "0000ff", "-d", "demo-strip/0")
    cli("brightness", "50", "-d", "demo-strip")
    assert writes()[-1]["colors"][0] == "#000080"
    cli("clear", "demo-strip/0")
    assert writes()[-1]["colors"][0] == "#800000"
    cli("brightness", "100", "-d", "demo-strip")

    # Animations run, but never above 30 FPS.
    cli("set", "rainbow-wave")
    a = len(writes())
    time.sleep(2)
    rate = (len(writes()) - a) / 2.25
    assert 20 <= rate <= 31, rate

    # Safety and privacy gates.
    assert "seizures" in cli("set", "strobe", ok=False)
    assert "key presses" in cli("set", "key-ripple", ok=False)
    cli("config", "allow-strobe", "on")
    cli("set", "strobe")
    cli("config", "allow-strobe", "off")  # revoking also stops a running strobe
    a = len(writes())
    time.sleep(1)
    assert len(writes()) - a <= 1

    # Errors, not crashes.
    for bad in (["set", "nope"], ["set", "red", "-d", "nothing"], ["profile", "load", "x"],
                ["profile", "save", "../evil"], ["brightness", "101"]):
        cli(*bad, ok=False)

    cli("set", "00ff00")
    cli("profile", "save", "Green")
    cli("set", "wave", "--direction", "center-out", "-c", "red,blue")
    cli("profile", "load", "Green")
    assert writes()[-1]["colors"] == ["#00ff00"] * 10
    cli("off")
    assert writes()[-1]["colors"] == ["#000000"] * 10
    cli("on")

    # One instance only.
    assert subprocess.run([BIN + "/lumorad"], env=env, capture_output=True).returncode == 2

    # SIGTERM (log-out) saves; the next start restores the same lights.
    d.send_signal(signal.SIGTERM)
    assert d.wait(5) == 0 and not os.path.exists(tmp + "/sock")
    os.remove(log)
    d = start()
    assert writes()[-1]["colors"] == ["#00ff00"] * 10
    mem = json.loads(cli("status", "--json"))["memory_kb"]
    cli("quit")
    assert d.wait(5) == 0
    print("end-to-end test passed; service memory %.1f MB" % (mem / 1024))
finally:
    if d.poll() is None:
        d.kill()
    shutil.rmtree(tmp)
