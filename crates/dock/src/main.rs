//! A5OS Dock. Mutter places the window. All GTK and D-Bus work shares the
//! default main context, with event-driven updates from the Shell bridge.
#[path = "../../app_icon.rs"]
mod app_icon;
mod feedback;
mod model;
#[path = "../../renderer.rs"]
mod renderer;
use gio_unix::DesktopAppInfo;
use gtk::{gdk, gio, glib, prelude::*};
use model::{DIVIDER, FRAME, GAP, PAD, PINS};
use std::{
    cell::{Cell, OnceCell, RefCell},
    rc::Rc,
};

const APP: &str = "org.a5os.Dock";
// Logical pixels, shared with the compositor backdrop in slide.js.
const INSET: i32 = 8;
type Snapshot = (Vec<String>, String, i32, feedback::Status);

// A running Shell may still have the previous three-field bridge loaded
// during an upgrade. Keep click-to-toggle working until the next login.
fn read_snapshot(reply: glib::Variant) -> Option<Snapshot> {
    let (running, focus, length) = reply.get::<(Vec<String>, String, i32)>()?;
    let status = if reply.n_children() > 3 {
        reply.try_child_get(3).ok()??
    } else {
        running
            .iter()
            .map(|id| (id.clone(), (1, false, 0)))
            .collect()
    };
    Some((running, focus, length, status))
}

fn main() -> glib::ExitCode {
    let app = gtk::Application::builder().application_id(APP).build();
    app.connect_startup(|app| {
        crate::renderer::configure();
        let dock = Dock::new(app);
        app.connect_activate(move |_| dock.window.set_visible(true));
    });
    app.run()
}

struct Dock {
    window: gtk::ApplicationWindow,
    rail: gtk::Box,
    scroll: gtk::ScrolledWindow,
    css: gtk::CssProvider,
    style: Cell<Option<(f64, i32, i32, i32)>>,
    shell: gio::Settings,
    settings: gio::Settings,
    accessibility: gio::Settings,
    notifications: gio::Settings,
    subscriptions: OnceCell<[gio::SignalSubscription; 2]>,
    proxy: OnceCell<gio::DBusProxy>,
    snapshot: RefCell<Snapshot>,
    querying: Cell<bool>,
    pending: Cell<bool>,
    held: Cell<bool>,
    hover_timer: Cell<Option<glib::SourceId>>,
    render_pending: Cell<bool>,
    geometry_pending: Cell<bool>,
    tiles: RefCell<Vec<Tile>>,
    pinned: Cell<usize>,
    feedback: RefCell<Option<String>>,
    drag_pin: Cell<Option<usize>>,
    drop_mark: Cell<Option<usize>>,
    monitor: gio::AppInfoMonitor,
}

struct Tile {
    id: String,
    slot: gtk::Revealer,
    button: gtk::Button,
    image: gtk::Image,
    indicators: feedback::Indicators,
}

