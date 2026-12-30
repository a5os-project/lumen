"""Private display checks for Lumen actions, result naming and review geometry."""
from pathlib import Path
import os
import subprocess
import time

import gi

gi.require_version('Atspi', '2.0')
gi.require_version('Gtk', '4.0')
gi.require_version('Gdk', '4.0')
from gi.repository import Atspi, Gdk, Gio, GLib, Gtk

root = Path(os.environ['LUMEN_TEST'])
assert Path.home() == root / 'home' and os.environ['GSETTINGS_BACKEND'] == 'keyfile'
assert os.environ['AT_SPI_BUS_ADDRESS'] == os.environ['DBUS_SESSION_BUS_ADDRESS']
Gtk.init()
Atspi.init()
announcements = []
listener = Atspi.EventListener.new(lambda event, *_: announcements.append(event.any_data))
assert listener.register('object:announcement')
binary = Path(os.environ['LUMEN_BIN']).resolve()
record = root / 'record'
apps = root / 'data/applications'
for name in ['record', 'ghostty']:
    script = root / 'bin' / name
    script.write_text(f'#!/bin/sh\nprintf "%s\\n" "$*" >> "{record}"\n')
    script.chmod(0o700)


def desktop(app_id, label):
    (apps / app_id).write_text(f"""[Desktop Entry]
Type=Application
Name={label}
Exec={root}/bin/record {app_id}
Actions=new-window;

[Desktop Action new-window]
Name=New Window
Exec={root}/bin/record {app_id} New
""")


desktop('org.gnome.Software.desktop', 'Software')
desktop('alpha.desktop', 'Quartz')
desktop('beta.desktop', 'Quartz')
for i in range(1000):
    desktop(f'item{i:03}.desktop', f'Slate {i:03}')

pins = Gio.Settings.new('org.gnome.shell')
pins.set_strv('favorite-apps', ['missing.desktop'])
bus = Gio.bus_get_sync(Gio.BusType.SESSION)
software = Gio.DBusNodeInfo.new_for_xml("""<node>
<interface name="org.gtk.Actions">
<method name="Activate"><arg type="s"/><arg type="av"/><arg type="a{sv}"/></method>
</interface></node>""")
details = []


def show_details(_bus, _name, _path, _interface, _method, args, reply):
    details.append(args.unpack())
    reply.return_value(None)


bus.register_object('/org/gnome/Software', software.interfaces[0], show_details)
Gio.bus_own_name_on_connection(bus, 'org.gnome.Software', Gio.BusNameOwnerFlags.NONE, None, None)


def pump(seconds=.18):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        GLib.MainContext.default().iteration(False)
        time.sleep(.002)


def run(*args):
    return subprocess.check_output(args, timeout=5, text=True).strip()


def keys(*names):
    run('xdotool', 'key', '--delay', '30', *names)
    pump()


def query(text):
    run('xdotool', 'key', 'ctrl+a', 'type', '--delay', '1', text)
    pump(.3)


def launch(text):
    subprocess.Popen([binary], env={**os.environ, 'PATH': str(root / 'bin')})
    pump(.4)
    run('xdotool', 'search', '--onlyvisible', '--sync', '--name',
        'App and Window Search', 'windowactivate', '--sync')
    pump(.25)
    query(text)


def visit(node):
    if node is None:
        return
    yield node
    for i in range(node.get_child_count()):
        yield from visit(node.get_child_at_index(i))


def snapshot():
    return [(n.get_role_name(), n.get_name(), n.get_description()) for n in visit(Atspi.get_desktop(0))]


def capture(name):
    run('import', '-window', 'root', f'dist/interactions/{name}.png')


def menu():
    return [name for role, name, _ in snapshot() if role == 'menu item']


def check_action(label):
    nodes = snapshot()
    assert any(role == 'text' and label in hint for role, _, hint in nodes), nodes


def expect(value):
    pump(.25)
    assert record.exists() and record.read_text().splitlines() == [value], (
        record.read_text() if record.exists() else 'no launch')
    record.unlink()


def point_at_result(number=0):
    rows = [n for n in visit(Atspi.get_desktop(0)) if n.get_role_name() == 'list item']
    box = rows[number].get_extents(Atspi.CoordType.WINDOW)
    run('xdotool', 'getactivewindow', 'mousemove', '--window', '%1', str(box.x + 70), str(box.y + 35))


