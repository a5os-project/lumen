import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import GObject from 'gi://GObject';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';
import St from 'gi://St';

import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import {ControlsState} from 'resource:///org/gnome/shell/ui/overviewControls.js';
import * as SystemActions from 'resource:///org/gnome/shell/misc/systemActions.js';

const APP = 'io.github.lumen.Launcher';
const PATH = '/io/github/lumen/Launcher';
const WINDOWS_IFACE = `
<node>
  <interface name="io.github.lumen.Windows">
    <method name="Activate">
      <arg type="s" direction="in" name="windowId"/>
      <arg type="b" direction="out" name="activated"/>
    </method>
    <method name="Frequent"><arg type="as" direction="out"/></method>
    <method name="SessionActions"><arg type="as" direction="out"/></method>
    <signal name="SessionActionsChanged"><arg type="as"/></signal>
    <method name="RequestSessionAction">
      <arg type="s" direction="in"/>
      <arg type="b" direction="out"/>
    </method>
    <method name="IsFocused">
      <arg type="s" direction="in" name="sender"/>
      <arg type="b" direction="out" name="focused"/>
    </method>
    <method name="OpenWebApp">
      <arg type="s" direction="in" name="desktopId"/>
      <arg type="b" direction="out" name="opened"/>
    </method>
  </interface>
</node>`;
const WINDOW_ROW = new GLib.VariantType('(ssssu)');
const TIMEOUT_MS = 2000;
// Shell looks for new launchers some seconds after they appear.
const DISCOVERY_MS = 10000;
const SESSION_ACTIONS = ['lock-screen', 'logout', 'restart', 'power-off', 'suspend', 'switch-user'];
const NAVIGATION = new Map([
    [Clutter.KEY_Up, -1], [Clutter.KEY_Down, 1],
    [Clutter.KEY_Page_Up, -6], [Clutter.KEY_Page_Down, 6],
    [Clutter.KEY_Tab, 0], [Clutter.KEY_ISO_Left_Tab, 0],
]);
// Position the input method at the future search field during startup.
// Once mapped, center the actual frame and keep the header fixed while typing.
const HOME_WIDTH = 388;
const HOME_HEIGHT = 597;

function currentMonitor() {
    return Main.layoutManager.monitors[global.display.get_current_monitor()] ??
        Main.layoutManager.primaryMonitor;
}

function position(monitor, width, height) {
    // Center on the display itself. Only use the work area to avoid clipping
    // under panels on small displays.
    const area = Main.layoutManager.getWorkAreaForMonitor(monitor.index);
    const x = monitor.x + Math.round((monitor.width - width) / 2);
    const y = monitor.y + Math.round((monitor.height - height) / 2);
    return [Math.max(area.x, Math.min(x, area.x + area.width - width)),
        Math.max(area.y, Math.min(y, area.y + area.height - height))];
}

function isLauncher(window) {
    return window?.get_gtk_application_id() === APP;
}

function canOpen() {
    return Main.actionMode === Shell.ActionMode.NORMAL &&
        !Main.sessionMode.isLocked && !Main.overview.visible;
}

function mruWindows() {
    // Mutter's MRU list includes minimized windows. A null workspace spans
    // every workspace, with the usual task switcher exclusions.
    return global.display.get_tab_list(Meta.TabList.NORMAL, null);
}

function switchableWorkspace(window) {
    if (window.skip_taskbar)
        return null;
    const id = window.get_gtk_application_id();
    if (id === APP || id === 'org.gnome.Shell' || id === 'org.a5os.Dock')
        return null;
    return window.get_workspace();
}

function windowId(window) {
    return String(window.get_stable_sequence());
}

