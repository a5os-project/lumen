"""Install and open web apps in the real Chromium through the real desktop."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import os
from pathlib import Path
import threading
import time

from keys import Keys
from selector import type_ahead
from stock import until
from windows import move_to, search

UP, DOWN = 0xff52, 0xff54
ID = 'org.chromium.Chromium.webapp.'
APPS = Path(os.environ['XDG_DATA_HOME']) / 'applications'
PROFILES = Path.home() / '.var/app/org.chromium.Chromium/config/lumen-web-apps'
visits = []


class Site(BaseHTTPRequestHandler):
    def do_GET(self):
        visits.append((self.path, 'Chrome/' in self.headers['User-Agent']))
        self.send_response(200)
        self.send_header('Content-Type', 'text/html')
        self.end_headers()
        self.wfile.write(b'<title>Local Site</title>Hello')

    def log_message(self, *_args):
        pass


def wait(ready, message, seconds=20):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if ready():
            return
        time.sleep(.03)
    raise AssertionError((message, visits, [p.name for p in APPS.glob('*webapp*')]))


def page(keys, log, text):
    search(keys, log, 'install web app')
    keys.tap(keys.ENTER)
    time.sleep(.7)
    type_ahead(keys, text)
    time.sleep(.4)


def tap(keys, *symbols):
    for symbol in symbols:
        keys.tap(symbol)
        time.sleep(.12)


def look_up(keys, log, address):
    count = len(visits)
    page(keys, log, address)
    keys.tap(keys.ENTER)
    wait(lambda: len(visits) > count, 'The site was not read')
    # The manifest and the icons are missing, so the answer is a letter.
    quiet = [0]

    def settled():
        time.sleep(.6)
        quiet[0], last = len(visits), quiet[0]
        return quiet[0] == last
    wait(settled, 'The look-up did not end')


def opened(log, slug, workspace):
    while (app := until(log, 'app')[1])[0].startswith('window:'):
        pass
    assert app == [f'{ID}{slug}.desktop', str(workspace)], (
        app, (APPS / f'{ID}{slug}.desktop').read_text())


def main(keys, log, port):
    until(log, 'ready')
    keys.tap(keys.ESC)
    time.sleep(.5)
    # Every kind of character that changes in a window name, plus a port and a
    # query, which are not part of it.
    address = f'127.0.0.1:{port}/a*b|c:d/~e%20f/?x=1&y=$z'
    look_up(keys, log, address)
    tap(keys, DOWN, DOWN, DOWN, DOWN, keys.ENTER)  # Workspace
    time.sleep(.3)
    tap(keys, DOWN, DOWN, DOWN, keys.ENTER)  # Workspace 3
    time.sleep(.3)
    tap(keys, UP, UP, UP, UP, keys.ENTER)  # Install
    entry = APPS / f'{ID}local_site.desktop'
    wait(entry.exists, 'The app was not installed')
    assert 'X-Lumen-Workspace=3' in entry.read_text(), entry.read_text()
    time.sleep(.4)
    log.read()
    keys.tap(keys.ENTER)  # Open
    opened(log, 'local_site', 3)
    wait(lambda: any(path.startswith('/a') and browser for path, browser in visits), 'No visit')
    sent = next(path for path, browser in visits if browser and path.startswith('/a'))
    assert sent == '/a*b%7Cc:d/~e%20f/?x=1&y=$z', sent
    print('Chromium opened the exact address with the identity and workspace of its launcher.')

    # The same address again gets its own profile and its own identity.
    move_to(keys, log, '1')
    look_up(keys, log, address)
    keys.tap(keys.ENTER)  # Install
    second = APPS / f'{ID}local_site_2.desktop'
    wait(second.exists, 'The second app was not installed')
    time.sleep(.4)
    log.read()
    keys.tap(keys.ENTER)  # Open
    opened(log, 'local_site_2', 1)
    profile = PROFILES / 'local_site_2'
    wait((profile / 'Local State').exists, 'The separate profile was not used')
    print('A second app at the same address has a separate profile and identity.')

    # Chromium still uses the profile, so nothing may be deleted.
    def remove():
        page(keys, log, 'local site')
        tap(keys, DOWN, keys.ENTER)  # The second of the two apps
        time.sleep(.5)
        tap(keys, *[DOWN] * 6, keys.ENTER)  # Remove…
        time.sleep(.3)
        tap(keys, DOWN, keys.ENTER)
        time.sleep(.8)
    # The same keys remove it below, so this refusal is not just a missed row.
    remove()
    assert second.exists() and (profile / 'Local State').exists(), 'Deleted a profile in use'
    tap(keys, keys.ESC, keys.ESC, keys.ESC, keys.ESC)
    time.sleep(.5)
    keys.send(keys.SUPER, True)
    keys.tap(ord('w'))
    keys.send(keys.SUPER, False)
    time.sleep(2.5)
    remove()
    wait(lambda: not second.exists() and not profile.exists(), 'The app was not removed')
    assert entry.exists()
    print('Removal waited for the browser and then deleted only the separate profile.')


if __name__ == '__main__':
    server = ThreadingHTTPServer(('127.0.0.1', 0), Site)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    keyboard = Keys()
    try:
        with (Path.home() / 'shell.log').open() as stream:
            main(keyboard, stream, server.server_port)
    finally:
        keyboard.stop()
