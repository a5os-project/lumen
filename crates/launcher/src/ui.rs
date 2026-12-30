pub mod ask;
mod context;
mod home;
mod session;
pub mod web;

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use gtk::{gdk, gio, glib, prelude::*};
use lumen_search::{Match, Window, WindowIndex};

use crate::{
    APP_ID, Catalog,
    actions::{Action, Power},
    calculate, chrome,
    clips::{self, Clips},
    files,
    menu::{Page, Target},
    rows::{self, Row},
    start::{self, View},
};

// Match the row and vertical padding in style.css.
const WIDTH: i32 = 388;
const PAGE: i32 = 6;
const ROW_HEIGHT: i32 = 50;
const LIST_PADDING: i32 = 18;

// One immutable snapshot per Super press. Nothing queries the shell while typing.
type Snapshot = Vec<(String, String, String, String, u32)>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Intent {
    Open,
    NewWindow,
}

// One query can arrive while the initial catalog is still being built.
// Never carry its navigation or submission over to a different query.
#[derive(Clone, Copy, Default)]
struct PendingSelection {
    position: u32,
    alternate: bool,
    enter: Option<Intent>,
    forwarded: bool,
    invalidated: bool,
}

fn action<T: glib::variant::FromVariant + 'static>(
    app: &gtk::Application,
    name: &str,
    handler: impl Fn(T) + 'static,
) {
    let action = gio::SimpleAction::new(name, Some(&T::static_variant_type()));
    action.connect_activate(move |_, param| {
        if let Some(value) = param.and_then(glib::Variant::get::<T>) {
            handler(value);
        }
    });
    app.add_action(&action);
}

pub fn run() -> glib::ExitCode {
    let app = gtk::Application::builder().application_id(APP_ID).build();
    app.connect_startup(|app| {
        crate::renderer::configure();
        let launcher = Launcher::new(app);
        // Keep older Shell actions working across an upgrade.
        let legacy = launcher.clone();
        action(app, "toggle", move |deadline| {
            legacy.toggle(deadline, vec![])
        });
        for name in ["toggle-windows", "toggle-start"] {
            let current = launcher.clone();
            action(app, name, move |(deadline, snapshot)| {
                current.toggle(deadline, snapshot)
            });
        }
        for (name, intent) in [
            ("prefill", Intent::Open),
            ("prefill-new", Intent::NewWindow),
        ] {
            let launcher = launcher.clone();
            action(app, name, move |(deadline, text, submit)| {
                launcher.prefill(deadline, text, submit, intent, vec![]);
            });
        }
        let current = launcher.clone();
        action(
            app,
            "prefill-nav",
            move |(deadline, text, submit, new, moves)| {
                let intent = if new { Intent::NewWindow } else { Intent::Open };
                current.prefill(deadline, text, submit, intent, moves);
            },
        );
        let current = launcher.clone();
        action(app, "cancel-start", move |deadline| {
            if current.session.opening.get() == Some(deadline) {
                current.dismiss();
            }
        });
        let quit = gio::SimpleAction::new("quit", None);
        quit.connect_activate(glib::clone!(
            #[weak]
            app,
            move |_, _| app.quit()
        ));
        app.add_action(&quit);
        app.set_accels_for_action("app.quit", &["<Control>q"]);
        let current = launcher.clone();
        app.connect_shutdown(move |_| current.ask.stop());
        app.connect_activate(move |_| launcher.present());
    });
    app.run()
}

struct Launcher {
    window: gtk::ApplicationWindow,
    entry: gtk::Entry,
    view: Cell<View>,
    parent: Cell<Page>,
    icon: gtk::Image,
    back: gtk::Button,
    scroller: gtk::ScrolledWindow,
    results: gio::ListStore,
    remaining: RefCell<std::vec::IntoIter<Match>>,
    selection: gtk::SingleSelection,
    home: home::Home,
    empty: gtk::Label,
    details: gtk::Label,
    ask: ask::Ask,
    web: web::Web,
    error: gtk::Label,
    message: gtk::ScrolledWindow,
    popup: RefCell<Option<gtk::Popover>>,
    shortcuts: gtk::Box,
    position: gtk::Label,
    primary: gtk::Label,
    secondary: gtk::Label,
    alternate: Cell<bool>,
    reviewing: Cell<bool>,
    catalog_results: Cell<bool>,
    clips: RefCell<Clips>,
    pending: RefCell<Option<glib::JoinHandle<()>>>,
    catalog: RefCell<Option<Catalog>>,
    loading: Cell<bool>,
    reload: Cell<bool>,
    waiting: Cell<Option<PendingSelection>>,
    windows: RefCell<WindowIndex>,
    switching: RefCell<Option<gio::Cancellable>>,
    monitor: gio::AppInfoMonitor,
    request: Cell<Option<i64>>,
    session: session::Session,
    early_moves: RefCell<Vec<i32>>,
    early_enter: Cell<Option<Intent>>,
    focused_at: Cell<i64>,
    dragging: Rc<Cell<bool>>,
    initial_times: RefCell<Vec<u32>>,
    deferred: RefCell<Option<glib::SourceId>>,
    idle_exit: Cell<Option<glib::SourceId>>,
}

impl Launcher {
    fn new(app: &gtk::Application) -> Rc<Self> {
        // Start GIO discovery while GTK constructs and maps the search bar.
        let monitor = gio::AppInfoMonitor::get();
        let initial = gio::spawn_blocking(Catalog::load);
        // Icon refresh runs independently of the first search and catalog reloads.
        drop(gio::spawn_blocking(lumen_webapps::refresh_icons));
        let home = View::Menu(Page::Home);
        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title("App and Window Search")
            .resizable(false)
            .default_width(WIDTH)
            .hide_on_close(true)
            .build();
        chrome::style(&window);

        let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
        window.set_child(Some(&body));
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 16);
        header.add_css_class("query");
        let icon = gtk::Image::from_icon_name("system-search-symbolic");
        icon.set_pixel_size(20);
        header.append(&icon);
        let back = gtk::Button::builder()
            .icon_name("go-previous-symbolic")
            .tooltip_text("Back to Start")
            .focus_on_click(false)
            .visible(false)
            .build();
        back.add_css_class("flat");
        back.update_property(&[gtk::accessible::Property::Label("Back to Start")]);
        header.append(&back);
        let entry = gtk::Entry::builder()
            .placeholder_text(home.placeholder())
            .hexpand(true)
            .has_frame(false)
            .max_length(ask::LIMIT as i32)
            .build();
        entry.set_enable_undo(false);
        entry.update_property(&[gtk::accessible::Property::Label(
            "Search apps, windows, files and actions",
        )]);
        header.append(&entry);
        entry.set_secondary_icon_tooltip_text(Some("Clear search"));
        body.append(&header);
        let controls = home::Home::new();
        header.append(&controls.section);

