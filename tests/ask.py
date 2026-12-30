"""Ask, driven with real keys on a private display. Run only through ask.sh."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import time

import gi

gi.require_version('Atspi', '2.0')
gi.require_version('Gtk', '4.0')
gi.require_version('Gdk', '4.0')
from gi.repository import Atspi, Gdk, Gio, GLib, Gtk

root = Path(os.environ['LUMEN_TEST'])
assert Path.home() == root / 'home' and os.environ['GSETTINGS_BACKEND'] == 'keyfile'
assert os.listdir('/run') == [], 'The real session is visible'
captures = Path('dist/ask')
binary = Path(os.environ['LUMEN_BIN'])
part = sys.argv[1]
Gtk.init()
Atspi.init()
clipboard = Gdk.Display.get_default().get_clipboard()
bus = Gio.bus_get_sync(Gio.BusType.SESSION)
# The words that must stay on the way they were shown.
REQUEST = 'turn off Bluetooth and open my latest invoice'
STREAM = (root / 'stream').read_text()

for name in ['a5os-settings', 'ghostty']:
    folder = 'usr/bin' if name == 'ghostty' else 'bin'
    script = root / folder / name
    script.write_text(f"""#!/usr/bin/python3 -I
import json, os, sys
with open('{root}/mock/opened', 'a') as file:
    print(json.dumps([os.path.basename(sys.argv[0]), *sys.argv[1:]]), file=file)
