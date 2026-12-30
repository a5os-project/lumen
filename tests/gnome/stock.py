"""Warm Super and search timings for GNOME's default overview."""
import math
from pathlib import Path
import statistics
import sys
import time

from gi.repository import GLib

from keys import Keys


QUERIES = {
    'calc': 'org.gnome.Calculator.desktop',
    'files': 'org.gnome.Nautilus.desktop',
    'text': 'org.gnome.TextEditor.desktop',
    'setti': 'org.gnome.Settings.desktop',
    'clock': 'org.gnome.clocks.desktop',
}


def until(log, wanted):
    # A cold start with software rendering takes longer than any reaction to input,
    # and a busy machine takes longer for both.
    deadline = time.monotonic() + (20 if wanted == 'ready' else 15)
    while time.monotonic() < deadline:
        line = log.readline()
        if not line:
            time.sleep(.005)
        elif line.startswith('LUMEN-PROBE '):
            _, stamp, event, *args = line.split()
            if event == wanted:
                return int(stamp), args
    raise TimeoutError(f'No {wanted} event from GNOME Shell')


def measure(keys, log, query):
    start = GLib.get_monotonic_time()
    keys.tap(keys.SUPER)
    frame, _ = until(log, 'frame')
    shown, _ = until(log, 'shown')
    typing = GLib.get_monotonic_time()
    keys.type(query)
    result, ids = until(log, 'result')
    if ids != [QUERIES[query]]:
        raise AssertionError(f'Unexpected top result for {query!r}: {ids}')
    keys.tap(keys.ESC)
    time.sleep(.25)
    keys.tap(keys.ESC)
    until(log, 'hidden')
    return frame - start, shown - start, result - typing


def main():
    count = int(sys.argv[1]) if len(sys.argv) > 1 else 50
    keys = Keys()
    try:
        with (Path.home() / 'shell.log').open() as log:
            until(log, 'ready')
            keys.tap(keys.ESC)
            time.sleep(.5)
            for query in QUERIES:
                measure(keys, log, query)
            samples = [measure(keys, log, tuple(QUERIES)[i % len(QUERIES)])
                       for i in range(count)]
    finally:
        keys.stop()
    print(f'{count} warm samples (ms)')
    for name, data in zip(('Super -> paint', 'Super -> shown',
                           'Query -> default result paint'), zip(*samples)):
        p95 = sorted(data)[math.ceil(.95 * count) - 1]
        print(f'{name}: median {statistics.median(data) / 1000:.2f}, p95 {p95 / 1000:.2f}')


if __name__ == '__main__':
    main()
