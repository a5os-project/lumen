# GNOME 51 Wayland baseline

Run the built-in overview benchmark from the project root on a machine with GNOME Shell 51, D-Bus, Bash, GSettings and the system Python GObject bindings. The five GNOME applications listed in [stock.py](stock.py) must be installed and visible.

```sh
GNOME_TEST_SETUP=tests/gnome/setup-stock.sh agent-job tests/gnome/session.sh \
    /usr/bin/python3 tests/gnome/stock.py 50
```

Omit `agent-job` if that workstation helper is unavailable. The wrapper starts a headless compositor with a private session bus, temporary home, runtime and XDG directories, and a keyfile settings backend. It loads a test observer alongside GNOME's built-in overview. The benchmark observer records signals and inspects search state. The packaged A5OS test also enables a private observer interface to check dock geometry and capture the virtual display. Software rendering is requested via `LIBGL_ALWAYS_SOFTWARE=1`. The process can still see the host's installed apps and system services. This is a desktop test harness, not a security sandbox.

## Results

Ubuntu 26.10, GNOME Shell and Mutter 51.0, Intel Core i7-14700, single virtual 1280×720 display at 60 Hz. Each cycle taps Super, waits for the overview's shown signal, types one query in a burst, checks the selected app's desktop ID, then dismisses with Escape. The benchmark warms up once per query and records ten further cycles each for `calc`, `files`, `text`, `setti` and `clock`.

| Event, 50 warm samples | Median | p95 |
| --- | ---: | ---: |
| Super to first stage paint after overview starts showing | 16.45 ms | 20.00 ms |
| Super to overview shown signal | 263.30 ms | 277.25 ms |
| First character to stage paint with expected default result mapped | 199.26 ms | 211.41 ms |

Timing starts just before the private Mutter virtual keyboard call. The observer takes timestamps on the same monotonic clock. The shown signal marks the end of the opening animation. GNOME can accept typing during the animation. All five queries returned the expected app first.

These measurements include input delivery and compositor work but do not measure display scanout, the time to launch the selected application, or a physical keyboard. GNOME 51 normally queues the initial search for 150 ms in `SearchResultsView.setTerms()`. Enter can force the pending search. Comparing these results to an in-memory search benchmark would overstate any speedup.

## Reusing the session

Pass an executable path as `GNOME_TEST_SETUP` to install test artifacts in the temporary user directories before D-Bus and GNOME start. The command following `session.sh` runs inside the private desktop. Python tests can import `Keys` from [keys.py](keys.py) to send input through Mutter there. GNOME may start in the overview, so press Escape and wait for it to close before testing shortcuts. Test logs are available in `$HOME/shell.log` until the command exits.

## Lumen first sprint

Build with `cargo build --release --locked` in the Lumen directory. These additional tests use desktop-file-utils and Zenity. Each command creates its own Wayland session. The selector setup hides system desktop entries with temporary user overrides, leaving only harmless launch fixtures to activate during rapid input tests.

```sh
GNOME_TEST_SETUP=tests/gnome/setup-selector.sh agent-job tests/gnome/session.sh \
    /usr/bin/python3 tests/gnome/selector.py --stress
GNOME_TEST_SETUP=tests/gnome/setup-stock-launch.sh agent-job tests/gnome/session.sh \
    /usr/bin/python3 tests/gnome/launch.py --stock
GNOME_TEST_SETUP=tests/gnome/setup-lumen.sh agent-job tests/gnome/session.sh \
    /usr/bin/python3 tests/gnome/launch.py
```

The selector test checks the actual app and action after Down and Tab before, during and after focus transfer. It also covers typing during the focus change, launch, no-match retry, live app installation and removal, arrow keys, focus restoration to a Wayland client, all five workspace shortcuts, the stock Super+A grid on standalone installations, disabling and re-enabling, and fallback when the binary goes missing.