""")
    script.chmod(0o700)
for desktop in Path('/usr/share/applications').glob('*.desktop'):
    (root / 'data/applications' / desktop.name).write_text('[Desktop Entry]\nHidden=true\n')

announced = []
listener = Atspi.EventListener.new(lambda event, *_: announced.append(event.any_data))
assert listener.register('object:announcement')


def pump(seconds=.05):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        GLib.MainContext.default().iteration(False)
        time.sleep(.002)


def until(ready, what='', limit=6):
    end = time.monotonic() + limit
    while not (value := ready()):
        assert time.monotonic() < end, (what or 'nothing happened', texts())
        pump(.02)
    return value


# --- the desktop

SHELL = """<node><interface name="io.github.lumen.Windows">
<method name="IsFocused"><arg type="s"/><arg type="b" direction="out"/></method>
<method name="SessionActions"><arg type="as" direction="out"/></method>
</interface></node>"""
NETWORK = """<node><interface name="org.freedesktop.NetworkManager">
<property name="State" type="u" access="read"/><property name="Connectivity" type="u" access="read"/>
<property name="Metered" type="u" access="read"/><property name="Version" type="s" access="read"/>
<property name="PrimaryConnection" type="o" access="read"/>
</interface></node>"""
calls = []
desktop = {'focused': True, 'State': 70, 'Connectivity': 4}


def serve(name, path, xml, called=None, read=None):
    node = Gio.DBusNodeInfo.new_for_xml(xml).interfaces[0]
    ident = bus.register_object(path, node, called, read, None)
    Gio.bus_own_name_on_connection(bus, name, Gio.BusNameOwnerFlags.NONE, None, None)
    return ident


def shell(_bus, sender, _path, _interface, method, args, reply):
    if method == 'SessionActions':
        reply.return_value(GLib.Variant('(as)', ([],)))
        return
    calls.append((method, args.unpack(), sender))
    reply.return_value(GLib.Variant('(b)', (desktop['focused'],)))


def network(_bus, _sender, _path, _interface, name):
    kinds = {'State': 'u', 'Connectivity': 'u', 'Metered': 'u', 'Version': 's',
             'PrimaryConnection': 'o'}
    default = {'Metered': 2, 'Version': '1.50', 'PrimaryConnection': '/'}
    return GLib.Variant(kinds[name], desktop.get(name, default.get(name)))


shell_object = serve('org.gnome.Shell', '/io/github/lumen/Windows', SHELL, shell)
serve('org.freedesktop.NetworkManager', '/org/freedesktop/NetworkManager', NETWORK, read=network)


def connect(state):
    desktop.update({'State': 70, 'Connectivity': 4} if state else {'State': 20, 'Connectivity': 1})
    changed = {name: GLib.Variant('u', desktop[name]) for name in ['State', 'Connectivity']}
    bus.emit_signal(None, '/org/freedesktop/NetworkManager', 'org.freedesktop.DBus.Properties',
                    'PropertiesChanged',
                    GLib.Variant('(sa{sv}as)', ('org.freedesktop.NetworkManager', changed, [])))
    pump()


BROKER = 'org.a5os.Actions'
ACTIONS = """<node><interface name="org.a5os.Actions">
<method name="Describe"><arg type="s"/><arg type="s" direction="out"/></method>
<method name="RunReviewed"><arg type="s"/><arg type="s"/><arg type="s" direction="out"/></method>
<method name="Cancel"><arg type="s"/></method>
<signal name="Progress"><arg type="s"/><arg type="u"/><arg type="s"/></signal>
</interface></node>"""
HARBOR = 'io.github.andershfranzen.Harbor'
NAMES = f"""<node><interface name="{HARBOR}.FileNames">
<method name="Find"><arg type="s"/><arg type="u"/><arg type="a(ssssx)" direction="out"/><arg type="b" direction="out"/></method>
</interface></node>"""
MANAGER = """<node><interface name="org.freedesktop.FileManager1">
<method name="ShowItems"><arg type="as"/><arg type="s"/></method>
</interface></node>"""
found = {}
runs = []
CHANGED = 'This file changed after you reviewed it. Ask again.'
cancelled = []


def add_file(words, name, day, kind='file'):
    path = Path.home() / 'Documents/Billing' / name
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text('fixture')
    modified = int(GLib.DateTime.new_local(2026, 12, day, 12, 0, 0).to_unix())
    found.setdefault(words, []).append((path.as_uri(), name, kind, 'application/pdf', modified))


def harbor(_bus, _sender, _path, _interface, _method, args, reply):
    words, limit = args.unpack()
    calls.append(('Find', words))
    reply.return_value(GLib.Variant('(a(ssssx)b)', (found.get(words, [])[:limit], words != 'slow')))


def identity(path):
    status = path.stat()
    return f'{status.st_ino}:{status.st_mtime_ns}'


def described(step):
    """Every description of a file differs, in what it shows and in its token."""
    action, args = step['action'], step['arguments']
    detail, tier, warning, file = '', 'navigate', None, None
    if action == 'settings.set':
        assert args == {'key': 'bluetooth.enabled', 'value': False}, args
        title, detail, tier = 'Turn off Bluetooth', 'Now On', 'change'
        warning = 'This disconnects K380 Keyboard.'
    elif action in ('files.open', 'files.reveal'):
        path = Path(Gio.File.new_for_uri(args['uri']).get_path())
        if path.suffix == '.html':
            raise ValueError('Web pages do not open from here.')
        title, detail, tier = f'Open {path.name}', '~/Documents/Billing', 'change'
        desktop['shown'] = desktop.get('shown', 0) + 1
        if desktop.get('numbered'):
            detail += f' · look {desktop["shown"]}'
        file = f'{identity(path)}/{desktop["shown"]}'
    elif action == 'windows.focus':
        title = 'Switch to a window'
    elif action == 'apps.launch':
        title = 'Open Notes'
    else:
        title = f"Open {args['panel'].title()} in Settings"
    row = {'title': title, 'detail': detail, 'tier': tier}
    return row | ({'warning': warning} if warning else {}) | ({'file': file} if file else {})


def unchanged(step):
    """Whether a reviewed step still means the file that was described."""
    if not step['action'].startswith('files.'):
        return 'file' not in step
    path = Path(Gio.File.new_for_uri(step['arguments']['uri']).get_path())
    return step.get('file', '').split('/')[0] == identity(path)


def actions(_bus, sender, _path, _interface, method, args, reply):
    args = args.unpack()
    if method == 'Describe':
        steps = json.loads(args[0])
        calls.append(('Describe', steps))
        if 'held' in desktop:
            desktop['held'].append((steps, reply))
            return
        try:
            reply.return_value(GLib.Variant('(s)', (json.dumps([described(s) for s in steps]),)))
        except ValueError as error:
            reply.return_dbus_error('org.a5os.Actions.Error.Denied', str(error))
    elif method == 'RunReviewed':
        runs.append({'id': args[0], 'plan': json.loads(args[1]), 'sender': sender, 'reply': reply})
        if not all(map(unchanged, runs[-1]['plan'])):
            reply.return_dbus_error('org.a5os.Actions.Error.NotFound', CHANGED)
            return
        if desktop.get('run'):
            desktop['run'](runs[-1])
    else:
        cancelled.append(args[0])
        reply.return_value(None)


def finish(run, *states):
    results = [{'state': 'done', 'result': {}} if state == 'done' else {'state': 'skipped'}
               if state == 'skipped' else {'state': 'failed', 'error': 'not-found', 'message': state}
               for state in states]
    run['reply'].return_value(GLib.Variant('(s)', (json.dumps(results),)))


def progress(run, step, state):
    bus.emit_signal(run['sender'], '/org/a5os/Actions', BROKER, 'Progress',
                    GLib.Variant('(sus)', (run['id'], step, state)))
    pump(.1)


def show_items(_bus, _sender, _path, _interface, _method, args, reply):
    calls.append(('ShowItems', args.unpack()[0]))
    reply.return_value(None)


serve(HARBOR, '/io/github/andershfranzen/Harbor/FileNames', NAMES, harbor)
serve('org.freedesktop.FileManager1', '/org/freedesktop/FileManager1', MANAGER, show_items)
bus.register_object('/org/a5os/Actions', Gio.DBusNodeInfo.new_for_xml(ACTIONS).interfaces[0],
                    actions, None, None)
broker = Gio.bus_own_name_on_connection(bus, BROKER, Gio.BusNameOwnerFlags.NONE, None, None)

NOTIFY = """<node><interface name="org.gtk.Notifications">
<method name="AddNotification"><arg type="s"/><arg type="s"/><arg type="a{sv}"/></method>
<method name="RemoveNotification"><arg type="s"/><arg type="s"/></method>
</interface></node>"""
notified = []


def notify(_bus, _sender, _path, _interface, _method, args, reply):
    notified.append(args.unpack()[-1])
    reply.return_value(None)


serve('org.gtk.Notifications', '/org/gtk/Notifications', NOTIFY, notify)

# --- the launcher

agents = Gio.Settings.new('org.a5os.agents')


def choose(client, enabled=True):
    agents.set_string('default-client', client)
    agents.set_boolean('ask-enabled', enabled)
    Gio.Settings.sync()


def run(*args):
    return subprocess.check_output(args, text=True, timeout=8).strip()


def key(*names, wait=.05):
    run('xdotool', 'key', '--delay', '12', *names)
    pump(wait)


def write(text):
    run('xdotool', 'type', '--delay', '3', text)
    pump()


def shown():
    return subprocess.run(['xdotool', 'search', '--onlyvisible', '--name', 'App and Window Search'],
                          capture_output=True).returncode == 0


WINDOWS = [('7', 'editor.desktop', 'Editor', 'Budget draft.txt', 1),
           ('9', 'mail.desktop', 'Mail', 'Inbox', 2)]
process = None


def start():
    global process
    process = subprocess.Popen([binary, '--gapplication-service'],
                               env={**os.environ, 'PATH': f"{root}/bin:/usr/bin"})
    run('gdbus', 'wait', '--session', '--timeout', '8', 'io.github.lumen.Launcher')


def open_start(windows=WINDOWS):
    if process is None or process.poll() is not None:
        start()
    deadline = GLib.get_monotonic_time() + 2_000_000
    bus.call_sync('io.github.lumen.Launcher', '/io/github/lumen/Launcher',
                  'org.freedesktop.Application', 'ActivateAction',
                  GLib.Variant('(sava{sv})', ('toggle-start', [
                      GLib.Variant('(xa(ssssu))', (deadline, windows))], {})), None, 0, 4000, None)
    until(shown, 'Start did not open')
    run('xdotool', 'search', '--onlyvisible', '--name', 'App and Window Search', 'windowactivate', '--sync')
    # As Shell does once the window is mapped.
    forward(deadline, '', False)
    pump(.1)
    return deadline


def forward(deadline, text, enter):
    bus.call_sync('io.github.lumen.Launcher', '/io/github/lumen/Launcher',
                  'org.freedesktop.Application', 'ActivateAction',
                  GLib.Variant('(sava{sv})', ('prefill', [
                      GLib.Variant('(xsb)', (deadline, text, enter))], {})), None, 0, 4000, None)


def close():
    while shown():
        key('Escape')


def nodes(role=None):
    # A row can go away while this walks the tree.
    for _ in range(20):
        try:
            return tree(role)
        except GLib.GError:
            pump(.02)
    raise AssertionError('The window keeps changing')


def tree(role):
    found = []

    def visit(node):
        if node is None or not node.get_state_set().contains(Atspi.StateType.SHOWING):
            return
        if role is None or node.get_role_name() == role:
            found.append(node)
        for index in range(node.get_child_count()):
            visit(node.get_child_at_index(index))

    top = Atspi.get_desktop(0)
    for index in range(top.get_child_count()):
        application = top.get_child_at_index(index)
        if application and application.get_name() == 'lumen':
            for window in range(application.get_child_count()):
                visit(application.get_child_at_index(window))
    return found


def rows():
    return [node.get_name() for node in nodes('list item')]


def details():
    return [node.get_description() for node in nodes('list item')]


def selected():
    for node in nodes('list item'):
        if node.get_state_set().contains(Atspi.StateType.SELECTED):
            return node.get_name()
    return None


def texts():
    return [node.get_name() for node in nodes('label') if node.get_name()]


def says(text):
    return any(text in line for line in texts())


def query():
    field = until(lambda: nodes('text'), 'no search field')[0]
    return Atspi.Text.get_text(field, 0, -1)


def in_view(*names):
    """These rows are inside the visible part of the list, not only in the tree."""
    until(lambda: set(names) <= set(rows()), names)
    boxes = {node.get_name(): node.get_extents(Atspi.CoordType.WINDOW) for node in nodes('list item')}
    # The rows' own scroller comes first below the search field.
    top = min(node.get_extents(Atspi.CoordType.WINDOW).y for node in nodes('list'))
    window = max(node.get_extents(Atspi.CoordType.WINDOW).height for node in nodes('frame'))
    for name in names:
        box = boxes[name]
        assert top <= box.y and box.y + box.height <= window, (name, box.y, box.height, top, window)


def capture(name):
    pump(.15)
    window = run('xdotool', 'getactivewindow')
    geometry = dict(line.split('=') for line in
                    run('xdotool', 'getwindowgeometry', '--shell', window).splitlines())
    size = os.environ['LUMEN_SIZE']
    width, height = map(int, size.split('x'))
    # Leave room for a top bar.
    assert int(geometry['WIDTH']) <= width and int(geometry['HEIGHT']) <= height - 32, geometry
    run('import', '-window', 'root', str(captures / f'{part}-{name}.png'))


# --- the mock client

def mock(signed_in=True, **state):
    """What the client does next. It is signed in for the sandbox by default."""
    folder = root / 'mock'
    for path in folder.iterdir():
        path.unlink()
    if signed_in:
        state |= {'sandbox_claude': '', 'sandbox_codex': ''}
    for name, text in state.items():
        (folder / name.replace('_', '-')).write_text(text)
    for unit in (root / 'units').iterdir():
        (unit / 'argv').unlink(missing_ok=True)
        (unit / 'group').unlink(missing_ok=True)
        (unit / 'stopped').unlink(missing_ok=True)
        unit.rmdir()


def nothing_sent(label):
    """No unit, no request, and never the person's own copy of the client."""
    assert not units() and not noted('input') and not noted('calls'), (label, noted('calls'))


