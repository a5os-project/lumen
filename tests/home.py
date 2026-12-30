"""Private GTK test. Verify real launches and capture the Start surfaces."""
import json
import os
from pathlib import Path
import subprocess
import time

import gi
gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, Gio, GLib

root = Path(os.environ["LUMEN_TEST"])
home = root / "home"
assert Path.home() == home and os.environ["GSETTINGS_BACKEND"] == "keyfile"
assert os.environ["DBUS_SESSION_BUS_ADDRESS"] == os.environ["DBUS_SYSTEM_BUS_ADDRESS"]
out = Path("dist/home") / os.environ["LUMEN_SIZE"]
out.mkdir(parents=True, exist_ok=True)
binary = Path(os.environ["LUMEN_BIN"])
record = root / "launch"
desktop = root / "data/applications"
for command in ("recorder", "a5os-settings", "a5os-software", "gnome-session-quit"):
    script = root / "bin" / command
    script.write_text("""#!/usr/bin/python3 -I
from pathlib import Path
import json, sys
with (Path.home().parent / "launch").open("a") as output:
    print(json.dumps([Path(sys.argv[0]).name, *sys.argv[1:]]), file=output)
""")
    script.chmod(0o700)

entries = [
    ("Files", "io.github.andershfranzen.Harbor"),
    ("Settings", "org.a5os.Settings"),
    ("Calculator", "org.a5os.Calculator"),
    ("Text Editor", "org.a5os.Editor"),
    ("Preview", "org.a5os.Preview"),
    ("Player", "org.a5os.Player"),
    ("System Monitor", "org.a5os.Monitor"),
    ("Disks", "org.a5os.Disks"),
    ("Zebra with a very long application name for browsing", "org.a5os.Test"),
]
for name, ident in entries:
    path = desktop / (ident + ".desktop")
    icon = ident if ident != "org.a5os.Test" else "utilities-terminal"
    path.write_text(f"""[Desktop Entry]
Type=Application
Name={name}
Exec={root}/bin/recorder {ident} %F
Icon={icon}
MimeType=inode/directory;text/plain;
""")
file_id = entries[0][1] + ".desktop"
(root / "config/mimeapps.list").write_text(
    f"[Default Applications]\ninode/directory={file_id};\ntext/plain={file_id};\n")
(home / "Incoming files").mkdir()
(home / "Work").mkdir()
(home / "Pictures").mkdir()
(root / "config/user-dirs.dirs").write_text('''XDG_DOWNLOAD_DIR="$HOME/Incoming files"
XDG_DOCUMENTS_DIR="$HOME/Work"
XDG_PICTURES_DIR="$HOME/Pictures"
''')
recent = home / "Review sample.txt"
recent.write_text("Test")
bookmarks = GLib.BookmarkFile()
bookmarks.add_application(recent.as_uri(), "Reader", "recorder %u")
bookmarks.to_file(str(root / "data/recently-used.xbel"))
shell = Gio.Settings.new("org.gnome.shell")
privacy = Gio.Settings.new("org.gnome.desktop.privacy")
privacy.set_boolean("remember-recent-files", True)
privacy.set_boolean("remember-app-usage", True)
pins = [ident + ".desktop" for _, ident in entries[:8]]
pins[1] = "org.gnome.Settings.desktop"
pins.insert(0, "offline.desktop")
shell.set_strv("favorite-apps", pins)
Gio.Settings.sync()
Atspi.init()
bus = Gio.bus_get_sync(Gio.BusType.SESSION)
node = Gio.DBusNodeInfo.new_for_xml("""<node>
<interface name="io.github.lumen.Windows">
<method name="Frequent"><arg type="as" direction="out"/></method>
</interface></node>""")
frequent = []


def called(_bus, _name, _path, _interface, method, _args, reply):
    assert method == "Frequent"
    frequent.append(method)
    reply.return_value(GLib.Variant("(as)", (["org.a5os.Disks.desktop"],)))


bus.register_object("/io/github/lumen/Windows", node.interfaces[0], called)
Gio.bus_own_name_on_connection(bus, "org.gnome.Shell", Gio.BusNameOwnerFlags.NONE, None, None)


def pump(seconds=.18):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        GLib.MainContext.default().iteration(False)
        time.sleep(.002)


