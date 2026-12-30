"""Check the real extension, native launcher and D-Bus service on GNOME Wayland."""
from pathlib import Path
import os
import argparse
import subprocess
import time

from keys import Keys
from launch import wait_for_proof
from stock import until


def type_ahead(keys, text):
    # Exercise typing across the focus change with a 5 ms inter-key interval.
    # This still exceeds 2,000 words per minute. Give Mutter distinct event times.
    for char in text:
        keys.tap(ord(char))
        time.sleep(.005)


def check_handoff(keys, log):
    """Distinguish both the desktop ID and the selected desktop action."""
    home = Path.home()
    binary = home / '.local/bin/lumen'
    real = binary.with_suffix('.real')
    apps = Path(os.environ['XDG_DATA_HOME']) / 'applications'
    entries = []
    markers = []
    for label, name in [('first', 'Needle'), ('second', 'Needle Zebra')]:
        desktop = apps / f'{label}.desktop'
        desktop.write_text(f"""[Desktop Entry]
Type=Application
Name={name}
Exec=/usr/bin/touch "{home}/{label}-open"
Actions=new-window;
StartupNotify=false

[Desktop Action new-window]
Name=New Window
Exec=/usr/bin/touch "{home}/{label}-new"
""")
        entries.append(desktop)
        markers.extend([f'{label}-open', f'{label}-new'])
    time.sleep(.6)

    def cold_start():
        subprocess.run([real, 'quit'], check=True)
        time.sleep(.2)
        (home / 'starting').unlink(missing_ok=True)

    def wait_for(pred):
        deadline = time.monotonic() + 4
        while not pred():
            assert time.monotonic() < deadline, 'Missing activation marker'
            time.sleep(.01)

    def extension(command):
        subprocess.run(['gnome-extensions', command, 'lumen@local'], check=True)
        time.sleep(.2)

    binary.rename(real)
    binary.write_text('#!/bin/sh\ntouch "$HOME/starting"\nsleep .4\nexec "$0.real" "$@"\n')
    binary.chmod(0o700)
    try:
        down, tab = 0xff54, 0xff09
        for when, moves, expected in [
                ('before', [down], 'second-open'),
                ('before', [tab], 'first-new'),
                ('during', [down, tab], 'second-new'),
                ('after', [down, tab], 'second-new'),
                ('edit', [down], 'first-open'),
                ('clear', [tab], 'first-open')]:
            if when != 'after':
                cold_start()
            log.read()
            keys.tap(keys.SUPER)
            if when == 'after':
                until(log, 'lumen')
            type_ahead(keys, 'needl' if when == 'edit' else 'needle')
            for key in moves:
                keys.tap(key)
            if when == 'during':
                until(log, 'lumen')
            elif when == 'edit':
                keys.tap(ord('e'))
            elif when == 'clear':
                keys.tap(keys.ESC)
                type_ahead(keys, 'needle')
            keys.tap(keys.ENTER)
            wait_for(lambda: any((home / marker).exists() for marker in markers))
            found = [marker for marker in markers if (home / marker).exists()]
            assert found == [expected], (when, moves, found, expected)
            (home / expected).unlink()
            time.sleep(.2)
        print('Down and Tab retained the selected app and action across focus transfer. Edits cleared both.')

        # A new match arrives ahead of the selected app after the handoff.
        # The alternate action must stay attached to the original desktop ID.
        cold_start()
        log.read()
        keys.tap(keys.SUPER)
        type_ahead(keys, 'needle')
        keys.tap(down)
        keys.tap(tab)
        until(log, 'lumen')
        time.sleep(.15)
        inserted = apps / 'inserted.desktop'
        inserted.write_text(entries[0].read_text().replace('Name=Needle', 'Name=Needle Alpha'))
        entries.append(inserted)
        time.sleep(.6)
        keys.tap(keys.ENTER)
        wait_for(lambda: any((home / marker).exists() for marker in markers))
        found = [marker for marker in markers if (home / marker).exists()]
        assert found == ['second-new'], found
        (home / 'second-new').unlink()
        time.sleep(.2)
        print('Live catalog insertion preserved the early selection and alternate action.')

        # A visible, Shell-owned opening closes on disable.
        log.read()
        keys.tap(keys.SUPER)
        until(log, 'lumen')
        extension('disable')
        until(log, 'unfocused')
        extension('enable')
        # D-Bus service startup can still be in progress when disabled.
        cold_start()
        log.read()
        keys.tap(keys.SUPER)
        wait_for((home / 'starting').exists)
        extension('disable')
        time.sleep(.8)
        events = log.read()
        assert ' menu-full' not in events, events
        extension('enable')
        # A direct GTK launch belongs to the user, irrespective of the extension.
        subprocess.Popen([real])
        until(log, 'lumen')
        extension('disable')
        assert ' unfocused' not in log.read()
        keys.tap(keys.ESC)
        until(log, 'unfocused')
        extension('enable')
        print('Disable closed visible and delayed Shell requests and left a standalone window alone.')
    finally:
        real.replace(binary)
        for entry in entries:
            entry.unlink()


