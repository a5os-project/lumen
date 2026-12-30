"""Activate real GTK windows on different workspaces in a private Wayland session."""
from pathlib import Path
import subprocess
import time

import gi
gi.require_version('Gtk', '4.0')
from gi.repository import Gio, GLib, Gtk

from keys import Keys
from selector import type_ahead
from stock import until


def wait_for(predicate, message):
    # The test process itself owns the fixture windows. Dispatch Wayland
    # events before checking the actual focus reported by the GTK client.
    # A busy machine can take more than four seconds to focus the first window.
    context = GLib.MainContext.default()
    end = time.monotonic() + 15
    while time.monotonic() < end:
        while context.pending() and time.monotonic() < end:
            context.iteration(False)
        if predicate():
            return
        time.sleep(.005)
    raise AssertionError(message)


def make_window(app, title):
    window = Gtk.ApplicationWindow(application=app, title=title)
    window.set_default_size(360, 270)
    window.present()
    wait_for(window.is_active, f'{title} did not receive initial focus')
    return window


def switched(log, workspace):
    _, observed = until(log, 'workspace')
    assert observed == [workspace], (observed, workspace)
    time.sleep(.4)  # Let the workspace transition finish.


def move_to(keys, log, workspace):
    keys.send(keys.SUPER, True)
    keys.tap(ord(workspace))
    keys.send(keys.SUPER, False)
    switched(log, workspace)


def search(keys, log, text):
    keys.tap(keys.SUPER)
    until(log, 'lumen')
    type_ahead(keys, text)


def open_pinned(keys, log):
    search(keys, log, '')
    until(log, 'menu-full')
    keys.tap(keys.ENTER)  # Apps
    until(log, 'panel')
    keys.tap(0xff54)  # Down to Pinned
    keys.tap(keys.ENTER)
    until(log, 'panel')


def new_window(keys, log, text, marker, restart=None):
    if restart:
        # Force the shell's temporary entry to handle Shift+Enter before
        # the new GTK process has a Wayland surface.
        subprocess.run([restart, 'quit'], check=True)
        time.sleep(.2)
        keys.tap(keys.SUPER)
        keys.type(text)
    elif text:
        search(keys, log, text)
    else:
        open_pinned(keys, log)
    keys.send(0xffe1, True)  # Shift_L
    keys.tap(keys.ENTER)
    keys.send(0xffe1, False)
    if restart:
        submitted = GLib.get_monotonic_time()
        focused, _ = until(log, 'lumen')
        assert submitted < focused, 'Shift+Enter missed the shell handoff'
    until(log, 'unfocused')
    wait_for(marker.exists, f'Shift+Enter did not invoke {marker.name}')
    marker.unlink()