def run(*args):
    return subprocess.check_output(args, text=True, timeout=4).strip()


def key(*keys):
    run("xdotool", "key", "--delay", "48", *keys)
    pump()


def show():
    subprocess.Popen([binary], env={**os.environ, "PATH": str(root / "bin"), "G_DEBUG": "fatal-criticals"})
    # Keep answering the private Shell service during cold startup.
    ready = subprocess.Popen(["xdotool", "search", "--onlyvisible", "--sync", "--name",
                              "App and Window Search", "windowactivate", "--sync"])
    deadline = time.monotonic() + 10
    while ready.poll() is None and time.monotonic() < deadline:
        pump(.05)
    if ready.poll() is None:
        ready.kill()
    assert ready.wait() == 0, "Start never mapped"
    pump(.35)


def capture(name):
    win = run("xdotool", "getactivewindow")
    geom = dict(line.split("=") for line in run("xdotool", "getwindowgeometry", "--shell", win).splitlines())
    print(name, geom, flush=True)
    run("magick", "import", "-window", win, str(out / (name + ".png")))
    width, height = map(int, os.environ["LUMEN_SIZE"].split("x"))
    assert int(geom["WIDTH"]) <= width and int(geom["HEIGHT"]) <= height, geom
    return int(geom["HEIGHT"])


def expect(*args):
    pump()
    assert record.exists() and record.read_text().splitlines() == [json.dumps(args)], (
        args, record.read_text() if record.exists() else None)
    record.unlink()


def visit(node):
    if node is None:
        return
    yield node
    for i in range(node.get_child_count()):
        yield from visit(node.get_child_at_index(i))


def names():
    return [n.get_name() for n in visit(Atspi.get_desktop(0))]