def test(keys, log, stress):
    until(log, 'ready')
    keys.tap(keys.ESC)
    until(log, 'hidden')
    # Force typing and Enter to race GTK focus, including on the very first map.
    delays = (0, .003, .006, .010, .012, .014, .016, .018, .020, .022, .024, .030, .050)
    for delay in delays * (12 if stress else 1):
        print(f'Launch with {delay*1000:.0f} ms delay', flush=True)
        keys.tap(keys.SUPER)
        time.sleep(delay)
        type_ahead(keys, 'smoke')
        keys.tap(keys.ENTER)
        wait_for_proof()
        time.sleep(.08 if stress else .25)
    assert 'standalone-entry' not in log.read(), 'Shell painted the search bar before Start'
    keys.tap(keys.SUPER)
    until(log, 'fade-in')
    until(log, 'menu-full')
    keys.tap(keys.SUPER)
    until(log, 'fade-out')
    until(log, 'menu-gone')
    animations = ['gsettings', 'set', 'org.gnome.desktop.interface', 'enable-animations']
    subprocess.run([*animations, 'false'], check=True)
    time.sleep(.3)
    start = log.tell()
    keys.tap(keys.SUPER)
    until(log, 'lumen')
    keys.tap(keys.ESC)
    until(log, 'menu-gone')
    log.seek(start)
    events = log.read()
    assert 'menu-full' in events and 'fade-' not in events, events
    subprocess.run([*animations, 'true'], check=True)
    time.sleep(.3)
    log.read()
    print('Menu fades follow the desktop animation preference')
    keys.tap(keys.SUPER)
    until(log, 'lumen')
    type_ahead(keys, 'zzzzxyz')
    keys.tap(keys.ENTER)
    keys.tap(keys.ESC)
    type_ahead(keys, 'smoke')
    keys.tap(keys.ENTER)
    wait_for_proof()
    until(log, 'unfocused')
    print('No-match, Escape and retry passed')
    keys.tap(keys.SUPER)
    until(log, 'lumen')
    keys.tap(keys.ESC)
    until(log, 'unfocused')
    # Add and remove an app while the service is already running. A
    # successful second hit also tests GTK keyboard selection and scrolling.
    apps = Path(os.environ['XDG_DATA_HOME']) / 'applications'
    added = apps / 'lumen-extra.desktop'
    added.write_text((apps / 'lumen-proof.desktop').read_text()
                     .replace('Lumen Smoke Probe', 'Lumen Smoke Zebra')
                     .replace('/launched', '/second'))
    time.sleep(.6)
    keys.tap(keys.SUPER)
    until(log, 'lumen')
    type_ahead(keys, 'smoke')
    keys.tap(0xff54)  # Down
    keys.tap(keys.ENTER)
    until(log, 'unfocused')
    time.sleep(.2)
    assert (Path.home() / 'second').exists(), 'Down did not launch the second result'
    (Path.home() / 'second').unlink()
    added.unlink()
    time.sleep(.6)
    keys.tap(keys.SUPER)
    until(log, 'lumen')
    type_ahead(keys, 'zebra')
    keys.tap(keys.ENTER)
    time.sleep(.2)
    keys.tap(keys.ESC)
    keys.tap(keys.ESC)
    until(log, 'unfocused')
    assert not (Path.home() / 'second').exists()
    print('Live catalog refresh and arrow-key selection passed')

    # An existing Wayland client should regain keyboard focus on dismissal.
    with subprocess.Popen(['zenity', '--question', '--text=Focus check']) as previous:
        try:
            time.sleep(.9)
            assert previous.poll() is None
            keys.tap(keys.SUPER)
            until(log, 'lumen')
            keys.tap(keys.ESC)
            until(log, 'unfocused')
            time.sleep(.2)
            keys.tap(keys.ESC)
            previous.wait(timeout=3)
            print('Escape restored focus to the previous client')
        finally:
            if previous.poll() is None:
                previous.terminate()

    check_handoff(keys, log)
    check_shortcuts(keys, log)
    binary = Path.home() / '.local/bin/lumen'
    binary.rename(binary.with_suffix('.offline'))
    subprocess.run([binary.with_suffix('.offline'), 'quit'], check=True)
    time.sleep(.3)
    keys.tap(keys.SUPER)
    until(log, 'shown')
    print('Missing executable falls back to stock')


def check_shortcuts(keys, log, *, grid=True):
    for workspace in '23451':
        keys.send(keys.SUPER, True)
        keys.tap(ord(workspace))
        keys.send(keys.SUPER, False)
        _, number = until(log, 'workspace')
        assert number == [workspace], number
        time.sleep(.4)
    print('All five Super+number shortcuts switched workspaces')
    log.read()
    keys.send(keys.SUPER, True)
    keys.tap(ord('a'))
    keys.send(keys.SUPER, False)
    if grid:
        until(log, 'shown')
        keys.tap(keys.SUPER)
        until(log, 'hidden')
    else:
        time.sleep(.5)
        events = log.read()
        assert ' showing' not in events and ' lumen' not in events, events
        keys.send(keys.SUPER, True)
        keys.send(0xffe3, True)  # Ctrl for the stock picker
        keys.tap(0xff52)  # Up
        keys.send(0xffe3, False)
        keys.send(keys.SUPER, False)
        _, state = until(log, 'overview')
        assert state == ['1', 'false'], state
        keys.tap(keys.ESC)
        until(log, 'hidden')
        print('Super+A leaves the grid closed and the window picker remains accessible.')
    subprocess.run(['gnome-extensions', 'disable', 'lumen@local'], check=True)
    time.sleep(.3)
    keys.tap(keys.SUPER)
    until(log, 'shown')
    if not grid:
        _, state = until(log, 'overview')
        assert state == ['2', 'false'], state
    print('Disabling restores the stock overview')
    keys.tap(keys.ESC)
    until(log, 'hidden')
    subprocess.run(['gnome-extensions', 'enable', 'lumen@local'], check=True)
    time.sleep(.3)
    keys.tap(keys.SUPER)
    until(log, 'lumen')
    keys.tap(keys.SUPER)
    until(log, 'unfocused')
    print('Re-enable and repeat Super passed')


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('--stress', action='store_true')
    args = parser.parse_args()
    keyboard = Keys()
    try:
        with (Path.home() / 'shell.log').open() as stream:
            test(keyboard, stream, args.stress)
    finally:
        keyboard.stop()
