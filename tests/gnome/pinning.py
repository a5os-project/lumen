"""Drag a fixture app from a real GTK result to the native A5OS dock."""
from pathlib import Path
import json
import os
import subprocess
import time

from gi.repository import Gio, GLib
from stock import until


def check_pinning(keys, log):
    assert os.environ['WAYLAND_DISPLAY'] == 'lumen-test'
    assert os.environ['GSETTINGS_BACKEND'] == 'keyfile'

    def favorites():
        return subprocess.check_output(
            ['gsettings', 'get', 'org.gnome.shell', 'favorite-apps'], text=True)

    def drag(x, y, cancel=False):
        # Drag from the first result below the 56 px search field.
        state = json.loads(dock_call(keys, 'Start')[0])
        left, top, width, _ = state['launcher']
        row_x, row_y = left + width // 2, top + 88
        px, py = state['pointer']
        motion(keys, row_x - px, row_y - py)
        button(keys, True)
        try:
            motion(keys, -80, 20)
            time.sleep(.35)
            motion(keys, x - (row_x - 80), y - (row_y + 20))
            time.sleep(.25)
            if cancel:
                capture(keys, 'dock-drag')
                keys.tap(keys.ESC)
                time.sleep(.2)
        finally:
            button(keys, False)
        time.sleep(.25)
        assert not (Path.home() / 'launched').exists()

    before = favorites()
    keys.tap(keys.SUPER)
    until(log, 'lumen')
    time.sleep(.35)
    keys.type('smoke')
    time.sleep(.35)
    running, focused, length, status = snapshot(keys)
    assert not status, 'App feedback was exposed to a different D-Bus client'
    assert length > 0 and not any(
        name.startswith(('io.github.lumen.Launcher', 'org.a5os.Dock'))
        for name in [*running, focused]), (running, focused)
    print('Lumen and the dock are absent from the running app list.')
    drag(200, 300)
    assert favorites() == before, 'Off-dock release pinned an app'
    drag(23, 355, cancel=True)
    assert favorites() == before, 'Escape pinned an app'
    # GTK normally consumes Escape during drag. Restore a known query.
    keys.send(0xffe3, True)
    keys.tap(ord('a'))
    keys.send(0xffe3, False)
    keys.type('smoke')
    time.sleep(.35)
    drag(23, 355)
    assert favorites().count('lumen-proof.desktop') == 1, favorites()
    assert favorites().count('io.github.lumen.Paperclip.desktop') == 1
    drag(23, 355)
    assert favorites().count('lumen-proof.desktop') == 1, 'Duplicate favorite'
    assert favorites().count('io.github.lumen.Paperclip.desktop') == 1
    keys.tap(keys.SUPER)
    until(log, 'unfocused')
    print('Dragging a result to the dock pinned it. Cancellation and outside drops left favorites alone.')


def dock_call(keys, method, args=None, interface='org.a5os.DockTest'):
    return keys.bus.call_sync(
        'org.gnome.Shell', '/' + interface.replace('.', '/'), interface,
        method, args, None, 0, 3000, None).unpack()


def geometry(keys):
    return json.loads(dock_call(keys, 'Geometry')[0])


def capture(keys, label):
    dock_call(keys, 'Capture', GLib.Variant('(s)', (label,)))


def snapshot(keys):
    return dock_call(keys, 'Snapshot', interface='org.a5os.Dock')


def motion(keys, dx, dy):
    keys._call('NotifyPointerMotionRelative', GLib.Variant('(dd)', (dx, dy)))
    time.sleep(.1)


def place(keys, x, y):
    """Move to a screen position. Mutter can stop one motion on an edge, along either axis."""
    target = [round(x), round(y)]
    for _ in range(4):
        px, py = json.loads(dock_call(keys, 'Start')[0])['pointer']
        if [px, py] == target:
            return
        motion(keys, target[0] - px, target[1] - py)
    raise AssertionError(f'The pointer did not reach {target}')


def button(keys, pressed, code=272):
    keys._call('NotifyPointerButton', GLib.Variant('(ib)', (code, pressed)))
    time.sleep(.1)


