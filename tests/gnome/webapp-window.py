"""One window with a chosen Wayland name. It records launches and focus."""
from pathlib import Path
import sys

import gi
gi.require_version('Gtk', '4.0')
from gi.repository import GLib, Gtk

name, title = sys.argv[1:]
GLib.set_prgname(name)
Gtk.init()
record = Path.home() / (name + '.log')


def note(text):
    with record.open('a') as output:
        print(text, file=output)


note('launched')
window = Gtk.Window(title=title, default_width=420, default_height=300)
window.connect('notify::is-active', lambda w, _: note('focused' if w.is_active() else 'unfocused'))
window.present()
loop = GLib.MainLoop()
window.connect('close-request', lambda _: loop.quit())
loop.run()
