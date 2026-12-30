import Gio from 'gi://Gio';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';
import GLib from 'gi://GLib';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

function mark(event) {
    print(`LUMEN-PROBE ${GLib.get_monotonic_time()} ${event}`);
}

export default class TestObserver extends Extension {
    enable() {
        // This observer is staged only in the isolated Wayland test session.
        if (GLib.getenv('A5OS_DOCK_TEST') === '1') {
            this._probe = Gio.DBusExportedObject.wrapJSObject(`
                <node><interface name="org.a5os.DockTest">
                    <method name="Geometry"><arg type="s" direction="out"/></method>
                    <method name="Start"><arg type="s" direction="out"/></method>
                    <method name="Capture"><arg type="s" direction="in"/></method>
                </interface></node>`, this);
            this._probe.export(Gio.DBus.session, '/org/a5os/DockTest');
        }
        this._switched = global.workspace_manager.connect('active-workspace-changed', manager =>
            mark(`workspace ${manager.get_active_workspace_index() + 1}`));
        this._showing = Main.overview.connect('showing', () => {
            this._firstFrame = true;
            this._firstResult = true;
            mark('showing');
        });
        this._shown = Main.overview.connect('shown', () => {
            mark('shown');
            const upper = Main.overview._overview.controls._stateAdjustment.upper;
            mark(`overview ${upper} ${Main.overview.dash.visible && Main.overview.dash._showAppsIcon.visible}`);
        });
        this._hidden = Main.overview.connect('hidden', () => {
            this._firstResult = false;
            mark('hidden');
        });
        global.window_manager.connectObject('map', (_wm, actor) => {
            if (actor.meta_window.get_gtk_application_id() === 'io.github.lumen.Launcher') {
                this._menu = actor;
                this._opacity = 0;
                actor.connectObject('destroy', () => {
                    if (actor === this._menu)
                        this._menu = null;
                    mark('menu-gone');
                }, this);
            }
        }, this);
        // Not on "map", which is missing during a switch of workspaces.
        global.display.connectObject('window-created', (_display, window) =>
            window.connectObject('shown', () => {
                window.disconnectObject(this);
                const app = Shell.WindowTracker.get_default().get_window_app(window);
                mark(`app ${app?.get_id()} ${window.get_workspace()?.index() + 1}`);
            }, 'unmanaging', () => window.disconnectObject(this), this), this);
        this._paint = global.stage.connect('after-paint', () => {
            const entry = Main.extensionManager.lookup('lumen@local')?.stateObj?._entry;
            if (entry?.mapped && entry.get_paint_opacity() > 0)
                mark('standalone-entry');
            if (this._menu?.mapped && this._menu.opacity !== this._opacity) {
                const {opacity, scale_x: x, scale_y: y} = this._menu;
                if (x !== 1 || y !== 1)
                    mark('menu-scaled');
                if (opacity === 255)
                    mark('menu-full');
                else if (opacity > 0)
                    mark(opacity > this._opacity ? 'fade-in' : 'fade-out');
                this._opacity = opacity;
            }
            const focus = global.display.focus_window;
            if (focus !== this._previousFocus) {
                this._previousFocus = focus;
                if (focus?.get_wm_class() === 'org.a5os.QuickTerminal')
                    mark(`quick-terminal ${focus.get_stable_sequence()}`);
                else if (focus?.get_wm_class() === 'com.mitchellh.ghostty')
                    mark('ghostty');
            }
            const active = focus?.get_gtk_application_id() === 'io.github.lumen.Launcher';
            if (active && !this._lumen) {
                this._lumen = true;
                mark('lumen');
            } else if (!active && this._lumen) {
                this._lumen = false;
                this._height = 0;
                mark('unfocused');
            }
            if (active) {
                const {x, y, width, height} = focus.get_frame_rect();
                if (height !== this._height) {
                    this._height = height;
                    mark(`panel ${x} ${y} ${width} ${height}`);
                }
            }
            if (this._firstFrame) {
                this._firstFrame = false;
                mark('frame');
            }
            if (this._firstResult) {
                const search = Main.overview.searchController._searchResults;
                const item = search._defaultResult;
                const id = item?.app?.get_id();
                // While a new search is queued the previous selection can still be mapped.
                if (!search._searchTimeoutId && item?.mapped && id &&
                    search._results.applications?.includes(id)) {
                    this._firstResult = false;
                    mark(`result ${id}`);
                }
            }
        });
        // Shell drops shortcuts until its start is complete.
        const ready = () => {
            this._name = Gio.bus_own_name(Gio.BusType.SESSION, 'org.a5os.TestDesktop',
                Gio.BusNameOwnerFlags.NONE, null, null, null);
            mark('ready');
        };
        if (Main.layoutManager._startingUp)
            Main.layoutManager.connectObject('startup-complete', ready, this);
        else
            ready();
    }

