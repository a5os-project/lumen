"""Time the last calculation key to a painted result panel on private Wayland."""
from pathlib import Path
import math
import statistics
import subprocess
import time

from gi.repository import GLib
from keys import Keys
from stock import until


def measure(keys, log):
    start = GLib.get_monotonic_time()
    keys.tap(keys.SUPER)
    frame, _ = until(log, 'lumen')
    _, home = until(log, 'panel')
    assert int(home[2]) == 388 and 570 < int(home[3]) < 610, home
    keys.type('42+')
    _, incomplete = until(log, 'panel')
    time.sleep(.09)
    last = GLib.get_monotonic_time()
    keys.tap(ord('3'))
    result, panel = until(log, 'panel')
    # A complete expression adds the action footer to the single row.
    assert int(panel[3]) > int(incomplete[3]), (incomplete, panel)
    keys.tap(keys.SUPER)
    until(log, 'unfocused')
    time.sleep(.075)
    return frame - start, result - last


if __name__ == '__main__':
    keyboard = Keys()
    try:
        with (Path.home() / 'shell.log').open() as stream:
            until(stream, 'ready')
            keyboard.tap(keyboard.ESC)
            time.sleep(.5)
            subprocess.run([Path.home() / '.local/bin/lumen', 'quit'], check=True)
            time.sleep(.25)
            cold, _ = measure(keyboard, stream)
            print(f'Fresh process, Super to paint {cold/1000:.2f} ms')
            data = [measure(keyboard, stream) for _ in range(54)][4:]
        for label, series in zip(['Super to paint', 'Last key to calculation panel'], zip(*data)):
            p95 = sorted(series)[math.ceil(.95 * len(series)) - 1]
            print(f'{label} median {statistics.median(series)/1000:.2f} ms, p95 {p95/1000:.2f} ms')
    finally:
        keyboard.stop()
