//! List navigation, optional app layouts and privacy-controlled history.
use super::*;
use crate::{
    favorites,
    places::{self, Place},
};
use std::{collections::BTreeMap, path::PathBuf};

pub(super) struct Home {
    pub section: gtk::Box,
    layout: gtk::Button,
    pub letters: gtk::MenuButton,
    pins: Option<gio::Settings>,
    privacy: Option<gio::Settings>,
    paths: RefCell<Vec<(Place, PathBuf)>>,
    refreshing: Cell<bool>,
    grid_pins: Cell<bool>,
    grid_apps: Cell<bool>,
    pub grid_active: Cell<bool>,
    pub columns: Cell<u32>,
    pub height: Cell<i32>,
    history: RefCell<Option<Result<Vec<String>, &'static str>>>,
    history_load: RefCell<Option<glib::JoinHandle<()>>>,
}

impl Home {
    pub fn new() -> Self {
        let section = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        section.add_css_class("start-section");
        section.set_halign(gtk::Align::End);
        let letters = gtk::MenuButton::builder()
            .label("A–Z")
            .tooltip_text("Jump to a letter (Alt + letter)")
            .build();
        letters.add_css_class("flat");
        letters.update_property(&[gtk::accessible::Property::Label("Jump to a letter")]);
        section.append(&letters);
        let layout = gtk::Button::builder().focus_on_click(false).build();
        layout.add_css_class("flat");
        section.append(&layout);
        let privacy = gio::SettingsSchemaSource::default()
            .and_then(|s| s.lookup("org.gnome.desktop.privacy", true))
            .map(|schema| gio::Settings::new_full(&schema, gio::SettingsBackend::NONE, None));
        Self {
            section,
            layout,
            letters,
            pins: favorites::settings(),
            privacy,
            paths: RefCell::default(),
            refreshing: Cell::new(false),
            grid_pins: Cell::new(false),
            grid_apps: Cell::new(false),
            grid_active: Cell::new(false),
            columns: Cell::new(4),
            height: Cell::new(720),
            history: RefCell::default(),
            history_load: RefCell::default(),
        }
    }

    pub fn letters_open(&self) -> bool {
        self.letters.popover().is_some_and(|p| p.is_visible())
    }

    fn history_allowed(&self, view: View) -> bool {
        self.privacy.as_ref().is_some_and(|prefs| match view {
            View::Recent => {
                prefs.boolean("remember-recent-files") && prefs.int("recent-files-max-age") != 0
            }
            View::Frequent => prefs.boolean("remember-app-usage"),
            _ => false,
        })
    }

    pub fn available(&self, target: &Target) -> bool {
        match *target {
            Target::Place(place) => self.paths.borrow().iter().any(|(p, _)| *p == place),
            Target::View(view @ (View::Recent | View::Frequent)) => self.history_allowed(view),
            _ => true,
        }
    }

    // The launcher needs to fit before Shell places it on first map. Keep
    // the same search origin while changing the height of the result list.
    fn fit(&self, window: &gtk::ApplicationWindow, monitor: Option<&gdk::Monitor>) {
        let display = WidgetExt::display(window);
        let Some(monitor) = monitor
            .cloned()
            .or_else(|| {
                window
                    .surface()
                    .and_then(|s| display.monitor_at_surface(&s))
            })
            .or_else(|| display.monitors().item(0).and_downcast::<gdk::Monitor>())
        else {
            return;
        };
        let rect = monitor.geometry();
        let text = window
            .pango_context()
            .font_description()
            .map_or(11., |font| {
                // GTK may resolve the same 11 pt font to 14.67 logical
                // pixels on Wayland. Compare both forms in points.
                let size = font.size() as f64 / gtk::pango::SCALE as f64;
                if font.is_size_absolute() {
                    size * 72. / 96.
                } else {
                    size
                }
            });
        // Keep the original menu width at normal sizes. Allow room for
        // the search hint and action labels when large text is enabled.
        let preferred = if text > 14. {
            (f64::from(WIDTH) * text / 11.).round() as i32
        } else {
            WIDTH
        };
        let width = (rect.width() - 24).min(preferred);
        self.columns.set(if width < 360 { 2 } else { 3 });
        self.height.set((rect.height() - 76).max(200));
        window.set_default_size(width, -1);
    }

    pub fn list_height(&self) -> i32 {
        // Leave room for the search entry. Short displays scroll the list.
        (self.height.get() - 62).max(ROW_HEIGHT + LIST_PADDING)
    }
}