    Geometry() {
        const panel = Main.uiGroup.get_children().find(actor => actor.has_style_class_name?.('dock-previews'));
        const previews = [];
        function visit(actor) {
            if (!actor.mapped || !actor.has_allocation())
                return;
            if (actor.has_style_class_name?.('dock-preview-card') ||
                actor.has_style_class_name?.('dock-preview-tool')) {
                const [x, y] = actor.get_transformed_position();
                const [width, height] = actor.get_transformed_size();
                previews.push({name: actor.accessible_name, x, y, width, height});
            }
            for (const child of actor.get_children())
                visit(child);
        }
        if (panel?.mapped)
            visit(panel);
        const docks = global.get_window_actors().filter(a =>
            a.meta_window.get_gtk_application_id() === 'org.a5os.Dock');
        return JSON.stringify(docks.map(a => {
            const w = a.meta_window;
            const {x, y, width, height} = w.get_frame_rect();
            const [hasIcon, icon] = global.display.focus_window?.get_icon_geometry() ?? [false];
            return {x, y, width, height, previews, previewOpen: !!panel?.mapped,
                visible: a.visible && a.opacity > 0,
                offset: [a.translation_x, a.translation_y],
                icon: hasIcon ? [icon.x, icon.y, icon.width, icon.height] : null,
                dock: w.get_window_type() === Meta.WindowType.DOCK,
                sticky: w.is_on_all_workspaces(), skip: w.skip_taskbar,
                focused: w === global.display.focus_window};
        }));
    }

    Start() {
        const {activities} = Main.panel.statusArea;
        const trigger = activities.container.child;
        const [x, y] = trigger.get_transformed_position();
        const [width, height] = trigger.get_transformed_size();
        const [px, py] = global.get_pointer();
        const focus = global.display.focus_window;
        const launcher = focus?.get_gtk_application_id() === 'io.github.lumen.Launcher';
        const frame = launcher ? focus.get_frame_rect() : null;
        return JSON.stringify({
            overviewVisible: Main.overview.visible,
            native: trigger === activities && trigger.mapped,
            icon: trigger.child?.gicon?.get_file?.().get_basename(),
            name: trigger.accessible_name, focusable: trigger.can_focus,
            button: [x, y, width, height], pointer: [px, py],
            launcher: frame && [frame.x, frame.y, frame.width, frame.height],
        });
    }

    async CaptureAsync([label], invocation) {
        try {
            if (!/^[a-z-]+$/.test(label))
                throw new Error('Bad capture name');
            const file = Gio.File.new_for_path(GLib.get_home_dir() + '/' + label + '.png');
            const stream = file.replace(null, false, Gio.FileCreateFlags.NONE, null);
            await new Shell.Screenshot().screenshot(false, stream);
            stream.close(null);
            invocation.return_value(null);
        } catch (e) {
            invocation.return_dbus_error('org.a5os.DockTest.Failed', String(e));
        }
    }

    disable() {
        this._probe?.unexport();
        Main.layoutManager.disconnectObject(this);
        if (this._name)
            Gio.bus_unown_name(this._name);
        this._name = null;
        global.workspace_manager.disconnect(this._switched);
        Main.overview.disconnect(this._showing);
        Main.overview.disconnect(this._shown);
        Main.overview.disconnect(this._hidden);
        this._menu?.disconnectObject(this);
        global.display.disconnectObject(this);
        global.window_manager.disconnectObject(this);
        global.stage.disconnect(this._paint);
    }
}