def check_slide(keys, settings, side, frame):
    from windows import wait_for
    axis, sign = dict(LEFT=(0, -1), RIGHT=(0, 1), TOP=(1, -1), BOTTOM=(1, 1))[side]
    breadth = frame['width' if axis == 0 else 'height']

    def sliding():
        dock = geometry(keys)[0]
        offset = dock['offset']
        assert offset[1 - axis] == 0 and dock['x'] == frame['x'] and dock['y'] == frame['y'], dock
        return dock['visible'] and 0 < offset[axis] * sign < breadth

    def shown():
        dock = geometry(keys)[0]
        return dock['visible'] and dock['offset'] == [0, 0]

    settings.set_boolean('autohide', True)
    settings.set_boolean('dock-fixed', False)
    Gio.Settings.sync()
    wait_for(sliding, f'{side} dock skipped the slide')
    # Reverse while still moving. A stale completion must not hide the dock.
    settings.set_boolean('dock-fixed', True)
    Gio.Settings.sync()
    wait_for(shown, f'{side} dock did not reverse')


def check_dock(keys, app):
    from windows import wait_for, make_window
    capture(keys, "dock-after-pin")
    wait_for(lambda: "lumen-proof.desktop" in Gio.Settings.new("org.gnome.shell").get_strv("favorite-apps"), "No pin update")
    settings = Gio.Settings.new('org.a5os.dock')
    settings.set_boolean('dock-fixed', True)
    settings.set_boolean('intellihide', False)
    settings.set_boolean('autohide', False)

    def position(side):
        settings.set_string('dock-position', side)
        Gio.Settings.sync()
        time.sleep(.5)
        docks = geometry(keys)
        capture(keys, 'dock-' + side.lower())
        assert len(docks) == 1, docks
        w = docks[0]
        assert w['dock'] and w['sticky'] and w['skip'] and not w['focused'], w
        assert w['visible'] and w['width'] > 0 and w['height'] > 0, w
        assert (w['width'] > w['height']) == (side in ('TOP', 'BOTTOM')), (side, w)
        distance = dict(LEFT=w['x'], TOP=w['y'], RIGHT=1280-w['x']-w['width'],
                        BOTTOM=720-w['y']-w['height'])[side]
        assert 0 <= distance < 64, (side, w)
        return w

    place(keys, 400, 300)
    accessibility = Gio.Settings.new('org.gnome.desktop.a11y.interface')
    interface = Gio.Settings.new('org.gnome.desktop.interface')
    settings.set_double('animation-time', .45)
    try:
        for side in ['BOTTOM', 'RIGHT', 'TOP', 'LEFT']:
            w = position(side)
            check_slide(keys, settings, side, w)
        accessibility.set_string('reduced-motion', 'reduce')
        Gio.Settings.sync()
        time.sleep(.2)
        settings.set_boolean('dock-fixed', False)
        Gio.Settings.sync()

        def hidden_without_slide():
            dock = geometry(keys)[0]
            assert not dock['visible'] or dock['offset'] == [0, 0], dock
            return not dock['visible']

        wait_for(hidden_without_slide, 'Reduced motion did not hide the dock')
        interface.set_boolean('enable-animations', False)
        accessibility.reset('reduced-motion')
        Gio.Settings.sync()
        time.sleep(.2)
        settings.set_boolean('dock-fixed', True)
        Gio.Settings.sync()
        wait_for(lambda: geometry(keys)[0]['visible'], 'Dock stayed hidden without animations')
        assert geometry(keys)[0]['offset'] == [0, 0]
    finally:
        settings.set_boolean('dock-fixed', True)
        settings.set_boolean('autohide', False)
        settings.reset('animation-time')
        accessibility.reset('reduced-motion')
        interface.reset('enable-animations')
        Gio.Settings.sync()
    print('All four edges slid and reversed. Reduced motion hid the dock immediately.')
    shell = Gio.Settings.new('org.gnome.shell')
    # Drag the first dock tile to the end. The click must not leak through.
    pins = shell.get_strv('favorite-apps')
    assert len(pins) == 2, pins
    x, y = w['x'] + w['width'] // 2, w['y'] + w['height'] // 4
    place(keys, x, y)
    button(keys, True)
    motion(keys, 0, 20)
    # Drag slightly sideways within the rail. A duplicate drawn on its
    # centerline would be hidden behind the native drag icon on a straight drag.
    dx, dy = 26, w['height'] // 2
    motion(keys, dx, dy - 20)
    time.sleep(.15)
    capture(keys, 'dock-reorder')
    from PIL import Image
    with Image.open(Path.home() / 'dock-reorder.png') as shot:
        frame = shot.convert('RGB')

        def artwork(left, top, right, bottom):
            colors = frame.crop((left, top, right, bottom)).getcolors(2048)
            return sum(count for count, rgb in colors if min(rgb) > 160)

        # Both fixture icons have white details on a dark background.
        assert artwork(x - 16, y - 16, x + 16, y + 16) > 25, 'Neighbor did not move into the gap'
        x1, y1 = x + dx, y + dy
        assert artwork(x1 - 16, y1 - 16, x1 + 16, y1 + 16) > 25, 'Missing drag icon'
        assert artwork(x - 20, y1 - 18, x, y1 + 18) == 0, 'Duplicate drag icon on the rail'
    assert shell.get_strv('favorite-apps') == pins, 'Moving a tile saved before release'
    button(keys, False)
    wait_for(lambda: shell.get_strv('favorite-apps') == pins[::-1], 'Dock reorder failed')
    assert not any((Path.home() / f).exists() for f in ('ordinary', 'launched'))
    print('Dragging a dock tile reordered the favorites without launching it.')
    paperclip = 'io.github.lumen.Paperclip.desktop'
    shell.set_strv('favorite-apps', [paperclip])
    Gio.Settings.sync()
    wait_for(lambda: w['width'] < geometry(keys)[0]['height'] < w['height'],
             'Removing a pin did not animate the gap closed')
    w = position('LEFT')
    place(keys, w['x'] + w['width'] // 2, w['y'] + w['height'] // 2)
    capture(keys, 'dock-hover')
    button(keys, True)
    capture(keys, 'dock-press')
    button(keys, False)
    capture(keys, 'dock-launch')
    proof = Path.home() / 'ordinary'
    wait_for(proof.exists, 'Clicking a pinned app did not launch it')
    proof.unlink()
    window = make_window(app, 'A5OS dock fixture')
    try:
        wait_for(lambda: 'io.github.lumen.Paperclip.desktop' in snapshot(keys)[0],
                 'Window missing from running apps')
        time.sleep(.3)
        capture(keys, 'dock-running')
        dock = geometry(keys)[0]
        assert dock['icon'], dock
        x, y, width, height = dock['icon']
        assert width == height == 44, dock
        assert x + width // 2 == dock['x'] + dock['width'] // 2, dock
        assert y + height // 2 == dock['y'] + dock['height'] // 2, dock
        button(keys, True)
        button(keys, False)
        wait_for(lambda: not window.is_active(), 'Click did not minimize the active window')
        time.sleep(.3)
        button(keys, True)
        button(keys, False)
        wait_for(window.is_active, 'Click did not restore the minimized window')
        assert not proof.exists(), 'Click launched a duplicate'
        button(keys, True, 274)  # Middle button
        button(keys, False, 274)
        new_window = Path.home() / 'new-window'
        wait_for(new_window.exists, 'Middle click did not invoke the new-window action')
        new_window.unlink()
        assert window.is_active() and not proof.exists()

        check_previews(keys, app, window, settings)
        check_feedback(keys, app, window, settings)
        check_file_drop(keys, window, settings)
        assert not proof.exists() and shell.get_strv('favorite-apps') == [paperclip]

        # The running app stays available below the pinned group. Exercise
        # the popover in both directions with the real GTK grab in place.
        shell.set_strv('favorite-apps', ['lumen-proof.desktop'])
        Gio.Settings.sync()
        for pinned in (False, True):
            time.sleep(.4)
            rail = geometry(keys)[0]
            # The target follows the lower app when the divider appears or disappears.
            assert rail['icon'] == [rail['x'] + 20, rail['y'] + rail['height'] - 64, 44, 44], rail
            place(keys, rail['x'] + rail['width'] // 2,
                  rail['y'] + rail['height'] - rail['width'] // 2)
            button(keys, True, 273)
            button(keys, False, 273)
            time.sleep(.2)
            capture(keys, 'dock-unpin' if pinned else 'dock-pin')
            # Pin/Unpin is the middle action, just below the popover arrow.
            motion(keys, 110, 12)
            button(keys, True)
            button(keys, False)
            wait_for(lambda: (paperclip in shell.get_strv('favorite-apps')) != pinned,
                     'Menu did not toggle pin')
            capture(keys, 'dock-unpinned' if pinned else 'dock-pinned')
            wait_for(window.is_active, 'The app lost focus after its menu closed')
            assert not proof.exists() and not new_window.exists()
        print('Middle click invoked New Window. Pin and Unpin kept the running app active.')
        # Dropping over the leading half of a running tile used to resolve
        # to "insert before myself" and silently leave the app unpinned.
        time.sleep(.4)
        rail = geometry(keys)[0]
        place(keys, rail['x'] + rail['width'] // 2,
              rail['y'] + rail['height'] - rail['width'] // 2)
        button(keys, True)
        motion(keys, 0, -20)
        motion(keys, 0, 5)
        capture(keys, 'dock-pin-running')
        button(keys, False)
        wait_for(lambda: shell.get_strv('favorite-apps') == ['lumen-proof.desktop', paperclip],
                 'Dropping on a running tile did not append to favorites')
        assert window.is_active() and not proof.exists()
        print('Dragging a running app pinned it after the last favorite.')
        shell.set_strv('favorite-apps', [paperclip])
        # Return to the center line of the newly shortened edge sensor.
        place(keys, 400, w['y'] + w['height'] // 2)
        for key in ('dock-fixed', 'intellihide', 'autohide'):
            settings.reset(key)
        Gio.Settings.sync()
        window.maximize()
        wait_for(lambda: not geometry(keys)[0]['visible'], 'Maximized window did not hide dock')
        motion(keys, -2000, 0)
        wait_for(lambda: geometry(keys)[0]['visible'] and geometry(keys)[0]['offset'] == [0, 0],
                 'Edge did not reveal dock')
        settings.set_double('hide-delay', .4)
        Gio.Settings.sync()
        motion(keys, 400, 0)
        assert geometry(keys)[0]['offset'] == [0, 0], 'Hiding began before the delay'
        motion(keys, -360, 0)
        time.sleep(.6)
        assert geometry(keys)[0]['visible'] and geometry(keys)[0]['offset'] == [0, 0], 'Re-entry failed to cancel hide'
        settings.reset('hide-delay')
        Gio.Settings.sync()
        motion(keys, 360, 0)
        wait_for(lambda: not geometry(keys)[0]['visible'], 'Dock stayed over the maximized window')
        window.unmaximize()
        wait_for(lambda: geometry(keys)[0]['visible'] and geometry(keys)[0]['offset'] == [0, 0],
                 'Dock did not return after unmaximizing')
        print('Intelligent hiding and edge reveal passed.')
    finally:
        window.destroy()
        window.get_display().sync()
        for key in ('dock-fixed', 'intellihide', 'autohide', 'dock-position', 'hide-delay'):
            settings.reset(key)
        Gio.Settings.sync()
    print('Click launched a favorite, minimized its window and restored it.')


def check_previews(keys, app, first, settings):
    from windows import Gtk, make_window, wait_for

    def move(x, y):
        px, py = json.loads(dock_call(keys, 'Start')[0])['pointer']
        motion(keys, x - px, y - py)

    def center(item):
        move(item['x'] + item['width'] / 2, item['y'] + item['height'] / 2)

    def items():
        return geometry(keys)[0]['previews']

    def dismissed():
        return not geometry(keys)[0]['previewOpen']

    def find(prefix):
        return next((item for item in items() if item['name'].startswith(prefix)), None)

    def hover(*expected):
        move(400, 310)
        center(geometry(keys)[0])
        # A freshly minimized window can still be changing the card layout.
        # Check the whole set of labels from one allocated frame.
        def ready():
            nonlocal visible
            visible = items()
            return visible and all(any(item['name'].startswith(prefix) for item in visible)
                                   for prefix in expected)
        visible = []
        wait_for(ready, f'Hover did not show the expected previews {expected}')
        return visible

    def click(prefix):
        wait_for(lambda: find(prefix), f'Missing preview or action: {prefix}')
        if prefix == 'Previous windows':
            time.sleep(.5)  # The list is empty for some milliseconds while it is drawn again.
        center(find(prefix))
        time.sleep(.3)  # Crossing the gap should cancel dismissal.
        assert find(prefix), f'Preview disappeared before click: {prefix}'
        button(keys, True)
        button(keys, False)

    first.set_title('Trip notes.txt')
    move(400, 310)
    center(geometry(keys)[0])
    move(400, 310)
    time.sleep(.4)
    assert dismissed(), 'Passing over a tile opened its previews'
    assert len(hover('Trip notes.txt,')) == 3 and first.is_active()
    keys.tap(keys.ESC)
    wait_for(dismissed, 'Escape did not dismiss the preview')
    assert first.is_active()

    second = make_window(app, 'Train times.txt')
    third = make_window(app, 'Packing list.txt')
    for window, text in [(first, 'Copenhagen\n\nFriday   Check in at the hotel\nSaturday   Visit the city museum'),
                         (second, 'Central Station\n\n09:30   Aarhus\n10:15   Odense\n11:00   Roskilde'),
                         (third, 'Weekend bag\n\n✓   Camera\n✓   Passport\n○   Rain jacket')]:
        window.set_child(Gtk.Label(label=text, xalign=0, yalign=0, margin_start=20, margin_top=18))
    second.minimize()
    extras = []
    try:
        for side in ('BOTTOM', 'RIGHT', 'TOP', 'LEFT'):
            settings.set_string('dock-position', side)
            Gio.Settings.sync()
            time.sleep(.35)
            visible = hover('Restore Train times', 'Packing list.txt, Workspace 1, Active')
            assert third.is_active() and len(visible) == 9, visible
            for item in visible:
                assert 0 <= item['x'] < item['x'] + item['width'] <= 1280, item
                assert 0 <= item['y'] < item['y'] + item['height'] <= 720, item
            capture(keys, 'dock-preview-' + side.lower())
            if side != 'LEFT':
                move(400, 310)
                wait_for(dismissed, 'Pointer exit left previews open')

        first.set_title('Updated notes.txt')
        wait_for(lambda: find('Updated notes'), 'Stale preview title')
        click('Train times.txt,')
        wait_for(second.is_active, 'Click did not restore the chosen window')
        hover()
        click('Minimize Train times')
        wait_for(lambda: not second.is_active(), 'Preview did not minimize the chosen window')
        hover()
        click('Close Train times')
        wait_for(lambda: second not in app.get_windows(), 'Preview failed to close one window')
        assert first in app.get_windows() and third in app.get_windows()

        for i in range(4):
            extras.append(make_window(app, f'Extra {i}'))
        hover('Extra 3,', 'Previous windows')
        capture(keys, 'dock-preview-overflow')
        click('Previous windows')
        click('Next windows')
        wait_for(lambda: find('Extra 3,'), 'Last window was unreachable')
        extras.pop().destroy()
        wait_for(lambda: not find('Extra 3,'), 'Closed window remained in preview')
        click('Previous windows')
        click('Updated notes.txt,')
        wait_for(first.is_active, 'Paging did not preserve the selected target')
    finally:
        for window in [second, third, *extras]:
            window.destroy()
        settings.reset('dock-position')
        Gio.Settings.sync()
    center(geometry(keys)[0])
    print('Dock hover, cancellation, all edges, restore, minimize, close and overflow passed.')


def check_feedback(keys, app, first, settings):
    from PIL import Image
    from windows import wait_for, make_window
    second = make_window(app, 'Second dock window')
    third = make_window(app, 'Third dock window')
    try:
        time.sleep(.3)
        capture(keys, 'dock-multiple')
        for delta, expected in [(1, first), (1, second), (1, third), (-1, second), (-1, first)]:
            keys._call('NotifyPointerAxisDiscrete', GLib.Variant('(ui)', (0, delta)))
            wait_for(expected.is_active, 'Wheel did not cycle through three windows in order')
        print('Scrolling cycled through three windows in both directions.')
    finally:
        third.destroy()
        second.destroy()
    wait_for(first.is_active, 'Original window did not regain focus')
    motion(keys, 220, 0)  # Keep the hover tooltip clear of the progress bar.
    x, y, w, h = geometry(keys)[0]['icon']

    def pixels(name, color=(255, 149, 102)):
        time.sleep(.3)
        capture(keys, name)
        with Image.open(Path.home() / (name + '.png')) as image:
            def accent(box):
                return sum(all(abs(a - b) < 12 for a, b in zip(rgb, color))
                           for rgb in image.convert('RGB').crop(box).get_flattened_data())
            return (accent((x + w // 2, y - 6, x + w + 6, y + 15)),
                    accent((x, y + h - 4, x + w, y + h + 4)))

    def publish(props):
        keys.bus.emit_signal(None, '/com/canonical/unity/launcherentry',
                             'com.canonical.Unity.LauncherEntry', 'Update',
                             GLib.Variant('(sa{sv})', ('application://io.github.lumen.Paperclip.desktop', props)))

    def shows(name, check, color=(255, 149, 102)):
        # The dock repaints on its own schedule. A loaded machine needs longer.
        for _ in range(8):
            badge, bar = pixels(name, color)
            if check(badge, bar):
                return
        raise AssertionError((name, badge, bar))

    publish({'count': GLib.Variant('x', 7), 'count-visible': GLib.Variant('b', True),
             'progress': GLib.Variant('d', .6), 'progress-visible': GLib.Variant('b', True)})
    shows('dock-progress', lambda badge, bar: badge > 80 and bar > 50)
    # Both indicators must repaint while the same notification is active.
    interface = Gio.Settings.new('org.gnome.desktop.interface')
    interface.set_string('accent-color', 'purple')
    Gio.Settings.sync()
    shows('dock-accent', lambda badge, bar: badge > 80 and bar > 50, (197, 165, 255))
    interface.reset('accent-color')
    Gio.Settings.sync()
    settings.set_boolean('show-icons-notifications-counter', False)
    Gio.Settings.sync()
    shows('dock-no-badges', lambda badge, bar: badge == 0 and bar > 50)
    settings.reset('show-icons-notifications-counter')
    publish({'count-visible': GLib.Variant('b', False), 'progress-visible': GLib.Variant('b', False)})
    app.send_notification('dock', Gio.Notification.new('Dock fixture'))
    shows('dock-notice', lambda badge, bar: badge > 80 and bar == 0)
    quiet = Gio.Settings.new('org.gnome.desktop.notifications')
    quiet.set_boolean('show-banners', False)
    Gio.Settings.sync()
    shows('dock-quiet', lambda badge, bar: badge == bar == 0)
    app.withdraw_notification('dock')
    quiet.reset('show-banners')
    Gio.Settings.sync()
    print('Launcher progress, notification badges, opt-out and Do Not Disturb passed.')


def check_file_drop(keys, window, settings):
    from gi.repository import Gdk, Gtk
    from windows import wait_for

    def pump():
        loop = GLib.MainLoop()
        GLib.timeout_add(120, loop.quit)
        loop.run()

    paths = [Path.home() / 'First file.txt', Path.home() / 'Other.txt']
    for path in paths:
        path.write_text('fixture')
    label = Gtk.Label(label='Drag files')
    window.set_child(label)
    drag = Gtk.DragSource(actions=Gdk.DragAction.COPY)
    files = Gdk.FileList.new_from_array([Gio.File.new_for_path(str(p)) for p in paths])
    drag.set_content(Gdk.ContentProvider.new_for_value(files))
    label.add_controller(drag)
    window.maximize()
    wait_for(window.is_maximized, 'Drag source did not maximize')
    pump()
    for key in ('dock-fixed', 'intellihide', 'autohide'):
        settings.reset(key)
    Gio.Settings.sync()
    wait_for(lambda: not geometry(keys)[0]['visible'], 'Dock did not hide above the drag source')
    px, py = json.loads(dock_call(keys, 'Start')[0])['pointer']
    motion(keys, 640 - px, 360 - py)
    button(keys, True)
    pump()
    motion(keys, -100, 0)
    pump()
    assert drag.get_drag(), 'Fixture did not start a file drag'
    x, y, width, height = geometry(keys)[0]['icon']
    motion(keys, -1000, y + height // 2 - 360)
    pump()
    wait_for(lambda: geometry(keys)[0]['visible'] and geometry(keys)[0]['offset'] == [0, 0],
             'Dragging a file to the edge did not reveal the dock')
    motion(keys, x + width // 2, 0)
    pump()
    capture(keys, 'dock-file-drop')
    button(keys, False)
    opened = Path.home() / 'opened'
    wait_for(opened.exists, 'File drop was not forwarded')
    assert opened.read_text().splitlines() == [str(p) for p in paths]
    settings.set_boolean('dock-fixed', True)
    Gio.Settings.sync()
    window.unmaximize()
    wait_for(lambda: not window.is_maximized(), 'Fixture did not unmaximize')
    print('File drop opened two files with the target app and left pins unchanged.')
