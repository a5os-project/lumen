"""Private GTK test. Install web apps from a local site through the real Start menu."""
import configparser
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import shlex
import subprocess
import threading
import time

import gi
gi.require_version("Atspi", "2.0")
gi.require_version("GdkPixbuf", "2.0")
from gi.repository import Atspi, GdkPixbuf, Gio, GLib

root = Path(os.environ["LUMEN_TEST"])
home = root / "home"
assert Path.home() == home and os.environ["GSETTINGS_BACKEND"] == "keyfile"
out = Path("dist/webapps") / os.environ["LUMEN_SIZE"]
out.mkdir(parents=True, exist_ok=True)
binary = Path(os.environ["LUMEN_BIN"])
record = root / "launch"
entries = root / "data/applications"
FLATPAK = "org.chromium.Chromium"
profiles = home / f".var/app/{FLATPAK}/config/lumen-web-apps"

# Images are decoded in a Bubblewrap sandbox.
for tool in ("curl", "bwrap"):
    (root / "bin" / tool).symlink_to("/usr/bin/" + tool)
script = root / "bin/flatpak"
script.write_text("""#!/usr/bin/python3 -I
from pathlib import Path
import json, sys
with (Path.home().parent / "launch").open("a") as output:
    print(json.dumps(sys.argv[1:]), file=output)
""")
script.chmod(0o700)
(root / f"base/applications/{FLATPAK}.desktop").write_text(f"""[Desktop Entry]
Type=Application
Name=Chromium
Exec=flatpak run {FLATPAK} %U
Icon=web-browser
X-Flatpak={FLATPAK}
""")
# Software knows nothing about web apps, so their menu must not offer it.
(root / "base/applications/org.a5os.Software.desktop").write_text("""[Desktop Entry]
Type=Application
Name=Software
Exec=/usr/bin/true
""")

picture = GdkPixbuf.Pixbuf.new(GdkPixbuf.Colorspace.RGB, False, 8, 192, 192)
picture.fill(0x1D7A5FFF)
PNG = picture.save_to_bufferv("png", [], [])[1]
requests = []


class Site(BaseHTTPRequestHandler):
    def do_GET(self):
        requests.append((self.path, self.headers["User-Agent"]))
        kind, body = {
            "/app": ("text/html", b"<title>Inbox</title><link rel=manifest href=/m.json>"),
            "/m.json": ("application/json", b'{"name":"Example App","icons":[{"src":"/i.png","sizes":"192x192"}]}'),
            "/i.png": ("image/png", PNG),
            "/slow": ("text/html", b"<title>Slow</title>"),
        }.get(self.path, (None, b""))
        if self.path == "/slow":
            time.sleep(2)
        self.send_response(200 if kind else 404)
        self.send_header("Content-Type", kind or "text/plain")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        try:
            self.wfile.write(body)
        except BrokenPipeError:
            pass

    def log_message(self, *_args):
        pass


server = ThreadingHTTPServer(("127.0.0.1", 0), Site)
threading.Thread(target=server.serve_forever, daemon=True).start()
site = f"127.0.0.1:{server.server_port}"

shell = Gio.Settings.new("org.gnome.shell")
shell.set_strv("favorite-apps", [])
Gio.Settings.new("org.gnome.desktop.wm.keybindings").set_strv("switch-to-workspace-1", ["<Super>1"])
Gio.Settings.new("org.gnome.mutter").set_boolean("dynamic-workspaces", False)
Gio.Settings.new("org.gnome.desktop.wm.preferences").set_int("num-workspaces", 5)
Gio.Settings.sync()
Atspi.init()
bus = Gio.bus_get_sync(Gio.BusType.SESSION)
node = Gio.DBusNodeInfo.new_for_xml("""<node><interface name="io.github.lumen.Windows">
<method name="OpenWebApp"><arg type="s" direction="in"/><arg type="b" direction="out"/></method>
</interface></node>""")
opened, known = [], [True]