// Build the D-Bus rows directly. Reuse app and workspace values only within
// this opening so renamed apps, moves and title changes show up on the next tap.
function windowSnapshot() {
    const tracker = Shell.WindowTracker.get_default();
    const apps = new Map();
    const workspaces = new Map();
    const snapshot = [];
    const {Variant} = GLib;
    for (const window of mruWindows()) {
        const workspace = switchableWorkspace(window);
        if (!workspace)
            continue;

        const app = tracker.get_window_app(window);
        let info = apps.get(app);
        if (!info) {
            const name = app?.get_name();
            info = {
                id: Variant.new_string(app?.get_app_info()?.get_id() ?? ''),
                name: name ? Variant.new_string(name) : null,
            };
            apps.set(app, info);
        }

        const space = window.is_on_all_workspaces() ? null : workspace;
        if (!workspaces.has(space))
            workspaces.set(space, Variant.new_uint32(space ? space.index() + 1 : 0));
        snapshot.push(Variant.new_tuple([
            Variant.new_string(windowId(window)),
            info.id,
            info.name ?? Variant.new_string(window.get_wm_class() || ''),
            Variant.new_string(window.get_title() ?? ''),
            workspaces.get(space),
        ]));
    }
    return snapshot;
}

function toggleParameter(deadline, opening) {
    const windows = opening ? windowSnapshot() : [];
    return GLib.Variant.new_tuple([
        GLib.Variant.new_int64(deadline),
        GLib.Variant.new_array(WINDOW_ROW, windows),
    ]);
}

// Web apps keep their shortcut and workspace in their own desktop entry, so
// removing the entry removes both. Only entries of this account count.
class WebApps {
    constructor() {
        this._folder = GLib.build_filenamev([GLib.get_user_data_dir(), 'applications']);
        this._workspaces = new Map();
        this._grabs = new Map();
        this._waiting = new Set();
        this._system = Shell.AppSystem.get_default();
        this._system.connectObject('installed-changed', () => this._refresh(), this);
        global.display.connectObject(
            'accelerator-activated', (_display, action) => {
                const id = [...this._grabs.values()].find(grab => grab.action === action)?.id;
                // Returns to the last window, on any workspace, or opens the app.
                if (id)
                    this._system.lookup_app(id)?.activate();
            },
            'window-created', (_display, window) => this._watch(window), this);
        this._refresh();
    }

    destroy() {
        this._system.disconnectObject(this);
        global.display.disconnectObject(this);
        for (const window of global.display.list_all_windows())
            window.disconnectObject(this);
        for (const accelerator of [...this._grabs.keys()])
            this._release(accelerator);
        for (const finish of [...this._waiting])
            finish();
    }

    _refresh() {
        this._workspaces.clear();
        const shortcuts = new Map();
        for (const info of this._system.get_installed()) {
            if (!info.has_key('X-Lumen-WebApp') ||
                GLib.path_get_dirname(info.get_filename() ?? '') !== this._folder)
                continue;
            const id = info.get_id();
            const workspace = Number.parseInt(info.get_string('X-Lumen-Workspace') ?? '');
            if (workspace > 0)
                this._workspaces.set(id, workspace - 1);
            const accelerator = info.get_string('X-Lumen-Shortcut');
            if (accelerator && !shortcuts.has(accelerator))
                shortcuts.set(accelerator, id);
        }
        for (const [accelerator, {id}] of [...this._grabs]) {
            if (shortcuts.get(accelerator) !== id)
                this._release(accelerator);
        }
        for (const [accelerator, id] of shortcuts) {
            if (this._grabs.has(accelerator))
                continue;
            // Mutter refuses a combination that already has an owner.
            const action = global.display.grab_accelerator(accelerator,
                Meta.KeyBindingFlags.IGNORE_AUTOREPEAT);
            if (action === Meta.KeyBindingAction.NONE) {
                console.warn(`Lumen: ${accelerator} for ${id} is already in use`);
                continue;
            }
            Main.wm.allowKeybinding(Meta.external_binding_name_for_action(action),
                Shell.ActionMode.NORMAL);
            this._grabs.set(accelerator, {action, id});
        }
        for (const finish of [...this._waiting])
            finish(false);
    }

    _release(accelerator) {
        const {action} = this._grabs.get(accelerator);
        this._grabs.delete(accelerator);
        global.display.ungrab_accelerator(action);
        Main.wm.allowKeybinding(Meta.external_binding_name_for_action(action),
            Shell.ActionMode.NONE);
    }

