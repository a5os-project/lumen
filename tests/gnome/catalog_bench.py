"""Measure fresh processes, typing and idle cost with many matching desktop files."""
import os
from pathlib import Path
import subprocess
import time

from gi.repository import GLib

from idle import running
from keys import Keys
from launch import wait_for_proof
from search_bench import report
from stock import until


def launcher(bus):
    pid, = bus.call_sync(
        'org.freedesktop.DBus', '/org/freedesktop/DBus', 'org.freedesktop.DBus',
        'GetConnectionUnixProcessID', GLib.Variant('(s)', ('io.github.lumen.Launcher',)),
        None, 0, 3000, None).unpack()
    return Path('/proc') / str(pid)


def open_home(keys, log):
    start = GLib.get_monotonic_time()
    keys.tap(keys.SUPER)
    frame, _ = until(log, 'lumen')
    _, home = until(log, 'panel')
    assert int(home[2]) == 388 and 570 < int(home[3]) < 610, home
    return (frame - start) / 1000


def add_apps():
    apps = Path(os.environ['XDG_DATA_HOME']) / 'applications'
    assert apps.parent.parent == Path.home().parent and (apps / 'lumen-proof.desktop').exists()
    for i in range(1000):
        (apps / f'quartz-{i}.desktop').write_text(f"""[Desktop Entry]
Type=Application
Name=Quartz {i:04}
Exec=/usr/bin/true
Icon=utilities-terminal
""")


def main(keys, log):
    add_apps()
    until(log, 'ready')
    keys.tap(keys.ESC)
    time.sleep(1)
    cold, launches = [], []
    for _ in range(12):
        assert not running(keys.bus)
        start = GLib.get_monotonic_time()
        keys.tap(keys.SUPER)
        keys.type('smoke')
        keys.tap(keys.ENTER)
        launches.append((wait_for_proof() - start) / 1000)
        frame, _ = until(log, 'lumen')
        cold.append((frame - start) / 1000)
        until(log, 'unfocused')
        subprocess.run([Path.home() / '.local/bin/lumen', 'quit'], check=True)
        time.sleep(.2)
    report('Fresh Super to paint', cold)
    report('Fresh Super to launch marker', launches)

    open_home(keys, log)
    proc = launcher(keys.bus)
    keys.tap(keys.SUPER)
    until(log, 'unfocused')
    time.sleep(.15)

    # Linux schedstat reports nanoseconds of CPU time on the GTK main thread.
    def cpu():
        return int((proc / 'schedstat').read_text().split()[0]) / 1e6

    samples = []
    for _ in range(104):
        opening = open_home(keys, log)
        time.sleep(.08)
        before = cpu()
        start = GLib.get_monotonic_time()
        keys.type('quartz')
        frame, panel = until(log, 'panel')
        assert 300 < int(panel[3]) < 460, panel
        # Include work queued after the initial paint, including deferred row binding.
        time.sleep(.25)
        samples.append((opening, (frame - start) / 1000, cpu() - before))
        keys.tap(keys.SUPER)
        until(log, 'unfocused')
        time.sleep(.1)
    for label, values in zip(('Warm Super to paint', 'First results paint', 'Typing main thread CPU'),
                             zip(*samples[4:])):
        report(label, values)
    time.sleep(.5)

    def process_ticks():
        fields = (proc / 'stat').read_text().rsplit(')', 1)[1].split()
        return int(fields[11]) + int(fields[12])

    before = process_ticks()
    time.sleep(5)
    print(f'Hidden process CPU in 5 s: {process_ticks() - before} ticks')
    for line in (proc / 'smaps_rollup').read_text().splitlines():
        if line.startswith(('Pss:', 'Pss_Anon:', 'Private_Dirty:')):
            print(line)


if __name__ == '__main__':
    keyboard = Keys()
    try:
        with (Path.home() / 'shell.log').open() as stream:
            main(keyboard, stream)
    finally:
        keyboard.stop()
