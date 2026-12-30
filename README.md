<h1 align="center">
  <img src="https://raw.githubusercontent.com/a5os-project/.github/main/profile/assets/banners/lumen.webp" width="100%" alt="Lumen">
</h1>

<p align="center">
  <a href="#start-menu">Start menu</a> ·
  <a href="#ask">Ask</a> ·
  <a href="#quick-actions">Quick actions</a> ·
  <a href="#build-and-try">Build and try</a> ·
  <a href="#verification">Verification</a>
</p>

Tap **Super**, click the A5 symbol in the top bar or press **Super+Space**. Each opens
the same centered [Start menu](#start-menu) with the search field focused.
Type to replace the menu with results. Press **Esc** or click **×** to clear
the search and bring the menu back. Press **Esc** again to close it.

![Lumen with the search field focused above the Start menu](https://raw.githubusercontent.com/a5os-project/a5os/main/artwork/previews/lumen-start.png)

Type an app name or a window title and press **Enter**. Typing `files`
returns to your most recent Files window. If Files is closed, Enter opens it.

Lumen starts on the first request. You can type immediately. GNOME passes
the text, result navigation and alternate action to Lumen when the menu
appears. If the selection is ambiguous, review the results and press Enter
again. The search field and menu fade
in and out together when desktop animations are enabled.
After dismissal, Lumen stays ready for two minutes and then exits if it has no saved
snippets and does not own the clipboard. Replacing a calculation on the
clipboard restarts that two-minute timer. The next request starts a new process.
The usage counts used to break search ties reset when the process exits.

GNOME lists the component as **App and Window Search**. The **Start** button sits beside the workspace numbers.

Type `@` to [see all open windows](assets/window-switching.png). Each row shows the title, app and workspace. Use `@3` to browse workspace 3 or `@3 notes` to search within it. Windows visible on every workspace are included. To look for a number in a title, leave a space after the prefix, as in `@ 3`.

The panel follows the desktop’s [light appearance](assets/search-light.png) and dark appearance on A5OS. High contrast and GTK versions before 4.20 use the system palette.

| Shortcut | Action |
| --- | --- |
| Super, Start button or Super+Space | Open Start with search focused. Repeat to dismiss. |
| `@` or `@notes` | List open windows only, optionally filtered by title or app name. |
| `@3` or `@3 notes` | Browse or search windows on workspace 3. Use a workspace number from 1 to 36. |
| `?` then a request | [Ask an AI client](#ask). Nothing is sent until you press Enter. |
| Enter | Switch to a window, restoring it if minimized, or launch an app. |
| Tab | Switch the selected result between the actions shown below it. Enter performs the active action. |
| Shift+Enter | Request a new window for the selected app. |
| Arrow keys | Move between results or across a grid. Page Up and Page Down move six list items or two grid rows. |
| Menu or Shift+F10 | Open actions for the selected result. Right-click and long press open the same menu. |
| F6 / Shift+F6 | Move between search and the controls in All Apps or Pinned. |
| Ctrl+1 / Ctrl+2 / Ctrl+3 | With the search field empty, browse all apps, search windows or search files. |
| Ctrl+G | Toggle the optional grid in All Apps or Pinned. |
| Alt+letter | Jump to that initial in the alphabetical app browser. |
| Escape | Cancel a review, clear the query, return from a section or dismiss. |
| Super+1 through Super+5 | Switch workspaces on A5OS. |
| Super+Alt+Up | Open the A5OS workspace overview. |
| Super+Ctrl+Up | Open GNOME’s window picker on A5OS. |
| Super+K | Edit [A5OS shortcuts](https://github.com/a5os-project/a5os/blob/main/docs/shortcuts.md). |
| Ctrl+Q | Quit the background process. |

Choose **Pin to Dock** or **Unpin from Dock** from an app’s action menu.
You can also drag an installed app from a result row to pin it on A5OS. The dock
appears as you drag. Drop at the insertion marker to save the pin, or press
Escape to cancel. Lumen sends the installed desktop ID to the native
[A5OS Dock](crates/dock/README.md) using GTK drag and drop. The personal
launcher installation does not install a dock.

Shift+Enter uses the app's new-window desktop action when available. Otherwise it launches the desktop entry, which can reuse an existing window in a single-instance app. A window with no corresponding installed app supports switching only.

Lumen targets Debian 14, GTK 4.14 or newer and GNOME Shell 51 on Wayland. The extension sends a snapshot of eligible windows across workspaces when you open Lumen from the desktop shortcuts or the Start button. Rust searches it locally as you type. Reopen Lumen to refresh titles and workspace labels. GNOME checks the selected window again before switching. If it has closed, Lumen stays open and reports the error.

## Start menu

Start opens as a single list with **Apps** selected. Use **↑** and **↓** to
choose a row, then **Enter** or **→** to open a submenu. Click a row to
open it with the pointer. The list scrolls on short displays.

In All Apps, Pinned and Frequent, clicking an app or pressing **Enter** restores
its most recent window on any workspace. If the app has no open windows,
Lumen launches it. Use **Shift+Enter** to request a new window.

| Choose | What you can do |
| --- | --- |
| Apps → All Apps | Browse alphabetically or jump with **A–Z**. **Ctrl+1** opens this list directly. You can also type a name as soon as you enter Apps. |
| Apps → Pinned | Open a dock favorite or switch to its most recent window. Missing pins stay saved for when those apps return. |
| Apps → Frequent | Browse frequently used applications when your privacy settings allow it. |
| Apps → Install Web App | Turn a site into an app with its own icon and window. The same page [changes and removes](#web-apps) it. |
| Windows | List open windows and filter by title, app or workspace using `@`. |
| Files | Search with `/`, browse **Recent** documents or open Home, Downloads, Documents and Pictures. Missing and disabled folders are hidden. |
| Capture | Take or edit a screenshot, or choose **Search Saved Text** to browse the snippets you saved. |
| Toggle · Style | Change switches such as Do Not Disturb, or adjust appearance, wallpaper, dock and workspaces. |
| Setup | Open **Settings** or a specific settings panel. |
| Install · Remove · Update | Browse A5OS Software, check for system, app and firmware updates or open Flatpak history. |
| About | View system information, System Monitor or Disks. |
| System | Lock, suspend, log out, restart or shut down, subject to session policy. |

Type immediately to search apps, windows and commands together. Try
`select region`, `do not disturb`, `touchpad` or `notifications`. Type `update`
for the section or `updates` for Settings → Updates. On a miss, select
**Search in Files** or **Search in Software** to send the query there. Enter
alone on a miss leaves the search local. **App details in Software** asks
A5OS Software to find an installed app by desktop ID. Software owns removal and
asks you to confirm.

Inside a section, type to filter its rows. With an empty search, **→**
opens the selected section and **←** or **Backspace** goes back. **Esc**
clears a filter, then returns one level at a time. All Apps and Pinned open
as lists by default. In the optional grid, left and right move between tiles.

**History** is read only when you choose a history view. Frequent uses
GNOME Shell’s app usage list through the Lumen extension. Recent reads up
to 20 available local documents from the account’s recent-file list, excluding
private entries and respecting the configured age limit. Disabling either
history setting in Settings → Privacy hides the corresponding row and
closes an open history view. Lumen creates no separate history database.

**Super+Alt+↑** opens the workspace overview. Disabling either Lumen or the
A5OS top bar restores the Activities button. The standalone extension leaves
the top bar and Super+Space alone.

## Web apps

Type `install web app`, press **Enter** and enter an address such as `linear.app` or
`localhost:3000`. Press **Enter** again to look up the site, then choose **Install**.

![The choices for a new web app](assets/web-app.png)

| Choice | What it does |
| --- | --- |
| Name | Comes from the site. Change it before or after you install. |
| Profile | **Shared** uses the sign-ins and extensions of your browser. **Separate** starts signed out and keeps its own, for a second account for example. This choice is final. |
| Shortcut | Returns to the open window on any workspace, or opens the app. Include Super, or both Ctrl and Alt. Lumen refuses combinations that are already in use. |
| Workspace | New windows open there and you follow them. |

An installed web app behaves like any other. Find it in search, pin it to the dock and switch
to its windows by name. To change or remove it, open its action menu and choose **Web App
Settings**, or choose it under **Install Web App**. Changes apply at once. The desktop can
take five seconds to notice a new app or shortcut.

**Removing** an app with a separate profile also deletes that profile with its sign-ins and site
data. Lumen asks first and refuses while the browser still uses it. A shared profile stays as it is.

Typing contacts nothing. **Look up** uses the A5OS icon pack for supported sites such as X
when available. When Lumen starts, it also refreshes icons for existing web apps from
the local pack. Custom icon paths stay as they are. For other sites, **Look up** asks only that site for its name and icon, plus any host
that the site itself names for them. It sends no cookies. If the site blocks the request or does not
answer, you can still install it with a letter as its icon. Addresses at home, such as
`homeassistant.local:8123`, use `http` unless you type `https://`.

Web apps need Chromium or Google Chrome. Your default browser wins if it is one of them. Each app is
one desktop entry in `~/.local/share/applications`, which also holds its shortcut and
workspace, so deleting that file removes them. Two addresses that differ only in their port or query look the same
to the desktop, so the second one always gets a separate profile. Shortcuts and workspaces need
the Lumen extension. Online lookups need `curl`.

## Ask

Type `?` and what you want, such as `? turn off Bluetooth and open my latest invoice`. The
AI client that you chose in **Settings → AI** proposes steps, and you decide whether they run.

![A review of two proposed steps with Cancel selected](assets/ask-review.png)

1. **Before Enter**, nothing is sent and no program starts. The line below the rows says what
   Enter would send. **Add current window** adds the app name and title of the window you came
   from. **Add clipboard text** adds up to 4 KiB of plain text. Both are off, show their
   text before you send it and last for one request.
2. **While you wait**, Enter or Esc cancels and stops the client. Closing Start does the same.
3. **The review** starts on Cancel. Use Up to reach a step. Enter lists the other matches for a
   file, window or app, and Tab changes that to **Skip**. Choose **Run** below Cancel to run the
   steps in order. They stop at the first failure, and finished steps stay as they are. Setting
   changes can be undone in Settings → AI.

Lumen looks up files, windows and apps on this computer, after the reply. Their names never go
to the client. Words from the client always sit beside a bar below its name. Everything else is
Lumen's own text.

A question without steps shows an answer of up to 1,200 characters. **Continue in Terminal**
opens the client in Ghostty with your request. There it has its own permission prompts and
can use everything that you can. The request is visible in the process list, as with `>`.

Ask can open files, show them in Files, search file names, switch windows, open apps, open
pages of Settings and change the settings that A5OS allows. It refuses programs, scripts,
packages and anything outside your home folder. It cannot read the contents of files or use the web.

The client only ever runs in the A5OS sandbox, with a sign-in of its own. Sign in once under
Settings → AI, beside **Sandbox Sign-In**. If the sandbox cannot start or has no sign-in, Ask says
so and sends nothing.

Lumen keeps the request, attachments and reply in memory and forgets them when Start closes. The
provider handles them under the terms of your account, and a client can keep logs of its own.
Requests of 1,000 characters or more are refused instead of cut. Turn Ask off in Settings → AI to
search for `?` as before. Ask needs the A5OS desktop. Standalone Lumen does not offer it.

## Quick actions

| Type | Press Enter to | Tab, then Enter |
| --- | --- | --- |
| `42 * 19`, `(15 + 5) * 10%` | Copy the result | Copy the equation and result |
| `1920px to rem`, `5 mi to km`, `32°F to C` | Copy the conversion | Copy the equation and result |
| `/invoice` | Open the file in its default app | Show in Files |
| `@chromium` | Switch to a matching window on any workspace | Request a new window if the app is installed |
| `bluetooth`, `wifi`, `sound`, `dock`, `privacy`, `vpn`, `printers`, `color`, `region` | Open the corresponding A5OS Settings section | |
| `top bar`, `control center` | Open Appearance, which contains Desktop Controls | |
| `updates` | Open APT updates in A5OS Settings. Installation remains a separate choice. | — |
| `restart`, `reboot` | Restart immediately by default | |
| `shut down`, `shutdown`, `power off`, `poweroff` | Shut down immediately by default | |
| `log out`, `logout`, `sleep`, `suspend` | Review logout or suspend | |
| `lock` | Lock the screen | |
| `>docker ps` | Review a terminal command | |
| `clip` | Open **Search saved text** | |
| `clip:`, `clip:meeting` | Save once or copy a selected snippet | Remove the selected snippet |

**Restart and Shut Down** work under **System** and from search. Save your work
first. Choose the row or type a complete command and press Enter in Lumen.
A partial match like `rest` needs a click or an arrow key to select it.
Enter sent by the Shell before the launcher takes focus cannot end the session.
GNOME still checks for apps blocking the request and handles authorization.
The [A5OS session preference](https://github.com/a5os-project/a5os/blob/main/tests/power/README.md#session-preference)
controls GNOME’s routine prompt. Standalone Lumen keeps your desktop’s setting.
Without the extension it uses GNOME’s lock and session helpers and omits
Suspend. If GNOME refuses a request, Start stays open.

**Review** for logout, suspend and terminal commands starts on Cancel.
Page Up and Page Down scroll long commands. To proceed,
select the second row with Down and press Enter. Escape cancels.
Only a confirmed `>` command goes to Ghostty via `/bin/sh -c`. Review the whole
line, including shell syntax, before running it. Lumen does not interpret
desktop entry commands. Avoid secrets in commands, which can appear in process
arguments.

**Clipboard** saves plain text only when you activate **Save clipboard text once**.
There is no background collection. Lumen rejects known privacy markers, but
some applications leave sensitive text unmarked. Save only text you want
visible in `clip:`. An ordinary query such as `clip studio` searches apps and
commands. Up to 20 items of 4 KiB each stay in memory until you
remove them, choose **Clear saved text** or quit Lumen. Clearing saved items
leaves the system clipboard alone.

**Calculations** use floating-point arithmetic with parentheses, powers and
postfix percentages. CSS conversions assume 16 px per rem. Other supported
units cover distance, mass, time, volume (US gallons), bytes and temperature.
**File search** starts after two characters and 100 ms of inactivity. It asks
Harbor for up to six local results. Select a row to see its path. Choose
**Search all in Files** to continue the search in Harbor. If a file moves
during lookup, search again to refresh the results. Editing or dismissing
the query cancels pending work. Opening uses the displayed URI, independent of Harbor's shared
search cache. There is no background file index in Lumen.

Standalone mode supports local actions. Desktop integrations require their
corresponding applications and window switching requires the Shell extension.
The command line searches installed apps only. GIO refreshes the catalog when apps change. Search matches names, initials, keywords, executable names and desktop IDs. Usage affects ties for the current catalog only. Lumen discards the window snapshot on dismissal and saves no titles, queries or usage history to disk.

## Build and try

Use the distribution Rust and Cargo toolchain, GTK4 development headers, pkg-config and Python 3 with PyGObject. For example, on Debian 14 with the development dependencies installed, run the following from this directory.

```sh
cargo build --release --locked
target/release/lumen search --why term
target/release/lumen list
target/release/lumen
```

Use `lumen launch org.a5os.Calculator.desktop` to launch by exact ID. The launcher passes the desktop entry to GIO. The CLI never interprets search text as a command.

## Personal installation

A5OS installs Lumen and the workspace defaults automatically. Its packaged
dock keeps Lumen out of running apps and favorites. A5OS hides
Show Apps, leaves Super+A unassigned and limits the overview to the window
picker. A standalone installation keeps GNOME’s existing grid shortcuts.
Use these scripts only for a separate, per-user installation on Debian.

```sh
scripts/install --enable
scripts/workspaces
```

The first command adds the executable to `~/.local/bin`, installs a desktop entry, icon, D-Bus service and extension, and adds Lumen to GNOME’s enabled extensions. Omit `--enable` to install without changing the shortcut. GNOME 51 discovers new local extensions at login. Sign out and back in once. Check `gnome-extensions info lumen@local` for the active state.

The independent second command sets five fixed workspaces. It transfers Super+1 through Super+5 from GNOME and the dock to workspace switching. It preserves unrelated shortcuts, including Super+Home. It records previous preferences under the XDG state directory in `lumen/workspaces.json`.

To undo either change independently, run the corresponding command.

```sh
scripts/workspaces --restore
scripts/install --remove
```

To keep Lumen installed and return bare Super to GNOME, use `gnome-extensions disable lumen@local`. To stop the warm process, run `lumen quit`.

## A5OS images

Run `./a5os build` from the [A5OS root](https://github.com/a5os-project/a5os/blob/main/README.md) to build all packages. `a5os-desktop` depends on `a5os-lumen` and configures five fixed workspaces. The Lumen package ships the launcher, the native dock, the D-Bus service and the launcher extension and enables it by default in A5OS sessions. Existing users with a saved extension list can run `gnome-extensions enable lumen@local` after signing in.

The [A5OS package builder](https://github.com/a5os-project/a5os/blob/main/packages/a5os-lumen/build-deb) stages the launcher and dock. Run the Ask and GNOME integration scripts from the Lumen directory in a prepared A5OS checkout.

## Verification

After building the full distribution, run `agent-job bash tests/lumen-default.sh` from the A5OS root to test the packages in a fresh Wayland session. For Start timings in the same packaged session, run
`A5OS_START_BENCH=1 agent-job bash tests/lumen-default.sh` from the A5OS root.
See [measurements and limitations](https://github.com/a5os-project/a5os/blob/main/docs/performance.md#lumen-search-and-startup).
Run the following from the Lumen directory for standalone development.

```sh
cargo test --workspace --locked --release
cargo clippy --workspace --all-targets --release --locked -- -D warnings
cargo fmt --all -- --check
cargo bench --locked -p lumen-search --bench catalog
bash tests/actions.sh
bash tests/home.sh
LUMEN_SIZE=360x480 bash tests/home.sh
LUMEN_SIZE=1024x600 LUMEN_FONT=22 bash tests/home.sh
bash tests/webapps.sh
LUMEN_SIZE=360x480 bash tests/webapps.sh
bash tests/interaction.sh
bash tests/ask.sh
bash tests/ask.sh idle
bash tests/gnome/ask.sh
GNOME_TEST_SETUP=tests/gnome/setup-policy.sh tests/gnome/session.sh /usr/bin/python3 tests/gnome/policy.py
GNOME_TEST_SETUP=tests/gnome/setup-selector.sh tests/gnome/session.sh /usr/bin/python3 tests/gnome/idle.py
GNOME_TEST_SETUP=tests/gnome/setup-selector.sh tests/gnome/session.sh /usr/bin/python3 tests/gnome/action_bench.py
GNOME_TEST_SETUP=tests/gnome/setup-lumen.sh tests/gnome/session.sh /usr/bin/python3 tests/gnome/search_bench.py
GNOME_TEST_SETUP=tests/gnome/setup-selector.sh tests/gnome/session.sh /usr/bin/python3 tests/gnome/catalog_bench.py
target/release/lumen bench
GNOME_TEST_SETUP=tests/gnome/setup-selector.sh tests/gnome/session.sh /usr/bin/python3 tests/gnome/selector.py
GNOME_TEST_SETUP=tests/gnome/setup-windows.sh tests/gnome/session.sh /usr/bin/python3 tests/gnome/windows.py
GNOME_TEST_SETUP=tests/gnome/setup-webapps.sh tests/gnome/session.sh /usr/bin/python3 tests/gnome/webapps.py
bash tests/gnome/webapps-chromium.sh
```

The private GTK tests need Xvfb, Openbox, xdotool, AT-SPI and ImageMagick. They use a temporary home,
private clipboard, D-Bus fixtures and executables that only record arguments.
The Ask tests use bubblewrap to hide the network, the real session and everything
outside a scratch folder. A mock client and a recording `systemd-run` replace the real ones.
`tests/gnome/ask.sh` also needs `cargo build --release --locked -p a5os-broker` in `apps`.
`cargo test -p lumen-ask --test run -- --ignored` runs the mock client in real systemd user units.
See the [accessibility checks](tests/interaction.md) for Orca and AT-SPI coverage.
The calculation benchmark measures 50 warm opens and the last key to the
first compositor paint with the result panel expanded. It excludes physical
screen latency. The search benchmark uses 60 warm samples per query and
records the first frame where results replace the menu. It cannot establish when the final result
order settles after rapid input. The window test uses a GTK fixture titled “Birch — Chromium”
on another workspace, with no browser profile.

See the [GNOME tests](tests/gnome/README.md) for the comparison with the built-in overview. The virtual session does not exercise physical displays, lock and unlock, or real input methods. The shell bridge relies on GNOME 51's overlay-key and map signals. Only enable one extension that takes over Super at a time.

---

Part of [A5OS](https://github.com/a5os-project/a5os), a keyboard-first GNOME desktop on Debian 14. [Report a bug](https://github.com/a5os-project/a5os/issues/new/choose) or read [how to contribute](https://github.com/a5os-project/.github/blob/main/CONTRIBUTING.md).
