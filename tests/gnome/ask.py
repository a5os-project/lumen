"""Ask against the real Shell bridge and the real broker. Run through ask.sh."""
import faulthandler
import json
from pathlib import Path
import subprocess
import time

import gi
gi.require_version('Gtk', '4.0')
from gi.repository import Gio, GLib, Gtk

from keys import Keys
from stock import until
from windows import make_window, wait_for

ask = Path('/tmp/ask')
DOWN = 0xff54


def noted(kind):
    path = ask / 'mock' / kind
    return [json.loads(line) for line in path.read_text().splitlines()] if path.exists() else []


def reply(*steps):
    plan = {'reply': 'This switches the window.', 'longer': False, 'steps': steps}
    lines = [json.loads(line) for line in (ask / 'stream').read_text().splitlines()]
    lines[1]['message']['content'][0]['input'] = plan
    lines[-1]['structured_output'] = plan
    (ask / 'mock/reply').write_text(''.join(json.dumps(line) + '\n' for line in lines))


def pump(seconds):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        GLib.MainContext.default().iteration(False)
        time.sleep(.005)


def seconds_shown():
    return subprocess.check_output(['gsettings', 'get', 'org.gnome.desktop.interface',
                                    'clock-show-seconds'], text=True).strip() == 'true'


def test(keys, log):
    keys.bus.call_sync('org.freedesktop.DBus', '/org/freedesktop/DBus', 'org.freedesktop.DBus',
                       'UpdateActivationEnvironment',
                       GLib.Variant('(a{ss})', ({'ASK_UNITS': str(ask / 'units'),
                                                 'GIO_USE_NETWORK_MONITOR': 'base'},)),
                       None, 0, 3000, None)
    until(log, 'ready')
    keys.tap(keys.ESC)
    until(log, 'hidden')
    app = Gtk.Application(application_id='io.github.lumen.Paperclip')
    app.register(None)
    birch = make_window(app, 'Birch notes')
    maple = make_window(app, 'Maple')
    reply({'action': 'settings.set', 'arguments': {'key': 'clock.seconds', 'value': True}},
          {'action': 'windows.focus', 'arguments': {'window': 'birch'}})

    # Start appears only after Enter, so Shell holds everything typed.
    # The text is longer than its field used to allow.
    binary = Path.home() / '.local/bin/lumen'
    binary.rename(binary.with_suffix('.real'))
    typed = ask / 'mock/typed'
    binary.write_text(f'#!/bin/sh\nuntil [ -e {typed} ]; do sleep .02; done\nexec "$0.real" "$@"\n')
    binary.chmod(0o700)
    request = 'show seconds and switch to birch ' + 'please ' * 40
    keys.tap(keys.SUPER)
    keys.type('?' + request.strip())
    keys.tap(keys.ENTER)
    submitted = GLib.get_monotonic_time()
    typed.touch()
    shown, _ = until(log, 'lumen')
    assert submitted < shown, 'Start appeared before Enter'
    pump(1.2)
    assert not noted('sandbox') and not noted('input'), 'An Enter from before Start appeared sent the request'
    assert 'unfocused' not in log.read()
    print('A forwarded Enter sent nothing', flush=True)

    keys.tap(keys.ENTER)
    wait_for(lambda: noted('input'), 'Enter did not send')
    sent = json.loads(noted('input')[0])
    assert sent == {'request': request.strip(), 'attachments': []}, sent
    pump(1.5)
    assert not seconds_shown() and maple.is_active() is False
    print('Shell confirmed the focused launcher and the whole request arrived', flush=True)

    keys.tap(DOWN)
    pump(.2)
    keys.tap(keys.ENTER)
    until(log, 'unfocused')
    wait_for(birch.is_active, 'The approved step did not switch the window')
    wait_for(seconds_shown, 'The approved setting did not change')
    print('The real broker ran the approved plan and Start stepped aside', flush=True)

    # The same bus name without a focused window is not enough.
    owner = keys.bus.call_sync('org.freedesktop.DBus', '/org/freedesktop/DBus',
                               'org.freedesktop.DBus', 'GetNameOwner',
                               GLib.Variant('(s)', ('io.github.lumen.Launcher',)),
                               None, 0, 3000, None).unpack()[0]
    for sender in [owner, keys.bus.get_unique_name()]:
        assert not keys.bus.call_sync('org.gnome.Shell', '/io/github/lumen/Windows',
                                      'io.github.lumen.Windows', 'IsFocused',
                                      GLib.Variant('(s)', (sender,)), None, 0, 3000, None).unpack()[0]
    try:
        keys.bus.call_sync('org.a5os.Actions', '/org/a5os/Actions', 'org.a5os.Actions', 'RunReviewed',
                           GLib.Variant('(ss)', ('test', json.dumps([
                               {'action': 'settings.set', 'arguments': {
                                   'key': 'clock.seconds', 'value': False}}]))), None, 0, 5000, None)
    except GLib.Error as error:
        assert 'NoApproval' in Gio.DBusError.get_remote_error(error), error.message
    else:
        raise AssertionError('Another program ran a plan')
    assert seconds_shown()
    print('The broker refused a plan from another program', flush=True)


if __name__ == '__main__':
    # Say where it hangs, before the session is stopped.
    faulthandler.dump_traceback_later(50, exit=True)
    keyboard = Keys()
    try:
        with (Path.home() / 'shell.log').open() as stream:
            test(keyboard, stream)
    finally:
        keyboard.stop()
    shell = (Path.home() / 'shell.log').read_text()
    assert 'JS ERROR' not in shell, shell[-3000:]