        let results = gio::ListStore::new::<glib::BoxedAnyObject>();
        let selection = gtk::SingleSelection::new(Some(results.clone()));
        selection.set_autoselect(false);
        selection.set_can_unselect(true);
        let dragging = Rc::new(Cell::new(false));
        let scroller = gtk::ScrolledWindow::builder()
            .focusable(false)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .min_content_height(ROW_HEIGHT + LIST_PADDING)
            .max_content_height(PAGE * ROW_HEIGHT + LIST_PADDING)
            .build();
        let panel = gtk::Box::new(gtk::Orientation::Vertical, 0);
        panel.add_css_class("results");
        let ask = ask::Ask::new();
        panel.append(&ask.head.area);
        let web = web::Web::new();
        panel.append(&web.head.area);
        panel.append(&scroller);
        let empty = gtk::Label::new(None);
        empty.add_css_class("empty");
        empty.set_wrap(true);
        empty.set_justify(gtk::Justification::Center);
        empty.set_max_width_chars(24);
        empty.set_height_request(ROW_HEIGHT + LIST_PADDING);
        panel.append(&empty);
        panel.append(&ask.foot.area);
        body.append(&panel);

        let details = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .lines(2)
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .max_width_chars(32)
            .margin_start(16)
            .margin_end(16)
            .margin_bottom(8)
            .visible(false)
            .build();
        details.add_css_class("hint");
        body.append(&details);

        let shortcuts = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        shortcuts.add_css_class("shortcuts");
        let position = gtk::Label::builder()
            .hexpand(true)
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        position.add_css_class("hint");
        shortcuts.append(&position);
        let shortcut = |key| {
            let group = gtk::Box::new(gtk::Orientation::Horizontal, 7);
            let key = gtk::Label::new(Some(key));
            key.add_css_class("keycap");
            let action = gtk::Label::builder()
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build();
            group.append(&key);
            group.append(&action);
            shortcuts.append(&group);
            action
        };
        let primary = shortcut("Enter");
        let secondary = shortcut("Tab");
        shortcuts.set_visible(false);
        body.append(&shortcuts);