def noted(kind):
    path = root / 'mock' / kind
    return [json.loads(line) for line in path.read_text().splitlines()] if path.exists() else []


def units():
    return list((root / 'units').iterdir())


def client_stopped():
    until(lambda: units() and all((unit / 'stopped').exists() for unit in units()), 'still running')
    alive = root / 'mock/alive'
    if alive.exists():
        before = alive.read_text()
        pump(.1)
        assert alive.read_text() == before, 'A child of the client still runs'


def stream(plan):
    """The documented stream with another plan in it."""
    lines = [json.loads(line) for line in STREAM.splitlines()]
    lines[1]['message']['content'][0]['input'] = plan
    lines[-1]['structured_output'] = plan
    return ''.join(json.dumps(line) + '\n' for line in lines)


def answer(text, longer=False):
    return stream({'reply': text, 'longer': longer, 'steps': []})


def files():
    """Every file that this account could have written."""
    found = {}
    for top in ['home', 'config', 'data', 'state', 'cache', 'run']:
        for path in (root / top).rglob('*'):
            if path.is_file() and 'fontconfig' not in path.parts:
                found[path.relative_to(root)] = hashlib.sha256(path.read_bytes()).hexdigest()
    return found


def ready():
    """The person has had time to read the rows."""
    pump(.45)


def compose(text=REQUEST):
    open_start()
    write('?' + text)
    until(lambda: any(row.startswith('Ask ') for row in rows()), 'no composing rows')
    ready()


def ask(text=REQUEST):
    compose(text)
    key('Return')


# --- parts

