"""Shortcuts, workspaces and first launches of web apps in the real Shell."""
import os
from pathlib import Path
import subprocess
import time

from keys import Keys
from selector import type_ahead
from stock import until
from windows import move_to, search

SHIFT = 0xffe1
APPS = Path(os.environ['XDG_DATA_HOME']) / 'applications'


def record(slug):
    path = Path.home() / f'chrome-{slug}.example__-Default.log'
    return path.read_text().split() if path.exists() else []


def wait(ready, message, seconds=15):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if ready():
            return
        time.sleep(.02)
    raise AssertionError(message)


def chord(keys, letter):
    keys.send(keys.SUPER, True)
    keys.send(SHIFT, True)
    keys.tap(ord(letter))
    keys.send(SHIFT, False)
    keys.send(keys.SUPER, False)


def mapped(log, slug, workspace):
    _, app = until(log, 'app')
    assert app == [f'org.chromium.Chromium.webapp.{slug}.desktop', str(workspace)], app


def main(keys, log):
    until(log, 'ready')
    keys.tap(keys.ESC)
    time.sleep(.5)
    log.read()

    chord(keys, 'm')
    assert until(log, 'workspace')[1] == ['3'], 'The first window opened on the wrong workspace'
    mapped(log, 'mail', 3)
    wait(lambda: record('mail')[-1:] == ['focused'], 'The new window has no focus')
    print('The shortcut opened the app on its workspace and focused it.')

    # An assigned shortcut never replaces one of the desktop.
    move_to(keys, log, '2')
    assert record('thief') == [], 'A web app took Super+2'
    log.read()
    chord(keys, 'm')
    assert until(log, 'workspace')[1] == ['3'], 'The shortcut did not return to the window'
    wait(lambda: record('mail')[-1:] == ['focused'], 'The window did not get the focus back')
    assert record('mail').count('launched') == 1, 'The shortcut opened a second window'
    print('The shortcut returned to the open window. Super+2 still belongs to the desktop.')

    # A workspace that does not exist leaves the window where the person is.
    move_to(keys, log, '1')
    search(keys, log, 'shortcut thief')
    keys.tap(keys.ENTER)
    while (app := until(log, 'app')[1])[0] != 'org.chromium.Chromium.webapp.thief.desktop':
        pass
    assert app[1] == '1', app
    wait(lambda: record('thief')[-1:] == ['focused'], 'The window without a workspace has no focus')

    # Only the focused launcher can ask Shell to open a web app.
    reply = subprocess.check_output([
        'gdbus', 'call', '--session', '--dest', 'org.gnome.Shell', '--object-path',
        '/io/github/lumen/Windows', '--method', 'io.github.lumen.Windows.OpenWebApp',
        'org.chromium.Chromium.webapp.mail.desktop'], text=True)
    assert reply.strip() == '(false,)', reply

    # Shell needs some seconds to notice a new entry. Its first window must
    # still get the right launcher and workspace, and the focus as well, even
    # though the first app already has a window there.
    subprocess.run([Path(__file__).with_name('setup-webapps.sh'), 'late'], check=True)
    created = time.monotonic()
    search(keys, log, 'install web app')
    keys.tap(keys.ENTER)
    time.sleep(.6)
    type_ahead(keys, 'late arrival')
    time.sleep(.3)
    keys.tap(keys.ENTER)  # Its page
    time.sleep(.5)
    log.read()
    keys.tap(keys.ENTER)  # Open
    assert until(log, 'workspace')[1] == ['3'], 'A new app opened on the wrong workspace'
    mapped(log, 'late', 3)
    time.sleep(.5)
    assert record('late')[-1:] == ['focused'], 'The other window on this workspace kept the focus'
    assert record('mail')[-1:] == ['unfocused'], record('mail')
    print(f'A new app opened with its own identity {time.monotonic() - created:.1f} s after its entry appeared.')

    (APPS / 'org.chromium.Chromium.webapp.mail.desktop').unlink()
    time.sleep(6.5)
    log.read()
    chord(keys, 'm')
    time.sleep(.6)
    assert 'workspace' not in log.read(), 'A removed app kept its shortcut'
    print('Removing the entry released the shortcut.')
    errors = [line for line in (Path.home() / 'shell.log').read_text().splitlines()
              if 'JS ERROR' in line or 'lumen@local' in line and 'rror' in line]
    assert not errors, errors


if __name__ == '__main__':
    keyboard = Keys()
    try:
        with (Path.home() / 'shell.log').open() as stream:
            main(keyboard, stream)
    finally:
        keyboard.stop()