    // A Wayland window gets its name after its creation and before its first
    // frame. Move it in between, so that it never shows on the wrong workspace.
    _watch(window) {
        if (!this._workspaces.size)
            return;
        const place = () => {
            if (!window.get_wm_class())
                return;
            window.disconnectObject(this);
            const app = Shell.WindowTracker.get_default().get_window_app(window);
            const manager = global.workspace_manager;
            const index = this._workspaces.get(app?.get_id());
            // A workspace that no longer exists leaves the window here.
            if (index === undefined || index >= manager.n_workspaces ||
                window.get_window_type() !== Meta.WindowType.NORMAL ||
                window.get_transient_for() || window.is_on_all_workspaces())
                return;
            const workspace = manager.get_workspace_by_index(index);
            window.change_workspace(workspace);
            if (!canOpen())
                return;
            // Follow the app. The browser rarely passes on the launch, so
            // Shell would keep the focus on a window that is already there.
            // The window manager's "map" is missing during the animation.
            workspace.activate(global.get_current_time());
            window.connectObject('shown', () => {
                window.disconnectObject(this);
                if (canOpen())
                    Main.activateWindow(window);
            }, 'unmanaging', () => window.disconnectObject(this), this);
        };
        window.connectObject('notify::wm-class', place,
            'unmanaging', () => window.disconnectObject(this), this);
        place();
    }

    // Resolves once Shell can link the windows of a new app to its launcher.
    _known(id) {
        if (this._system.lookup_app(id))
            return Promise.resolve(true);
        return new Promise(resolve => {
            const finish = (last = true) => {
                const found = Boolean(this._system.lookup_app(id));
                if (!found && !last)
                    return;
                this._waiting.delete(finish);
                GLib.Source.remove(timer);
                resolve(found);
            };
            const timer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, DISCOVERY_MS, () => {
                finish();
                return GLib.SOURCE_CONTINUE;
            });
            this._waiting.add(finish);
        });
    }

    async open(id) {
        if (!await this._known(id))
            return false;
        this._system.lookup_app(id).activate();
        return true;
    }
}

export default class LumenExtension extends Extension {
    enable() {
        // Mutter emits overlay-key only for a tap. Leave all chord handling
        // and the user's configured overlay key intact.
        this._stock = GObject.signal_handler_find(global.display, {signalId: 'overlay-key'});
        if (!this._stock)
            throw new Error('GNOME overlay-key handler unavailable');

        this._windows = Gio.DBusExportedObject.wrapJSObject(WINDOWS_IFACE, this);
        this._windows.export(Gio.DBus.session, '/io/github/lumen/Windows');
        this._watch = Gio.bus_watch_name_on_connection(Gio.DBus.session, APP,
            Gio.BusNameWatcherFlags.NONE,
            (_bus, _name, owner) => this._owner = owner,
            () => this._owner = null);

        this._a11y = new Gio.Settings({schema_id: 'org.gnome.desktop.a11y.keyboard'});
        this._entry = this._createEntry();
        this._map = global.window_manager.connect('map', (_wm, actor) => this._onMap(actor));
        this._destroy = global.window_manager.connect('destroy', (_wm, actor) => {
            if (!isLauncher(actor.meta_window))
                return;
            if (actor.get_transition('opacity')) {
                this._closing = actor;
                actor.connectObject('destroy', () => this._closing = null, this);
            }
            // Keep Shell's fade and completion callback, without shrinking the menu.
            actor.get_transition('scale-x')?.set_to(1);
            actor.get_transition('scale-y')?.set_to(1);
        });
        this._overlay = global.display.connect('overlay-key', () => {
            if (!this._a11y.get_boolean('stickykeys-enable'))
                this.toggleStart();
        });
        GObject.signal_handler_block(global.display, this._stock);
        // The standalone launcher doesn't install A5OS shortcut defaults.
        const shortcuts = Gio.SettingsSchemaSource.get_default().lookup('org.a5os.shortcuts', true);
        if (shortcuts && Main.sessionMode.currentMode === 'a5os') {
            this._shortcuts = new Gio.Settings({settings_schema: shortcuts});
            Main.wm.addKeybinding('a5os-open-lumen', this._shortcuts,
                Meta.KeyBindingFlags.IGNORE_AUTOREPEAT, Shell.ActionMode.NORMAL,
                () => this.toggleStart());
        }

        // A5OS keeps the window picker as the last vertical overview state.
        // Leave horizontal workspace gestures and standalone Lumen alone.
        const adjustment = Main.overview._overview?.controls?._stateAdjustment;
        const bindings = new Gio.Settings({schema_id: 'org.gnome.shell.keybindings'});
        if (Main.sessionMode.currentMode === 'a5os' &&
            !bindings.get_strv('toggle-application-view').length &&
            adjustment?.upper === ControlsState.APP_GRID) {
            this._overviewAdjustment = adjustment;
            adjustment.upper = ControlsState.WINDOW_PICKER;
            // Shell initializes the picker state even when the session starts
            // on the desktop. Match the hidden overview before the first shortcut.
            if (!Main.overview.visible && !adjustment.getStateTransitionParams().transitioning)
                adjustment.value = ControlsState.HIDDEN;
        }

        this._webApps = new WebApps();

        // The first ActivateAction starts Lumen over D-Bus. The Shell entry
        // takes focus immediately and hands off any text when GTK maps.
        this._lifetime = new Gio.Cancellable();
    }

