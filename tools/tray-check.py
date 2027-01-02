"""Starts a built gravify on Wayland, closes its window and brings it back from the tray.

    dbus-run-session -- python3 tools/tray-check.py <program> <folder for the logs>

For the Linux computers of GitHub. It needs sway with swaybar, and gdbus. Sway draws nothing that anybody sees: its one
screen is not real. Wayland cannot hide a window, so gravify destroys it and makes a new one later. A handle that is
still held somewhere keeps the window open, and no test without a window sees that.
"""
import json
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path

CONFIG = """
xwayland disable
output * resolution 1440x900
bar {{
    tray_output *
}}
exec sh -c 'env > "{env}.part" && mv "{env}.part" "{env}"'
"""


def until(what, seconds, ask, running):
    """Asks until the answer is yes. Ends the check when that takes too long or gravify is gone."""
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if running.poll() is not None:
            sys.exit(f"{what}: it ended by itself with {running.returncode}")
        if ask():
            print(f"{what}: yes")
            return
        time.sleep(0.25)
    sys.exit(f"{what}: not after {seconds} s")


def said(*command, env):
    done = subprocess.run(command, capture_output=True, text=True, timeout=30, env=env)
    return done.stdout if done.returncode == 0 else ""


def windows(env):
    def inside(node):
        yield node
        for child in node.get("nodes", []) + node.get("floating_nodes", []):
            yield from inside(child)

    tree = said("swaymsg", "-t", "get_tree", env=env)
    # Without an answer nobody knows, and that is neither open nor closed.
    return [n["id"] for n in inside(json.loads(tree)) if n.get("app_id") == "gravify"] if tree else None


def check(program, out, home):
    told, settings = home / "env", home / "config/gravify/settings.json"
    settings.parent.mkdir(parents=True)
    settings.write_text(json.dumps({"close_to_tray": True}), encoding="utf-8")
    (home / "sway").write_text(CONFIG.format(env=told), encoding="utf-8")
    (home / "run").mkdir(mode=0o700)
    env = {k: v for k, v in os.environ.items() if k not in ("DISPLAY", "WAYLAND_DISPLAY", "SWAYSOCK")}
    env |= {"XDG_RUNTIME_DIR": str(home / "run"), "WLR_BACKENDS": "headless", "WLR_RENDERER": "pixman"}
    env |= {"WLR_LIBINPUT_NO_DEVICES": "1", "XDG_CONFIG_HOME": str(home / "config")}
    out.mkdir(parents=True, exist_ok=True)
    started = []

    def start(name, *command):
        log = open(out / f"tray-{name}.txt", "w", encoding="utf-8")
        started.append(subprocess.Popen(command, stdout=log, stderr=subprocess.STDOUT, env=env))
        return started[-1]

    try:
        sway = start("sway", "sway", "-c", str(home / "sway"))
        until("sway is there", 20, told.exists, sway)
        for line in told.read_text(encoding="utf-8").splitlines():
            name, _, value = line.partition("=")
            if name in ("WAYLAND_DISPLAY", "SWAYSOCK"):
                env[name] = value
        bus = ("gdbus", "call", "--session", "--dest", "org.kde.StatusNotifierWatcher")
        bus += ("--object-path", "/StatusNotifierWatcher", "--method", "org.freedesktop.DBus.Properties.Get")
        bus += ("org.kde.StatusNotifierWatcher", "RegisteredStatusNotifierItems")
        # gravify looks for a tray only once, when it starts.
        until("the tray is there", 20, lambda: said(*bus, env=env), sway)
        gravify = start("gravify", program)
        name = f"org.kde.StatusNotifierItem-{gravify.pid}-1"
        until("the window is open", 60, lambda: windows(env), gravify)
        until("the icon is in the tray", 20, lambda: name in said(*bus, env=env), gravify)
        for _ in range(2):
            time.sleep(3)
            said("swaymsg", '[app_id="gravify"] kill', env=env)
            until("the window is closed", 10, lambda: windows(env) == [], gravify)
            time.sleep(2)
            until("gravify still runs", 1, lambda: windows(env) == [], gravify)
            said("gdbus", "call", "--session", "--dest", name, "--object-path", "/StatusNotifierItem",
                 "--method", "org.kde.StatusNotifierItem.Activate", "0", "0", env=env)
            until("the window is back", 20, lambda: windows(env), gravify)
    finally:
        for process in reversed(started):
            process.terminate()
            try:
                process.wait(10)
            except subprocess.TimeoutExpired:
                process.kill()
        for log in sorted(out.glob("tray-*.txt")):
            print(f"--- {log.name}\n{log.read_text(encoding='utf-8', errors='replace')[-4000:]}")


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as folder:
        check(str(Path(sys.argv[1]).resolve()), Path(sys.argv[2]), Path(folder))