impl Dock {
    fn new(app: &gtk::Application) -> Rc<Self> {
        let rail = gtk::Box::new(gtk::Orientation::Vertical, GAP);
        rail.add_css_class("rail");
        // Scroll only after hitting the minimum usable icon size.
        let scroll = gtk::ScrolledWindow::builder()
            .child(&rail)
            .margin_start(INSET)
            .margin_end(INSET)
            .margin_top(INSET)
            .margin_bottom(INSET)
            .build();
        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title("A5OS Dock")
            .decorated(false)
            .resizable(false)
            .focusable(false)
            .child(&scroll)
            .build();
        window.add_css_class("dock");
        a5os_accent::install();
        let css = gtk::CssProvider::new();
        gtk::style_context_add_provider_for_display(
            &WidgetExt::display(&window),
            &css,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
        let dock = Rc::new(Self {
            window,
            rail,
            scroll,
            css,
            style: Cell::new(None),
            shell: gio::Settings::new("org.gnome.shell"),
            settings: gio::Settings::new("org.a5os.dock"),
            accessibility: gio::Settings::new("org.gnome.desktop.a11y.interface"),
            notifications: gio::Settings::new("org.gnome.desktop.notifications"),
            subscriptions: OnceCell::new(),
            proxy: OnceCell::new(),
            snapshot: RefCell::new((vec![], String::new(), 720, feedback::Status::new())),
            querying: Cell::new(false),
            pending: Cell::new(false),
            held: Cell::new(false),
            hover_timer: Cell::new(None),
            render_pending: Cell::new(false),
            geometry_pending: Cell::new(false),
            tiles: RefCell::new(vec![]),
            pinned: Cell::new(0),
            feedback: RefCell::new(None),
            drag_pin: Cell::new(None),
            drop_mark: Cell::new(None),
            monitor: gio::AppInfoMonitor::get(),
        });
        dock.shell.connect_changed(
            Some(PINS),
            glib::clone!(
                #[weak]
                dock,
                move |_, _| dock.render()
            ),
        );
        dock.settings.connect_changed(
            None,
            glib::clone!(
                #[weak]
                dock,
                move |_, key| {
                    if matches!(
                        key,
                        "dock-position" | "background-opacity" | "dash-max-icon-size"
                    ) {
                        dock.render();
                    } else if matches!(
                        key,
                        "show-icons-emblems"
                            | "show-icons-notifications-counter"
                            | "application-counter-overrides-notifications"
                            | "dance-urgent-applications"
                    ) {
                        dock.update_feedback();
                    }
                }
            ),
        );
        dock.notifications.connect_changed(
            Some("show-banners"),
            glib::clone!(
                #[weak]
                dock,
                move |_, _| dock.update_feedback()
            ),
        );
        dock.watch_entries(app);
        dock.monitor.connect_changed(glib::clone!(
            #[weak]
            dock,
            move |_| dock.render()
        ));
        dock.accessibility.connect_changed(
            Some("reduced-motion"),
            glib::clone!(
                #[weak]
                dock,
                move |_, _| dock.update_motion()
            ),
        );
        dock.window
            .settings()
            .connect_gtk_enable_animations_notify(glib::clone!(
                #[weak]
                dock,
                move |_| dock.update_motion()
            ));
        dock.update_motion();
        gtk::IconTheme::for_display(&gtk::prelude::WidgetExt::display(&dock.window))
            .connect_changed(glib::clone!(
                #[weak]
                dock,
                move |_| dock.render()
            ));
        dock.install_drop();
        dock.track_geometry();
        dock.render();
        gio::DBusProxy::for_bus(
            gio::BusType::Session,
            gio::DBusProxyFlags::DO_NOT_AUTO_START | gio::DBusProxyFlags::DO_NOT_LOAD_PROPERTIES,
            None,
            "org.gnome.Shell",
            "/org/a5os/Dock",
            APP,
            gio::Cancellable::NONE,
            glib::clone!(
                #[weak]
                dock,
                move |result| {
                    let Ok(proxy) = result else { return };
                    proxy.connect_local(
                        "g-signal",
                        false,
                        glib::clone!(
                            #[weak]
                            dock,
                            #[upgrade_or]
                            None,
                            move |args| {
                                if args[2].get::<&str>() == Ok("Changed") {
                                    dock.refresh();
                                }
                                None
                            }
                        ),
                    );
                    let _ = dock.proxy.set(proxy);
                    dock.geometry_pending.set(true);
                    dock.window.queue_draw();
                    dock.refresh();
                }
            ),
        );
        dock
    }

    fn track_geometry(self: &Rc<Self>) {
        for adjustment in [self.scroll.hadjustment(), self.scroll.vadjustment()] {
            adjustment.connect_value_changed(glib::clone!(
                #[weak(rename_to=dock)]
                self,
                move |_| dock.geometry_pending.set(true)
            ));
        }
        self.window.connect_realize(glib::clone!(
            #[weak(rename_to=dock)]
            self,
            move |window| {
                let Some(clock) = window.frame_clock() else {
                    return;
                };
                clock.connect_after_paint(glib::clone!(
                    #[weak]
                    dock,
                    move |_| {
                        if dock.geometry_pending.replace(false) {
                            dock.publish_geometry();
                        }
                    }
                ));
            }
        ));
    }

    // GTK knows the allocated tile positions, including scrolling and RTL.
    // Send logical coordinates relative to the dock. Only Shell knows the
    // window's position on the desktop under Wayland.
    fn publish_geometry(&self) {
        // Leave clicks in the shadow available to the window underneath.
        if let Some(surface) = self.window.surface() {
            let frame = gtk::cairo::RectangleInt::new(
                INSET,
                INSET,
                self.window.width() - 2 * INSET,
                self.window.height() - 2 * INSET,
            );
            surface.set_input_region(Some(&gtk::cairo::Region::create_rectangle(&frame)));
        }
        let tiles = self.tiles.borrow();
        let icons: Vec<_> = tiles
            .iter()
            .filter_map(|tile| {
                if !tile.slot.is_child_revealed() {
                    return None;
                }
                let rect = tile.button.compute_bounds(&self.window)?;
                let size = tile.image.pixel_size();
                let x = (rect.x() + (rect.width() - size as f32) / 2.).round() as i32;
                let y = (rect.y() + (rect.height() - size as f32) / 2.).round() as i32;
                (x >= 0
                    && y >= 0
                    && x + size <= self.window.width()
                    && y + size <= self.window.height())
                .then_some((tile.id.as_str(), x, y, size))
            })
            .collect();
        self.send("Icons", (icons,).to_variant());
    }

    fn update_motion(&self) {
        if self.window.settings().is_gtk_enable_animations()
            && self.accessibility.string("reduced-motion") != "reduce"
        {
            self.rail.add_css_class("motion");
        } else {
            self.rail.remove_css_class("motion");
        }
    }

    fn refresh(self: &Rc<Self>) {
        let Some(proxy) = self.proxy.get() else {
            return;
        };
        if self.querying.replace(true) {
            self.pending.set(true);
            return;
        }
        proxy.call(
            "Snapshot",
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            2000,
            gio::Cancellable::NONE,
            glib::clone!(
                #[weak(rename_to=dock)]
                self,
                move |reply| {
                    dock.querying.set(false);
                    if let Some(state) = reply.ok().and_then(read_snapshot) {
                        dock.apply_snapshot(state);
                    }
                    if dock.pending.replace(false) {
                        dock.refresh();
                    }
                }
            ),
        );
    }

    fn apply_snapshot(self: &Rc<Self>, mut state: Snapshot) {
        model::stabilize(&mut state.0, &self.snapshot.borrow().0);
        let old = self.snapshot.replace(state);
        let current = self.snapshot.borrow();
        if *current == old {
            return;
        }
        if self.held.get() {
            self.render_pending.set(true);
            return;
        }
        // Switching between running apps should only touch the indicators.
        if current.0 == old.0 && current.2 == old.2 {
            for tile in &*self.tiles.borrow() {
                let changed_focus =
                    current.1 != old.1 && (tile.id == current.1 || tile.id == old.1);
                if changed_focus {
                    tile.set_focus(tile.id == current.1);
                }
                if changed_focus || current.3.get(&tile.id) != old.3.get(&tile.id) {
                    self.update_status(tile);
                }
            }
        } else {
            self.render();
        }
    }

    fn send(&self, method: &str, args: glib::Variant) {
        if let Some(proxy) = self.proxy.get() {
            proxy.call(
                method,
                Some(&args),
                gio::DBusCallFlags::NO_AUTO_START,
                1500,
                gio::Cancellable::NONE,
                |result| {
                    if let Err(e) = result {
                        eprintln!("Dock action: {e}");
                    }
                },
            );
        }
    }

    fn pins(&self) -> Vec<String> {
        self.shell
            .strv(PINS)
            .iter()
            .map(|s| model::display_id(s).to_string())
            .collect()
    }

    fn save(&self, mut pins: Vec<String>, id: &str) -> bool {
        if pins == self.pins() {
            return true;
        }
        if !self.shell.is_writable(PINS) {
            return false;
        }
        // GSettings can dispatch changed synchronously, or the next render
        // may wait for the drag or popover grab to finish.
        model::preserve_aliases(&mut pins, self.shell.strv(PINS).iter().map(|s| s.as_str()));
        self.feedback.replace(Some(id.to_owned()));
        if self.shell.set_strv(PINS, pins).is_err() {
            self.feedback.take();
            return false;
        }
        true
    }

    fn app(id: &str) -> Option<DesktopAppInfo> {
        if !model::candidate(id) {
            return None;
        }
        DesktopAppInfo::new(id).filter(|app| app.should_show() && app.id().as_deref() == Some(id))
    }

    fn render(self: &Rc<Self>) {
        if self.held.get() {
            self.render_pending.set(true);
            return;
        }
        self.render_pending.set(false);
        self.geometry_pending.set(true);
        let (running, focused, length, _) = &*self.snapshot.borrow();
        let position = self.settings.string("dock-position");
        let vertical = matches!(position.as_str(), "LEFT" | "RIGHT");
        let direction = if vertical {
            gtk::Orientation::Vertical
        } else {
            gtk::Orientation::Horizontal
        };
        let opacity = self.settings.double("background-opacity").clamp(0., 1.);
        // Positive motion is always toward the inside of the monitor.
        let (dx, dy) = match position.as_str() {
            "RIGHT" => (-1, 0),
            "TOP" => (0, 1),
            "BOTTOM" => (0, -1),
            _ => (1, 0),
        };
        self.rail.set_orientation(direction);
        let mut apps = Vec::new();
        let pins = self.pins();
        for id in pins.iter().chain(running) {
            if !apps.iter().any(|(key, _)| key == id)
                && let Some(app) = Self::app(id)
            {
                apps.push((id.clone(), app));
            }
        }
        let pinned = apps.iter().take_while(|(id, _)| pins.contains(id)).count();
        let split = pinned > 0 && pinned < apps.len();
        let divider = if split { DIVIDER } else { 0 };
        let length = (*length - 2 * INSET).max(64);
        let size = model::icon_size(
            apps.len(),
            length - divider,
            self.settings.int("dash-max-icon-size"),
        );
        let side = size + PAD * 2;
        let style = Some((opacity, dx, dy, side));
        if self.style.replace(style) != style {
            self.css.load_from_string(
                &include_str!("style.css")
                    .replace("@opacity", &opacity.to_string())
                    .replace("@pitch", &format!("{}px", side + GAP))
                    .replace("@in-x", &format!("{dx}px"))
                    .replace("@in-y", &format!("{dy}px")),
            );
        }
        let span = (side + GAP) * apps.len().max(1) as i32 - GAP + FRAME + divider;
        let breadth = side + FRAME;
        use gtk::PolicyType::{Automatic, Never};
        // Let the rail follow the natural size of a revealing tile. Only
        // constrain the long axis once the smallest icons no longer fit.
        let overflow = span > length;
        let limit = if overflow { length } else { -1 };
        let along = if overflow { Automatic } else { Never };
        if vertical {
            self.scroll.set_policy(Never, along);
        } else {
            self.scroll.set_policy(along, Never);
        }
        self.scroll
            .set_min_content_width(if vertical { breadth } else { limit });
        self.scroll
            .set_min_content_height(if vertical { limit } else { breadth });
        self.window.set_default_size(1, 1);
        let mut tiles = self.tiles.borrow_mut();
        let previous = self.pinned.replace(pinned);
        if previous != pinned
            || self.rail.first_child().is_none()
            || !tiles
                .iter()
                .map(|t| &t.id)
                .eq(apps.iter().map(|(id, _)| id))
        {
            let animate = self.rail.has_css_class("motion")
                && !overflow
                && !apps.is_empty()
                && !tiles.is_empty()
                && tiles.iter().all(|tile| tile.image.pixel_size() == size);
            self.sync_tiles(&mut tiles, &apps, pinned, animate);
        }
        if tiles.is_empty()
            && let Some(cue) = self.rail.first_child().and_downcast::<gtk::Image>()
        {
            cue.set_size_request(side, side);
            cue.set_pixel_size(size.min(24));
        }
        let feedback = self.feedback.take();
        for (index, (tile, (id, app))) in tiles.iter().zip(apps).enumerate() {
            tile.update(
                &app,
                size,
                &position,
                running.contains(&id),
                focused == &id,
                index < pinned,
            );
            self.update_status(tile);
            if feedback.as_ref() == Some(&id) {
                tile.animate("placed");
            }
        }
    }

    // Reuse surviving widgets, including any running launch animation.
    // Exiting slots stay in the layout but leave the live drop targets now.
    fn sync_tiles(
        self: &Rc<Self>,
        tiles: &mut Vec<Tile>,
        apps: &[(String, DesktopAppInfo)],
        pinned: usize,
        animate: bool,
    ) {
        let direction = self.rail.orientation();
        let (mut old, removed): (Vec<_>, Vec<_>) = tiles
            .drain(..)
            .partition(|tile| apps.iter().any(|(id, _)| tile.id == *id));
        // Discard the old separator, empty cue and any unfinished exits.
        let mut child = self.rail.first_child();
        while let Some(widget) = child {
            child = widget.next_sibling();
            if !widget
                .downcast_ref::<gtk::Revealer>()
                .is_some_and(|r| r.reveals_child())
            {
                self.rail.remove(&widget);
            }
        }
        let mut after: Option<gtk::Widget> = None;
        let transition = if direction == gtk::Orientation::Vertical {
            gtk::RevealerTransitionType::SlideDown
        } else {
            gtk::RevealerTransitionType::SlideRight
        };
        for (index, (id, _)) in apps.iter().enumerate() {
            if pinned > 0 && index == pinned {
                let line = gtk::Box::new(direction, 0);
                line.add_css_class("divider");
                self.rail.insert_child_after(&line, after.as_ref());
                after = Some(line.upcast());
            }
            let tile = if let Some(i) = old.iter().position(|t| t.id == *id) {
                let tile = old.remove(i);
                // Leave disappearing siblings in place as they shrink.
                if i > 0 {
                    self.rail.reorder_child_after(&tile.slot, after.as_ref());
                }
                tile
            } else {
                let tile = self.tile(id);
                tile.slot.set_transition_type(transition);
                self.rail.insert_child_after(&tile.slot, after.as_ref());
                if animate {
                    tile.animate("arriving");
                }
                tile.slot
                    .set_transition_duration(if animate { 180 } else { 0 });
                tile.slot.set_reveal_child(true);
                tile
            };
            after = Some(tile.slot.clone().upcast());
            tiles.push(tile);
        }
        for tile in removed {
            if animate && tile.slot.is_child_revealed() {
                tile.slot.set_sensitive(false);
                tile.button.add_css_class("leaving");
                tile.slot.set_transition_type(transition);
                tile.slot.set_transition_duration(160);
                tile.slot.set_reveal_child(false);
            } else {
                self.rail.remove(&tile.slot);
            }
        }
        if tiles.is_empty() {
            let cue = gtk::Image::from_icon_name("list-add-symbolic");
            cue.add_css_class("empty");
            cue.set_tooltip_text(Some("Drag an app here to pin it"));
            self.rail.append(&cue);
        }
    }

    fn tile(self: &Rc<Self>, id: &str) -> Tile {
        let image = gtk::Image::new();
        image.add_css_class("app-icon");
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&image));
        let indicators = feedback::Indicators::new(&overlay);
        let button = gtk::Button::builder()
            .child(&overlay)
            .focus_on_click(false)
            .build();
        button.add_css_class("tile");
        let dock = self;
        let id = id.to_owned();
        button.connect_clicked(glib::clone!(
            #[weak]
            dock,
            #[strong]
            id,
            move |_| {
                dock.cancel_hover();
                if dock.snapshot.borrow().0.contains(&id) {
                    dock.send("Action", (&id, "toggle").to_variant());
                } else {
                    dock.launch(&id, false);
                }
            }
        ));
        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_SECONDARY);
        click.connect_pressed(glib::clone!(
            #[weak]
            dock,
            #[weak]
            button,
            #[strong]
            id,
            move |gesture, _, _, _| {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                dock.menu(&button, &id);
            }
        ));
        button.add_controller(click);
        let middle = gtk::GestureClick::new();
        middle.set_button(gdk::BUTTON_MIDDLE);
        middle.connect_released(glib::clone!(
            #[weak]
            dock,
            #[strong]
            id,
            #[weak]
            button,
            move |_, _, x, y| {
                dock.cancel_hover();
                if button.contains(x, y) {
                    dock.launch(&id, true);
                }
            }
        ));
        button.add_controller(middle);
        self.install_interactions(&button, &id);
        let source = gtk::DragSource::new();
        source.set_actions(gdk::DragAction::COPY);
        source.set_content(Some(&gdk::ContentProvider::for_value(&id.to_value())));
        source.connect_drag_begin(glib::clone!(
            #[weak]
            dock,
            #[weak]
            image,
            #[weak]
            button,
            move |source, _| {
                let half = image.pixel_size() / 2;
                if let Some(icon) = image.gicon() {
                    let theme = gtk::IconTheme::for_display(&image.display());
                    let paintable = theme.lookup_by_gicon(
                        &icon,
                        image.pixel_size(),
                        image.scale_factor(),
                        image.direction(),
                        gtk::IconLookupFlags::empty(),
                    );
                    // GTK owns the drag image both on and off the dock.
                    // Painting a second copy on the rail duplicates it on Wayland.
                    source.set_icon(Some(&paintable), half, half);
                }
                dock.drag_pin.set(
                    dock.tiles.borrow()[..dock.pinned.get()]
                        .iter()
                        .position(|tile| tile.button == button),
                );
                dock.rail.remove_css_class("committed");
                button.add_css_class("dragging");
                dock.hold(true);
            }
        ));
        source.connect_drag_end(glib::clone!(
            #[weak]
            dock,
            #[weak]
            button,
            move |_, _, _| {
                dock.highlight(None);
                dock.drag_pin.set(None);
                button.remove_css_class("dragging");
                dock.hold(false);
                // Replace offsets and commit the real slot order together.
                // Waiting another frame here flashes the previous order.
                if dock.feedback.borrow().is_some() {
                    dock.render();
                }
            }
        ));
        button.add_controller(source);
        let slot = gtk::Revealer::builder().child(&button).build();
        slot.connect_child_revealed_notify(glib::clone!(
            #[weak]
            dock,
            move |slot| {
                if !slot.reveals_child() && slot.parent().is_some() {
                    dock.rail.remove(slot);
                }
                dock.geometry_pending.set(true);
            }
        ));
        Tile {
            id,
            slot,
            button,
            image,
            indicators,
        }
    }

    fn cancel_hover(&self) {
        if let Some(timer) = self.hover_timer.take() {
            timer.remove();
        }
    }

    // Shell alone can clone the live Wayland surfaces and keep them
    // visible as the pointer crosses from the tile to the previews.
    fn schedule_hover(self: &Rc<Self>, button: &gtk::Button, id: &str) {
        self.cancel_hover();
        if self.held.get() || !self.snapshot.borrow().0.iter().any(|app| app == id) {
            return;
        }
        let dock = Rc::downgrade(self);
        let button = button.downgrade();
        let id = id.to_owned();
        let delay = std::time::Duration::from_millis(320);
        self.hover_timer
            .set(Some(glib::timeout_add_local_once(delay, move || {
                let Some(dock) = dock.upgrade() else { return };
                dock.hover_timer.take();
                if let Some(button) = button.upgrade()
                    && button.is_mapped()
                    && !button.state_flags().contains(gtk::StateFlags::ACTIVE)
                {
                    dock.send("Action", (&id, "preview").to_variant());
                }
            })));
    }

    fn install_interactions(self: &Rc<Self>, button: &gtk::Button, id: &str) {
        let id = id.to_owned();
        let motion = gtk::EventControllerMotion::new();
        let dock = self;
        motion.connect_enter(glib::clone!(
            #[weak]
            dock,
            #[weak]
            button,
            #[strong]
            id,
            move |_, _, _| dock.schedule_hover(&button, &id)
        ));
        motion.connect_leave(glib::clone!(
            #[weak]
            dock,
            move |_| dock.cancel_hover()
        ));
        button.add_controller(motion);
        let scroll = gtk::EventControllerScroll::new(
            gtk::EventControllerScrollFlags::VERTICAL | gtk::EventControllerScrollFlags::DISCRETE,
        );
        scroll.connect_scroll(glib::clone!(
            #[weak]
            dock,
            #[strong]
            id,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, _, dy| {
                // In an overflowing rail the wheel must still reach other tiles.
                let overflow = dock.scroll.hscrollbar_policy() == gtk::PolicyType::Automatic
                    || dock.scroll.vscrollbar_policy() == gtk::PolicyType::Automatic;
                if dy == 0. || overflow || dock.snapshot.borrow().3.get(&id).is_none_or(|s| s.0 < 2)
                {
                    return glib::Propagation::Proceed;
                }
                let action = if dy > 0. { "next" } else { "previous" };
                dock.cancel_hover();
                dock.send("Action", (&id, action).to_variant());
                glib::Propagation::Stop
            }
        ));
        button.add_controller(scroll);
        let files = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        files.connect_accept(glib::clone!(
            #[strong]
            id,
            move |_, drop| {
                drop.formats().contains_type(gdk::FileList::static_type())
                    && Dock::app(&id).is_some_and(|app| app.supports_files() || app.supports_uris())
            }
        ));
        files.connect_drop(glib::clone!(
            #[weak]
            dock,
            #[upgrade_or]
            false,
            move |_, value, _, _| {
                let Ok(list) = value.get::<gdk::FileList>() else {
                    return false;
                };
                let Some(app) = Dock::app(&id) else {
                    return false;
                };
                let files = list.files();
                if files.is_empty()
                    || !app.supports_uris()
                        && (!app.supports_files() || files.iter().any(|file| !file.is_native()))
                {
                    return false;
                }
                let uris: Vec<_> = files.iter().map(|file| file.uri()).collect();
                let refs: Vec<_> = uris.iter().map(|uri| uri.as_str()).collect();
                dock.open(&id, &app, false, &refs);
                true
            }
        ));
        button.add_controller(files);
    }

    fn launch(&self, id: &str, new_window: bool) {
        let Some(app) = Self::app(id) else {
            return;
        };
        self.open(id, &app, new_window, &[]);
    }

    fn open(&self, id: &str, app: &DesktopAppInfo, new_window: bool, uris: &[&str]) {
        if let Some(tile) = self.tiles.borrow().iter().find(|tile| tile.id == id) {
            tile.animate("launching");
        }
        let ctx = WidgetExt::display(&self.window).app_launch_context();
        if new_window
            && let Some(action) = app.list_actions().into_iter().find(|a| {
                a.eq_ignore_ascii_case("new-window") || a.eq_ignore_ascii_case("newwindow")
            })
        {
            app.launch_action(&action, Some(&ctx));
        } else {
            app.launch_uris_async(uris, Some(&ctx), gio::Cancellable::NONE, |result| {
                if let Err(e) = result {
                    eprintln!("Dock launch failed: {e}");
                }
            });
        }
    }

    fn hold(self: &Rc<Self>, enabled: bool) {
        self.cancel_hover();
        self.held.set(enabled);
        self.send("Hold", (enabled,).to_variant());
        // Closing an unchanged menu or cancelling a drag needs no icon reload.
        if !enabled && self.render_pending.get() {
            glib::idle_add_local_once(glib::clone!(
                #[weak(rename_to=dock)]
                self,
                move || {
                    if dock.render_pending.get() {
                        dock.render();
                    }
                }
            ));
        }
    }

    fn menu(self: &Rc<Self>, button: &gtk::Button, id: &str) {
        let Some(app) = Self::app(id) else {
            return;
        };
        let popover = gtk::Popover::new();
        popover.add_css_class("dock-menu");
        popover.set_parent(button);
        popover.set_position(match self.settings.string("dock-position").as_str() {
            "TOP" => gtk::PositionType::Bottom,
            "BOTTOM" => gtk::PositionType::Top,
            "RIGHT" => gtk::PositionType::Left,
            _ => gtk::PositionType::Right,
        });
        let content = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let title = gtk::Label::new(Some(&app.display_name()));
        title.add_css_class("title");
        title.set_xalign(0.);
        title.set_max_width_chars(28);
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        content.append(&title);
        let dock = self;
        let id = id.to_string();
        let pinned = self.pins().contains(&id);
        let pin_label = if pinned {
            "Unpin from Dock"
        } else {
            "Pin to Dock"
        };
        let pin_icon = if pinned {
            "list-remove-symbolic"
        } else {
            "view-pin-symbolic"
        };
        for (label, icon) in [
            ("New Window", "window-new-symbolic"),
            (pin_label, pin_icon),
            ("Quit", "window-close-symbolic"),
        ] {
            if label == "Quit" && !self.snapshot.borrow().0.contains(&id) {
                continue;
            }
            if label == "Quit" {
                content.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
            }
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            row.append(&gtk::Image::from_icon_name(icon));
            row.append(&gtk::Label::new(Some(label)));
            let item = gtk::Button::builder().child(&row).build();
            item.update_property(&[gtk::accessible::Property::Label(label)]);
            item.add_css_class("flat");
            item.set_sensitive(label != pin_label || self.shell.is_writable(PINS));
            item.connect_clicked(glib::clone!(
                #[weak]
                dock,
                #[weak]
                popover,
                #[strong]
                id,
                move |_| {
                    popover.popdown();
                    match label {
                        "New Window" => dock.launch(&id, true),
                        "Quit" => dock.send("Action", (&id, "quit").to_variant()),
                        _ => {
                            let mut pins = dock.pins();
                            if pinned {
                                pins.retain(|p| p != &id);
                            } else if !pins.contains(&id) {
                                pins.push(id.clone());
                            }
                            dock.save(pins, &id);
                        }
                    }
                }
            ));
            content.append(&item);
        }
        popover.set_child(Some(&content));
        popover.connect_closed(glib::clone!(
            #[weak]
            dock,
            move |menu| {
                menu.unparent();
                dock.hold(false);
            }
        ));
        self.hold(true);
        popover.popup();
    }

    fn rail_offset(&self, x: f64, y: f64) -> f64 {
        if self.rail.orientation() == gtk::Orientation::Vertical {
            y
        } else if self.rail.direction() == gtk::TextDirection::Rtl {
            self.rail.width() as f64 - x
        } else {
            x
        }
    }

    fn insertion(&self, offset: f64) -> usize {
        // Use the resting slots, never the translated artwork. Otherwise
        // a moving neighbor can cross the pointer and reverse its own move.
        let tiles = self.tiles.borrow();
        let Some(tile) = tiles.first() else { return 0 };
        let side = tile.image.pixel_size() + 2 * PAD;
        model::insertion(offset, side, self.pinned.get(), self.drag_pin.get())
    }

    fn highlight(&self, slot: Option<usize>) {
        if self.drop_mark.replace(slot) == slot {
            return;
        }
        let tiles = self.tiles.borrow();
        let from = self.drag_pin.get();
        let vertical = self.rail.orientation() == gtk::Orientation::Vertical;
        let rtl = !vertical && self.rail.direction() == gtk::TextDirection::Rtl;
        for (i, tile) in tiles.iter().enumerate() {
            for class in ["earlier", "later", "nudge-back", "nudge-forward"] {
                tile.slot.remove_css_class(class);
            }
            for class in ["before-y", "after-y", "before-x", "after-x"] {
                tile.button.remove_css_class(class);
            }
            let Some(to) = slot else { continue };
            if let Some(from) = from {
                if (from + 1..to).contains(&i) {
                    tile.slot
                        .add_css_class(if rtl { "later" } else { "earlier" });
                } else if (to..from).contains(&i) {
                    tile.slot
                        .add_css_class(if rtl { "earlier" } else { "later" });
                }
            } else {
                // A new pin needs an insertion cue without resizing the
                // window or shifting the edge underneath the pointer.
                if i == to || i + 1 == to {
                    tile.slot.add_css_class(if (i == to) != rtl {
                        "nudge-forward"
                    } else {
                        "nudge-back"
                    });
                }
                let before = to < self.pinned.get() || to == 0;
                let marker = if before { to } else { to - 1 };
                if i == marker {
                    tile.button.add_css_class(match (before != rtl, vertical) {
                        (true, true) => "before-y",
                        (true, false) => "before-x",
                        (false, true) => "after-y",
                        (false, false) => "after-x",
                    });
                }
            }
        }
    }

    fn install_drop(self: &Rc<Self>) {
        let target = gtk::DropTarget::new(String::static_type(), gdk::DragAction::COPY);
        // File managers may offer both files and text. Never interpret
        // a file drop as an application ID, even over an unsupported tile.
        target.connect_accept(|_, drop| {
            let formats = drop.formats();
            !formats.contains_type(gdk::FileList::static_type())
                && formats.contains_type(String::static_type())
        });
        let dock = self;
        target.connect_motion(glib::clone!(
            #[weak]
            dock,
            #[upgrade_or]
            gdk::DragAction::empty(),
            move |_, x, y| {
                if !dock.shell.is_writable(PINS) {
                    return gdk::DragAction::empty();
                }
                dock.rail.remove_css_class("committed");
                let offset = dock.rail_offset(x, y);
                dock.highlight(Some(dock.insertion(offset)));
                gdk::DragAction::COPY
            }
        ));
        target.connect_leave(glib::clone!(
            #[weak]
            dock,
            move |_| {
                // Wayland can deliver leave before the data arrives. The
                // source ends the preview on either release or cancellation.
                if dock.drag_pin.get().is_none() {
                    dock.highlight(None);
                }
            }
        ));
        target.connect_drop(glib::clone!(
            #[weak]
            dock,
            #[upgrade_or]
            false,
            move |_, value, x, y| {
                dock.rail.add_css_class("committed");
                if dock.drag_pin.get().is_none() {
                    dock.highlight(None);
                }
                let Ok(id) = value.get::<String>() else {
                    return false;
                };
                if Self::app(&id).is_none() {
                    return false;
                }
                let mut pins = dock.pins();
                let slot = dock.insertion(dock.rail_offset(x, y));
                {
                    let tiles = dock.tiles.borrow();
                    let before = tiles[..dock.pinned.get()].get(slot).map(|t| t.id.as_str());
                    model::pin(&mut pins, &id, before);
                }
                dock.save(pins, &id)
            }
        ));
        self.rail.add_controller(target);
    }
}

