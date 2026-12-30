"""Check on-demand startup and real idle expiry in the private Wayland session."""
from pathlib import Path
import subprocess
import time

from gi.repository import Gio, GLib

from keys import Keys
from launch import wait_for_proof
from selector import type_ahead
from stock import until


def running(bus):
    return bus.call_sync(
        'org.freedesktop.DBus', '/org/freedesktop/DBus', 'org.freedesktop.DBus',
        'NameHasOwner', GLib.Variant('(s)', ('io.github.lumen.Launcher',)),
        None, 0, 3000, None).unpack()[0]


def launch(keys, log):
    start = GLib.get_monotonic_time()
    keys.tap(keys.SUPER)
    type_ahead(keys, 'smoke')
    keys.tap(keys.ENTER)
    wait_for_proof()
    frame, _ = until(log, 'lumen')
    until(log, 'unfocused')
    print(f'Cold launch accepted immediate input, GTK frame at {(frame - start) / 1000:.1f} ms',
          flush=True)


def release_clipboard(keys, log):
    keys.tap(keys.SUPER)
    until(log, 'lumen')
    type_ahead(keys, '45-3')
    keys.tap(keys.ENTER)
    until(log, 'unfocused')
    time.sleep(123)
    assert running(keys.bus), 'Lumen exited while it still owned the clipboard'
    assert subprocess.check_output(['wl-paste', '--no-newline'], timeout=5) == b'42'
    subprocess.run(['wl-copy', 'replacement'], timeout=5, check=True)
    assert subprocess.check_output(['wl-paste', '--no-newline'], timeout=5) == b'replacement'
    time.sleep(3)
    assert running(keys.bus), 'Clipboard replacement skipped the warm period'
    time.sleep(121)
    assert not running(keys.bus), 'Lumen did not exit after losing clipboard ownership'
    print('Clipboard ownership protected the result and losing it rearmed idle expiry')


if __name__ == '__main__':
    keyboard = Keys()
    try:
        with (Path.home() / 'shell.log').open() as stream:
            until(stream, 'ready')
            keyboard.tap(keyboard.ESC)
            until(stream, 'hidden')
            assert not running(keyboard.bus), 'Lumen started at login'
            launch(keyboard, stream)
            time.sleep(2)
            assert running(keyboard.bus), 'Lumen did not stay warm'
            time.sleep(122)
            assert not running(keyboard.bus), 'Hidden launcher did not exit'
            launch(keyboard, stream)
            release_clipboard(keyboard, stream)
    finally:
        keyboard.stop()