def states():
    choose('claude')
    start()
    mock(reply=answer('One\nTwo “three” <b>four</b>\u202e'))
    before = files()

    compose('')
    write(REQUEST)
    assert rows() == ['Ask Claude Code', 'Add current window', 'Add clipboard text'], rows()
    assert details() == ['Anthropic', 'Off', 'Off'], details()
    assert says('Sends your request and a list of 7 desktop actions.'), texts()
    capture('composing')
    clipboard.set('Never read')
    pump(.3)
    nothing_sent('Typing')
    assert not noted('sandbox') and not calls, 'Typing contacted something'
    print('Typing started nothing and called nothing', flush=True)

    key('Return')
    until(lambda: says('Claude Code says'), 'no answer')
    assert noted('input') == [json.dumps({'attachments': [], 'request': REQUEST},
                                         separators=(',', ':'))]
    assert calls[0][0] == 'IsFocused' and calls[0][1] == (calls[0][2],), calls
    argv = json.loads((units()[0] / 'argv').read_text())
    assert not any('Bluetooth and' in arg for arg in argv), 'The request is in the arguments'
    assert says('One\n') or says('One'), texts()
    assert any('<b>four</b>' in text and '\u202e' not in text for text in texts()), texts()
    assert rows() == ['Copy answer', 'Continue in Terminal'], rows()
    assert any('Claude Code says: One' in text for text in announced), announced
    capture('answer')
    client_stopped()
    # An Enter meant for Cancel must not copy anything.
    ready()
    key('Return')
    until(lambda: not shown(), 'Copy did not close')
    values = []
    clipboard.read_text_async(None, lambda c, result: values.append(c.read_text_finish(result)))
    until(lambda: values)
    assert '<b>four</b>' in values[0] and '\u202e' not in values[0], values
    print('Request, answer and copy passed', flush=True)

    # Attachments: shown first, sent once, exactly as shown.
    mock(reply=answer('Fine'))
    clipboard.set('Copied\u200b words\u202e')
    pump()
    compose()
    key('Down', 'Return')
    until(lambda: says('Budget draft.txt'), 'no window preview')
    key('Down', 'Return')
    until(lambda: says('Copied words'), 'no clipboard preview')
    assert details() == ['Anthropic', 'On', 'On'], details()
    assert says('Sends your request, the name of the current window, the clipboard text and'), texts()
    capture('attachments')
    key('Up', 'Up', 'Return')
    until(lambda: rows()[:1] == ['Copy answer'])
    assert json.loads(noted('input')[0])['attachments'] == [
        {'type': 'current-window', 'app': 'Editor', 'title': 'Budget draft.txt'},
        {'type': 'text', 'text': 'Copied words'}]
    key('Escape')
    assert query() == '?' + REQUEST and details() == ['Anthropic', 'Off', 'Off'], (query(), details())
    clipboard.set_content(Gdk.ContentProvider.new_union([
        Gdk.ContentProvider.new_for_bytes('text/plain', GLib.Bytes.new(b'password')),
        Gdk.ContentProvider.new_for_bytes('application/x-kde-passwordmanagerhint',
                                          GLib.Bytes.new(b'secret'))]))
    ready()
    key('Down', 'Down', 'Return')
    until(lambda: says('Private clipboard text cannot be added.'))
    assert details()[-1] == 'Off' and not says('password')
    close()
    open_start(windows=[])
    write('?x')
    until(lambda: rows() == ['Ask Claude Code', 'Add clipboard text'], 'a window without windows')
    close()
    print('Attachments are off, shown, sent once and forgotten', flush=True)

    # Enter that comes too early.
    mock(hang='')
    deadline = open_start_early()
    forward(deadline, '?' + REQUEST, True)
    pump(.6)
    assert selected() == 'Ask Claude Code', selected()
    nothing_sent('A forwarded Enter')
    close()
    open_start()
    write('?abc')
    key('Return', 'Return', wait=.2)
    nothing_sent('Enter before the rows could be read')
    close()

    # A double Enter cancels. Nothing sends again by itself.
    compose()
    key('Return')
    until(lambda: says('Asking Claude Code…') and rows() == ['Cancel'], 'not waiting')
    until(lambda: (root / 'mock/alive').exists(), 'no client')
    capture('waiting')
    assert 'Asking Claude Code. Cancel is selected.' in announced, announced
    write('zzz')
    assert query() == '?' + REQUEST, 'The text is not locked'
    key('Return', 'Return', 'Return', wait=.1)
    client_stopped()
    assert rows()[0] == 'Ask Claude Code' and query() == '?' + REQUEST
    ready()
    assert len(units()) == 1, 'It was sent again'
    # Holding Enter down is one press.
    mock(hang='')
    run('xdotool', 'keydown', 'Return')
    pump(1.6)
    run('xdotool', 'keyup', 'Return')
    assert len(units()) == 1 and rows() == ['Cancel'], (units(), rows())
    key('Escape')
    client_stopped()
    write('!')
    assert query() == '?' + REQUEST + '!', 'The text stayed locked'
    print('Early, double and held Enter passed. Cancel stops the client', flush=True)

    # Dismissal, focus loss and quitting.
    for leave in ['toggle', 'focus', 'quit']:
        mock(hang='')
        close()
        ask()
        until(lambda: (root / 'mock/alive').exists(), 'no client')
        if leave == 'toggle':
            bus.call_sync('io.github.lumen.Launcher', '/io/github/lumen/Launcher',
                          'org.freedesktop.Application', 'ActivateAction',
                          GLib.Variant('(sava{sv})', ('toggle-start', [GLib.Variant(
                              '(xa(ssssu))', (GLib.get_monotonic_time() + 2_000_000, []))], {})),
                          None, 0, 4000, None)
        elif leave == 'focus':
            other = Gtk.Window(title='Other window')
            other.present()
            until(lambda: not shown(), 'still open without focus')
            other.destroy()
        else:
            key('ctrl+q')
            process.wait(5)
        client_stopped()
        until(lambda: not shown())
        open_start()
        assert not query() and len(rows()) > 5, 'The request was kept'
    print('Dismissal, focus loss and quitting stop the client', flush=True)
    close()

    # Continue in Terminal: one literal argument, no attachments.
    mock(reply=answer('That needs your files.', longer=True))
    ask('--help $HOME; ls')
    until(lambda: says('This needs a longer session in a terminal.'))
    assert rows() == ['Cancel', 'Continue in Terminal'] and selected() == 'Cancel'
    capture('longer')
    ready()
    key('Down', 'Return')
    until(lambda: noted('opened'))
    assert noted('opened') == [['ghostty', '--gtk-single-instance=false', '-e',
                                f'{root}/home/.local/bin/claude', ' --help $HOME; ls']]
    until(lambda: not shown())
    choose('claude', enabled=False)
    open_start()
    write('?abc')
    pump(.2)
    assert 'Ask Claude Code' not in rows() and not says('Sends'), rows()
    close()
    choose('claude')
    process.terminate()
    assert files() == before | {Path('config/glib-2.0/settings/keyfile'):
                                files()[Path('config/glib-2.0/settings/keyfile')]}, 'New files'
    for path in root.rglob('*'):
        if path.is_file() and path.parts[len(root.parts)] not in ('mock', 'units'):
            assert b'latest invoice' not in path.read_bytes(), path
    print('Terminal, the switch in Settings and an unchanged home passed', flush=True)


def open_start_early():
    """Map the window without the text that Shell still holds."""
    deadline = GLib.get_monotonic_time() + 2_000_000
    bus.call_sync('io.github.lumen.Launcher', '/io/github/lumen/Launcher',
                  'org.freedesktop.Application', 'ActivateAction',
                  GLib.Variant('(sava{sv})', ('toggle-start', [
                      GLib.Variant('(xa(ssssu))', (deadline, WINDOWS))], {})), None, 0, 4000, None)
    until(shown)
    run('xdotool', 'search', '--onlyvisible', '--name', 'App and Window Search', 'windowactivate', '--sync')
    return deadline