def called(_bus, _name, _path, _interface, _method, args, reply):
    opened.append(args.unpack()[0])
    reply.return_value(GLib.Variant("(b)", (known[0],)))


bus.register_object("/io/github/lumen/Windows", node.interfaces[0], called)
Gio.bus_own_name_on_connection(bus, "org.gnome.Shell", Gio.BusNameOwnerFlags.NONE, None, None)


def pump(seconds=.15):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        GLib.MainContext.default().iteration(False)
        time.sleep(.002)


def run(*args):
    return subprocess.check_output(args, text=True, timeout=4).strip()


def key(*keys):
    run("xdotool", "key", "--delay", "40", *keys)
    pump()


def write(text):
    run("xdotool", "type", "--delay", "8", text)
    pump()


def visit(item):
    if item is None:
        return
    yield item
    for i in range(item.get_child_count()):
        yield from visit(item.get_child_at_index(i))


def items():
    return {n.get_name(): n.get_description() for n in visit(Atspi.get_desktop(0))
            if n.get_role_name() == "list item"}


def names():
    return [n.get_name() for n in visit(Atspi.get_desktop(0))]


def until(ready, message, seconds=8):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        pump(.05)
        try:
            if ready():
                return
        except GLib.Error:
            pass  # A row went away while it was read.
    raise AssertionError((message, names()))


def visible():
    return subprocess.run(["xdotool", "search", "--onlyvisible", "--name", "App and Window Search"],
                          stdout=subprocess.DEVNULL).returncode == 0


def show():
    subprocess.Popen([binary], env={**os.environ, "PATH": str(root / "bin"), "G_DEBUG": "fatal-criticals"})
    until(visible, "Start never mapped", 10)
    run("xdotool", "search", "--onlyvisible", "--name", "App and Window Search", "windowactivate", "--sync")
    pump(.3)


def capture(name):
    pump(.2)
    win = run("xdotool", "getactivewindow")
    run("magick", "import", "-window", win, str(out / (name + ".png")))
    geometry = dict(line.split("=") for line in
                    run("xdotool", "getwindowgeometry", "--shell", win).splitlines())
    width, height = map(int, os.environ["LUMEN_SIZE"].split("x"))
    assert int(geometry["WIDTH"]) <= width and int(geometry["HEIGHT"]) <= height, (name, geometry)


def move(label):
    """Select a row with the keyboard, as a person does."""
    end = time.monotonic() + 8
    while selected() != label:
        assert time.monotonic() < end, (label, selected(), items())
        shown = list(items())
        if label in shown and selected() in shown:
            steps = shown.index(label) - shown.index(selected())
            key(*["Down" if steps > 0 else "Up"] * abs(steps))
        else:
            key("Down")  # A short display binds the next rows on the way.


def selected():
    for item in visit(Atspi.get_desktop(0)):
        if item.get_role_name() == "list item" and item.get_state_set().contains(Atspi.StateType.SELECTED):
            return item.get_name()
    return None


def pick(label):
    move(label)
    key("Return")


def note(text):
    until(lambda: any(text in (name or "") for name in names()), f"No note: {text}")


def files():
    return sorted(path.name for path in entries.glob("*.webapp.*.desktop"))


def entry(name):
    parser = configparser.RawConfigParser(delimiters="=")
    parser.optionxform = str
    parser.read(entries / name)
    return dict(parser["Desktop Entry"])


def look_up(address):
    write(address)
    until(lambda: selected() == f"Look up {address.split('/')[0]}", "No address row")
    key("Return")


def web_apps():
    show()
    write("install web app")
    until(lambda: selected() == "Install Web App", "Search missed the page")
    key("Return")
    until(lambda: "Enter a web address" in names(), "The page did not open")
    pump(.3)


