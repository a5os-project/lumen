"""Keyboard tests for the release executable. Run only via actions.sh."""
import json
import os
from pathlib import Path
import subprocess
import time

root = Path(os.environ['LUMEN_TEST'])
assert Path.home() == root / 'home' and os.environ['GDK_BACKEND'] == 'x11'

import gi
gi.require_version('Gtk', '4.0')
gi.require_version('Gdk', '4.0')
from gi.repository import Gdk, Gio, GLib, Gtk

Gtk.init()
clipboard = Gdk.Display.get_default().get_clipboard()
binary = Path('target/release/lumen').resolve()
record = root / 'argv'
# Hide host launchers even when a test query matches their names.
for desktop in Path('/usr/share/applications').glob('*.desktop'):
    (root / 'data/applications' / desktop.name).write_text('[Desktop Entry]\nHidden=true\n')
for name in ['a5os-settings', 'ghostty', 'gnome-session-quit', 'reader', 'a5os-software',
             'a5snap', 'gnome-firmware', 'gdbus',
             'a5os-monitor', 'a5os-disks']:
    fixture = root / 'bin' / name
    fixture.write_text("""#!/usr/bin/python3 -I
from pathlib import Path
import json, sys
with (Path.home().parent / 'argv').open('a') as f:
    print(json.dumps([Path(sys.argv[0]).name, *sys.argv[1:]]), file=f)
""")
    fixture.chmod(0o700)

for i in range(20):
    (root / f'data/applications/quartz-{i}.desktop').write_text(f"""[Desktop Entry]
Type=Application
Name=Quartz {i:02}
Exec={root}/bin/reader {i}
""")

(root / 'data/applications/reader.desktop').write_text(f"""[Desktop Entry]
Type=Application
Name=Fixture reader
Exec={root}/bin/reader %f
MimeType=text/plain;
""")
(root / 'config/mimeapps.list').write_text('[Default Applications]\ntext/plain=reader.desktop;\n')

for desktop, name, args in [
        ('studio', 'Clip Studio', 'reader studio'),
        ('org.a5os.Settings', 'Settings', 'a5os-settings'),
        ('org.a5os.Wallpaper', 'Wallpaper', 'a5os-settings wallpaper')]:
    (root / f'data/applications/{desktop}.desktop').write_text(f"""[Desktop Entry]
Type=Application
Name={name}
Exec={root}/bin/{args}
Keywords=Bluetooth;touchpad;notifications;print;
""")

# A slow search, reversed metadata and a stale file exercise identity checks.
files = [Path.home() / f'Invoice {n}.txt' for n in range(2)]
for path in files:
    path.write_text('fixture')
reports = [Path.home() / f'Team {i}' / 'Shared' / 'Quarterly report.txt' for i in range(10)]
for path in reports:
    path.parent.mkdir(parents=True)
    path.write_text('fixture')
shown = []
queries = []
continued = []
metadata = []
cache = []
bus = Gio.bus_get_sync(Gio.BusType.SESSION)
other = Gio.DBusConnection.new_for_address_sync(
    os.environ['DBUS_SESSION_BUS_ADDRESS'],
    Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION)
harbor = 'io.github.andershfranzen.Harbor'
manager = 'org.freedesktop.FileManager1'
node = Gio.DBusNodeInfo.new_for_xml("""<node>
<interface name="org.gnome.Shell.SearchProvider2">
<method name="GetInitialResultSet"><arg type="as"/><arg type="as" direction="out"/></method>
<method name="GetResultMetas"><arg type="as"/><arg type="aa{sv}" direction="out"/></method>
<method name="LaunchSearch"><arg type="as"/><arg type="u"/></method>
</interface>
<interface name="org.freedesktop.FileManager1">
<method name="ShowItems"><arg type="as"/><arg type="s"/></method>
</interface></node>""")