try:
    launch('quartz')
    capture('names')
    nodes = snapshot()
    for name in ('alpha', 'beta'):
        assert ('list item', 'Quartz', f'{name}.desktop') in nodes, nodes
    check_action('alpha.desktop, Enter to Open')
    keys('Down', 'Tab')
    check_action('beta.desktop, Enter to New window')
    assert 'Enter to New window' in announcements, announcements
    keys('Tab')
    assert 'Enter to Open' in announcements, announcements
    keys('shift+F10')
    capture('menu')
    assert menu() == ['Open', 'New window', 'Pin to Dock', 'App details in Software'], snapshot()
    keys('Escape')
    query('slate')
    check_action('Slate 000')
    query('quartz')
    keys('Down', 'Menu')
    keys('Down', 'Return')
    expect('beta.desktop New')
    print('Named duplicate results, active action, Shift+F10 and New window passed', flush=True)

    launch('quartz')
    point_at_result(1)
    run('xdotool', 'click', '3')
    pump()
    assert 'Pin to Dock' in menu(), snapshot()
    capture('right-click')
    keys('Down', 'Down', 'Return')
    pump(.35)
    assert pins.get_strv('favorite-apps') == ['missing.desktop', 'alpha.desktop']
    keys('Menu')
    assert 'Unpin from Dock' in menu(), snapshot()
    keys('Down', 'Down', 'Return')
    pump(.35)
    assert pins.get_strv('favorite-apps') == ['missing.desktop']
    keys('Menu')
    assert 'App details in Software' in menu(), snapshot()
    keys('End', 'Return')
    pump(.45)
    assert details == [('details', [('alpha.desktop', '')], {})], details
    print('Right click, Menu, Pin and Unpin, Software details and unavailable pins passed', flush=True)

    launch('2+3')
    point_at_result()
    run('xdotool', 'mousedown', '1')
    pump(.9)
    capture('hold')
    run('xdotool', 'mouseup', '1')
    pump()
    assert menu() == ['Copy result', 'Copy equation'], snapshot()
    keys('Down', 'Return')
    pump(.35)
    values = []
    clipboard = Gdk.Display.get_default().get_clipboard()
    clipboard.read_text_async(None, lambda cb, result: values.append(cb.read_text_finish(result)))
    pump()
    assert values == ['2+3 = 5'], values
    print('Long press and Copy equation passed', flush=True)

    launch('do not disturb')
    banners = Gio.Settings.new('org.gnome.desktop.notifications')
    for enabled in (False, True):
        banners.set_boolean('show-banners', enabled)
        pump(.4)
        nodes = snapshot()
        assert ('list item', 'Do Not Disturb', 'Off' if enabled else 'On') in nodes, nodes
    keys('Return')
    assert not banners.get_boolean('show-banners')
    assert 'Do Not Disturb, On' in announcements, announcements
    print('Live switch state and accessible description passed', flush=True)

    query('slate')
    keys('Page_Down')
    rows = [name for role, name, _ in snapshot() if role == 'list item']
    assert 7 <= len(rows) <= 31, len(rows)
    check_action('Slate 006')
    keys('Page_Down', 'Page_Down', 'Page_Down', 'Page_Down', 'Page_Down')
    check_action('Slate 036')
    desktop('added.desktop', 'Slate 010a')
    pump(.7)
    check_action('Slate 036')
    keys('Return')
    expect('item036.desktop')
    print('Bounded scrolling through 1,000 results and preserved selection passed', flush=True)

    run(str(binary), 'quit')
    pump(.35)
    settings = root / 'config/gtk-4.0/settings.ini'
    settings.write_text('[Settings]\ngtk-theme-name=HighContrast\ngtk-interface-contrast=more\n'
                        'gtk-font-name=Sans 22\n')
    command = 'echo ' + ('testing ' * 29) + 'END'
    launch('>' + command)
    keys('Return')
    capture('review')
    review = next(n for n in visit(Atspi.get_desktop(0))
                  if n.get_role_name() == 'label' and n.get_name().startswith('Run this command'))
    assert review.get_name().endswith(command)
    check_action('Cancel, Enter to Cancel')
    pos = Atspi.CoordType.WINDOW
    before = review.get_extents(pos)
    keys('Page_Down', 'Page_Down', 'Page_Down')
    capture('review-bottom')
    after = review.get_extents(pos)
    bounds = review.get_parent().get_parent().get_extents(pos)
    win = dict(line.split('=') for line in run('xdotool', 'getactivewindow',
               'getwindowgeometry', '--shell').splitlines())
    assert int(win['Y']) >= 0 and int(win['Y']) + int(win['HEIGHT']) <= 720
    assert before.y > after.y and bounds.y < after.y + after.height <= bounds.y + bounds.height + 1, (
        before.y, after.y, after.height, bounds.y, bounds.height)
    keys('Escape')
    assert not record.exists()
    keys('Return', 'Down', 'Return')
    expect('--wait-after-command=true -e /bin/sh -c ' + command)
    print('Large text, high contrast, command review and explicit launch passed', flush=True)
finally:
    run(str(binary), 'quit')