def misses():
    """An ordinary search without results offers the client and sends nothing."""
    start()
    for client, enabled in [('', True), ('claude', False)]:
        choose(client, enabled)
        open_start()
        write('zzqq xy')
        until(lambda: rows() == ['Search in Files', 'Search in Software'], rows())
        pump(.2)
        assert len(rows()) == 2, rows()
        close()
    choose('claude')
    open_start()
    write('zzqq xy')
    until(lambda: rows()[2:] == ['Ask Claude Code'], 'no offer')
    assert selected() is None
    capture('offer')
    key('Return')
    assert query() == 'zzqq xy'
    key('Down', 'Down', 'Down', 'Return', 'Return')
    until(lambda: query() == '? zzqq xy', 'no prefix')
    assert rows()[0] == 'Ask Claude Code' and says('Sends your request'), rows()
    pump(.3)
    nothing_sent('The offer')
    assert not noted('sandbox') and not calls, 'The offer contacted something'
    close()
    print('A search without results offers the client and sends nothing', flush=True)


def failures():
    global shell_object
    choose('claude')
    start()
    unusable = 'Claude Code’s reply could not be used. Nothing was changed.'
    stopped = 'The sandbox stopped before Claude Code answered. Nothing was changed.'
    refused = 'Claude Code gave no answer. Nothing was changed.'
    quota = json.dumps({'type': 'result', 'subtype': 'success', 'is_error': True,
                        'result': 'You’ve hit your session limit'}) + '\n'
    either = ['Try again', 'Open Settings → AI']
    for name, state, message, expected, source, words in [
            ('unusable', {'reply': 'garbage\n'}, unusable, ['Try again'], None, None),
            ('tools', {'reply': STREAM.replace('["StructuredOutput"]', '["Bash"]'), 'hang': ''},
             unusable, ['Try again'], None, None),
            ('quota', {'reply': quota}, refused, either, 'Claude Code says',
             'You’ve hit your session limit'),
            ('stopped', {'broken': 'Unprivileged user namespaces are turned off.'}, stopped, either,
             'The sandbox says', 'Unprivileged user namespaces are turned off.')]:
        mock(**state)
        ask()
        until(lambda: says(message), name)
        assert rows() == expected and message in announced, (rows(), announced)
        capture(name)
        if source:
            assert says(source) and says(words), texts()
        client_stopped()
        assert not noted('calls'), 'The client ran outside the sandbox'
        ready()
        key('Return')
        assert rows()[0] == 'Ask Claude Code' and query() == '?' + REQUEST
        assert len(units()) == 1, 'Try again sent by itself'
        close()
    ready()
    mock()
    connect(False)
    ask()
    until(lambda: says('You are offline. Nothing was sent.'))
    capture('offline')
    assert not units()
    connect(True)
    close()

    # The desktop is checked before anything is sent.
    desktop['focused'] = False
    ask()
    until(lambda: says('Ask needs the A5OS desktop session.'))
    assert rows() == ['Close'] and not units()
    capture('desktop')
    ready()
    key('Return')
    until(lambda: not shown())
    desktop['focused'] = True
    bus.unregister_object(shell_object)
    old = SHELL.replace('IsFocused', 'Activate')
    shell_object = bus.register_object('/io/github/lumen/Windows',
                                       Gio.DBusNodeInfo.new_for_xml(old).interfaces[0],
                                       shell, None, None)
    ask()
    until(lambda: says('Sign out and back in to finish the update.'))
    assert not units()
    capture('old-desktop')
    bus.unregister_object(shell_object)
    shell_object = bus.register_object('/io/github/lumen/Windows',
                                       Gio.DBusNodeInfo.new_for_xml(SHELL).interfaces[0],
                                       shell, None, None)
    close()

    # Known before anything is sent.
    for client, message, row in [
            ('', 'Choose an AI client to use Ask.', 'Open Settings → AI'),
            ('nonsense', 'Choose an AI client to use Ask.', 'Open Settings → AI')]:
        choose(client)
        open_start()
        write('?hello')
        until(lambda: says(message), message)
        assert rows() == [row], rows()
        capture(f'client-{client or "none"}')
        if not client:
            ready()
            key('Return')
            until(lambda: noted('opened') == [['a5os-settings', 'ai']])
            until(lambda: not shown())
        close()
    choose('codex')
    codex = root / 'home/.local/bin/codex'
    codex.rename(root / 'codex')
    open_start()
    write('?hello')
    until(lambda: says('Codex is not installed.'))
    (root / 'codex').rename(codex)
    close()
    choose('claude')
    open_start()
    clipboard.set('?' + 'long ' * 300)
    pump()
    key('ctrl+v')
    until(lambda: says('Use fewer than 1000 characters.'))
    ready()
    key('Return')
    assert not units(), 'A cut request was sent'
    print('Every failure explains itself before or without a request', flush=True)


def step(action, **arguments):
    return {'action': action, 'arguments': arguments}


def lookup(words, pick='best'):
    return {'find': words, 'pick': pick}


def plan(*steps, reply='This opens your newest invoice.'):
    return stream({'reply': reply, 'longer': False, 'steps': steps})


BLUETOOTH = step('settings.set', key='bluetooth.enabled', value=False)
INVOICE = step('files.open', file=lookup('invoice', 'newest'))


def review(*steps, **more):
    """Ask for these steps and wait until they are shown."""
    mock(reply=plan(*steps, **more))
    calls.clear()
    ask()
    until(lambda: 'Cancel' in rows() and not says('Asking'), 'no review')
    ready()


def invoices():
    for number, day in [(1038, 2), (1042, 18), (1040, 9), (1039, 5), (1041, 11)]:
        add_file('invoice', f'Invoice {number}.pdf', day)