def called(_bus, _name, _path, _interface, method, args, reply):
    if method == 'GetInitialResultSet':
        terms = args.unpack()[0]
        queries.append(terms)
        cache[:] = files
        if terms in (['many', 'reports'], ['overlap']):
            cache[:] = reports
        elif terms == ['missing']:
            cache[:] = [Path.home() / 'Lost.txt']
        elif terms == ['empty']:
            cache.clear()
        uris = [p.as_uri() for p in cache]
        if terms == ['overlap']:
            # The second client replaces the last-query cache before Lumen
            # fetches metadata. It must still be safe to open the shown URI.
            other.call(harbor, _path, _interface, 'GetInitialResultSet',
                       GLib.Variant('(as)', (['other'],)), None, 0, 1000)
            other.flush_sync(None)
        if terms == ['offline']:
            reply.return_dbus_error('org.freedesktop.DBus.Error.ServiceUnknown', 'Fixture offline')
        elif terms == ['slow']:
            GLib.timeout_add(750, reply.return_value, GLib.Variant('(as)', (uris[:1],)))
        else:
            reply.return_value(GLib.Variant('(as)', (uris,)))
    elif method == 'GetResultMetas':
        metadata.append(args.unpack()[0])
        meta = [{'name': GLib.Variant('s', p.name), 'id': GLib.Variant('s', p.as_uri())}
                for p in reversed(cache) if p.is_file() and p.as_uri() in metadata[-1]]
        reply.return_value(GLib.Variant('(aa{sv})', (meta,)))
    elif method == 'LaunchSearch':
        continued.append(args.unpack()[0])
        reply.return_value(None)
    else:
        shown.append(args.unpack()[0])
        reply.return_value(None)


for name, suffix, iface in [(harbor, '/SearchProvider', node.interfaces[0]),
                            (manager, '', node.interfaces[1])]:
    bus.register_object('/' + name.replace('.', '/') + suffix, iface, called)
    Gio.bus_own_name_on_connection(bus, name, Gio.BusNameOwnerFlags.NONE, None, None)


def pump(seconds=.15):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        GLib.MainContext.default().iteration(False)
        time.sleep(.002)


def key(*keys):
    subprocess.run(['xdotool', 'key', '--delay', '30', *keys], check=True)
    pump()


def query(text):
    subprocess.run(['xdotool', 'key', 'ctrl+a', 'type', '--delay', '8', text], check=True)
    pump(.24)


def launch(text):
    subprocess.Popen([binary], env={**os.environ, 'PATH': str(root / 'bin'), 'XDG_DATA_DIRS': '/usr/share'})
    subprocess.run(['xdotool', 'search', '--onlyvisible', '--sync', '--name',
                    'App and Window Search', 'windowactivate', '--sync'], timeout=5, check=True)
    pump()
    query(text)


def start(text='', submit=False):
    # Send the real extension handoff to the already-running private service.
    def activate(name, parameter):
        bus.call_sync('io.github.lumen.Launcher', '/io/github/lumen/Launcher',
                      'org.freedesktop.Application', 'ActivateAction',
                      GLib.Variant('(sava{sv})', (name, [parameter], {})), None, 0, 3000, None)

    deadline = GLib.get_monotonic_time() + 2_000_000
    activate('toggle-start', GLib.Variant('(xa(ssssu))', (deadline, [])))
    subprocess.run(['xdotool', 'search', '--onlyvisible', '--sync', '--name',
                    'App and Window Search', 'windowactivate', '--sync'], timeout=5, check=True)
    activate('prefill', GLib.Variant('(xsb)', (deadline, text, submit)))
    pump()


def expect(*args):
    pump()
    assert record.exists() and record.read_text().splitlines() == [json.dumps(args)], args
    record.unlink()


def copied(value):
    values = []
    clipboard.read_text_async(None, lambda cb, result: values.append(cb.read_text_finish(result)))
    pump()
    assert values == [value], values


