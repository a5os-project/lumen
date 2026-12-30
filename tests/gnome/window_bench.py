from pathlib import Path
import math
import statistics
import time

from keys import Keys
from stock import until
from windows import GLib, Gtk, make_window, type_ahead, wait_for


def measure(keys, log, target):
    start = GLib.get_monotonic_time()
    keys.tap(keys.SUPER)
    frame, _ = until(log, 'lumen')
    type_ahead(keys, target.get_title())
    wait_for(lambda: not target.is_active(), 'Fixture was already focused')
    time.sleep(.06)
    enter = GLib.get_monotonic_time()
    keys.tap(keys.ENTER)
    wait_for(target.is_active, 'Wrong window')
    focused = GLib.get_monotonic_time()
    until(log, 'unfocused')
    time.sleep(.12)
    return frame - start, focused - enter


def benchmark(keys, log):
    until(log, 'ready')
    keys.tap(keys.ESC)
    time.sleep(.6)
    app = Gtk.Application(application_id='io.github.lumen.Paperclip')
    app.register(None)
    pair = [make_window(app, name) for name in ('maple', 'birch')]
    data = [measure(keys, log, pair[i % 2]) for i in range(54)][4:]
    for window in pair:
        window.destroy()
    for label, series in zip(['Super to paint', 'Enter to GTK focus'], zip(*data)):
        p95 = sorted(series)[math.ceil(.95 * len(series)) - 1]
        print(f'{label} median {statistics.median(series)/1000:.2f} ms, p95 {p95/1000:.2f} ms')


if __name__ == '__main__':
    keyboard = Keys()
    try:
        with (Path.home() / 'shell.log').open() as stream:
            benchmark(keyboard, stream)
    finally:
        keyboard.stop()