    disable() {
        this._webApps.destroy();
        this._webApps = null;
        if (this._shortcuts)
            Main.wm.removeKeybinding('a5os-open-lumen');
        this._shortcuts = null;
        if (this._overviewAdjustment?.upper === ControlsState.WINDOW_PICKER)
            this._overviewAdjustment.upper = ControlsState.APP_GRID;
        this._overviewAdjustment = null;
        // A pending D-Bus activation can outlive the extension. Send a
        // matching cancellation on the same connection, after the open.
        // Never start or dismiss a directly launched menu on disable.
        const opening = this._request?.opening;
        const deadline = opening ? this._request.deadline : this._opened;
        if (deadline) {
            this._action('cancel-start', new GLib.Variant('x', deadline),
                opening ? Gio.DBusCallFlags.NONE : Gio.DBusCallFlags.NO_AUTO_START,
                null).catch(() => {});
        }
        this._lifetime.cancel();
        this._clearRequest();
        this._forgetLauncher();
        this._stopFade();
        Gio.bus_unwatch_name(this._watch);
        this._owner = null;
        this._windows.unexport();
        this._windows = null;
        global.window_manager.disconnect(this._map);
        global.window_manager.disconnect(this._destroy);
        global.display.disconnect(this._overlay);
        if (GObject.signal_handler_is_connected(global.display, this._stock))
            GObject.signal_handler_unblock(global.display, this._stock);
        this._entry.destroy();
        this._entry = null;
        this._a11y = null;
    }

    _focusedCaller(invocation) {
        return this.IsFocused(invocation.get_sender());
    }

    // The action broker also asks this about a caller that hands it a plan.
    IsFocused(sender) {
        const window = global.display.focus_window;
        return Boolean(sender) && sender === this._owner && canOpen() && !Main.sessionMode.isGreeter &&
            isLauncher(window) && window.get_client_type() === Meta.WindowClientType.WAYLAND &&
            window.get_gtk_unique_bus_name() === sender;
    }

    FrequentAsync(_args, invocation) {
        let ids = [];
        if (this._focusedCaller(invocation) &&
            new Gio.Settings({schema_id: 'org.gnome.desktop.privacy'}).get_boolean('remember-app-usage')) {
            ids = Shell.AppUsage.get_default().get_most_used().slice(0, 24)
                .map(app => app.get_id());
        }
        invocation.return_value(new GLib.Variant('(as)', [ids]));
    }

    async OpenWebAppAsync([id], invocation) {
        const opened = this._focusedCaller(invocation) && await this._webApps.open(id);
        invocation.return_value(new GLib.Variant('(b)', [opened]));
    }

    SessionActions() {
        const actions = SystemActions.getDefault();
        return SESSION_ACTIONS.filter(id => actions[`can-${id}`]);
    }

    async RequestSessionActionAsync([id], invocation) {
        let accepted = false;
        if (this._focusedCaller(invocation) && this.SessionActions().includes(id)) {
            try {
                await this._requestSessionAction(id);
                accepted = true;
            } catch {
                // Lumen remains open and explains the failed request.
            }
        }
        invocation.return_value(new GLib.Variant('(b)', [accepted]));
    }

