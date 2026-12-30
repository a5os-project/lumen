# A5OS Dock

![A5OS Dock showing three live previews and controls for each window](https://raw.githubusercontent.com/a5os-project/a5os/main/artwork/previews/dock.png)

The dock runs as a native Rust and GTK4 application on the primary display.
Click an icon to open the app, switch back to its most recent window or minimize
the focused window. Middle-click to request a new window. Right-click for
**New Window**, **Pin to Dock** or **Unpin from Dock** and, for running apps,
**Quit**.

An edge mark shows that an app is running and uses your accent color when the app has focus.
For two or more windows, the lower-left number shows the count. Hover over the
icon to see live previews. An outline in your accent color marks the active window. A number
before a title identifies a window on another workspace.

Click a preview to switch to that window. Use the buttons beside its title
to minimize, restore or close it. If the windows don’t all fit, use the arrows
to see more. Move away or press **Esc** to dismiss the previews.

Scroll over an app to cycle through its windows in
creation order. When the dock overflows, the wheel scrolls the list instead.
Drop files onto an app that accepts them to open them together.

Apps requesting attention pulse briefly and keep an outline in your accent color. Turn
**Notification Badges** on or off in **Settings → Dock**. Do Not Disturb
silences badges and attention cues. Files and other apps that report progress
can show a bar along the bottom of their icon independently of badges.

The translucent dock floats just inside the screen edge. It waits 200 ms by
default before hiding under an overlapping window. Return the pointer to
cancel the hide or touch the screen edge to bring it back. Icons grow on
hover, compress on press and spring inward on launch. Windows minimize
toward their app icon and restore from it when GNOME uses a moving transition.
The dock respects reduced motion and the desktop animations switch.

Drag an installed app from Lumen to the insertion line. Drag a pinned icon to
open a gap between its neighbors. The order changes only when you drop it.
Dropping over the running apps adds the pin at the end of your favorites.
The updated tile briefly lights up. Escape and off-dock drops cancel it. A small
plus sign marks the drop target when the dock is empty. Long lists shrink the
icons down to 16 px and then scroll. Lumen, the dock itself, Show Apps,
mounted volumes and Trash stay out of the list.

## How it runs

- [main.rs](src/main.rs) owns rendering, application lookup, menus, GTK drag
  and drop, GSettings and asynchronous D-Bus calls. [model.rs](src/model.rs)
  handles sizing, desktop IDs and ordering. The dock preserves unavailable
  favorites in the saved list. Only visible installed apps can become tiles.
- The [GNOME 51 bridge](https://github.com/a5os-project/a5os/blob/main/packages/a5os-desktop/usr/share/gnome-shell/extensions/dock@a5os/extension.js)
  starts the client through Mutter. GNOME Wayland requires Shell integration to
  place a non-focusable dock above windows and to control windows across
  workspaces. Only the supervised client gets dock placement. Shell hides the
  built-in overview dash while the native dock is mapped and restores it
  if the client exits. It retries short-lived failures up to three times.
- The bridge exports `org.a5os.Dock` at `/org/a5os/Dock` on
  `org.gnome.Shell`. `Snapshot` supplies running desktop IDs, the focused
  desktop ID and available space. Only the dock receives window counts,
  urgency and notification counts. `Changed` triggers a refresh. The dock
  coalesces pending requests. `Action` toggles, cycles or quits a running app
  and requests previews after a short hover. The [preview strip](https://github.com/a5os-project/a5os/blob/main/packages/a5os-desktop/usr/share/gnome-shell/extensions/dock@a5os/previews.js)
  uses live compositor clones for the visible windows. Titles and window
  contents stay inside Shell. Each action checks the original window and
  app again before acting.
  `Icons` reports visible tile positions after GTK layout. The bridge adds
  the dock's position and supplies the resulting rectangles to Mutter.
  `Hold` keeps the dock available for its menu and drag. `Dragging` reveals
  the dock for Lumen. These requests check the corresponding application’s
  session bus owner. Drag data passes directly between GTK clients.
- [feedback.rs](src/feedback.rs) listens for `com.canonical.Unity.LauncherEntry`
  updates for displayed apps. Only progress, counter and urgency fields are
  used. The dock clears the publisher’s state when it disconnects.
- GNOME stores pins in `org.gnome.shell favorite-apps`. The dock, GNOME
  bridge, Settings and Welcome share the [`org.a5os.dock` schema](https://github.com/a5os-project/a5os/blob/main/packages/a5os-desktop/usr/share/glib-2.0/schemas/org.a5os.dock.gschema.xml)
  supplied by `a5os-desktop`. It keeps the existing
  `/org/gnome/shell/extensions/dash-to-dock/` path and key types, so saved
  preferences carry over without a migration.
  These include position, maximum icon size, opacity, visibility, slide
  duration (`animation-time`), hide delay (`hide-delay`), app progress,
  notification counts and attention animations.
  Welcome can change the edge at runtime. The 44 px cap, click behavior and
  running indicators are A5OS choices. Fixed visibility overlays windows
  without reserving space. Fullscreen and the window picker hide the dock.

## Development

From the [A5OS root](https://github.com/a5os-project/a5os/blob/main/README.md), run these commands in a dedicated checkout.

```sh
cargo test --manifest-path lumen/Cargo.toml --release --locked -p a5os-dock
./a5os build
bash tests/lumen-default.sh
```

The [packaged session test](https://github.com/a5os-project/a5os/blob/main/tests/lumen-default.sh) extracts the
Debian packages, starts a private GNOME session and uses a virtual pointer
and keyboard. Inspect the captures in `dist/dock/`. A standalone GTK launch
cannot exercise Mutter placement or window actions. Also check real display
scaling, edge reveal on a multi-monitor layout and lock and unlock in a VM
or on an authorized test machine.

Upgrade `a5os-desktop` and `a5os-lumen` together and sign out and back in.
The badge switch ships in `a5os-apps` and file progress in `a5os-harbor`.
Check `gnome-extensions info dock@a5os` from the A5OS session. If a
separate Dash to Dock was enabled in your profile, disable that copy in
Extensions. Avoid launching a second dock from a terminal.