try:
    # Navigate beyond the rows bound for typing with no pause to load them.
    launch('zzzz')
    subprocess.run(['xdotool', 'key', '--delay', '2', 'ctrl+a', 'q',
                    'Page_Down', 'Page_Down', 'Return'], check=True)
    expect('reader', '12')
    print('Immediate Page Down into deferred results passed')

    # A query with the same leading results must reset selection after
    # navigation. A catalog change should keep the selected ID instead.
    launch('quar')
    key('Down', 'Down', 't', 'z', 'Return')
    expect('reader', '12')  # Most recent launch wins the tie.
    launch('quartz')
    key('Page_Down', 'Page_Down', 'Page_Down', 'Page_Down')
    extra = root / 'data/applications/quartz-extra.desktop'
    extra.write_text(f'''[Desktop Entry]
Type=Application
Name=Quartz 01a
Exec={root}/bin/reader extra
''')
    pump(.6)
    key('Return')
    expect('reader', '19')
    launch('quartz 01a')
    extra.unlink()
    pump(.6)
    key('Return')
    assert not record.exists(), 'Removed application activated'
    key('Escape', 'Escape')
    print('Refinement, refresh and removal with a selected result passed')
    launch('2+3')
    subprocess.run(['xdotool', 'getactivewindow', 'mousemove', '--window', '%1',
                    '170', '88', 'click', '1'], check=True)
    pump()
    copied('5')
    for text, expected in [('logout', ['gnome-session-quit', '--logout']),
                           ('>docker ps', ['ghostty', '--wait-after-command=true',
                                           '-e', '/bin/sh', '-c', 'docker ps'])]:
        launch(text)
        key('Return')
        # Put the pointer over the second row, where a growing window
        # previously selected the command without a deliberate choice.
        subprocess.run(['xdotool', 'getactivewindow', 'mousemove', '--window', '%1',
                        '200', '150'], check=True)
        pump()
        key('Return')  # Repeated Enter must cancel.
        assert not record.exists(), record.read_text()
        query(text)
        key('Return', 'Down', 'Escape')
        assert not record.exists(), record.read_text()
        query(text)
        key('Return', 'Down')
        assert not record.exists(), record.read_text()
        key('Return')
        expect(*expected)
    print('Logout and terminal review, cancellation and explicit submission passed')
    for text, flag in [('restart', '--reboot'), ('reboot', '--reboot'),
                       ('shutdown', '--power-off'), ('shut down', '--power-off'),
                       ('power off', '--power-off'), ('poweroff', '--power-off')]:
        launch(text)
        assert not record.exists()
        key('Return')
        expect('gnome-session-quit', flag)
    start('reboot', submit=True)
    assert not record.exists(), 'A Shell prefill alone must not end the session'
    key('Escape', 'Escape')
    start('restart')
    key('BackSpace', 'Return')
    assert not record.exists(), 'A partial restart must not be the default'
    key('Down', 'Return')
    expect('gnome-session-quit', '--reboot')
    start('shut')
    key('Return')
    assert not record.exists(), 'A partial shutdown must not be the default'
    # A click still chooses the visible row directly.
    subprocess.run(['xdotool', 'getactivewindow', 'mousemove', '--window', '%1',
                    '170', '88', 'click', '1'], check=True)
    expect('gnome-session-quit', '--power-off')
    start('power')
    key('Return')
    expect('a5os-settings', 'power')
    print('Exact power aliases, partial matches and early submission passed')
    for text, argv in [('bluetooth', ('a5os-settings', 'bluetooth')), ('vpn', ('a5os-settings', 'vpn')),
                       ('printers', ('a5os-settings', 'printers')), ('updates', ('a5os-settings', 'updates')),
                       ('wallpaper', ('a5os-settings', 'wallpaper'))]:
        launch(text)
        assert not record.exists(), record.read_text()
        key('Return')
        expect(*argv)
    for text, route in [('blu', 'bluetooth'), ('touchpad', 'hardware'),
                        ('notifications', 'notifications'), ('print', 'printers')]:
        launch(text)
        key('Return')
        expect('a5os-settings', route)
    start('setup')
    key('Return')
    query('wifi')
    key('Return')
    expect('a5os-settings', 'wifi')
    (root / 'data/applications/touch.desktop').write_text(f"""[Desktop Entry]
Type=Application
Name=Touchpad
Exec={root}/bin/reader exact
""")
    pump(.6)
    launch('touchpad')
    key('Return')
    expect('reader', 'exact')
    launch('check for updates')
    key('Return')
    expect('a5os-settings', 'updates')
    print('Settings and updater argument checks passed')
    # Start has its own hierarchy. Exact section labels win over Settings
    # aliases, while direct matches also find the actions inside a section.
    start('system')
    key('Return', 'Down', 'Down', 'Return')
    expect('gnome-session-quit', '--reboot')
    start('system')
    key('Return', 'Down', 'Down', 'Down', 'Return')
    expect('gnome-session-quit', '--power-off')
    start('system')
    key('Return')
    query('shut')
    key('Return')
    assert not record.exists(), 'Filtering System must not arm a partial shutdown'
    query('power off')
    key('Return')
    expect('gnome-session-quit', '--power-off')
    start()
    key('Down', 'Down', 'Down', 'Right', 'Down', 'Left', 'Right', 'Down', 'Return')
    expect('a5snap', 'region')
    start('toggle')
    key('Return')
    banners = Gio.Settings.new('org.gnome.desktop.notifications')
    before = banners.get_boolean('show-banners')
    key('Return')
    assert banners.get_boolean('show-banners') != before
    key('Return')
    assert banners.get_boolean('show-banners') == before
    key('BackSpace', 'Down', 'Return')
    query('wall')
    key('Return')
    expect('a5os-settings', 'wallpaper')
    start('update')
    key('Return', 'Down', 'Return')
    expect('a5os-software', '--mode=updates')
    for text, args in [('install', ('a5os-software', '--mode=overview')),
                       ('remove', ('a5os-software', '--mode=installed')),
                       ('app updates', ('a5os-software', '--mode=updates')),
                       ('update history', ('a5os-software', '--mode=updated')),
                       ('capture and edit', ('a5snap', 'smart', '--edit')),
                       ('default apps', ('a5os-settings', 'applications'))]:
        start(text)
        assert not record.exists()
        key('Return')
        expect(*args)
    start('about')
    key('Return', 'Return')
    expect('a5os-settings', 'about')
    start()
    key('Down', 'Down', 'Escape')
    start()
    key('Return')  # Apps still lets you type a name immediately.
    query('quartz 03')
    key('Return')
    expect('reader', '3')
    start()
    key('Escape')
    launch('system')  # Direct launch uses the very same menu and search.
    key('Return', 'Down', 'Return', 'Escape')
    assert not record.exists(), 'Escape must cancel the logout review'
    key('Down', 'Return', 'Down', 'Return')
    expect('gnome-session-quit', '--logout')
    launch('system settings')
    key('Return')
    expect('a5os-settings', 'system')
    print('Start navigation, toggles, filtered apps, action routes and confirmation passed')
    launch('42 * 19')
    key('Return')
    copied('798')
    launch('1920px to rem')
    key('Tab', 'Return')
    copied('1920px to rem = 120 rem')
    launch('clip')
    clipboard.set('Manually saved studio')
    pump()
    key('Return')  # Enter saved text mode, with no clipboard read.
    key('Return')  # Save clipboard text once.
    clipboard.set('Never imported')
    pump()
    query('clip:never')
    key('Return')
    copied('Never imported')
    query('clip studio')
    key('Return')
    expect('reader', 'studio')
    copied('Never imported')
    launch('clip:manually')
    key('Return')
    copied('Manually saved studio')
    launch('clip:')
    key('Down', 'Down', 'Return')  # Clear all
    clipboard.set('Unchanged')
    query('clip:manually')
    key('Return')
    copied('Unchanged')
    print('Explicit saved text mode, app name collision, manual save and clear passed')
    query('clip:')
    clipboard.set_content(Gdk.ContentProvider.new_union([
        Gdk.ContentProvider.new_for_bytes('text/plain', GLib.Bytes.new(b'private fixture')),
        Gdk.ContentProvider.new_for_bytes('application/x-kde-passwordmanagerhint',
                                          GLib.Bytes.new(b'secret'))]))
    pump()
    key('Return')
    clipboard.set('Unchanged')
    query('clip:private')
    key('Return')
    copied('Unchanged')
    print('Marked private clipboard content excluded')
    query('/slow')
    key('Return')
    assert not record.exists() and not continued
    query('/invoice')
    key('Down')
    pump(.5)
    key('Tab', 'Return')
    assert shown == [[files[1].as_uri()]], shown
    assert queries == [['slow'], ['invoice']], queries
    launch('/many reports')
    assert metadata[-1] == [p.as_uri() for p in reports[:6]], metadata
    key('Page_Down', 'Return')
    assert continued == [['many', 'reports']], continued
    launch('/overlap')
    pump(.25)
    assert queries[-2:] == [['overlap'], ['other']] and cache == files
    key('Down', 'Return')
    expect('reader', str(reports[1]))
    launch('/missing')
    key('Return')
    assert not record.exists() and len(continued) == 1
    key('Down', 'Return')
    assert continued[-1] == ['missing']
    launch('zzzzxyz')
    key('Return')
    assert queries[-1] == ['missing'] and not record.exists()
    key('Down', 'Down', 'Return')
    expect('a5os-software', '--search=zzzzxyz')
    launch('zzzzxyz')
    key('Down', 'Return')
    pump(.3)
    assert queries[-1] == ['zzzzxyz']
    query('/empty')
    key('Return')
    assert not record.exists() and len(continued) == 2
    key('Escape', 'Escape')
    print('File continuation, overlapping clients, stale metadata and deliberate fallbacks passed')
    launch('/invoice')
    files[0].unlink()
    key('Return')
    assert not record.exists(), record.read_text()
    key('Down', 'Return')
    expect('reader', str(files[1]))
    print('Stale replies, Show in Files, missing file and default open passed')
    launch('/offline')
    key('Return')
    assert not record.exists()
    query('clip:')
    clipboard.set('Only this process')
    pump()
    key('Return')
    subprocess.run([binary, 'quit'], check=True)
    pump(.3)
    clipboard.set('New process')
    launch('clip:only')
    key('Return')
    copied('New process')
    query('2*20')
    key('Return')
    copied('40')
    print('Provider failure recovery and disposal on quit passed')
finally:
    subprocess.run([binary, 'quit'], check=True)