    async _requestSessionAction(id) {
        // Keep Shell's native lock and account switching. For operations
        // backed by SessionManager, await the normal (non-force) call so
        // that policy errors reach the launcher instead of only the log.
        const method = {logout: 'Logout', restart: 'Reboot', 'power-off': 'Shutdown',
            suspend: 'Suspend'}[id];
        if (!method) {
            SystemActions.getDefault().activateAction(id);
            return;
        }
        await Gio.DBus.session.call('org.gnome.SessionManager', '/org/gnome/SessionManager',
            'org.gnome.SessionManager', method, id === 'logout' ? new GLib.Variant('(u)', [0]) : null,
            null, Gio.DBusCallFlags.NO_AUTO_START, -1, this._lifetime);
    }

    ActivateAsync([id], invocation) {
        // Resolve the stable ID again. A window may have closed or moved
        // since Super was pressed. Never use a stale MRU index for activation.
        let target;
        if (this._focusedCaller(invocation)) {
            target = mruWindows().find(window =>
                windowId(window) === id && switchableWorkspace(window));
        }
        if (target) {
            if (target.minimized)
                target.unminimize();
            Main.activateWindow(target);
        }
        invocation.return_value(new GLib.Variant('(b)', [Boolean(target)]));
    }

    toggleStart() {
        if (!this._entry)
            return;
        if (Main.actionMode === Shell.ActionMode.OVERVIEW) {
            Main.overview.hide();
            return;
        }
        if (!canOpen())
            return;

        if (this._request) {
            // Coalesce a second tap during cold startup.
            const request = this._request;
            request.reverse = !request.reverse;
            if (request.opening) {
                if (request.reverse)
                    this._endEntry();
                else
                    this._beginEntry(request);
            }
            return;
        }

        this._toggle(!isLauncher(global.display.focus_window));
    }

    // Keep a single accessible field for the lifetime of the extension.
    // Destroying a focused ClutterText on each map races AT-SPI notifications.
    _createEntry() {
        const entry = new St.Entry({
            // Keep the text actor mapped for input methods without painting
            // a separate search bar before the complete GTK menu.
            opacity: 0,
            accessible_name: 'Search apps, windows, files and actions',
            visible: false,
            can_focus: true,
            height: 56,
        });
        // The same as Lumen's own field, so that a long request is never cut here.
        entry.clutter_text.max_length = 1000;
        entry.clutter_text.connect('activate', () => {
            if (this._grab) {
                this._request.submit = true;
                entry.clutter_text.editable = false;
            }
        });
        // Until Start is visible, a click (including a second click on Start)
        // cancels the pending open. There is no visible field to click yet.
        entry.connect('captured-event', (_entry, event) => {
            if (!this._grab ||
                (event.type() !== Clutter.EventType.BUTTON_PRESS &&
                 event.type() !== Clutter.EventType.TOUCH_BEGIN))
                return Clutter.EVENT_PROPAGATE;
            this._request.reverse = true;
            this._endEntry();
            return Clutter.EVENT_STOP;
        });
        const keys = new Clutter.KeyController();
        keys.connect('key-press', () => {
            if (!this._grab)
                return Clutter.EVENT_PROPAGATE;
            const [, symbol] = keys.get_key();
            const event = Clutter.get_current_event();
            const replay = event?.get_flags() & Clutter.EventFlags.FLAG_INPUT_METHOD;
            if (replay && event.get_time_us() <= this._request.clearedAt)
                return Clutter.EVENT_STOP;
            if (NAVIGATION.has(symbol)) {
                // Keep 64 keys and an overflow sentinel. GTK will leave
                // the list visible if the intended row is ambiguous.
                const {moves, submit} = this._request;
                if (!submit && moves.length <= 64)
                    moves.push(NAVIGATION.get(symbol));
                return Clutter.EVENT_STOP;
            }
            if (symbol === Clutter.KEY_Return || symbol === Clutter.KEY_KP_Enter ||
                symbol === Clutter.KEY_ISO_Enter) {
                const [, pressed, latched] = keys.get_state();
                if ((pressed | latched) & Clutter.ModifierType.SHIFT_MASK) {
                    // Shift+Enter does not emit ClutterText's activate signal.
                    // Leave the field editable for pending input-method commits.
                    this._request.submit = true;
                    this._request.newWindow = true;
                    return Clutter.EVENT_STOP;
                }
            } else if (!replay &&
                (Clutter.keysym_to_unicode(symbol) >= 32 || symbol === Clutter.KEY_BackSpace ||
                symbol === Clutter.KEY_Delete || symbol === Clutter.KEY_Escape)) {
                // Clear on the original edit key. The input method may
                // replay the same key and commit its text after Down/Tab.
                this._request.moves = [];
            }
            if (symbol !== Clutter.KEY_Escape)
                return Clutter.EVENT_PROPAGATE;
            if (entry.get_text()) {
                // Discard any late input-method replay from the old query.
                this._request.clearedAt = event?.get_time_us() ?? 0;
                this._request.submit = false;
                this._request.newWindow = false;
                entry.clutter_text.editable = true;
                entry.set_text('');
            } else {
                this._request.reverse = true;
                this._endEntry();
            }
            return Clutter.EVENT_STOP;
        });
        entry.add_action_full('launcher-keys', Clutter.EventPhase.CAPTURE, keys);
        Main.uiGroup.add_child(entry);
        return entry;
    }