impl Tile {
    fn animate(&self, class: &'static str) {
        if self.button.has_css_class(class) {
            return;
        }
        self.button.add_css_class(class);
        let button = self.button.downgrade();
        glib::timeout_add_local_once(std::time::Duration::from_millis(500), move || {
            if let Some(button) = button.upgrade() {
                button.remove_css_class(class);
            }
        });
    }

    fn update(
        &self,
        app: &DesktopAppInfo,
        size: i32,
        position: &str,
        running: bool,
        focused: bool,
        pinned: bool,
    ) {
        let title = app.display_name();
        self.button
            .update_property(&[gtk::accessible::Property::Label(&title)]);
        self.indicators.title.replace(title);
        if pinned {
            self.button.add_css_class("pinned");
        } else {
            self.button.remove_css_class("pinned");
        }
        if size < 28 {
            self.button.add_css_class("compact");
        } else {
            self.button.remove_css_class("compact");
        }
        self.button.set_size_request(size + 2 * PAD, size + 2 * PAD);
        self.image.set_pixel_size(size);
        if let Some(icon) = app.icon() {
            let theme = gtk::IconTheme::for_display(&self.image.display());
            let icon = app_icon::resolve(icon, &self.id, &theme);
            self.image.set_from_gicon(&icon);
        } else {
            self.image.set_icon_name(Some("application-x-executable"));
        }
        if running {
            self.button.add_css_class("running");
        } else {
            self.button.remove_css_class("running");
        }
        self.set_focus(focused);
        use gtk::Align::{Center, End, Start};
        let (x, y) = match position {
            "RIGHT" => (End, Center),
            "TOP" => (Center, Start),
            "BOTTOM" => (Center, End),
            _ => (Start, Center),
        };
        self.indicators.indicator.set_halign(x);
        self.indicators.indicator.set_valign(y);
    }

    fn set_focus(&self, focused: bool) {
        if focused {
            self.button.add_css_class("focused");
        } else {
            self.button.remove_css_class("focused");
        }
    }
}
