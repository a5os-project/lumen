"""Input helper for disposable GNOME Wayland sessions."""
import os

from gi.repository import Gio, GLib


class Keys:
    SUPER = 0xffeb
    ESC = 0xff1b
    ENTER = 0xff0d
    _bus_name = 'org.gnome.Mutter.RemoteDesktop'

    def __init__(self):
        if os.getenv('WAYLAND_DISPLAY') != 'lumen-test':
            raise RuntimeError('Run under tests/gnome/session.sh')
        self.bus = Gio.bus_get_sync(Gio.BusType.SESSION)
        self.path, = self.bus.call_sync(
            self._bus_name, '/org/gnome/Mutter/RemoteDesktop', self._bus_name,
            'CreateSession', None, None, 0, 3000, None).unpack()
        self._call('Start')

    def _call(self, name, args=None):
        self.bus.call_sync(self._bus_name, self.path, self._bus_name + '.Session',
                           name, args, None, 0, 3000, None)

    def send(self, sym, pressed):
        self._call('NotifyKeyboardKeysym', GLib.Variant('(ub)', (sym, pressed)))

    def tap(self, sym):
        self.send(sym, True)
        self.send(sym, False)

    def type(self, text):
        for char in text:
            self.tap(ord(char))

    def stop(self):
        self._call('Stop')