def click(label, role="button"):
    # Openbox leaves the top left anchored when a short search result
    # grows back into Home. Keep the fixture on the Xvfb screen.
    run("xdotool", "getactivewindow", "windowmove", "%1", "10", "10")
    pump(.1)
    nodes = list(visit(Atspi.get_desktop(0)))
    button = next((node for node in nodes if node.get_name() == label
                   and role in node.get_role_name()), None)
    assert button, [(n.get_name(), n.get_role_name()) for n in nodes]
    box = button.get_extents(Atspi.CoordType.WINDOW)
    assert box.width > 0 and box.height > 0, label
    # GTK reports widget bounds inside the undecorated content. Aim
    # inside the button, allowing for the client-side window shadow.
    run("xdotool", "getactivewindow", "mousemove", "--window", "%1",
        str(box.x + box.width // 2 + 8), str(box.y + box.height // 2 + 10), "click", "1")
    pump(.35)


def change(settings, key, value):
    if isinstance(value, bool):
        assert settings.set_boolean(key, value)
    else:
        assert settings.set_strv(key, value)
    Gio.Settings.sync()
    pump(.35)


def rows():
    return [node.get_name() for node in visit(Atspi.get_desktop(0))
            if node.get_role_name() == "list item"]


def check_list(expected):
    # GTK exposes the bound part of a scrolling list. Check the first
    # page in order and scroll to verify the last row on short displays.
    visible = rows()
    assert visible and visible == expected[:len(visible)], (visible, expected)
    if len(visible) < len(expected):
        key("Page_Down", "Page_Down")
        assert rows()[-1] == expected[-1], rows()
        key("Page_Up", "Page_Up")


def choose(label):
    click(label, "list item")


def system():
    # Short displays scroll the list. Bring the last row into view first.
    key("Page_Down", "Page_Down")
    choose("System")
    assert "Restart" in rows() and "Shut Down" in rows(), names()


try:
    show()
    height = capture("start")
    start = ["Apps", "Windows", "Files", "Capture", "Toggle", "Style", "Setup",
             "Install", "Remove", "Update", "About", "System"]
    check_list(start)
    key("ctrl+g")
    check_list(start)
    key("Right")
    assert rows() == ["All Apps", "Pinned", "Frequent", "Install Web App"], rows()
    choose("All Apps")
    assert "Calculator" in rows(), rows()
    capture("all-apps")
    click("Jump to a letter")
    assert "Z" in names(), names()
    key("Escape")
    key("ctrl+g")
    assert "List view" in names(), names()
    capture("grid")
    key("ctrl+g", "Escape")
    choose("Pinned")
    check_list([name for name, _ in entries[:8]])
    capture("pinned")
    key("Left", "Right")
    assert rows()[0] == "Files", rows()
    key("Down", "Return")
    expect("recorder", "org.a5os.Settings")
    show()
    key("ctrl+1", "F6", "Escape", "alt+z", "Return")
    expect("recorder", "org.a5os.Test")
    show()
    run("xdotool", "type", "files")
    key("Return")
    expect("recorder", entries[0][1])
    show()
    run("xdotool", "type", "touchpad")
    key("Return")
    expect("a5os-settings", "hardware")
    show()
    run("xdotool", "type", "downloads")
    key("Return")
    expect("recorder", entries[0][1], str(home / "Incoming files"))
    show()
    assert not frequent and recent.name not in names()
    choose("Apps")
    choose("Frequent")
    assert frequent == ["Frequent"] and "Disks" in names(), names()
    key("Return")
    expect("recorder", "org.a5os.Disks")
    show()
    choose("Files")
    check_list(["Search Files", "Recent", "Home", "Downloads", "Documents", "Pictures"])
    capture("folders")
    choose("Recent")
    assert recent.name in names() and str(recent) in names(), names()
    key("Return")
    expect("recorder", entries[0][1], str(recent))
    show()
    choose("Files")
    choose("Recent")
    change(privacy, "remember-recent-files", False)
    assert "Recent" not in names() and recent.name not in names() and "Home" in rows()
    choose("Search Files")
    assert "Search files" in names(), names()
    key("Escape", "Escape", "Page_Up")
    check_list(start)
    choose("Apps")
    choose("Frequent")
    change(privacy, "remember-app-usage", False)
    assert rows() == ["All Apps", "Pinned", "Install Web App"], rows()
    print("History on request and immediate privacy opt-out passed.", flush=True)
    key("Escape")
    choose("Windows")
    assert "Search windows" in names(), names()
    key("Escape", "ctrl+1", "ctrl+3")
    assert "Search files" in names(), names()
    key("Escape")
    system()
    capture("power")
    choose("Restart")
    expect("gnome-session-quit", "--reboot")
    show()
    system()
    choose("Shut Down")
    expect("gnome-session-quit", "--power-off")
    show()
    choose("Capture")
    choose("Search Saved Text")
    assert "Save clipboard text once" in names(), names()
    key("Escape", "Escape", "Page_Up")
    check_list(start)
    change(shell, "favorite-apps", ["offline.desktop"])
    choose("Apps")
    key("Down", "Return")
    assert "No pinned apps. Pin apps from All Apps." in names(), names()
    capture("no-pins")
    key("Left", "Up", "Return", "alt+z", "Menu")
    assert "Pin to Dock" in names(), names()
    key("End", "Return")
    pump(.35)
    assert shell.get_strv("favorite-apps") == ["offline.desktop", "org.a5os.Test.desktop"]
    key("Left", "Down", "Return")
    assert rows() == [entries[-1][0]], rows()
    capture("new-pin")
    assert any(n.get_role_name() == "text" and n.get_state_set().contains(Atspi.StateType.FOCUSED)
               for n in visit(Atspi.get_desktop(0))), "Pinning did not restore search focus"
    key("shift+F10")
    assert "Unpin from Dock" in names(), names()
    key("End", "Return")
    pump(.35)
    assert shell.get_strv("favorite-apps") == ["offline.desktop"], shell.get_strv("favorite-apps")
    assert not rows(), rows()
    change(shell, "favorite-apps", pins)
    check_list([name for name, _ in entries[:8]])
    for _ in range(4):
        key("ctrl+g")
    key("Escape", "Escape", "Page_Down", "Right")
    assert rows()[:2] == ["Settings", "Shortcuts"], rows()
    capture("setup")
    assert "Account" not in rows() and "Users" not in rows()
    choose("Shortcuts")
    expect("a5os-settings", "shortcuts")
    (home / "Pictures").rmdir()
    show()
    assert capture("restored") == height, "Home changed height after reopening"
    choose("Files")
    assert "Pictures" not in rows()
    choose("Downloads")
    expect("recorder", entries[0][1], str(home / "Incoming files"))
    print("List navigation, pin redirects, app layout, letter navigation and configured Downloads passed.")
finally:
    run(str(binary), "quit")