    // GTK cannot focus its Wayland surface until the first frame maps. Give
    // early typing a focused text actor until GTK can receive it.
    _beginEntry(request) {
        const monitor = Main.layoutManager.monitors[request.monitor] ?? currentMonitor();
        const width = Math.min(HOME_WIDTH, monitor.width);
        request.submit = false;
        request.newWindow = false;
        request.moves = [];
        request.clearedAt = 0;
        this._entry.width = width;
        this._entry.set_position(...position(monitor, width, HOME_HEIGHT));
        this._entry.show();
        this._grab = Main.pushModal(this._entry, {actionMode: Shell.ActionMode.NORMAL});
        this._entry.clutter_text.grab_key_focus();
    }

    _endEntry() {
        if (!this._grab)
            return;

        Main.popModal(this._grab);
        this._grab = null;
        this._entry.hide();
        this._entry.clutter_text.editable = true;
        this._entry.set_text('');
    }

    _action(name, parameter, flags = Gio.DBusCallFlags.NONE, cancellable = this._lifetime) {
        return Gio.DBus.session.call(
            APP, PATH, 'org.freedesktop.Application', 'ActivateAction',
            new GLib.Variant('(sava{sv})', [name, [parameter], {}]),
            null, flags, TIMEOUT_MS, cancellable);
    }