Run [the packaged A5OS test](https://github.com/a5os-project/a5os/blob/main/tests/lumen-default.sh) from the distribution root after `./a5os build`. It verifies that the Start button, Super, Super+Space and direct launch open the same centered menu. It checks keyboard and pointer navigation, dismissal and both extension opt-outs. It also checks the hidden grid, the window picker, exclusion from the dock, drag-to-pin, cancellation, off-dock release, launch, minimize and restore, all four dock positions and intelligent hiding. Screenshots are in `dist/lumen/` and `dist/dock/`.

Set `A5OS_START_BENCH=1` for a separate timed run of that script with 1,000 extra desktop entries. It measures the first focused stage paint on opening, then the first frame at the new size on entering Apps and returning to Start. See [the results](https://github.com/a5os-project/a5os/blob/main/docs/performance.md#lumen-search-and-startup).

Both launch benchmarks use the same test app. After three warmups they send Super, wait until 400 ms from the start, type `smoke`, wait 350 ms, and press Enter. The app runs `touch` on a marker in the temporary home. The harness checks for that file every millisecond. These pauses allow both implementations to settle. They dominate the total time. The paint timestamp is the first stage paint with Lumen focused or the first stage paint after the stock overview starts opening. Neither measures visible pixels on hardware.

| 50 warm samples | Lumen median | Lumen p95 | Stock median | Stock p95 |
| --- | ---: | ---: | ---: | ---: |
| Super to observed stage paint | 31.10 ms | 34.80 ms | 22.92 ms | 28.69 ms |
| Enter to launch marker | 23.60 ms | 27.91 ms | 31.05 ms | 32.88 ms |
| Whole script including pauses | 780.33 ms | 785.55 ms | 785.54 ms | 789.66 ms |

The full launcher reached its 50 ms warm opening target. The launch marker appeared sooner after Enter on Lumen, while the stock overview started painting sooner. The data do not establish a general speedup for starting graphical applications. In separate CPU benchmarks, indexing the local 42 visible apps took 6.65 ms. Matching 1,000 synthetic apps had a median of 0.131 ms and p95 of 0.174 ms, excluding IPC and UI work.

The final input-order fix passed 156 launches with the checked-in stress test, plus a separate run of 200 launches starting input within 0–6 ms of Super. Those tests use a 5 ms interval between characters to distinguish key timestamps. The earlier comparison above was recorded before the last change for out-of-order modifier events during the initial 60 ms. Its scripted typing starts at 400 ms.

## Sprint 2 window switching

Build the release binary as above, then run this command from the Lumen directory.

```sh
GNOME_TEST_SETUP=tests/gnome/setup-windows.sh agent-job tests/gnome/session.sh \
    /usr/bin/python3 tests/gnome/windows.py
```

The test opens two GTK4 windows of the same fixture app on workspaces 1 and 4. Starting on workspace 5, it checks that Super opens Start and typing replaces its rows without moving the search field. Backspace and Escape restore the menu. Shift+Enter on a pin requests a new window. An empty window search leaves the previous window and the pin alone. It then checks that Enter activates the most recent window by app name, that a title selects its sibling, and that `@` limits results to windows and restores a minimized window. The client checks keyboard focus and the shell observer checks workspace changes.

Separate marker files distinguish the desktop entry's ordinary launch from its `new-window` action. The test exercises Shift+Enter while Lumen is warm and during a cold start, then closes the selected window after search and verifies that Enter leaves the launcher open without switching to its sibling or starting the app.

For warm switching timings, use the same command with `tests/gnome/window_bench.py`. It alternates between two windows of the test app on the same workspace by title. The script discards four warmups and measures 50 switches. On this GNOME 51 virtual display, Super to the first observed stage paint with Lumen focused took 12.09 ms median and 18.46 ms p95. Enter to the test client's GTK focus notification took 7.15 ms median and 8.83 ms p95, including the test's focus polling interval. The test uses a small fixture catalog. These numbers exclude physical display latency and workspace animations.

## Quick action latency

From the Lumen directory, build the release binary and run

```sh
agent-job cargo build --release --locked -p lumen
GNOME_TEST_SETUP=tests/gnome/setup-selector.sh agent-job tests/gnome/session.sh \
    /usr/bin/python3 tests/gnome/action_bench.py
```

On an Intel Core i7-14700 running Ubuntu 26.10, GNOME Shell 51.0 and a
1280×720 virtual Wayland monitor at 60 Hz and 100% scale, the test used
software rendering and the selector fixture catalog. One fresh process
took 91.06 ms from Super to the first paint with the centered menu focused.

After four warmups, 50 warm opens took 19.01 ms median and 21.35 ms p95.
The last key in `42+3` to the first stage paint with the action footer
expanded took 24.06 ms median and 24.81 ms p95. The observer uses panel
geometry as a proxy for the result. Physical input and display scanout
are outside this measurement. The Xvfb interaction test checks actual
copied values separately.

## Idle lifecycle

Run the following after building Lumen in release mode. It uses the real
two-minute grace period. The test verifies a fresh session has no launcher
owner, types a query and Enter without waiting for GTK, checks warm reuse
and expiry, then repeats the cold launch.

```sh
GNOME_TEST_SETUP=tests/gnome/setup-selector.sh agent-job tests/gnome/session.sh \
    /usr/bin/python3 tests/gnome/idle.py
```

## Ask

`bash tests/gnome/ask.sh` runs [Ask](https://github.com/a5os-project/a5os/blob/main/README.md#ask) with the real Shell extension, the
real action broker and its Shell bridge. Build Lumen first, and the broker with
`cargo build --release --locked -p a5os-broker` in `apps`. A mock client and a recording
`systemd-run` replace the real ones, and the test has no network.

It types a long request and Enter before Start appears and checks that the text arrives whole
and that nothing is sent. It then approves a plan that changes a setting and switches the
window, and checks that the broker refuses the same plan from another program. The states and
their appearance are covered by `tests/ask.sh`.

## Web apps

`webapps.py` opens web apps from their desktop entries with a small GTK client that has the
window name Chromium would use. It checks the first window of an app on an occupied workspace,
its focus, the shortcut for an open and a closed app, a shortcut that the desktop already uses, a
new entry that Shell has not noticed yet and the removal of an entry.

`webapps-chromium.sh` installs, opens and removes web apps in the real Chromium Flatpak, with a
disposable home folder and a site on loopback. Only the browser decides how its windows are
named, so run this test after an update of Chromium. If it fails on the identity of a window,
compare `Address::window_class` with the name that the browser uses now. There is no keyring in the
test session. Chromium waits for one before its first request, so the test turns that off.

Headless GNOME Shell 51 can crash while it is being stopped, with or without Lumen. That
happens after the checks and does not affect their result.