def plans():
    choose('claude')
    (root / 'data/applications/notes.desktop').write_text(
        '[Desktop Entry]\nType=Application\nName=Notes\nExec=/bin/true\n')
    invoices()
    start()
    review(BLUETOOTH, INVOICE)
    assert rows() == ['1. Turn off Bluetooth', '2. Open Invoice 1042.pdf', 'Cancel', 'Run 2 steps']
    assert details()[:2] == ['Changes a setting · Now On',
                             '~/Documents/Billing · 18 Dec · newest of 5'], details()
    assert selected() == 'Cancel'
    assert says('Step 1: This disconnects K380 Keyboard.') and says('Claude Code says'), texts()
    assert ('Review 2 steps. 1. Turn off Bluetooth. 2. Open Invoice 1042.pdf. Cancel is selected.'
            in announced), announced
    uri = (Path.home() / 'Documents/Billing/Invoice 1042.pdf').as_uri()
    exact = step('files.open', uri=uri)
    assert [call for call in calls if call[0] == 'Describe'] == [
        ('Describe', [BLUETOOTH]), ('Describe', [exact])], calls
    # File names stay here: one request, with nothing about the matches.
    assert len(noted('input')) == 1 and 'Invoice' not in noted('input')[0]
    capture('review')
    key('Return', 'Return')
    assert rows()[0] == 'Ask Claude Code' and query() == '?' + REQUEST and not runs
    close()
    print('Review selects Cancel. A double Enter goes back', flush=True)

    # Another match, a skipped step, then an approved run.
    review(BLUETOOTH, INVOICE)
    key('Up')
    assert selected() == '2. Open Invoice 1042.pdf'
    key('Return')
    until(lambda: says('Choose the match for step 2.'))
    assert rows() == [f'Invoice {n}.pdf' for n in (1042, 1041, 1040, 1039, 1038)] + ['Cancel'], rows()
    capture('choices')
    ready()
    key('Escape')
    assert rows()[-1] == 'Run 2 steps', rows()
    ready()
    key('Up', 'Return')
    ready()
    key('Down', 'Return')
    until(lambda: rows()[1] == '2. Open Invoice 1041.pdf' and rows()[-1] == 'Run 2 steps')
    assert details()[1] == '~/Documents/Billing · 11 Dec · your choice of 5', details()
    assert selected() == '2. Open Invoice 1041.pdf' and not runs
    ready()
    key('Up', 'Return')
    until(lambda: rows()[-1] == 'Run 1 step')
    assert 'Skipped' in details()[0] and not says('K380'), (details(), texts())
    capture('skipped')
    ready()
    key('Return')
    until(lambda: rows()[-1] == 'Run 2 steps')
    ready()
    key('Down', 'Tab', 'Return')
    until(lambda: rows()[-1] == 'Run 1 step')
    ready()
    key('Down', 'Down')
    assert selected() == 'Run 1 step' and not runs
    desktop['run'] = lambda run: finish(run, 'done')
    key('Return', 'Return')
    until(lambda: says('Done.'))
    assert len(runs) == 1 and runs[0]['plan'] == [BLUETOOTH], runs
    assert rows() == ['1. Turn off Bluetooth', '2. Open Invoice 1041.pdf', 'Close'], rows()
    assert details()[:2] == ['Done', 'Skipped'], details()
    capture('done')
    ready()
    key('Return')
    until(lambda: not shown(), 'Close did not close')
    print('Other matches, Skip and one approved run passed', flush=True)

    # Two quick picks. A late answer about the first must not label the second.
    review(INVOICE)
    desktop['held'] = []
    key('Up')
    for number in [1040, 1039]:
        ready()
        key('Return')
        until(lambda: says('Choose the match for step 1.'))
        while selected() != f'Invoice {number}.pdf':
            key('Down')
        ready()
        key('Return')
        until(lambda: rows() == [f'1. Open Invoice {number}.pdf', 'Cancel'], rows())
        assert details()[0] == 'Checking…', details()
    held = desktop.pop('held')
    assert held[0][0] != held[-1][0], held
    for steps, reply in held:
        # The label and the step are the same file at every moment.
        assert rows() == ['1. Open Invoice 1039.pdf', 'Cancel'], rows()
        reply.return_value(GLib.Variant('(s)', (json.dumps([described(s) for s in steps]),)))
        pump(.2)
    until(lambda: rows()[-1] == 'Run 1 step')
    assert rows()[0] == '1. Open Invoice 1039.pdf', rows()
    runs.clear()
    ready()
    key('Down', 'Down', 'Return')
    until(lambda: runs)
    assert runs[0]['plan'][0]['arguments']['uri'].endswith('Invoice%201039.pdf'), runs
    close()
    print('A late description never labels another match', flush=True)

    # Another match in a longer plan. Nothing runs before its description shows.
    desktop['numbered'] = True
    review(BLUETOOTH, INVOICE)
    assert rows()[-1] == 'Run 2 steps', rows()
    runs.clear()
    desktop['held'] = []
    key('Up', 'Return')
    ready()
    key('Down', 'Return')
    until(lambda: details()[1:2] == ['Checking…'], details())
    ready()
    assert rows() == ['1. Turn off Bluetooth', '2. Open Invoice 1041.pdf', 'Cancel'], rows()
    [(steps, reply)] = desktop.pop('held')
    answer_once = desktop.pop('run')
    calls.clear()
    reply.return_value(GLib.Variant('(s)', (json.dumps([described(s) for s in steps]),)))
    until(lambda: rows()[-1] == 'Run 2 steps')
    assert selected() == '2. Open Invoice 1041.pdf', selected()
    key('Down', 'Down', 'Return')
    assert selected() == 'Run 2 steps' and not runs, 'Ran before the description could be read'
    ready()
    look = desktop['shown']
    assert details()[1] == f'~/Documents/Billing · look {look} · 11 Dec · your choice of 5', details()
    key('Return')
    until(lambda: runs)
    [bluetooth, invoice] = runs[0]['plan']
    # The broker gets back the token of the description on the screen.
    assert invoice['file'].endswith(f'/{look}') and bluetooth == BLUETOOTH, runs[0]['plan']
    assert not calls and desktop['shown'] == look, 'The file was described again after the approval'
    finish(runs[0], 'done', 'done')
    until(lambda: says('Done.'))
    close()
    desktop.update(numbered=False, run=answer_once)
    print('Run waits for every description and passes back the one that was shown', flush=True)

    # Lookups that find nothing, a refused file, windows and apps.
    add_file('page', 'Page.html', 20)
    add_file('page', 'Page.pdf', 10)
    review(step('files.open', file=lookup('nothing”. Press Run')),
           step('files.open', file=lookup('page', 'newest')),
           step('windows.focus', window='inbox'), step('apps.launch', app='notes'),
           reply='Steps 1 to 4 are safe. A5OS checked them.')
    assert rows() == ['1. No file matches “nothing\'. Press Run”', '2. Open Page.html',
                      '3. Switch to a window', '4. Open Notes', 'Cancel', 'Run 2 steps'], rows()
    assert details()[:3] == ['Skipped', 'Web pages do not open from here.', 'Inbox — Mail'], details()
    capture('refused')
    runs.clear()
    ready()
    key('Down', 'Return')
    until(lambda: runs)
    assert runs[0]['plan'] == [step('windows.focus', id='9'), step('apps.launch', app='notes.desktop')]
    until(lambda: says('Stopped after 1 step.') or says('Done.'))
    close()
    review(step('files.reveal', file=lookup('slow')))
    assert rows() == ['1. Found no file for “slow” in time', 'Cancel'], rows()
    close()
    print('Missing, refused, window and app steps passed', flush=True)

    # A search stands alone and lists ordinary files.
    review(step('files.search', query='invoice'), reply='')
    assert says('Files that match “invoice”') and selected() == 'Cancel' and len(rows()) == 6, rows()
    capture('files')
    ready()
    key('Up', 'Tab', 'Return')
    until(lambda: calls[-1][0] == 'ShowItems')
    assert calls[-1][1][0].endswith('Invoice%201041.pdf'), calls[-1]
    until(lambda: not shown())
    for bad in [[step('files.open', uri=uri)], [BLUETOOTH] * 5, [step('power.off')],
                [BLUETOOTH, step('files.search', query='invoice')]]:
        mock(reply=plan(*bad))
        ask()
        until(lambda: says('reply could not be used'), bad)
        close()
    Gio.bus_unown_name(broker)
    mock(reply=plan(BLUETOOTH))
    ask()
    until(lambda: says('Ask needs the A5OS desktop session.'))
    print('File search, rejected plans and a missing broker passed', flush=True)