impl Launcher {
    pub(super) fn fit_home(&self, monitor: Option<&gdk::Monitor>) {
        self.home.fit(&self.window, monitor);
        if let Some(grid) = self.scroller.child().and_downcast::<gtk::GridView>() {
            let columns = self.home.columns.get();
            if grid.max_columns() != columns {
                grid.set_min_columns(1);
                grid.set_max_columns(columns);
                grid.set_min_columns(columns);
            }
        }
        if self.at_home() {
            self.scroller
                .set_max_content_height(self.home.list_height());
        }
        self.ask_fit();
        self.web_fit();
    }

    fn refresh_list(self: &Rc<Self>) {
        let selected = self
            .selection
            .selected_item()
            .and_downcast::<glib::BoxedAnyObject>();
        self.search(selected.as_ref());
    }

    pub(super) fn wire_home(self: &Rc<Self>) {
        let this = self;
        this.home.layout.connect_clicked(glib::clone!(
            #[weak]
            this,
            move |_| this.toggle_layout()
        ));
        if let Some(settings) = &this.home.pins {
            settings.connect_changed(
                Some("favorite-apps"),
                glib::clone!(
                    #[weak]
                    this,
                    move |_, _| {
                        if this.view.get() == View::Pinned {
                            this.refresh_list();
                        }
                    }
                ),
            );
        }
        if let Some(prefs) = &this.home.privacy {
            prefs.connect_changed(
                None,
                glib::clone!(
                    #[weak]
                    this,
                    move |_, key| {
                        if !matches!(
                            key,
                            "remember-app-usage" | "remember-recent-files" | "recent-files-max-age"
                        ) {
                            return;
                        }
                        let view = this.view.get();
                        if matches!(view, View::Recent | View::Frequent) {
                            if this.home.history_allowed(view) {
                                this.start_history(view);
                                this.search(None);
                            } else {
                                this.go_back();
                            }
                        } else if matches!(view, View::Menu(Page::Apps | Page::Files))
                            || this.catalog_results.get() && view == View::Menu(Page::Home)
                        {
                            this.refresh_list();
                        }
                    }
                ),
            );
        }
        this.home.fit(&this.window, None);
        // Shell chooses the output after map. The monitor used while
        // constructing the window can be a different size or scale.
        this.window.connect_realize(glib::clone!(
            #[weak]
            this,
            move |window| {
                if let Some(surface) = window.surface() {
                    surface.connect_enter_monitor(glib::clone!(
                        #[weak]
                        this,
                        move |_, monitor| this.fit_home(Some(monitor))
                    ));
                }
            }
        ));
        this.home.letters.set_create_popup_func(glib::clone!(
            #[weak]
            this,
            move |button| {
                let popover = gtk::Popover::new();
                let grid = gtk::Grid::builder().column_homogeneous(true).build();
                for (i, (letter, pos)) in this.letters().into_iter().enumerate() {
                    let key = gtk::Button::with_label(&letter.to_string());
                    key.add_css_class("flat");
                    key.connect_clicked(glib::clone!(
                        #[weak]
                        this,
                        move |_| {
                            this.home.letters.popdown();
                            this.entry.grab_focus();
                            this.select(pos);
                        }
                    ));
                    grid.attach(&key, i as i32 % 6, i as i32 / 6, 1, 1);
                }
                let scroll = gtk::ScrolledWindow::builder()
                    .child(&grid)
                    .propagate_natural_width(true)
                    .propagate_natural_height(true)
                    .max_content_width(300)
                    .max_content_height(220)
                    .build();
                popover.set_child(Some(&scroll));
                button.set_popover(Some(&popover));
            }
        ));
    }

