"""Drive the packaged Start button and Lumen in the private Wayland session."""
import json
import os
from pathlib import Path
import subprocess
import time

from gi.repository import Gio, GLib
from launch import wait_for_proof
from pinning import button, capture, dock_call, geometry, motion
from stock import until
from windows import open_pinned, wait_for


def leave_overview(keys, log):
    until(log, 'ready')
    if json.loads(dock_call(keys, 'Start')[0])['overviewVisible']:
        keys.tap(keys.ESC)
        until(log, 'hidden')


def all_apps(keys):
    keys.send(0xffe3, True)  # Control_L
    keys.tap(ord('1'))
    keys.send(0xffe3, False)


def check_start(keys, log):
    assert os.environ['WAYLAND_DISPLAY'] == 'lumen-test'
    assert os.environ['GSETTINGS_BACKEND'] == 'keyfile'

    def state():
        return json.loads(dock_call(keys, 'Start')[0])

    def click(x, y):
        px, py = state()['pointer']
        motion(keys, x - px, y - py)
        assert state()['pointer'] == [x, y], state()
        button(keys, True)
        button(keys, False)

    def toggle():
        panel = state()
        assert panel.get('icon') == 'start-symbolic.svg', panel
        assert panel['name'] == 'A5 Start menu' and panel['focusable'], panel
        x, y, width, height = panel['button']
        assert 0 <= x < 32 and 0 <= y < 16 and width >= 40 and height > 0, panel
        click(x + width // 2, y + height // 2)

    def painted():
        # Window geometry can change before the new contents reach the stage.
        # Ignore superseded frames if several keystrokes landed together.
        while True:
            _, bounds = until(log, 'panel')
            frame = list(map(int, bounds))
            if frame == state()['launcher']:
                return frame

    def open_menu():
        toggle()
        until(log, 'lumen')
        frame = painted()
        x, y, width, height = frame
        # The 1280 × 720 fixture has a top panel and a left-side dock.
        assert abs(2 * x + width - 1280) <= 1, frame
        assert abs(2 * y + height - 720) <= 1, frame
        assert width == 388 and 570 < height < 610 and y + height <= 720, frame
        for dock in geometry(keys):
            if dock['visible']:
                assert x >= dock['x'] + dock['width'], (frame, dock)
        return frame

    def subpage(label):
        frame = painted()
        assert frame[:3] == home[:3] and 100 < frame[3] < home[3], (label, frame)
        capture(keys, 'start-' + label)
        return frame

    # The test catalog contains just two entries, so Apps and search each
    # shrink the menu. Escape should return to the same full-height home.
    home = open_menu()
    until(log, 'fade-in')
    until(log, 'menu-full')
    capture(keys, 'start-home')
    keys.type('smoke')
    subpage('search')
    keys.tap(keys.ESC)
    assert painted() == home, 'Escape did not clear the query'
    all_apps(keys)
    apps = subpage('apps')
    keys.tap(keys.ESC)
    assert painted() == home, 'Escape did not leave Apps'

    # The first row opens Apps. Navigate back from both levels, then
    # verify that Start restores the original selection on another row.
    keys.tap(keys.ENTER)
    categories = subpage('categories')
    keys.tap(0xff53)  # Right to All Apps
    assert painted() == apps, 'All Apps did not open from the Apps list'
    keys.tap(0xff51)
    assert painted() == categories, 'Left did not restore Apps'
    keys.tap(0xff08)
    assert painted() == home, 'Backspace did not restore Start'
    for _ in range(4):
        keys.tap(0xff54)  # Down to Toggle
    keys.tap(0xff53)
    toggles = subpage('toggle')
    keys.tap(0xff51)
    assert painted() == home, 'Left did not restore Start'
    keys.tap(0xff53)
    assert painted() == toggles, 'Back lost the selected section'
    keys.tap(keys.ESC)
    assert painted() == home, 'Escape did not restore Start'
    keys.tap(keys.ESC)
    until(log, 'unfocused')

    # Use the Apps row and then the back arrow in the 56 px header.
    x, y, width, _ = open_menu()
    click(x + width // 2, y + 84)
    assert painted() == categories, 'Clicking Apps did not open the list'
    click(x + 30, y + 28)
    assert painted() == home, 'Back did not restore Home'
    all_apps(keys)
    assert painted() == apps, 'Ctrl+1 did not open All Apps'
    keys.tap(keys.ENTER)
    wait_for_proof()
    until(log, 'unfocused')
    open_menu()
    keys.type('smoke')
    keys.tap(keys.ENTER)
    wait_for_proof()
    until(log, 'unfocused')
    print(f'Start opened at {home}. Search and Apps both launched the smoke fixture.')

    for dismiss in [toggle, lambda: click(1100, 600)]:
        open_menu()
        until(log, 'menu-full')
        dismiss()
        until(log, 'unfocused')
        until(log, 'fade-out')
        until(log, 'menu-gone')
        time.sleep(.2)  # Catch a second opening from the same button release.
        assert state()['launcher'] is None, 'Start reopened on dismissal'

    keys.send(keys.SUPER, True)
    keys.tap(ord(' '))
    keys.send(keys.SUPER, False)
    until(log, 'lumen')
    assert painted() == home, 'Super+Space did not open Start'
    keys.tap(keys.ESC)
    until(log, 'unfocused')

    keys.tap(keys.SUPER)
    until(log, 'lumen')
    assert painted() == home, 'Super did not open the same centered menu'
    until(log, 'fade-in')
    until(log, 'menu-full')
    keys.type('smoke')
    subpage('super-search')
    keys.tap(keys.ESC)
    assert painted() == home, 'Clearing Super search did not restore Start'
    keys.tap(keys.SUPER)
    until(log, 'unfocused')

    until(log, 'fade-out')
    until(log, 'menu-gone')
    print('The Start button and Super faded the whole menu in and out.')

    # The GTK service is already running, so ordinary activation returns
    # after forwarding the request to the same process.
    subprocess.run([Path.home().parent / 'usr/bin/lumen'], check=True, timeout=3)
    until(log, 'lumen')
    assert painted() == home, 'Direct activation did not open the same centered menu'
    keys.tap(keys.ESC)
    until(log, 'unfocused')
    print('Escape, a second tap or click and an outside click dismissed Start.')
    print('The Start button, Super, Super+Space and direct launch opened the same centered menu.')

    def after_reload():
        # A session-mode reload briefly unexports the observer itself.
        try:
            return state()
        except GLib.Error as error:
            if error.matches(Gio.dbus_error_quark(), Gio.DBusError.UNKNOWN_METHOD):
                return {}
            raise

    settings = Gio.Settings.new('org.gnome.shell')
    disabled = settings.get_strv('disabled-extensions')
    for extension in ['lumen@local', 'panel@a5os']:
        settings.set_strv('disabled-extensions', [*disabled, extension])
        Gio.Settings.sync()
        wait_for(lambda: after_reload().get('native'), f'{extension} opt-out did not restore Activities')
        settings.set_strv('disabled-extensions', disabled)
        Gio.Settings.sync()
        wait_for(lambda: after_reload().get('icon') == 'start-symbolic.svg',
                 f'Start button missing after restoring {extension}')
    print('Opting out of either Lumen or the custom top bar restored Activities.')


def check_favorites(keys, log, settings):
    """Rebuild the pin list in a warm launcher and verify the actual target."""
    entries = [
        ('Files', 'io.github.andershfranzen.Harbor'),
        ('Settings', 'org.a5os.Settings'),
        ('Calculator', 'org.a5os.Calculator'),
        ('Text Editor', 'org.a5os.Editor'),
        ('Preview', 'org.a5os.Preview'),
        ('Player', 'org.a5os.Player'),
        ('System Monitor', 'org.a5os.Monitor'),
        ('Disks', 'org.a5os.Disks'),
    ]
    apps = Path(os.environ['XDG_DATA_HOME']) / 'applications'
    assert apps.parent.parent == Path.home().parent
    before = settings.get_strv('favorite-apps')
    saved = {}
    marker = Path.home() / 'pinned'
    try:
        for label, app_id in entries:
            path = apps / (app_id + '.desktop')
            saved[path] = path.read_bytes() if path.exists() else None
            path.write_text(f"""[Desktop Entry]
Type=Application
Name={label}
Icon={app_id}
Exec=/usr/bin/touch "{marker}-{app_id}"
StartupNotify=false
""")
        settings.set_strv('favorite-apps', [p.name for p in saved])
        Gio.Settings.sync()
        time.sleep(.7)  # GIO coalesces changes to the applications directory.
        open_pinned(keys, log)
        capture(keys, 'start-pinned')
        keys.tap(0xff54)
        keys.tap(keys.ENTER)
        until(log, 'unfocused')
        expected = Path(f'{marker}-{entries[1][1]}')
        wait_for(expected.exists, 'Down did not select the second favorite')
        assert list(Path.home().glob('pinned-*')) == [expected]
        print('The warm pin list followed the new favorite order and launched Settings.')
    finally:
        settings.set_strv('favorite-apps', before)
        Gio.Settings.sync()
        for path, contents in saved.items():
            if contents is None:
                path.unlink()
            else:
                path.write_bytes(contents)
        time.sleep(.6)


def benchmark(keys, log):
    """Time the packaged Start menu in its A5OS session with a large catalog."""
    from catalog_bench import add_apps
    from idle import running
    from search_bench import report

    home_height = None

    def open_start():
        nonlocal home_height
        start = GLib.get_monotonic_time()
        keys.send(keys.SUPER, True)
        keys.tap(ord(' '))
        keys.send(keys.SUPER, False)
        frame, _ = until(log, 'lumen')
        _, panel = until(log, 'panel')
        assert int(panel[2]) == 388 and 570 < int(panel[3]) < 610, panel
        home_height = int(panel[3])
        # Time the first focused paint, then let the opening fade finish.
        # Closing mid-fade skips the effect and may destroy the actor before
        # the next paint reports the change of focus.
        until(log, 'menu-full')
        return (frame - start) / 1000

    def close_start():
        keys.tap(keys.ESC)
        until(log, 'unfocused')
        # The previous window can still be fading out after focus moves.
        until(log, 'menu-gone')

    def navigate(apps):
        start = GLib.get_monotonic_time()
        if apps:
            all_apps(keys)
        else:
            keys.tap(0xff51)
        frame, panel = until(log, 'panel')
        if apps:
            assert 350 < int(panel[3]) < 500 and int(panel[3]) != home_height, panel
        else:
            assert int(panel[3]) == home_height, panel
        return (frame - start) / 1000

    add_apps()
    leave_overview(keys, log)
    time.sleep(1)
    cold = []
    for _ in range(12):
        assert not running(keys.bus)
        cold.append(open_start())
        close_start()
        subprocess.run([Path.home().parent / 'usr/bin/lumen', 'quit'], check=True)
        time.sleep(.3)
    report('Fresh Super+Space to Start', cold)

    warm, apps, back = [], [], []
    for _ in range(54):
        warm.append(open_start())
        apps.append(navigate(True))
        time.sleep(.10)
        back.append(navigate(False))
        time.sleep(.07)
        close_start()
    report('Warm Super+Space to Start', warm[4:])
    report('Ctrl+1 to All Apps paint', apps[4:])
    report('Left to Start paint', back[4:])