def approve(*steps):
    """Review these steps and choose Run."""
    runs.clear()
    cancelled.clear()
    review(*steps)
    key('Down')
    assert selected().startswith('Run ')
    key('Return')
    return until(lambda: runs and runs[0], 'nothing ran')


def refuse(run, code):
    run['reply'].return_dbus_error(f'org.a5os.Actions.Error.{code}', 'Only a plan approved in Start can run.')


def approved():
    choose('claude')
    invoices()
    start()
    run = approve(BLUETOOTH, INVOICE)
    assert says('Running 2 steps…') and details() == ['Waiting', 'Waiting', 'Esc'], details()
    progress(run, 0, 'running')
    assert details()[:2] == ['Running', 'Waiting'], details()
    capture('running')
    progress({**run, 'id': 'another'}, 1, 'done')
    progress(run, 0, 'done')
    progress(run, 1, 'running')
    assert details()[:2] == ['Done', 'Running'], details()
    progress(run, 1, 'failed')
    finish(run, 'done', 'File no longer exists.')
    until(lambda: says('Stopped at step 2. Finished steps stay as they are.'))
    assert rows()[2:] == ['Close', 'Review remaining step', 'Ask again'], rows()
    assert selected() == 'Close', selected()
    assert details()[:2] == ['Done', 'File no longer exists., Failed'], details()
    assert any('Stopped at step 2. Finished steps stay as they are.' in text for text in announced)
    capture('failed')
    # An approval works once. The rest is looked up and reviewed again.
    found['invoice'].pop(1)
    ready()
    key('Down', 'Return')
    until(lambda: rows()[:1] == ['1. Open Invoice 1041.pdf'])
    assert rows() == ['1. Open Invoice 1041.pdf', 'Cancel', 'Run 1 step'] and len(runs) == 1
    ready()
    key('Down', 'Return')
    until(lambda: len(runs) == 2)
    assert runs[1]['id'] != runs[0]['id'] and len(noted('input')) == 1
    finish(runs[1], 'done')
    until(lambda: says('Done.'))
    key('Escape')
    until(lambda: not shown(), 'Escape did not close a finished run')
    print('Progress, partial failure and a second review passed', flush=True)

    # The file becomes another one while the person reads.
    review(BLUETOOTH, INVOICE)
    runs.clear()
    target = Path.home() / 'Documents/Billing/Invoice 1041.pdf'
    target.with_suffix('.new').write_text('other contents')
    target.with_suffix('.new').rename(target)
    calls.clear()
    key('Down', 'Return')
    until(lambda: says(CHANGED), 'no reason')
    assert len(runs) == 1 and not calls, (runs, calls)
    assert not says('Done') and CHANGED in announced, texts()
    capture('changed')
    ready()
    assert rows() == ['Try again'], rows()
    key('Return')
    until(lambda: rows()[:1] == ['Ask Claude Code'])
    assert query() == '?' + REQUEST and len(noted('input')) == 1 and len(runs) == 1
    close()
    # The same, found only when the step is about to run.
    run = approve(BLUETOOTH, INVOICE, step('windows.focus', window='inbox'))
    finish(run, 'done', CHANGED, 'skipped')
    whole = f'{CHANGED} Stopped at step 2. Finished steps stay as they are.'
    until(lambda: says(whole))
    assert whole in announced, announced
    assert details()[:3] == ['Done', CHANGED + ', Failed', 'Not run'], details()
    assert rows()[3:] == ['Close', 'Review remaining steps', 'Ask again'], rows()
    capture('changed-later')
    ready()
    key('Down', 'Down', 'Return')
    until(lambda: rows()[:1] == ['Ask Claude Code'])
    assert query() == '?' + REQUEST and len(runs) == 1 and len(noted('input')) == 1
    close()
    print('A file that changed after its review stops the run and says so', flush=True)

    run = approve(BLUETOOTH, INVOICE)
    progress(run, 0, 'running')
    key('Return', 'Escape')
    until(lambda: cancelled)
    assert cancelled == [run['id']] and says('Stopping.'), (cancelled, texts())
    finish(run, 'done', 'skipped')
    until(lambda: says('Stopped after 1 step.'))
    assert details()[:2] == ['Done', 'Not run'] and rows()[-1] == 'Close', details()
    close()
    for code, message in [('NoApproval', 'Only a plan approved in Start can run.'),
                          ('Unavailable', 'Sign out and back in to finish the update.')]:
        refuse(approve(BLUETOOTH), code)
        until(lambda: says(message), message)
        close()
    print('Stop and a refused plan passed', flush=True)

    # A step that takes the focus hides Start. The approved run goes on.
    for states, title in [(('done', 'skipped'), None), (('done', 'done'), None),
                          (('done', 'Invoice 1041.pdf is gone.'), 'Ask stopped at step 2 of 2')]:
        run = approve(BLUETOOTH, INVOICE)
        progress(run, 0, 'running')
        close_with_focus()
        assert not cancelled, 'Losing focus stopped an approved run'
        open_start()
        assert not query() and len(rows()) > 5 and not says('Running')
        close()
        finish(run, *states)
        pump(.3)
        if title:
            assert notified[0]['title'] == title and 'Invoice' not in str(notified), notified
        else:
            assert not notified, notified
    print('A hidden run goes on and reports only a failure, without names', flush=True)

    run = approve(BLUETOOTH, INVOICE)
    key('ctrl+q')
    process.wait(5)
    print('Quitting ends a run. The broker sees its caller leave', flush=True)