    pub(super) fn refresh_places(self: &Rc<Self>) {
        if self.home.refreshing.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = gio::spawn_blocking(Place::available).await;
            if let Some(this) = weak.upgrade() {
                this.home.refreshing.set(false);
                if let Ok(available) = result
                    && *this.home.paths.borrow() != available
                {
                    this.home.paths.replace(available);
                    if this.view.get() == View::Menu(Page::Files)
                        && !this.entry.text().starts_with('/')
                    {
                        this.refresh_list();
                    }
                }
            }
        });
    }

    pub(super) fn open_place(self: &Rc<Self>, place: Place) {
        let Some((_, path)) = self
            .home
            .paths
            .borrow()
            .iter()
            .find(|(p, _)| *p == place)
            .cloned()
        else {
            self.error("Folder unavailable. Reopen Start to refresh.");
            return;
        };
        let context = WidgetExt::display(&self.window)
            .app_launch_context()
            .upcast();
        self.run_task(places::open(path, context), |this, ()| this.dismiss());
    }

    fn toggle_layout(self: &Rc<Self>) {
        self.entry.grab_focus_without_selecting();
        let option = if self.view.get() == View::Pinned {
            &self.home.grid_pins
        } else {
            &self.home.grid_apps
        };
        option.set(!option.get());
        self.browse_controls();
        let selected = self.selection.selected();
        if selected != gtk::INVALID_LIST_POSITION {
            self.select(selected);
        }
    }

    pub(super) fn at_home(&self) -> bool {
        self.view.get() == View::Menu(Page::Home) && self.entry.text().trim().is_empty()
    }

    // Keep only the active renderer bound so an inactive grid can't announce
    // stale results or do duplicate icon work on every keystroke.
    pub(super) fn browse_controls(self: &Rc<Self>) {
        let home = self.at_home();
        let apps = self.view.get() == View::AllApps && self.entry.text_length() == 0;
        let pins = self.view.get() == View::Pinned && self.entry.text_length() == 0;
        let ui = &self.home;
        ui.section.set_visible(pins || apps);
        ui.letters.set_visible(apps);
        let grid = (pins && ui.grid_pins.get()) || (apps && ui.grid_apps.get());
        if pins || apps {
            let (icon, label) = if grid {
                ("view-list-symbolic", "List view")
            } else {
                ("view-grid-symbolic", "Grid view")
            };
            ui.layout.set_icon_name(icon);
            ui.layout.set_tooltip_text(Some(label));
            ui.layout
                .update_property(&[gtk::accessible::Property::Label(label)]);
        }
        if grid != ui.grid_active.replace(grid) || self.scroller.child().is_none() {
            self.describe_selection(None);
            let factory = rows::factory(self.dragging.clone(), &self.entry, grid);
            let this = self;
            if grid {
                let view = gtk::GridView::new(Some(self.selection.clone()), Some(factory));
                view.set_focusable(false);
                view.set_min_columns(ui.columns.get());
                view.set_max_columns(ui.columns.get());
                view.connect_activate(glib::clone!(
                    #[weak]
                    this,
                    move |_, pos| this.activate(pos, Intent::Open)
                ));
                self.scroller.set_child(Some(&view));
            } else {
                let view = gtk::ListView::new(Some(self.selection.clone()), Some(factory));
                view.set_focusable(false);
                view.connect_activate(glib::clone!(
                    #[weak]
                    this,
                    move |_, pos| this.activate(pos, Intent::Open)
                ));
                self.scroller.set_child(Some(&view));
            }
        }
        if let Some(view) = self.scroller.child() {
            if home {
                view.add_css_class("start-home");
            } else {
                view.remove_css_class("start-home");
            }
        }
    }

    pub(super) fn pins(&self, catalog: &Catalog) -> Vec<usize> {
        let saved = self
            .home
            .pins
            .as_ref()
            .map(|settings| {
                settings
                    .strv("favorite-apps")
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        favorites::visible(catalog, &saved)
    }

    fn letters(&self) -> BTreeMap<char, u32> {
        let mut letters = BTreeMap::new();
        if let Some(catalog) = self.catalog.borrow().as_ref() {
            for (pos, hit) in catalog.index.search("").iter().enumerate() {
                let name = &catalog.apps[hit.index].name;
                let key = lumen_search::normalize(name)
                    .chars()
                    .next()
                    .filter(|c| c.is_alphabetic())
                    .and_then(|c| c.to_uppercase().next())
                    .unwrap_or('#');
                letters.entry(key).or_insert(pos as u32);
            }
        }
        letters
    }

    pub(super) fn browse_key(
        self: &Rc<Self>,
        key: gdk::Key,
        state: gdk::ModifierType,
    ) -> Option<glib::Propagation> {
        use gdk::Key;
        if self.entry.text_length() != 0 || self.reviewing.get() {
            return None;
        }
        if self.home.letters_open() {
            return Some(glib::Propagation::Proceed);
        }
        if state.contains(gdk::ModifierType::CONTROL_MASK) {
            match key {
                Key::_1 => self.set_view(View::AllApps),
                Key::_2 => self.open_prefix("@"),
                Key::_3 => self.open_prefix("/"),
                Key::g if self.home.section.is_visible() => self.toggle_layout(),
                _ => return None,
            }
            return Some(glib::Propagation::Stop);
        }
        if !self.home.section.is_visible() {
            return None;
        }
        let editing = self
            .entry
            .state_flags()
            .contains(gtk::StateFlags::FOCUS_WITHIN);
        if key == Key::F6 {
            if editing {
                self.home
                    .section
                    .child_focus(gtk::DirectionType::TabForward);
            } else {
                self.entry.grab_focus();
            }
            return Some(glib::Propagation::Stop);
        }
        if !editing {
            if key == Key::Escape {
                self.entry.grab_focus();
                return Some(glib::Propagation::Stop);
            }
            if key
                .to_unicode()
                .is_some_and(|c| !c.is_control() && c != ' ')
            {
                self.entry.grab_focus_without_selecting();
            } else {
                return Some(glib::Propagation::Proceed);
            }
        }
        if state.contains(gdk::ModifierType::ALT_MASK) {
            if self.view.get() == View::AllApps
                && let Some(ch) = key.to_unicode()
            {
                let letter = lumen_search::normalize(&ch.to_string())
                    .to_uppercase()
                    .chars()
                    .next()?;
                if let Some(pos) = self.letters().get(&letter) {
                    self.select(*pos);
                }
                return Some(glib::Propagation::Stop);
            }
            return None;
        }
        if self.home.grid_active.get() {
            let columns = self.home.columns.get() as i32;
            let step = match key {
                Key::Left => -1,
                Key::Right => 1,
                Key::Down => columns,
                Key::Up => -columns,
                Key::Page_Down => columns * 2,
                Key::Page_Up => -columns * 2,
                _ => return None,
            };
            let current = self.selection.selected();
            let next = if current == gtk::INVALID_LIST_POSITION {
                0
            } else {
                current.saturating_add_signed(step)
            };
            self.select(next.min(self.total().saturating_sub(1)));
            return Some(glib::Propagation::Stop);
        }
        None
    }

    pub(super) fn start_history(self: &Rc<Self>, view: View) {
        self.home.history.take();
        if let Some(task) = self.home.history_load.take() {
            task.abort();
        }
        if !self.home.history_allowed(view) {
            return;
        }
        let weak = Rc::downgrade(self);
        let bus = self
            .window
            .application()
            .and_then(|app| app.dbus_connection());
        let age = self
            .home
            .privacy
            .as_ref()
            .unwrap()
            .int("recent-files-max-age");
        self.home
            .history_load
            .replace(Some(glib::spawn_future_local(async move {
                let data = if view == View::Recent {
                    gio::spawn_blocking(move || places::recent(age))
                        .await
                        .unwrap_or(Err("Could not read recent files."))
                } else if let Some(bus) = bus {
                    bus.call_future(
                        Some("org.gnome.Shell"),
                        "/io/github/lumen/Windows",
                        "io.github.lumen.Windows",
                        "Frequent",
                        None,
                        Some(&<(Vec<String>,)>::static_variant_type()),
                        gio::DBusCallFlags::NO_AUTO_START,
                        1500,
                    )
                    .await
                    .ok()
                    .and_then(|v| v.get::<(Vec<String>,)>())
                    .map(|r| r.0)
                    .ok_or("Frequent apps need the Lumen desktop extension.")
                } else {
                    Err("Frequent apps need a desktop session.")
                };
                let Some(this) = weak.upgrade() else { return };
                this.home.history_load.take();
                if this.view.get() == view && this.home.history_allowed(view) {
                    this.home.history.replace(Some(data));
                    this.search(None);
                }
            })));
    }

    pub(super) fn history(
        self: &Rc<Self>,
        view: View,
        query: &str,
        preserve: Option<&glib::BoxedAnyObject>,
    ) {
        let history = self.home.history.borrow();
        let ids = match history.as_ref() {
            None => {
                self.show(vec![], "Loading…", None);
                return;
            }
            Some(Err(message)) => {
                self.show(vec![], message, None);
                return;
            }
            Some(Ok(ids)) => ids,
        };
        let term = lumen_search::normalize(query);
        if view == View::Recent {
            let mut hits: Vec<_> = ids
                .iter()
                .cloned()
                .filter_map(files::recent)
                .filter(|hit| lumen_search::normalize(&hit.name).contains(&term))
                .collect();
            files::distinguish(&mut hits);
            self.show(
                hits.into_iter()
                    .map(|hit| Row::Action(Action::File(hit)))
                    .collect(),
                "No recent files",
                None,
            );
        } else {
            self.catalog_results.set(true);
            let catalog = self.catalog.borrow();
            let Some(catalog) = catalog.as_ref() else {
                self.show(vec![], "Loading…", None);
                return;
            };
            let rows = favorites::visible(catalog, ids)
                .into_iter()
                .filter(|&i| lumen_search::normalize(&catalog.apps[i].name).contains(&term))
                .map(|i| Row::App(i, catalog.apps[i].clone()))
                .collect();
            self.show(rows, "No frequently used apps", preserve);
        }
    }
}