try:
    web_apps()
    until(lambda: "ChatGPT" in items(), "No suggestions")
    assert items()["Home Assistant" if os.environ["LUMEN_SIZE"] == "1280x720" else "Claude"]
    capture("suggestions")
    write("music")
    until(lambda: list(items()) == ["YouTube Music"], "Suggestions did not filter")
    key("Escape")
    write("chat")
    until(lambda: list(items()) == ["ChatGPT"], "Suggestions did not filter by name")
    key("Escape")
    write("two words")
    until(lambda: "A web address has no spaces" in names(), "No help for a bad address")
    key("Escape")

    # Typing contacts nothing. Enter asks only this site.
    write(site + "/app")
    pump(.5)
    assert requests == [], requests
    key("Return")
    until(lambda: "Install Example App" in items(), "The site was not read")
    assert [path for path, _ in requests] == ["/app", "/m.json", "/i.png"], requests
    assert all(agent.endswith(" Lumen") for _, agent in requests), requests
    capture("review")
    assert items()["Profile"] == "Uses your sign-ins from Chromium, Shared", items()
    pick("Profile")
    until(lambda: items()["Profile"] == "Its own sign-ins and extensions, Separate", "Profile did not change")
    assert selected() == "Profile"
    key("Return")
    until(lambda: items()["Profile"].endswith("Shared"), "Profile did not change back")

    pick("Name")
    until(lambda: "Save “Example App”" in items(), "No name field")
    key("ctrl+a", "BackSpace", "BackSpace")
    until(lambda: "Type a name" in names(), "An empty name left the field")
    write("Team Chat")
    key("Return")
    until(lambda: "Install Team Chat" in items(), "The name was not kept")

    pick("Shortcut")
    note("Press the keys")
    key("ctrl+shift+c")
    note("Include Super, or both Ctrl and Alt.")
    key("super+1")
    note("Super+1 is already used by")
    capture("shortcut")
    key("super+shift+c")
    until(lambda: items().get("Shortcut") == "Super+Shift+C", "The shortcut was not kept")
    pick("Workspace")
    until(lambda: "Workspace 5" in items() and "Workspace 6" not in items(), "Wrong workspaces")
    pick("Workspace 3")
    until(lambda: items().get("Workspace") == "3", "The workspace was not kept")
    assert files() == [] and not (root / "data/lumen").exists(), "Saved before Install"
    capture("ready")

    pick("Install Team Chat")
    until(lambda: "Open Team Chat" in items(), "Not installed")
    note("Team Chat is installed.")
    capture("installed")
    chat = f"{FLATPAK}.webapp.team_chat.desktop"
    assert files() == [chat], files()
    subprocess.run(["desktop-file-validate", entries / chat], check=True)
    saved = entry(chat)
    url = f"http://{site}/app"
    assert saved["X-Lumen-WebApp"] == url and saved["X-Lumen-Workspace"] == "3", saved
    assert saved["X-Lumen-Shortcut"] == "<Shift><Super>c", saved
    assert saved["StartupWMClass"] == "chrome-127.0.0.1__app-Default", saved
    argv = ["run", FLATPAK, "--profile-directory=Default", f"--app={url}"]
    assert shlex.split(saved["Exec"]) == ["flatpak", *argv], saved
    icon = GdkPixbuf.Pixbuf.new_from_file(saved["Icon"])
    assert (icon.get_width(), icon.get_pixels()[:3]) == (192, b"\x1d\x7a\x5f"), saved

    pick("Pin to Dock")
    until(lambda: "Pin to Dock" not in items(), "Still offers to pin")
    assert shell.get_strv("favorite-apps") == [chat]
    pick("Open Team Chat")
    until(lambda: not visible(), "Start stayed open")
    assert opened == [chat] and not record.exists(), opened

    # Without the extension the launcher opens it, with the same arguments.
    known[0] = False
    web_apps()
    until(lambda: selected() == "Team Chat", "The installed app is not listed first")
    write("127.0")
    until(lambda: list(items()) == ["Team Chat"], "Its address did not find the app")
    key("Escape")
    until(lambda: selected() == "Team Chat" and "Claude" in items(), "The list did not return")
    assert items()["Team Chat"] == f"{site}, Installed"
    capture("installed-list")
    key("Return")
    until(lambda: "Open Team Chat" in items(), "No page for the installed app")
    key("Return")
    until(record.exists, "The app was not launched")
    until(lambda: not visible(), "Start stayed open")
    assert [json.loads(line) for line in record.read_text().splitlines()] == [argv]
    record.unlink()

    # Search finds it like any app. Its menu leads back to the settings.
    show()
    write("team chat")
    until(lambda: selected() == "Team Chat", "Search missed the app")
    key("Menu")
    until(lambda: "Web App Settings" in names(), "No settings in the menu")
    assert "App details in Software" not in names()
    key("End", "Return")
    until(lambda: "Open Team Chat" in items(), "The menu did not open the page")
    pick("Workspace")
    pick("Any workspace")
    until(lambda: "X-Lumen-Workspace" not in entry(chat), "The workspace was not removed")
    pick("Shortcut")
    key("super+shift+t")
    until(lambda: entry(chat)["X-Lumen-Shortcut"] == "<Shift><Super>t", "The shortcut was not saved")
    assert entry(chat)["Exec"] == saved["Exec"]
    key("Escape")
    pump(.3)

    # A second app at the same address cannot share the window name.
    look_up(site + "/app")
    note("Team Chat already uses this address")
    assert items()["Profile"].endswith("Separate"), items()
    capture("twin")
    pick("Shortcut")
    key("super+shift+t")
    note("Super+Shift+T is already used by Team Chat.")
    key("Escape")
    pick("Install Example App")
    until(lambda: "Open Example App" in items(), "The second app was not installed")
    example = f"{FLATPAK}.webapp.example_app.desktop"
    saved = entry(example)
    profile = profiles / "example_app"
    assert saved["X-Lumen-Profile"] == str(profile) and f"--user-data-dir={profile}" in saved["Exec"]
    assert saved["StartupWMClass"] == "chrome-127.0.0.1__app-example_app", saved
    profile.mkdir(parents=True)
    (profile / "Cookies").write_text("fixture")

    # Removal starts on Cancel and says what else goes.
    pick("Remove Example App")
    note("This also deletes its separate profile")
    assert selected() == "Cancel"
    capture("remove")
    key("Return")
    until(lambda: selected() == "Remove Example App", "Cancel left the page")
    assert (profile / "Cookies").exists() and example in files()
    key("Return")
    pick("Remove Example App")
    until(lambda: example not in files(), "The app was not removed")
    assert not profile.exists() and not Path(saved["Icon"]).exists() and files() == [chat]
    until(lambda: "Example App" not in items() and "Team Chat" in items(), "The list is stale")
    pick("Team Chat")
    until(lambda: "Remove Team Chat" in items() or selected() == "Open Team Chat", "No page")
    pick("Remove Team Chat")
    note("Your sign-ins and site data stay in the browser.")
    pick("Remove Team Chat")
    until(lambda: files() == [], "The shared app was not removed")
    until(lambda: shell.get_strv("favorite-apps") == [], "The pin stayed")

    # A silent site is no dead end, and Escape ends a request.
    look_up("localhost:1")
    note("localhost:1 did not answer. You can still install it.")
    assert "Install localhost:1" in items()
    capture("no-answer")
    key("Escape")
    until(lambda: selected() == "Look up localhost:1", "The address was lost")
    key("Escape")
    look_up(site + "/slow")
    until(lambda: selected() == "Cancel", "No way to cancel")
    capture("waiting")
    key("Escape")
    pump(2.5)
    assert "Install Slow" not in items() and selected() == f"Look up {site}", items()
    key("Escape", "Escape")
    assert "All Apps" in items() or "Apps" in items(), items()
    print("Suggestions, look-up, choices, install, open, change, twin and removal passed.")
finally:
    run(str(binary), "quit")