        let error = gtk::Label::new(None);
        error.add_css_class("error");
        error.set_wrap(true);
        error.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        error.set_max_width_chars(64);
        error.set_justify(gtk::Justification::Center);
        error.set_visible(false);
        // A long command must never push the consent controls off screen.
        let message = gtk::ScrolledWindow::builder()
            .child(&error)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(180)
            .build();
        error
            .bind_property("visible", &message, "visible")
            .sync_create()
            .build();
        body.append(&message);
        let this = Rc::new(Self {
            window,
            entry,
            view: Cell::new(home),
            parent: Cell::new(Page::Home),
            icon,
            back,
            scroller,
            results,
            remaining: RefCell::default(),
            selection,
            home: controls,
            ask,
            web,
            error,
            message,
            popup: RefCell::default(),
            shortcuts,
            position,
            primary,
            secondary,
            alternate: Cell::new(false),
            reviewing: Cell::new(false),
            catalog_results: Cell::new(false),
            clips: RefCell::default(),
            pending: RefCell::default(),
            empty,
            details,
            monitor,
            request: Cell::new(None),
            session: session::Session::default(),
            early_moves: RefCell::default(),
            early_enter: Cell::new(None),
            focused_at: Cell::new(0),
            dragging,
            initial_times: RefCell::default(),
            deferred: RefCell::new(None),
            idle_exit: Cell::new(None),
            catalog: RefCell::default(),
            loading: Cell::new(false),
            reload: Cell::new(false),
            waiting: Cell::new(None),
            windows: RefCell::default(),
            switching: RefCell::default(),
        });
        this.wire();
        this.load_catalog(Some(initial));
        this.search(None);
        // Also cover service activation with no valid request (e.g. a timeout).
        this.update_idle_exit();
        WidgetExt::realize(&this.window);
        this
    }

    // Keep rapid relaunches warm. Never discard saved snippets or take
    // copied text away from a user while Lumen still owns the clipboard.
    fn update_idle_exit(self: &Rc<Self>) {
        if let Some(id) = self.idle_exit.take() {
            id.remove();
        }
        if self.window.is_visible() || !self.clips.borrow().is_empty() || self.ask.running() {
            return;
        }
        let weak = Rc::downgrade(self);
        self.idle_exit
            .set(Some(glib::timeout_add_seconds_local_once(120, move || {
                if let Some(this) = weak.upgrade() {
                    this.idle_exit.take();
                    if !this.entry.clipboard().is_local()
                        && let Some(app) = this.window.application()
                    {
                        app.quit();
                    }
                }
            })));
    }

    fn wire(self: &Rc<Self>) {
        let this = self;
        this.wire_context();
        this.wire_home();
        this.scroller
            .vadjustment()
            .connect_value_changed(glib::clone!(
                #[weak]
                this,
                move |adjustment| {
                    if adjustment.value() > 0.0
                        && adjustment.value() + adjustment.page_size() + ROW_HEIGHT as f64
                            >= adjustment.upper()
                    {
                        this.expand_results(this.results.n_items());
                    }
                }
            ));
        let owned = Cell::new(false);
        this.entry.clipboard().connect_changed(glib::clone!(
            #[weak]
            this,
            move |clipboard| {
                // Rearm after a client replaces our result, even if the
                // one-shot timer already fired. Never read the clipboard.
                if owned.replace(clipboard.is_local()) && !clipboard.is_local() {
                    this.update_idle_exit();
                }
            }
        ));
        this.window.connect_visible_notify(glib::clone!(
            #[weak]
            this,
            move |_| {
                this.watch_session();
                this.update_idle_exit();
            }
        ));
        this.selection.connect_selected_item_notify(glib::clone!(
            #[weak]
            this,
            move |_| this.update_shortcuts(false)
        ));
        this.entry.connect_changed(glib::clone!(
            #[weak]
            this,
            move |_| this.search(None)
        ));
        this.entry.connect_activate(glib::clone!(
            #[weak]
            this,
            move |_| this.enter(Intent::Open)
        ));
        this.back.connect_clicked(glib::clone!(
            #[weak]
            this,
            move |_| this.go_back()
        ));
        this.entry.connect_icon_release(glib::clone!(
            #[weak]
            this,
            move |_, _| this.escape()
        ));
        this.window.connect_is_active_notify(glib::clone!(
            #[weak]
            this,
            move |window| {
                if window.is_active() {
                    this.focused_at.set(glib::monotonic_time());
                // Native drags and popovers can temporarily transfer keyboard
                // focus. Keep their source surface alive while GTK owns the grab.
                } else if window.is_visible()
                    && !this.dragging.get()
                    && this.popup.borrow().is_none()
                    && !this.home.letters_open()
                {
                    this.dismiss();
                }
            }
        ));
        this.window.connect_close_request(glib::clone!(
            #[weak]
            this,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_| {
                this.dismiss();
                glib::Propagation::Stop
            }
        ));
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            this,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |controller, key, _, state| {
                if this.popup.borrow().is_some() {
                    return glib::Propagation::Proceed;
                }
                if let Some(result) = this.web_key(controller, key, state) {
                    return result;
                }
                if !(this.request.get().is_some()
                    && matches!(
                        key,
                        gdk::Key::Down | gdk::Key::Up | gdk::Key::Page_Up | gdk::Key::Page_Down
                    ))
                    && let Some(result) = this.browse_key(key, state)
                {
                    return result;
                }
                if key == gdk::Key::Menu
                    || key == gdk::Key::F10 && state.contains(gdk::ModifierType::SHIFT_MASK)
                {
                    this.open_context(this.selection.selected(), None);
                    return glib::Propagation::Stop;
                }
                if matches!(
                    key,
                    gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::ISO_Enter
                ) && this.ask.enter_down.replace(true)
                    && (this.ask.active() || this.view.get() == View::WebApps)
                {
                    return glib::Propagation::Stop;
                }
                if this.ask.active()
                    && matches!(key, gdk::Key::Page_Up | gdk::Key::Page_Down)
                    && this.ask_page_text(if key == gdk::Key::Page_Up { -1.0 } else { 1.0 })
                {
                    return glib::Propagation::Stop;
                }
                if this.reviewing.get() && matches!(key, gdk::Key::Page_Up | gdk::Key::Page_Down) {
                    let scroll = this.message.vadjustment();
                    let direction = if key == gdk::Key::Page_Up { -1.0 } else { 1.0 };
                    scroll.set_value(scroll.value() + direction * scroll.page_increment());
                    return glib::Propagation::Stop;
                }
                if this.request.get().is_some()
                    && (key.to_unicode().is_some_and(|c| !c.is_control())
                        || matches!(key, gdk::Key::BackSpace | gdk::Key::Delete))
                {
                    // Track edit keys, not delayed text commits for older keys.
                    this.early_moves.borrow_mut().clear();
                }
                if glib::monotonic_time() - this.focused_at.get() < 60_000
                    && this.insert_late_key(controller.current_event_time(), key, state)
                {
                    return glib::Propagation::Stop;
                }
                match key {
                    gdk::Key::Escape => this.escape(),
                    gdk::Key::BackSpace | gdk::Key::Left
                        if this.entry.text_length() == 0 && this.view.get().nested() =>
                    {
                        this.escape()
                    }
                    gdk::Key::Right if this.entry.text_length() == 0 => {
                        if let Some(item) = this
                            .selection
                            .selected_item()
                            .and_downcast::<glib::BoxedAnyObject>()
                            && let Row::Menu(entry) = &*item.borrow::<Row>()
                        {
                            this.open_section(&entry.target);
                        }
                    }
                    gdk::Key::Tab | gdk::Key::ISO_Left_Tab => this.navigate(0),
                    gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::ISO_Enter
                        if state.contains(gdk::ModifierType::SHIFT_MASK) =>
                    {
                        this.enter(Intent::NewWindow);
                    }
                    gdk::Key::Down | gdk::Key::Up | gdk::Key::Page_Up | gdk::Key::Page_Down => {
                        let step = match key {
                            gdk::Key::Down => 1,
                            gdk::Key::Up => -1,
                            gdk::Key::Page_Down => PAGE,
                            _ => -PAGE,
                        };
                        this.navigate(step);
                    }
                    _ => return glib::Propagation::Proceed,
                }
                glib::Propagation::Stop
            }
        ));
        keys.connect_key_released(glib::clone!(
            #[weak]
            this,
            move |_, key, _, _| {
                if matches!(
                    key,
                    gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::ISO_Enter
                ) {
                    this.ask.enter_down.set(false);
                }
            }
        ));
        this.window.add_controller(keys);

        this.monitor.connect_changed(glib::clone!(
            #[weak]
            this,
            move |_| {
                if let Some(mut pending) = this.waiting.get()
                    && (pending.position != 0 || pending.alternate)
                {
                    // A scan invalidated before it finished cannot prove
                    // that the selected position still means the same app.
                    pending.invalidated = true;
                    this.waiting.set(Some(pending));
                }
                this.load_catalog(None);
            }
        ));
    }

    // Only one scan at a time. Coalesce package installs and discard a scan
    // invalidated by a later notification before it can replace the catalog.
    fn load_catalog(self: &Rc<Self>, initial: Option<gio::JoinHandle<Catalog>>) {
        if self.loading.replace(true) {
            self.reload.set(true);
            return;
        }
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let task = if let Some(task) = initial {
                task
            } else {
                glib::timeout_future(Duration::from_millis(120)).await;
                let Some(this) = weak.upgrade() else { return };
                this.reload.set(false);
                gio::spawn_blocking(Catalog::load)
            };
            let result = task.await;
            let Some(this) = weak.upgrade() else { return };
            this.loading.set(false);
            if this.reload.take() {
                this.load_catalog(None);
                return;
            }
            let Ok(catalog) = result else {
                this.waiting.take();
                if this.catalog_results.get() {
                    this.error("Could not load applications.");
                }
                return;
            };
            this.install_catalog(catalog);
        });
    }

    fn install_catalog(self: &Rc<Self>, catalog: Catalog) {
        self.home.letters.set_popover(gtk::Popover::NONE);
        self.remaining.take();
        self.catalog.replace(Some(catalog));
        if !self.catalog_results.get() {
            return;
        }
        let selected = self
            .selection
            .selected_item()
            .and_downcast::<glib::BoxedAnyObject>();
        let waiting = self.waiting.take();
        // Unselected rows can still reference the old catalog.
        if selected.is_none() {
            self.results.remove_all();
        }
        self.search(selected.as_ref());
        if let Some(pending) = waiting {
            if self.selection.selected() == gtk::INVALID_LIST_POSITION {
                return;
            }
            if pending.position != 0 {
                self.select(pending.position.min(self.total().saturating_sub(1)));
            }
            if pending.alternate {
                self.update_shortcuts(true);
            }
            if let Some(intent) = pending.enter
                && !pending.invalidated
                && pending.position < self.total()
                && (!pending.alternate || self.alternate.get())
            {
                self.submit_ready(intent, pending.forwarded);
            }
        }
    }

    fn total(&self) -> u32 {
        self.results.n_items() + self.remaining.borrow().len() as u32
    }

    fn expand_results(&self, pos: u32) {
        let mut remaining = self.remaining.borrow_mut();
        if remaining.len() == 0 {
            return;
        }
        let catalog = self.catalog.borrow();
        let catalog = catalog.as_ref().unwrap();
        let windows = self.windows.borrow();
        // Keep scroll work local to a couple of pages. A direct jump can
        // still materialize the requested position in this event.
        let count = pos.saturating_sub(self.results.n_items()) + 2 * PAGE as u32;
        let items: Vec<_> = remaining
            .by_ref()
            .take(count as usize)
            .map(|hit| glib::BoxedAnyObject::new(Row::new(hit, catalog, &windows)))
            .collect();
        drop(remaining);
        self.results.extend_from_slice(&items);
    }

    fn select(&self, pos: u32) {
        if pos >= self.results.n_items() {
            self.expand_results(pos);
        }
        if pos < self.selection.n_items() {
            self.selection.set_selected(pos);
            self.scroll(pos);
        }
    }

    fn scroll(&self, pos: u32) {
        if let Some(view) = self.scroller.child() {
            if let Some(grid) = view.downcast_ref::<gtk::GridView>() {
                grid.scroll_to(pos, gtk::ListScrollFlags::NONE, None);
            } else if let Some(list) = view.downcast_ref::<gtk::ListView>() {
                list.scroll_to(pos, gtk::ListScrollFlags::NONE, None);
            }
        }
    }

    fn update_shortcuts(&self, alternate: bool) {
        let was_alternate = self.alternate.replace(false);
        self.details.set_visible(false);
        let Some(item) = self
            .selection
            .selected_item()
            .and_downcast::<glib::BoxedAnyObject>()
        else {
            self.shortcuts.set_visible(false);
            self.describe_selection(None);
            return;
        };
        let row = item.borrow::<Row>();
        if let Row::Action(Action::File(file)) = &*row {
            let path = file.path();
            self.details.set_text(&path);
            self.details.set_tooltip_text(Some(&path));
            self.details.set_visible(true);
        }
        let Some((primary, secondary)) = row.shortcuts(self.reviewing.get()) else {
            self.describe_selection(Some(&row));
            self.shortcuts.set_visible(false);
            return;
        };
        let total = self.total();
        let mut position = if total > 1 {
            format!("{} of {total}", self.selection.selected() + 1)
        } else {
            String::new()
        };
        if let Row::Window(window, _) = &*row
            && window.workspace != 0
            && self.entry.text().trim() == "@"
        {
            if !position.is_empty() {
                position.push_str("  ·  ");
            }
            let n = window.workspace;
            position.push_str(&format!("@{n}"));
            self.position
                .set_tooltip_text(Some(&format!("Type @{n} to show workspace {n}")));
        } else if self.position.has_tooltip() {
            self.position.set_tooltip_text(None);
        }
        self.position.set_text(&position);
        self.secondary
            .parent()
            .unwrap()
            .set_visible(secondary.is_some());
        if let Some(secondary) = secondary {
            self.alternate.set(alternate);
            let (active, other) = if alternate {
                (secondary, primary)
            } else {
                (primary, secondary)
            };
            self.primary.set_text(active);
            self.secondary.set_text(other);
            // Tab changes the action without moving accessible focus. Let
            // the list announce normal navigation, just speak this change.
            if was_alternate != alternate
                && self
                    .entry
                    .state_flags()
                    .contains(gtk::StateFlags::FOCUS_WITHIN)
            {
                self.scroller.announce(
                    &format!("Enter to {active}"),
                    gtk::AccessibleAnnouncementPriority::Medium,
                );
            }
        } else {
            self.primary.set_text(primary);
        }
        self.shortcuts.set_visible(true);
        self.describe_selection(Some(&row));
    }

    fn search(self: &Rc<Self>, preserve: Option<&glib::BoxedAnyObject>) {
        if let Some(task) = self.pending.take() {
            task.abort();
        }
        self.waiting.take();
        self.remaining.take();
        self.catalog_results.set(false);
        self.reviewing.set(false);
        let input = self.entry.text();
        let query = input.trim();
        self.error.set_visible(false);
        let view = self.view.get();
        if query.starts_with('?') && view == View::Menu(Page::Home) && self.ask_compose() {
            return;
        }
        self.ask_leave();
        if matches!(view, View::Menu(Page::Home | Page::System))
            && let Some(power) = Power::from_query(query)
            && !self.session.allowed(power)
        {
            self.show(vec![], "This session action is unavailable.", None);
            return;
        }
        if matches!(view, View::Recent | View::Frequent) {
            self.history(view, query, preserve);
            return;
        }
        if view == View::WebApps {
            self.web_typed();
            return;
        }
        // Apps still accepts an application name immediately, without
        // requiring a second Enter to reach the alphabetical list.
        if matches!(view, View::AllApps | View::Pinned)
            || (view == View::Menu(Page::Apps) && !query.is_empty())
        {
            self.search_catalog(query, preserve);
            return;
        }
        if let View::Menu(page) = view
            && !view.search_input(query)
        {
            let rows = start::matches(page, query)
                .into_iter()
                .filter(|item| self.session.allows(item) && self.home.available(&item.target))
                .map(Row::Menu)
                .collect();
            self.show(rows, "No matching actions", preserve);
            return;
        }
        if let Some(term) = query.strip_prefix('/') {
            self.search_files(term.trim());
            return;
        }
        if let Some(text) = query.strip_prefix('>') {
            let text = text.trim();
            if text.is_empty() {
                self.show(vec![], "Type a command to review in Terminal", None);
            } else if input.chars().count() >= 256
                || text.chars().any(|c| {
                    c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
                })
            {
                self.show(
                    vec![],
                    "Use a single line of fewer than 256 characters",
                    None,
                );
            } else {
                self.show(vec![Row::Action(Action::Terminal(text.into()))], "", None);
            }
            return;
        }
        // An ordinary app name like “Clip Studio” must never expose or copy
        // snippets. Only the explicit prefix enters this local, private mode.
        if query
            .get(..5)
            .is_some_and(|s| s.eq_ignore_ascii_case("clip:"))
        {
            let rows = self
                .clips
                .borrow()
                .results(&query[5..])
                .into_iter()
                .map(Row::Action)
                .collect();
            self.show(rows, "No matching saved text", None);
            return;
        }
        if let Some(answer) = calculate::evaluate(query) {
            match answer {
                Ok(answer) => self.show(vec![Row::Action(Action::Copy(answer))], "", None),
                Err(message) => self.show(vec![], message, None),
            }
            return;
        }
        self.search_catalog(query, preserve);
    }

    fn search_catalog(self: &Rc<Self>, query: &str, preserve: Option<&glib::BoxedAnyObject>) {
        self.catalog_results.set(true);
        let catalog = self.catalog.borrow();
        let Some(catalog) = catalog.as_ref() else {
            if !self.loading.get() {
                self.load_catalog(None);
            }
            self.waiting.set(Some(PendingSelection::default()));
            self.show(vec![], "Loading applications…", None);
            return;
        };
        let windows = self.windows.borrow();
        let view = self.view.get();
        let apps_only = view != View::Menu(Page::Home);
        let mut hits = match view {
            View::Pinned => {
                let term = lumen_search::normalize(query);
                self.pins(catalog)
                    .into_iter()
                    .filter(|&i| {
                        term.is_empty()
                            || lumen_search::normalize(&catalog.apps[i].name).contains(&term)
                    })
                    .map(Match::App)
                    .collect()
            }
            View::AllApps | View::Menu(Page::Apps) => catalog
                .index
                .search(query)
                .into_iter()
                .map(|hit| Match::App(hit.index))
                .collect(),
            _ => catalog.index.search_all(query, &windows),
        }
        .into_iter();
        // GTK binds far more rows than fit on screen. Keep the ranking as
        // indices until scrolling or keyboard navigation needs more. One
        // extra row lets the scroller accept input even on a full page.
        let initial = preserve
            .and_then(|selected| {
                let selected = selected.borrow::<Row>();
                hits.as_slice()
                    .iter()
                    .position(|hit| match (hit, &*selected) {
                        (Match::App(i), Row::App(_, app)) => catalog.apps[*i].id == app.id,
                        (Match::Window { index, .. }, Row::Window(window, _)) => {
                            windows.entries()[*index].id == window.id
                        }
                        _ => false,
                    })
            })
            .map_or(0, |i| i + 1)
            .max(if apps_only && query.is_empty() {
                24
            } else {
                PAGE as usize + 1
            });
        let mut rows = Vec::new();
        let mut commands = match view {
            View::Menu(Page::Home) if !query.starts_with('@') => start::matches(Page::Home, query),
            View::Menu(Page::Apps) => start::matches(Page::Apps, query),
            _ => vec![],
        };
        // A running or installed application has a richer result (switch,
        // new window and pinning) than a duplicate menu launch command.
        commands.retain(|entry| {
            if !self.home.available(&entry.target) || !self.session.allows(entry) {
                return false;
            }
            let Target::Command(command) = &entry.target else {
                return true;
            };
            let Some(id) = command.desktop_id() else {
                return true;
            };
            !hits.as_slice().iter().any(|hit| match *hit {
                Match::App(i) => catalog.apps[i].id == id,
                Match::Window { index, .. } => windows.entries()[index].desktop_id == id,
            })
        });
        let exact_app = hits.as_slice().first().is_some_and(|hit| {
            let name = match *hit {
                Match::App(i) => &catalog.apps[i].name,
                Match::Window { index, .. } => &windows.entries()[index].app_name,
            };
            lumen_search::normalize(name) == lumen_search::normalize(query)
        });
        if !apps_only && query.eq_ignore_ascii_case("clip") {
            rows.push(Row::Action(Action::BrowseClips));
        } else if commands
            .first()
            .is_some_and(|entry| start::before_catalog(entry, query, exact_app))
        {
            rows.push(Row::Menu(commands.remove(0)));
        }
        // Keep matching actions discoverable even with hundreds of app hits.
        // Use the same order during a catalog refresh and during typing.
        let mut page = hits
            .by_ref()
            .take(initial)
            .map(|hit| Row::new(hit, catalog, &windows));
        if !commands.is_empty() {
            rows.extend(page.by_ref().take(3));
            rows.extend(commands.into_iter().map(Row::Menu));
        }
        rows.extend(page);
        self.remaining.replace(hits);
        let empty = if view == View::Pinned {
            if query.is_empty() {
                "No pinned apps. Pin apps from All Apps."
            } else {
                "No matching pinned apps"
            }
        } else if apps_only {
            "No matching apps"
        } else if query.trim_start().starts_with('@') {
            "No matching windows"
        } else if catalog.apps.is_empty() && windows.entries().is_empty() {
            "No applications available"
        } else {
            "No matching apps or windows"
        };
        if rows.is_empty() && view != View::Pinned && !query.is_empty() && !query.starts_with('@') {
            if !apps_only {
                rows.push(Row::Action(Action::FindFiles(query.to_owned())));
            }
            rows.push(Row::Action(Action::SearchSoftware(query.to_owned())));
            if !apps_only && let Some(line) = self.ask_offer(query) {
                rows.push(Row::Ask(line));
            }
        }
        self.show(rows, empty, preserve);
    }

    fn show(self: &Rc<Self>, rows: Vec<Row>, empty: &str, preserve: Option<&glib::BoxedAnyObject>) {
        self.close_context();
        // Keep partial matches discoverable, but never let Enter on e.g.
        // "rest" or "down" end a session without selecting the row first.
        let partial_power = if let Some(Row::Menu(entry)) = rows.first()
            && let Target::Action(Action::Power(power)) = entry.target
        {
            power.immediate()
                && !(power == Power::LockScreen && self.entry.text_length() == 0)
                && !entry.exact(self.entry.text().trim())
        } else {
            false
        };
        // Broader searches are always opt-in. In particular an early Enter
        // on a miss must not send a local query to Software.
        let fallback = matches!(
            rows.first(),
            Some(Row::Action(
                Action::FindFiles(_) | Action::SearchSoftware(_) | Action::SearchAll(_)
            ))
        );
        let menu = matches!(rows.first(), Some(Row::Menu(_))) && !self.catalog_results.get();
        self.browse_controls();
        let home = self.at_home();
        let extra = if matches!(rows.first(), Some(Row::Action(Action::File(_)))) {
            164
        } else {
            114
        };
        let available = (self.home.height.get() - extra).max(ROW_HEIGHT + LIST_PADDING);
        let max_height = if home {
            self.home.list_height()
        } else if menu {
            available.min(480)
        } else if matches!(rows.last(), Some(Row::Action(Action::SearchAll(_)))) {
            available.min((PAGE + 1) * ROW_HEIGHT + LIST_PADDING)
        } else {
            available.min(PAGE * ROW_HEIGHT + LIST_PADDING)
        };
        self.scroller.set_max_content_height(max_height);
        let alternate = self.alternate.get();
        let selected = preserve.and_then(|old| {
            rows.iter()
                .position(|row| row.same_target(&old.borrow::<Row>()))
        });
        // Longer queries often keep the leading results unchanged. Leave
        // their GTK rows, layout and icons intact within the same snapshot.
        let count = self.results.n_items();
        let keep = if self.catalog_results.get() && preserve.is_none() {
            rows.iter()
                .enumerate()
                .take_while(|(i, row)| {
                    self.results
                        .item(*i as u32)
                        .and_downcast::<glib::BoxedAnyObject>()
                        .is_some_and(|item| row.same_target(&item.borrow::<Row>()))
                })
                .count() as u32
        } else {
            0
        };
        if keep != count || keep as usize != rows.len() {
            let items: Vec<_> = rows
                .into_iter()
                .skip(keep as usize)
                .map(glib::BoxedAnyObject::new)
                .collect();
            self.results.splice(keep, count - keep, &items);
        }
        if let Some(index) = selected {
            self.select(index as u32);
        } else if preserve.is_none() && !partial_power && !fallback {
            self.select(0);
        } else {
            self.selection.set_selected(gtk::INVALID_LIST_POSITION);
        }
        self.update_shortcuts(selected.is_some() && alternate);
        if fallback && selected.is_none() {
            self.details.set_text(empty);
            self.details.set_tooltip_text(None);
            self.details.set_visible(true);
        }
        let is_empty = self.results.n_items() == 0;
        if is_empty {
            self.empty.set_text(empty);
        }
        self.empty.set_visible(is_empty);
        self.scroller.set_visible(!is_empty);
        self.clear_button();
    }

    fn clear_button(&self) {
        let clear = self.entry.text_length() > 0;
        if clear != self.entry.secondary_icon_name().is_some() {
            self.entry
                .set_secondary_icon_name(clear.then_some("window-close-symbolic"));
        }
    }

    // Dropping GIO futures cancels their requests. A changed query or
    // dismissal also aborts debounce timers and suppresses stale completions.
    fn run_task<T: 'static>(
        self: &Rc<Self>,
        work: impl Future<Output = Result<T, &'static str>> + 'static,
        finish: impl FnOnce(&Rc<Self>, T) + 'static,
    ) {
        let weak = Rc::downgrade(self);
        let handle = glib::spawn_future_local(async move {
            let result = work.await;
            if let Some(this) = weak.upgrade() {
                this.pending.take();
                match result {
                    Ok(value) => finish(&this, value),
                    Err(message) => this.error(message),
                }
            }
        });
        self.pending.replace(Some(handle));
    }

    fn search_files(self: &Rc<Self>, term: &str) {
        if term.chars().count() < 2 {
            self.show(vec![], "Type at least two characters after /", None);
            return;
        }
        self.show(vec![], "Searching Files…", None);
        let Some(bus) = self.window.application().and_then(|a| a.dbus_connection()) else {
            self.show(vec![], "File search needs a desktop session", None);
            return;
        };
        let query = term.to_owned();
        self.run_task(files::search(bus, query.clone()), move |this, result| {
            let mut rows: Vec<_> = result
                .hits
                .into_iter()
                .map(|hit| Row::Action(Action::File(hit)))
                .collect();
            let message = if result.stale {
                "File results changed. Search again to refresh."
            } else {
                "No matching files"
            };
            let partial = result.stale && !rows.is_empty();
            rows.push(Row::Action(Action::SearchAll(query)));
            this.show(rows, message, None);
            if partial {
                this.error(message);
            }
        });
    }

    // Mutter can deliver a queued press after a newer press during the first
    // Wayland focus change. Only correct out-of-order plain text at the end of
    // the field. Leave shortcuts, selection, editing and composition to GTK.
    fn insert_late_key(&self, time: u32, key: gdk::Key, state: gdk::ModifierType) -> bool {
        let mut times = self.initial_times.borrow_mut();
        let Some(ch) = key
            .to_unicode()
            .filter(|c| c.is_ascii_graphic() || *c == ' ')
        else {
            // The original Super press can itself arrive late. Modifier
            // events leave both the contents and their ordering intact.
            if matches!(
                key,
                gdk::Key::BackSpace
                    | gdk::Key::Delete
                    | gdk::Key::Escape
                    | gdk::Key::Left
                    | gdk::Key::Right
                    | gdk::Key::Home
                    | gdk::Key::End
            ) {
                times.clear();
            }
            return false;
        };
        let len = self.entry.text_length() as usize;
        if state.intersects(
            gdk::ModifierType::CONTROL_MASK
                | gdk::ModifierType::ALT_MASK
                | gdk::ModifierType::SUPER_MASK,
        ) || self.entry.selection_bounds().is_some()
            || self.entry.position() != len as i32
            || len < times.len()
        {
            times.clear();
            return false;
        }
        let pos = times.partition_point(|&old| time.wrapping_sub(old) as i32 >= 0);
        let later = times.len() - pos;
        times.insert(pos, time);
        if later == 0 {
            return false;
        }
        let mut offset = (len - later) as i32;
        self.entry.insert_text(&ch.to_string(), &mut offset);
        self.entry.set_position(-1);
        true
    }

    fn set_view(self: &Rc<Self>, view: View) {
        self.cancel_submit();
        self.web_reset();
        let parent = match (self.view.replace(view), view) {
            (
                View::Menu(Page::Apps),
                View::AllApps | View::Pinned | View::Frequent | View::WebApps,
            ) => Page::Apps,
            (View::Menu(Page::Files), View::Recent) => Page::Files,
            _ => Page::Home,
        };
        self.parent.set(parent);
        self.start_history(view);
        if view == View::WebApps {
            self.web_load();
        }
        let parent = if parent == Page::Home {
            "Start"
        } else {
            parent.title()
        };
        let label = format!("Back to {parent}");
        self.back.set_tooltip_text(Some(&label));
        self.back
            .update_property(&[gtk::accessible::Property::Label(&label)]);
        self.entry.set_placeholder_text(Some(view.placeholder()));
        self.back.set_visible(view.nested());
        self.icon.set_visible(!view.nested());
        if self.entry.text_length() == 0 {
            self.search(None);
        } else {
            self.entry.set_text("");
        }
        self.entry.grab_focus();
    }

    fn open_prefix(self: &Rc<Self>, prefix: &str) {
        self.cancel_submit();
        if !self.view.get().search_input(prefix) {
            self.set_view(View::Menu(Page::Home));
        }
        self.entry.set_text(prefix);
        self.entry.set_position(-1);
        self.entry.grab_focus_without_selecting();
    }

    fn open_section(self: &Rc<Self>, target: &Target) {
        match target {
            Target::View(view) if self.home.available(target) => self.set_view(*view),
            Target::Prefix(prefix) => self.open_prefix(prefix),
            _ => {}
        }
    }

    fn go_back(self: &Rc<Self>) {
        let view = self.view.get();
        self.set_view(View::Menu(self.parent.get()));
        // Privacy changes can remove a row. Restore by destination, not by
        // its former position in the unfiltered menu.
        for pos in 0..self.results.n_items() {
            let item = self
                .results
                .item(pos)
                .and_downcast::<glib::BoxedAnyObject>()
                .unwrap();
            if matches!(&*item.borrow::<Row>(), Row::Menu(entry) if entry.target == Target::View(view))
            {
                self.select(pos);
                break;
            }
        }
    }

    fn toggle(self: &Rc<Self>, deadline: i64, snapshot: Snapshot) {
        if glib::monotonic_time() >= deadline {
            return;
        }
        if self.window.is_visible() {
            self.dismiss();
            return;
        }
        self.request.set(Some(deadline));
        self.session.opening.set(Some(deadline));
        if !snapshot.is_empty() {
            let windows = snapshot
                .into_iter()
                .map(|(id, desktop_id, app_name, title, workspace)| Window {
                    id,
                    desktop_id,
                    app_name,
                    title,
                    workspace,
                })
                .collect();
            self.windows.replace(WindowIndex::new(windows));
        }
        self.present();
    }

    fn prefill(
        self: &Rc<Self>,
        deadline: i64,
        text: String,
        submit: bool,
        intent: Intent,
        mut moves: Vec<i32>,
    ) {
        if self.request.get() != Some(deadline) || !self.window.is_visible() {
            return;
        }
        self.request.set(None);
        // A later GTK edit invalidates navigation recorded by Shell.
        // Take local movements before inserting the missing text prefix.
        let edited = self.entry.text_length() != 0;
        if edited {
            moves.clear();
        }
        moves.append(&mut self.early_moves.borrow_mut());
        let shell_only = !text.is_empty() && self.entry.text_length() == 0;
        if shell_only {
            self.entry.set_text(&text);
            self.entry.set_position(-1);
        } else if !text.is_empty() {
            self.entry.set_text(&format!("{text}{}", self.entry.text()));
            self.entry.set_position(-1);
        }
        let early = self.early_enter.take();
        if self.selection.selected() == gtk::INVALID_LIST_POSITION && self.waiting.get().is_none() {
            return;
        }
        if moves.len() > 64
            || moves
                .iter()
                .any(|step| !matches!(*step, -6 | -1 | 0 | 1 | 6))
        {
            return;
        }
        let mut precise = true;
        for step in moves {
            let step = if self.home.grid_active.get() {
                let rows = if step.abs() == PAGE {
                    2 * step.signum()
                } else {
                    step
                };
                rows * self.home.columns.get() as i32
            } else {
                step
            };
            precise &= self.apply_navigation(step);
        }
        if !precise || (edited && submit) {
            return;
        }
        if submit && intent == Intent::Open && shell_only && early.is_none() {
            // Shell submitted its committed text and stopped editing before
            // handing off focus. No GTK input-method commit is outstanding.
            self.submit_ready(intent, true);
        } else if submit {
            self.submit(intent, true);
        } else if let Some(intent) = early {
            self.submit(intent, true);
        }
    }

    fn navigate(&self, step: i32) {
        if self
            .request
            .get()
            .is_some_and(|deadline| glib::monotonic_time() < deadline)
        {
            let mut moves = self.early_moves.borrow_mut();
            if moves.len() <= 64 {
                moves.push(step);
            }
            return;
        }
        self.apply_navigation(step);
    }

    // A zero step toggles the alternate action. Retain movements until
    // the catalog is ready, without guessing the target of an early Enter.
    fn apply_navigation(&self, step: i32) -> bool {
        if let Some(mut pending) = self.waiting.get() {
            pending.position = pending.position.saturating_add_signed(step);
            pending.alternate = step == 0 && !pending.alternate;
            self.waiting.set(Some(pending));
            return true;
        }
        if step == 0 {
            let alternate = !self.alternate.get();
            self.update_shortcuts(alternate);
            return self.alternate.get() == alternate;
        }
        let pos = match self.selection.selected() {
            gtk::INVALID_LIST_POSITION => 0,
            selected => selected.saturating_add_signed(step),
        };
        self.select(pos.min(self.total().saturating_sub(1)));
        pos < self.total()
    }

    fn enter(self: &Rc<Self>, intent: Intent) {
        // Never activate a partial match while a prefix is still in flight.
        if self
            .request
            .get()
            .is_some_and(|deadline| glib::monotonic_time() < deadline)
        {
            self.early_enter.set(Some(intent));
        } else {
            self.submit(intent, false);
        }
    }

    fn submit(self: &Rc<Self>, intent: Intent, forwarded: bool) {
        // Around a Wayland focus change GTK can receive Return before the
        // text input method commits preceding characters. Allow one frame
        // for outstanding commits only during that first burst.
        if self.request.get().is_none() && glib::monotonic_time() - self.focused_at.get() < 60_000 {
            if self.deferred.borrow().is_none() {
                let this = self;
                let id = glib::timeout_add_local_once(
                    Duration::from_millis(16),
                    glib::clone!(
                        #[weak]
                        this,
                        move || {
                            this.deferred.borrow_mut().take();
                            this.submit_ready(intent, forwarded);
                        }
                    ),
                );
                self.deferred.replace(Some(id));
            }
        } else {
            self.submit_ready(intent, forwarded);
        }
    }

    fn submit_ready(self: &Rc<Self>, intent: Intent, forwarded: bool) {
        // Check the final target, including after loading a cold catalog.
        // Never let a forwarded Enter end the session, access snippets or send
        // a request. The person has not seen what it would do.
        if forwarded {
            if self.ask.active() {
                return;
            }
            if let Some(mut pending) = self.waiting.get() {
                pending.forwarded = true;
                self.waiting.set(Some(pending));
            }
            if let Some(item) = self
                .selection
                .selected_item()
                .and_downcast::<glib::BoxedAnyObject>()
            {
                let row = item.borrow::<Row>();
                if matches!(&*row, Row::Menu(entry) if matches!(entry.target, Target::Action(Action::Power(_))))
                    || matches!(
                        &*row,
                        Row::Action(
                            Action::Save | Action::Clip(_) | Action::Clear | Action::Power(_)
                        )
                    )
                {
                    return;
                }
            }
        }
        self.activate(self.selection.selected(), intent);
    }

    fn cancel_submit(&self) {
        self.waiting.take();
        self.early_enter.set(None);
        self.early_moves.borrow_mut().clear();
        if let Some(id) = self.deferred.take() {
            id.remove();
        }
    }

    fn activate(self: &Rc<Self>, pos: u32, intent: Intent) {
        if let Some(mut pending) = self.waiting.get() {
            pending.enter = Some(intent);
            self.waiting.set(Some(pending));
            return;
        }
        if self.switching.borrow().is_some() || self.pending.borrow().is_some() {
            if self.results.n_items() == 0 && self.entry.text().trim_start().starts_with('/') {
                self.error("Still searching. Try Enter again.");
            }
            return;
        }
        let Some(item) = self
            .selection
            .item(pos)
            .and_downcast::<glib::BoxedAnyObject>()
        else {
            return;
        };
        let row = item.borrow::<Row>();
        let alternate = self.alternate.get() && pos == self.selection.selected();
        if let Row::Menu(entry) = &*row {
            if intent != Intent::Open {
                return;
            }
            match &entry.target {
                Target::View(_) | Target::Prefix(_) => self.open_section(&entry.target),
                Target::Place(place) => self.open_place(*place),
                Target::Action(action) => self.perform(action, false),
                Target::Command(command) => match command.run() {
                    Ok(()) if command.is_toggle() => self.error.set_visible(false),
                    Ok(()) => self.dismiss(),
                    Err(message) => self.error(message),
                },
            }
            return;
        }
        if let Row::Action(action) = &*row {
            if intent == Intent::Open {
                self.perform(action, alternate);
            }
            return;
        }
        if let Row::Ask(line) = &*row {
            if intent == Intent::Open {
                let choice = line.choice.clone();
                drop(row);
                self.ask_activate(&choice, alternate);
            }
            return;
        }
        if let Row::Web(line) = &*row {
            if intent == Intent::Open && line.enter.is_some() {
                let choice = line.choice.clone();
                drop(row);
                self.web_activate(&choice);
            }
            return;
        }
        let intent = if alternate { Intent::NewWindow } else { intent };
        if intent == Intent::Open
            && let Row::Window(window, _) = &*row
        {
            self.switch_to(&window.id);
            return;
        }
        let Some((index, app)) = row.application() else {
            self.error("This window has no installed app to launch.");
            return;
        };
        // App-only lists keep one row per desktop ID. Restore its most recent
        // window even for single-instance apps that ignore a second launch.
        if intent == Intent::Open
            && let Some(id) = self
                .windows
                .borrow()
                .entries()
                .iter()
                .find(|window| window.desktop_id == app.id)
                .map(|w| w.id.clone())
        {
            self.switch_to(&id);
            return;
        }
        let Some(app) = app.resolve() else {
            self.error("Application unavailable. Search again to refresh.");
            return;
        };
        let context = WidgetExt::display(&self.window).app_launch_context();
        // Prefer an explicit desktop action, including Harbor's NewWindow.
        // For single-instance apps GIO may reuse a window on ordinary launch.
        if intent == Intent::NewWindow
            && let Some(action) = app.list_actions().into_iter().find(|a| {
                a.eq_ignore_ascii_case("new-window") || a.eq_ignore_ascii_case("newwindow")
            })
        {
            app.launch_action(&action, Some(&context));
        } else if let Err(error) = app.launch(&[], Some(&context)) {
            self.error(&format!("Could not open {}: {error}", app.display_name()));
            return;
        }
        if let Some(catalog) = self.catalog.borrow_mut().as_mut() {
            catalog.index.record_launch(index);
        }
        self.dismiss();
    }

    fn perform(self: &Rc<Self>, action: &Action, alternate: bool) {
        match action {
            Action::Copy(answer) => {
                let mut value = answer.text.clone();
                if alternate {
                    value = format!(
                        "{} = {value}",
                        self.entry.text().trim().trim_start_matches('=')
                    );
                }
                self.entry.clipboard().set_text(&value);
            }
            Action::BrowseClips => return self.open_prefix("clip:"),
            Action::FindFiles(query) => return self.open_prefix(&format!("/{query}")),
            Action::SearchAll(query) => {
                let Some(bus) = self.window.application().and_then(|a| a.dbus_connection()) else {
                    self.error("Could not reach the desktop session.");
                    return;
                };
                self.run_task(files::launch_search(bus, query.clone()), |this, ()| {
                    this.dismiss()
                });
                return;
            }
            Action::File(file) => {
                let Some(bus) = self.window.application().and_then(|a| a.dbus_connection()) else {
                    self.error("Could not reach the desktop session.");
                    return;
                };
                let context = WidgetExt::display(&self.window)
                    .app_launch_context()
                    .upcast();
                let file = file.clone();
                self.run_task(
                    async move { file.open(bus, alternate, context).await },
                    |this, ()| this.dismiss(),
                );
                return;
            }
            Action::Cancel => {
                self.escape();
                return;
            }
            Action::Power(Power::LogOut | Power::Suspend) | Action::Terminal(_)
                if !self.reviewing.get() =>
            {
                self.cancel_submit();
                self.remaining.take();
                self.catalog_results.set(false);
                self.reviewing.set(true);
                self.show(
                    vec![Row::Action(Action::Cancel), Row::Action(action.clone())],
                    "",
                    None,
                );
                let prompt = if let Action::Terminal(text) = action {
                    format!("Run this command in Terminal?\n{text}")
                } else if *action == Action::Power(Power::Suspend) {
                    "Suspend? Your apps stay open while the computer sleeps.".into()
                } else {
                    "Log out? Save your work before ending this session.".into()
                };
                self.error(&prompt);
                return;
            }
            Action::Power(power) => {
                self.request_power(*power);
                return;
            }
            Action::Save => {
                let clipboard = self.entry.clipboard();
                self.run_task(
                    async {
                        clips::read(clipboard)
                            .await
                            .map_err(|refused| match refused {
                                clips::Refused::Private => {
                                    "Private clipboard text cannot be saved."
                                }
                                clips::Refused::NotText => {
                                    "Copy plain text first. Saved items can be up to 4 KiB."
                                }
                            })
                    },
                    |this, text| {
                        this.clips.borrow_mut().save(text);
                        this.search(None);
                    },
                );
                return;
            }
            Action::Clip(text) if alternate => {
                self.clips.borrow_mut().remove(text);
                self.search(None);
                return;
            }
            Action::Clip(text) => self.entry.clipboard().set_text(text),
            Action::Clear => {
                self.clips.take();
                self.search(None);
                return;
            }
            _ => {
                if let Err(message) = action.launch() {
                    self.error(message);
                    return;
                }
            }
        }
        self.dismiss();
    }

    fn switch_to(self: &Rc<Self>, id: &str) {
        let Some(bus) = self
            .window
            .application()
            .and_then(|app| app.dbus_connection())
        else {
            self.error("Window switching needs a GNOME session.");
            return;
        };
        let cancel = gio::Cancellable::new();
        self.switching.replace(Some(cancel.clone()));
        let this = self;
        bus.call(
            Some("org.gnome.Shell"),
            "/io/github/lumen/Windows",
            "io.github.lumen.Windows",
            "Activate",
            Some(&(id,).to_variant()),
            Some(&<(bool,)>::static_variant_type()),
            gio::DBusCallFlags::NO_AUTO_START,
            1000,
            Some(&cancel),
            glib::clone!(
                #[weak]
                this,
                #[strong]
                cancel,
                move |response| {
                    // A normal focus loss can dismiss us before the reply.
                    if cancel.is_cancelled() {
                        return;
                    }
                    this.switching.take();
                    match response.ok().and_then(|v| v.get::<(bool,)>()) {
                        Some((true,)) => this.dismiss(),
                        Some((false,)) => {
                            this.error("Window unavailable. Reopen Lumen to refresh.")
                        }
                        None => this.error("Could not reach GNOME Shell."),
                    }
                }
            ),
        );
    }

    fn error(&self, message: &str) {
        if !self.window.is_visible() {
            return;
        }
        if self.results.n_items() == 0 {
            self.empty.set_text(message);
            return;
        }
        self.error.set_text(message);
        if let Some(monitor) = self
            .window
            .surface()
            .and_then(|surface| surface.display().monitor_at_surface(&surface))
        {
            let height = monitor.geometry().height();
            self.message
                .set_max_content_height((height / 3).clamp(72, 240));
        }
        self.message.vadjustment().set_value(0.0);
        self.error.set_visible(true);
        self.entry.grab_focus_without_selecting();
    }

    fn escape(self: &Rc<Self>) {
        self.cancel_submit();
        if self.ask_escape() || self.web_escape() {
        } else if self.reviewing.get() {
            self.search(None);
        } else if self.entry.text_length() != 0 {
            self.entry.set_text("");
            self.entry.grab_focus();
        } else if self.view.get().nested() {
            self.go_back();
        } else {
            self.dismiss();
        }
    }

    fn present(self: &Rc<Self>) {
        self.fit_home(None);
        self.refresh_places();
        self.initial_times.borrow_mut().clear();
        self.focused_at.set(glib::monotonic_time());
        self.entry.grab_focus();
        self.window.present();
    }

    fn dismiss(self: &Rc<Self>) {
        self.close_context();
        self.cancel_submit();
        self.request.set(None);
        if let Some(cancel) = self.switching.take() {
            cancel.cancel();
        }
        self.window.set_visible(false);
        self.ask_dismiss();
        // Keep the Home rows ready for a second open. Never retain
        // typed text, switch state, window titles or a previous selection.
        self.windows.take();
        if self.view.get() == View::Menu(Page::Home) && self.entry.text_length() == 0 {
            self.error.set_visible(false);
            self.select(0);
            self.update_shortcuts(false);
        } else {
            self.set_view(View::Menu(Page::Home));
        }
    }
}
