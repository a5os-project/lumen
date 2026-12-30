"""GNOME session action checks with recording-only backends in a private session."""
from pathlib import Path
import os
import subprocess
import time

from gi.repository import Gio, GLib

from keys import Keys
from selector import type_ahead
from stock import until


def pump(seconds=.25):
    context = GLib.MainContext.default()
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        while context.pending():
            context.iteration(False)
        time.sleep(.005)


def test(keys, log):
    manager = 'org.gnome.SessionManager'
    path = '/org/gnome/SessionManager'
    bus = keys.bus
    records = []
    reject = False

    def request(_bus, _name, _path, _interface, method, args, reply):
        records.append((method, args.unpack()))
        if reject:
            reply.return_dbus_error('org.gnome.SessionManager.NotAllowed', 'Test denial')
        else:
            reply.return_value(None)

    interface = Gio.DBusNodeInfo.new_for_xml("""<node>
      <interface name="org.gnome.SessionManager">
        <method name="Shutdown"/><method name="Suspend"/><method name="Reboot"/>
        <method name="Logout"><arg type="u" direction="in"/></method>
      </interface>
    </node>""")
    bus.register_object(path, interface.interfaces[0], request)
    assert bus.call_sync('org.freedesktop.DBus', '/org/freedesktop/DBus', 'org.freedesktop.DBus',
                         'RequestName', GLib.Variant('(su)', (manager, 4)), None, 0,
                         3000, None).unpack() == (1,)

    def call(method, args=None):
        return bus.call_sync('org.gnome.Shell', '/io/github/lumen/Windows',
                             'io.github.lumen.Windows', method, args, None,
                             0, 3000, None).unpack()[0]

    def lock(key, value):
        subprocess.run(['gsettings', 'set', 'org.gnome.desktop.lockdown', key,
                        'true' if value else 'false'], check=True)
        pump()

    def search(text):
        log.read()
        keys.tap(keys.SUPER)
        until(log, 'lumen')
        type_ahead(keys, text)
        pump()

    def submit(*presses):
        for key in presses:
            keys.tap(key)
            pump(.10)
        pump()

    until(log, 'ready')
    keys.tap(keys.ESC)
    until(log, 'hidden')
    search('restart')
    assert set(call('SessionActions')) == {
        'lock-screen', 'logout', 'restart', 'power-off', 'suspend', 'switch-user'}
    # An unrelated bus client has neither launch nor usage privileges.
    assert not call('RequestSessionAction', GLib.Variant('(s)', ('restart',)))
    assert not call('Frequent')
    assert records == []
    # The broker asks about whoever sent it a plan, never about itself.
    owner = bus.call_sync('org.freedesktop.DBus', '/org/freedesktop/DBus', 'org.freedesktop.DBus',
                          'GetNameOwner', GLib.Variant('(s)', ('io.github.lumen.Launcher',)),
                          None, 0, 3000, None).unpack()[0]

    def focused(sender):
        return call('IsFocused', GLib.Variant('(s)', (sender,)))

    assert focused(owner)
    for sender in [bus.get_unique_name(), 'io.github.lumen.Launcher', 'org.gnome.Shell', '']:
        assert not focused(sender), sender
    reject = True
    submit(keys.ENTER)
    assert records == [('Reboot', ())]
    assert ' unfocused' not in log.read(), 'The launcher hid after refusal'
    reject = False
    submit(keys.ENTER)
    until(log, 'unfocused')
    assert not focused(owner), 'A hidden launcher still counts as focused'
    assert records.pop() == ('Reboot', ())
    records.clear()
    search('shutdown')
    submit(keys.ENTER)
    until(log, 'unfocused')
    assert records == [('Shutdown', ())]
    records.clear()
    print('Restart and shutdown, rejected request, retry and caller checks passed.')

    down = 0xff54
    for query, expected in [('logout', ('Logout', (0,))), ('sleep', ('Suspend', ()))]:
        search(query)
        submit(keys.ENTER, keys.ENTER)
        assert not records, 'Repeated Enter must cancel the review'
        submit(keys.ENTER, down, keys.ENTER)
        until(log, 'unfocused')
        assert records == [expected], records
        records.clear()
    search('logout')
    submit(keys.ENTER, down)
    lock('disable-log-out', True)
    assert 'logout' not in call('SessionActions')
    submit(keys.ENTER)
    assert not records and ' unfocused' not in log.read()
    submit(keys.ESC, keys.ESC)
    until(log, 'unfocused')
    print('Suspend and logout confirm on Cancel. A policy change invalidates a pending review.')

    search('switch user')
    lock('disable-user-switching', True)
    assert 'switch-user' not in call('SessionActions')
    submit(keys.ENTER)
    assert ' unfocused' not in log.read()
    lock('disable-user-switching', False)
    assert 'switch-user' in call('SessionActions')
    submit(keys.ENTER)
    until(log, 'unfocused')
    assert 'POWER request switch-user' in Path(log.name).read_text()
    assert not records
    print('Switch User followed live availability and only the recorded action ran.')


if __name__ == '__main__':
    assert os.environ['GSETTINGS_BACKEND'] == 'keyfile'
    staged = Path(os.environ['XDG_DATA_HOME']) / 'gnome-shell/extensions/lumen@local'
    assert "import * as SystemActions from './recording.js'" in (staged / 'extension.js').read_text()
    keyboard = Keys()
    try:
        with (Path.home() / 'shell.log').open() as stream:
            test(keyboard, stream)
    finally:
        keyboard.stop()