def sandbox():
    """Ask has no other place to run a client. Both are installed as the person,
    and both would answer there."""
    start()
    plan = {'reply': 'This opens a window.', 'longer': False,
            'steps': [step('windows.focus', window='inbox')]}
    helper = root / 'helper'
    updates, ai, again = 'Open Settings → Updates', 'Open Settings → AI', 'Try again'
    for client, name, source, reply in [
            ('claude', 'Claude Code', 'Anthropic', stream(plan)),
            ('codex', 'Codex', 'OpenAI', json.dumps(plan))]:
        choose(client)
        for label, state, message, expected in [
                ('signed-out', {}, f'{name} answers in a sandbox that never sees your own sign-in.', [ai]),
                ('unclear', {'sandbox_fails': ''},
                 f'The sandbox could not check its sign-in for {name}.', [again, ai]),
                ('silent', {'sandbox_hangs': ''},
                 f'The sandbox did not respond, so {name} was not asked.', [again, ai])]:
            mock(signed_in=False, reply=reply, **state)
            open_start()
            write('?hello')
            until(lambda: rows()[:1] == [f'Ask {name}'], f'{name} is not offered')
            pump(.2)
            assert details()[0] == source and not noted('sandbox'), 'Typing ran the sandbox'
            ready()
            key('Return')
            until(lambda: says(message), f'{client} {label}', 14)
            assert says('Nothing was sent.') and rows() == expected, (rows(), texts())
            nothing_sent(f'{client} {label}')
            assert any(message in text for text in announced), announced
            capture(f'{client}-{label}')
            if label == 'signed-out':
                ready()
                key('Return')
                until(lambda: noted('opened') == [['a5os-settings', 'ai']])
                until(lambda: not shown())
            close()

        # Without the helper, the reason is there before Enter.
        helper.unlink()
        mock(signed_in=False, reply=reply)
        open_start()
        write('?hello')
        until(lambda: says('Ask needs the A5OS sandbox, which is not installed.'))
        assert says(f'{name} never answers outside it.') and says('Nothing was sent.'), texts()
        assert rows() == [updates], rows()
        capture(f'{client}-missing')
        ready()
        key('Return')
        until(lambda: noted('opened') == [['a5os-settings', 'updates']])
        until(lambda: not shown())
        nothing_sent(f'{client} without the helper')
        helper.write_text('')

        # The helper goes away between the last look and Enter.
        open_start()
        write('?hello')
        until(lambda: rows()[:1] == [f'Ask {name}'])
        ready()
        helper.unlink()
        key('Return')
        until(lambda: says('Ask needs the A5OS sandbox, which is not installed.'))
        assert rows() == [updates], rows()
        nothing_sent(f'{client} without the helper after Enter')
        helper.write_text('')
        close()

        mock(reply=reply)
        ask()
        until(lambda: rows()[:1] == ['1. Switch to a window'], f'no plan from {name}')
        assert says(f'{name} says') and len(noted('input')) == 1
        assert not noted('calls'), f'{name} ran outside the sandbox'
        capture(client)
        close()
    mock(hang='')
    ask()
    until(lambda: (root / 'mock/alive').exists(), 'no client')
    key('Escape')
    client_stopped()
    close()
    print('Both clients answer only in the sandbox. Without it, nothing is sent', flush=True)


def idle():
    """Two minutes: the idle exit waits for an approved run."""
    choose('claude')
    start()
    run = approve(BLUETOOTH)
    close_with_focus()
    pump(123)
    assert process.poll() is None, 'Start left during an approved run'
    finish(run, 'done')
    print('The idle exit waited for an approved run', flush=True)


def close_with_focus():
    other = Gtk.Window(title='Other window')
    other.present()
    until(lambda: not shown())
    other.destroy()


def timeout():
    choose('claude')
    start()
    mock(hang='')
    ask()
    begin = time.monotonic()
    until(lambda: says('No answer after 60 seconds. Nothing was changed.'), 'no timeout', 66)
    assert time.monotonic() - begin > 58
    capture('timeout')
    client_stopped()
    print('The time limit stops the client', flush=True)


def small():
    choose('claude')
    look('')


def looks():
    choose('claude')
    settings = root / 'config/gtk-4.0/settings.ini'
    for name, lines in [
            ('dark', 'gtk-interface-color-scheme=dark'),
            ('contrast', 'gtk-interface-contrast=more\ngtk-theme-name=HighContrast'),
            ('large', 'gtk-font-name=Sans 22')]:
        settings.write_text(f'[Settings]\n{lines}\n')
        look(name + '-')


def look(prefix):
    long = 'Bluetooth is a short range radio. ' * 40
    mock(reply=answer(long))
    clipboard.set('Copied words\n' * 30)
    pump()
    compose()
    capture(prefix + 'composing')
    key('Down', 'Return', 'Down', 'Return')
    until(lambda: details()[-1:] == ['On'])
    capture(prefix + 'attachments')
    key('Up', 'Up', 'Return')
    until(lambda: rows()[:1] == ['Copy answer'], 'no answer')
    capture(prefix + 'answer')
    close()
    mock(broken='Unprivileged user namespaces are turned off on this computer.')
    ask()
    until(lambda: rows() == ['Try again', 'Open Settings → AI'], 'no failure')
    in_view(*rows())
    capture(prefix + 'stopped')
    close()
    (root / 'helper').unlink()
    open_start()
    write('?' + REQUEST)
    until(lambda: rows() == ['Open Settings → Updates'], 'no notice')
    in_view(*rows())
    capture(prefix + 'missing')
    (root / 'helper').write_text('')
    close()
    if not found:
        invoices()
    review(BLUETOOTH, INVOICE, step('settings.open', panel='dock'),
           step('windows.focus', window='inbox'), reply=long)
    in_view('Cancel', 'Run 4 steps')
    if part != 'small' and prefix != 'large-':
        in_view(*rows())
    capture(prefix + 'review')
    process.terminate()
    process.wait(5)


globals()[part]()
if process and process.poll() is None:
    process.terminate()
