"""Time a real launch via a harmless .desktop entry in the private session."""
import argparse
import statistics
import math
import time
from pathlib import Path
from gi.repository import GLib
from keys import Keys
from stock import until


def wait_for_proof():
    proof = Path.home() / 'launched'
    end = time.monotonic() + 3
    while time.monotonic() < end:
        if proof.exists():
            stamp = GLib.get_monotonic_time()
            proof.unlink()
            return stamp
        time.sleep(.001)
    raise RuntimeError('No launch marker')


def measure(keys, log, stock, fast):
    start = GLib.get_monotonic_time()
    keys.tap(keys.SUPER)
    frame, _ = until(log, 'frame' if stock else 'lumen')
    # Start on both desktops after the stock overview animation completes.
    if not fast:
        time.sleep(max(0, .400 - (GLib.get_monotonic_time() - start) / 1e6))
    keys.type('smoke')
    if not fast:
        time.sleep(.35)
    enter = GLib.get_monotonic_time()
    keys.tap(keys.ENTER)
    launched = wait_for_proof()
    until(log, 'hidden' if stock else 'unfocused')
    time.sleep(.06 if fast else .15)
    return frame - start, launched - enter, launched - start


def main():
    parser = argparse.ArgumentParser()
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument('--stock', action='store_true')
    mode.add_argument('--fast', action='store_true', help='stress the launcher with no typing delays')
    parser.add_argument('--count', type=int, default=50)
    args = parser.parse_args()
    keys = Keys()
    try:
        with (Path.home() / 'shell.log').open() as log:
            until(log, 'ready')
            keys.tap(keys.ESC)
            time.sleep(.6)
            for _ in range(3):
                measure(keys, log, args.stock, args.fast)
            data = [measure(keys, log, args.stock, args.fast) for _ in range(args.count)]
    finally:
        keys.stop()
    shell = (Path.home() / 'shell.log').read_text()
    if any(error in shell for error in ('Clutter-CRITICAL', 'Atk-CRITICAL', 'JS ERROR')):
        raise RuntimeError('Shell error during benchmark')
    print('GNOME' if args.stock else 'Lumen', args.count, 'warm samples (ms)')
    for label, series in zip(['Super to paint', 'Enter to marker', 'Super to marker'], zip(*data)):
        p95 = sorted(series)[math.ceil(.95 * args.count) - 1]
        print(f'{label} median {statistics.median(series)/1000:.2f} p95 {p95/1000:.2f}')


if __name__ == '__main__':
    main()
