# Lumen result accessibility

Build the release launcher and run `bash tests/interaction.sh` from the
Lumen directory. The test uses an isolated Xvfb display, an AT-SPI listener,
a private bus and synthetic applications. It checks row names, action and
switch announcements, typing immediately after Escape closes a popup,
actions actually invoked, selection after refresh and scrolling to the last
character of a long command at 22 points. Inspect the images under
`dist/interactions/` for clipping. No screen reader is needed for this test.

## Orca speech check

The separate speech trial used Orca 51.0, GTK 4.24.1 and Speech Dispatcher
0.12.1 with the dummy output module on a private Unix socket. It used the
same Quartz entries and eight Slate entries on a disposable 1280 × 720
display. The trial checked Orca's speech requests in its private debug log.
No sound went to speakers. It did not assess pronunciation or physical input.

To repeat with a screen reader, use a disposable desktop with test data.
Keep debug logs private because they can contain everything typed or read.

1. Type `quartz` and press Down. Listen for Quartz and `beta.desktop`.
2. Press Tab twice. Expect “Enter to New window” and “Enter to Open”.
3. Use Shift+F10, then Down twice. Expect “Result actions menu”, “Open”,
   “New window” and “Pin to Dock”.
4. Press Escape. Check that the search field regains focus and accepts
   typing. Replace the query with `do not disturb`. With banners initially
   enabled, expect “Off”, then “Do Not Disturb, On” after Enter.
5. Search for `slate`. Check the first result and move down to “Slate 001”.

The speech trial inspected the accessibility tree before navigation. In
some cold starts Orca treated early GTK objects as defunct until the tree
was queried or a popup opened. Repeat from a cold session on real hardware
before drawing conclusions about the first announcement.