    async _toggle(opening) {
        const deadline = GLib.get_monotonic_time() + TIMEOUT_MS * 1000;
        const request = {opening, deadline, monitor: currentMonitor()?.index};
        this._request = request;
        // A D-Bus reply alone doesn't guarantee GTK actually mapped a window.
        request.timer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, TIMEOUT_MS, () => {
            request.timer = 0;
            this._fallback(request);
            return GLib.SOURCE_REMOVE;
        });
        try {
            if (opening)
                this._beginEntry(request);
            await this._action('toggle-start', toggleParameter(deadline, opening));
            if (!opening && request === this._request) {
                this._clearRequest();
                if (request.reverse)
                    this._toggle(true);
            }
        } catch {
            this._fallback(request);
        }
    }

    _fallback(request) {
        if (request !== this._request)
            return;
        this._clearRequest();
        if (!request.reverse && canOpen())
            Main.overview.show();
    }

    _clearRequest() {
        this._endEntry();
        if (this._request?.timer)
            GLib.Source.remove(this._request.timer);
        this._request = null;
    }

    _forgetLauncher() {
        this._launcher?.disconnectObject(this);
        this._launcher = null;
        this._opened = null;
        this._actions?.disconnectObject(this);
        this._actions = null;
        Main.layoutManager.disconnectObject(this);
        global.stage.disconnectObject(this);
    }

    _watchLauncher(window, deadline) {
        this._forgetLauncher();
        this._launcher = window;
        this._opened = deadline;
        window.connectObject('unmanaged', () => this._forgetLauncher(), this);
        this._actions = SystemActions.getDefault();
        let last = this.SessionActions().join();
        const update = () => {
            const ids = this.SessionActions();
            if (ids.join() !== last) {
                this._windows.emit_signal('SessionActionsChanged', new GLib.Variant('(as)', [ids]));
                last = ids.join();
            }
        };
        for (const id of SESSION_ACTIONS)
            this._actions.connectObject(`notify::can-${id}`, update, this);
        this._actions.forceUpdate();
        // Preserve the header's vertical anchor as results change unless
        // the launcher would extend outside the current work area.
        const fit = () => {
            const monitor = Main.layoutManager.monitors[window.get_monitor()] ?? currentMonitor();
            if (!monitor)
                return;
            const frame = window.get_frame_rect();
            const area = Main.layoutManager.getWorkAreaForMonitor(monitor.index);
            const [x] = position(monitor, frame.width, frame.height);
            const y = Math.max(area.y, Math.min(frame.y, area.y + area.height - frame.height));
            if (x !== frame.x || y !== frame.y)
                window.move_frame(false, x, y);
        };
        window.connectObject('size-changed', fit, this);
        Main.layoutManager.connectObject('monitors-changed', fit, this);
        // Clicking the wallpaper leaves a Wayland client's focus unchanged.
        // Watch only the desktop, leaving panel gestures and GTK drags alone.
        global.stage.connectObject('captured-event', (stage, event) => {
            if ((event.type() === Clutter.EventType.BUTTON_PRESS ||
                 event.type() === Clutter.EventType.TOUCH_BEGIN) &&
                stage.get_event_actor(event) instanceof Meta.BackgroundActor &&
                canOpen() && global.display.focus_window === window)
                window.delete(event.get_time());
            return Clutter.EVENT_PROPAGATE;
        }, this);
    }

    _stopFade() {
        // A rapid reopen must never paint over an old search.
        this._closing?.disconnectObject(this);
        this._closing?.remove_transition('opacity');
        this._closing = null;
    }

    _onMap(actor) {
        const window = actor.meta_window;
        if (!isLauncher(window))
            return;

        const request = this._request;
        // Direct application activation has no Shell entry to hand off.
        if (!request?.opening && !canOpen())
            return;

        this._stopFade();
        const text = this._entry.get_text();
        if (request?.opening) {
            this._clearRequest();
            if (request.reverse || !canOpen()) {
                // A second tap can cancel before the service starts. Keep
                // that first frame invisible while GTK handles dismissal.
                Main.wm.skipNextEffect(actor);
                actor.hide();
                this._toggle(false);
                return;
            }
        }

        const monitor = Main.layoutManager.monitors[request?.monitor] ?? currentMonitor();
        if (monitor) {
            const frame = window.get_frame_rect();
            window.move_frame(false, ...position(monitor, frame.width, frame.height));
        }
        this._watchLauncher(window, request?.opening ? request.deadline : null);
        window.connectObject('unmanaging', () => {
            // When a command runs during the opening fade, Shell would
            // otherwise flash the menu at full opacity before fading out.
            if (actor.opacity < 255)
                Main.wm.skipNextEffect(actor);
        }, this);
        // Shell sets the opening transform before this callback. Keep its
        // opacity transition and focus the full-size menu immediately.
        actor.set_scale(1, 1);
        if (!St.Settings.get().enable_animations)
            actor.opacity = 255;
        if (!request?.opening)
            return;

        // Always complete the handoff, even if GTK received the whole query.
        // An early Enter must wait for the full input before selecting a result.
        const navigate = request.moves.length > 0;
        const prefix = navigate
            ? new GLib.Variant('(xsbbai)', [request.deadline, text, request.submit,
                request.newWindow, request.moves])
            : new GLib.Variant('(xsb)', [request.deadline, text, request.submit]);
        const action = navigate ? 'prefill-nav' : request.submit && request.newWindow ? 'prefill-new' : 'prefill';
        this._action(action, prefix, Gio.DBusCallFlags.NO_AUTO_START).catch(() => {});
        Main.activateWindow(window);
    }
}