def check_windows(keys, log, binary, app=None):
    keys.tap(keys.ESC)
    time.sleep(.5)
    if app is None:
        app = Gtk.Application(application_id='io.github.lumen.Paperclip')
        app.register(None)
    maple = make_window(app, 'Maple')
    # All Apps shows application rows even when a window is already open.
    # A second launch can exit without restoring a minimized single-instance app.
    maple.minimize()
    wait_for(lambda: not maple.is_active(), 'Maple did not minimize')
    search(keys, log, '')
    until(log, 'menu-full')
    keys.send(0xffe3, True)  # Control_L
    keys.tap(ord('1'))
    keys.send(0xffe3, False)
    until(log, 'panel')
    type_ahead(keys, 'paperclip')
    keys.tap(keys.ENTER)
    until(log, 'unfocused')
    ordinary = Path.home() / 'ordinary'
    wait_for(lambda: maple.is_active() or ordinary.exists(), 'All Apps did not respond')
    assert maple.is_active() and not ordinary.exists(), 'All Apps relaunched minimized Paperclip'
    print('All Apps restored the minimized window without a second launch')

    move_to(keys, log, '4')
    birch = make_window(app, 'Birch — Chromium')
    move_to(keys, log, '5')
    wait_for(lambda: not birch.is_active(), 'Birch remained focused on workspace 5')

    # Start stays centered even with windows on other workspaces. Replacing
    # the menu with search results must leave the field under the pointer.
    search(keys, log, '')
    _, home = until(log, 'panel')
    assert int(home[2]) == 388 and 570 < int(home[3]) < 610, home
    keys.tap(ord('@'))
    _, results = until(log, 'panel')
    assert results[:3] == home[:3] and 100 < int(results[3]) < int(home[3]), (home, results)
    keys.tap(0xff08)
    _, cleared = until(log, 'panel')
    assert cleared == home, (cleared, home)
    # Clearing a window search leaves Apps selected. Shift+Enter must
    # never reach a hidden window or a favorite from the catalog.
    keys.send(0xffe1, True)
    keys.tap(keys.ENTER)
    keys.send(0xffe1, False)
    time.sleep(.15)
    assert not (Path.home() / 'new-window').exists(), 'Hidden window activated on Start'
    assert 'unfocused' not in log.read()
    type_ahead(keys, '@nonexistent')
    # '@' itself may have painted the previous set of windows first.
    while int(until(log, 'panel')[1][3]) >= int(results[3]):
        pass
    keys.send(0xffe1, True)  # Shift_L
    keys.tap(keys.ENTER)
    keys.send(0xffe1, False)
    time.sleep(.15)
    assert not (Path.home() / 'new-window').exists(), 'Hidden window activated'

    keys.tap(keys.ESC)
    assert until(log, 'panel')[1] == home
    keys.tap(ord('m'))
    until(log, 'panel')
    keys.tap(keys.ESC)
    _, cleared = until(log, 'panel')
    assert cleared == home, (cleared, home)
    keys.tap(keys.ESC)
    until(log, 'unfocused')
    print('Super opened Start. Typing filtered in place and clearing restored the menu.')

    assert Gio.Settings.new('org.gnome.shell').get_strv('favorite-apps') == [
        'io.github.lumen.Paperclip.desktop']
    new_window(keys, log, '', Path.home() / 'new-window')
    open_pinned(keys, log)
    keys.tap(keys.ENTER)  # First favorite
    switched(log, '4')
    wait_for(birch.is_active, 'The pin did not return to its existing window')
    move_to(keys, log, '5')
    search(keys, log, 'paperclip')
    keys.tap(keys.ENTER)
    switched(log, '4')
    wait_for(birch.is_active, 'App search did not activate its most recent window')
    print('App search returned to the most recent window on workspace 4')

    search(keys, log, '@1 paperclip')
    keys.tap(keys.ENTER)
    switched(log, '1')
    wait_for(maple.is_active, 'Workspace search selected the more recent sibling')
    search(keys, log, '@4')
    keys.tap(keys.ENTER)
    switched(log, '4')
    wait_for(birch.is_active, 'Workspace browse did not switch back to Birch')
    print('Workspace filter and browse switched between windows of the same app')

    birch.minimize()
    wait_for(lambda: not birch.is_active(), 'Birch did not minimize')
    search(keys, log, 'maple')
    keys.tap(keys.ENTER)
    switched(log, '1')
    wait_for(maple.is_active, 'Title search did not activate Maple')
    print('Title search switched to a different window of the same app')

    search(keys, log, '@smoke')
    keys.tap(keys.ENTER)
    time.sleep(.2)
    assert not (Path.home() / 'launched').exists(), '@ matched an unopened application'
    keys.tap(keys.ESC)
    type_ahead(keys, '@chromium')
    keys.tap(keys.ENTER)
    switched(log, '4')
    wait_for(birch.is_active, 'Window-only search did not activate Birch')
    print('Window-only search excluded app launches and restored minimized Birch')

    new_window(keys, log, 'paperclip', Path.home() / 'new-window')
    new_window(keys, log, 'smoke', Path.home() / 'launched')
    print('Shift+Enter used the new-window action and the ordinary app fallback')
    new_window(keys, log, 'paperclip', Path.home() / 'new-window', restart=binary)
    print('Shift+Enter during cold startup reached the new-window action')

    # Close the selected MRU window after the snapshot. Its sibling and the
    # desktop entry both remain valid, but neither should be activated.
    search(keys, log, 'paperclip')
    display = birch.get_display()
    birch.destroy()
    display.sync()  # Flush the Wayland destroy request before sending Enter.
    keys.tap(keys.ENTER)
    time.sleep(.4)
    events = log.read()
    assert 'unfocused' not in events and 'workspace' not in events, events
    for name in ('ordinary', 'new-window', 'launched'):
        assert not (Path.home() / name).exists(), f'Unexpected desktop launch: {name}'
    keys.tap(keys.ESC)
    keys.tap(keys.ESC)
    until(log, 'unfocused')
    maple.destroy()
    print('Closing the selected window kept Lumen open without launching anything')


if __name__ == '__main__':
    keyboard = Keys()
    try:
        with (Path.home() / 'shell.log').open() as stream:
            until(stream, 'ready')
            check_windows(keyboard, stream, Path.home() / '.local/bin/lumen')
    finally:
        keyboard.stop()
