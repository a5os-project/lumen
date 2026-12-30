//! A row owns the target it displays, even while GIO refreshes the catalog.
#[path = "../../app_icon.rs"]
mod app_icon;
use crate::{
    Catalog,
    actions::Action,
    catalog::App,
    menu::{Item, Target},
    ui::{ask::Line, web},
};
use gtk::{gdk, gio, glib, pango, prelude::*};
use lumen_search::{Match, Window, WindowIndex};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    sync::Arc,
};

pub enum Row {
    Menu(Item),
    Action(Action),
    Ask(Line),
    Web(Line<web::Choice>),
    App(usize, Arc<App>),
    Window(Window, Option<(usize, Arc<App>)>),
}

fn icon(app: &App, theme: &gtk::IconTheme) -> Option<gio::Icon> {
    let icon = gio::Icon::deserialize(app.icon.as_ref()?)?;
    Some(app_icon::resolve(icon, &app.id, theme))
}

impl Row {
    pub fn new(hit: Match, catalog: &Catalog, windows: &WindowIndex) -> Self {
        match hit {
            Match::App(i) => Self::App(i, catalog.apps[i].clone()),
            Match::Window { index, app } => Self::Window(
                windows.entries()[index].clone(),
                app.map(|i| (i, catalog.apps[i].clone())),
            ),
        }
    }

    pub fn application(&self) -> Option<(usize, &App)> {
        match self {
            Self::App(i, app) | Self::Window(_, Some((i, app))) => Some((*i, app)),
            Self::Menu(_)
            | Self::Action(_)
            | Self::Ask(_)
            | Self::Web(_)
            | Self::Window(_, None) => None,
        }
    }

    pub fn shortcuts(&self, review: bool) -> Option<(&'static str, Option<&'static str>)> {
        Some(match self {
            Self::Menu(_) => return None,
            Self::Action(action) => action.shortcuts(review),
            Self::Ask(line) => return line.enter,
            Self::Web(line) => return line.enter,
            Self::App(..) => ("Open", Some("New window")),
            Self::Window(_, app) => ("Switch", app.is_some().then_some("New window")),
        })
    }

    pub fn title(&self) -> &str {
        match self {
            Self::Menu(item) => item.title,
            Self::Action(action) => action.presentation().1,
            Self::Ask(line) => &line.title,
            Self::Web(line) => &line.title,
            Self::App(_, app) => &app.name,
            Self::Window(window, _) => window_labels(&window.title, &window.app_name).0,
        }
    }

    pub fn same_target(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Menu(a), Self::Menu(b)) => a == b,
            (Self::Action(a), Self::Action(b)) => a == b,
            (Self::Ask(a), Self::Ask(b)) => a == b,
            (Self::Web(a), Self::Web(b)) => a == b,
            (Self::App(_, a), Self::App(_, b)) => a.id == b.id,
            (Self::Window(a, _), Self::Window(b, _)) => a.id == b.id,
            _ => false,
        }
    }
}

// Many clients append their name to the title. Keep it visible even when
// the document name is ellipsized, without showing the same name twice.
fn window_labels<'a>(title: &'a str, app: &'a str) -> (&'a str, &'a str) {
    match (title, app) {
        ("", "") => ("Untitled window", ""),
        ("", _) => (app, ""),
        (_, "") => (title, ""),
        _ if title == app => (title, ""),
        _ => {
            let document = title.strip_suffix(app).and_then(|prefix| {
                [" — ", " – ", " - "]
                    .into_iter()
                    .find_map(|sep| prefix.strip_suffix(sep))
            });
            (document.filter(|s| !s.is_empty()).unwrap_or(title), app)
        }
    }
}

// An Entry delegates keyboard focus to an inner GtkText. Keep the relation
// on both, including when a selected row first scrolls into view.
fn active_descendant(item: &gtk::ListItem, entry: &gtk::Entry) {
    if item.is_selected()
        && let Some(row) = item.child().and_then(|child| child.parent())
    {
        let relation = [gtk::accessible::Relation::ActiveDescendant(
            row.upcast_ref(),
        )];
        entry.update_relation(&relation);
        if let Some(text) = entry.delegate().and_downcast::<gtk::Text>() {
            text.update_relation(&relation);
        }
    }
}

fn request_actions(item: &gtk::ListItem, x: f64, y: f64) {
    let Some(row) = item.child() else { return };
    if let Some(scroller) = row.ancestor(gtk::ScrolledWindow::static_type())
        && let Some(point) =
            row.compute_point(&scroller, &gtk::graphene::Point::new(x as f32, y as f32))
    {
        let args = (item.position(), point.x() as i32, point.y() as i32);
        let _ = row.activate_action("results.actions", Some(&args.to_variant()));
    }
}

fn bind_line<C>(item: &gtk::ListItem, line: &Line<C>) {
    let row = item.child().unwrap();
    let image = row.first_child().and_downcast::<gtk::Image>().unwrap();
    let labels = image.next_sibling().unwrap();
    let name = labels.first_child().and_downcast::<gtk::Label>().unwrap();
    let detail = labels.last_child().and_downcast::<gtk::Label>().unwrap();
    let badge = row.last_child().and_downcast::<gtk::Label>().unwrap();
    row.add_css_class("menu-item");
    if let Some(picture) = &line.image {
        image.set_pixel_size(28);
        image.add_css_class("picture");
        image.set_paintable(Some(picture));
    } else {
        image.set_pixel_size(20);
        image.set_icon_name(Some(line.icon));
    }
    name.set_text(&line.title);
    row.set_tooltip_text(None);
    detail.set_text(&line.detail);
    detail.set_visible(!line.detail.is_empty());
    badge.set_text(&line.hint);
    badge.set_visible(!line.hint.is_empty());
    if line.step {
        name.set_single_line_mode(false);
        name.set_wrap(true);
        name.set_wrap_mode(pango::WrapMode::WordChar);
        name.set_lines(3);
        name.set_ellipsize(pango::EllipsizeMode::Middle);
        detail.set_ellipsize(pango::EllipsizeMode::Middle);
        row.set_tooltip_text(Some(&line.detail));
    }
    if line.dim {
        row.add_css_class("dim");
    }
    item.set_accessible_description(&line.description());
}

pub fn factory(
    dragging: Rc<Cell<bool>>,
    entry: &gtk::Entry,
    grid: bool,
) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    let active = entry.downgrade();
    factory.connect_setup(move |_, object| {
        let item = object.downcast_ref::<gtk::ListItem>().unwrap();
        // The entry handles navigation and typing. Otherwise a clicked row
        // can take keyboard focus again when GTK recycles it on the next open.
        item.set_focusable(false);
        let entry = active.clone();
        item.connect_selected_notify(move |item| {
            if let Some(entry) = entry.upgrade() {
                active_descendant(item, &entry);
            }
        });
        let row = if grid {
            gtk::Box::new(gtk::Orientation::Vertical, 6)
        } else {
            gtk::Box::new(gtk::Orientation::Horizontal, 14)
        };
        row.add_css_class("result");
        let image = gtk::Image::new();
        image.set_pixel_size(if grid { 40 } else { 32 });
        row.append(&image);
        let labels = gtk::Box::new(gtk::Orientation::Vertical, 0);
        labels.set_valign(gtk::Align::Center);
        let label = || {
            gtk::Label::builder()
                .xalign(if grid { 0.5 } else { 0.0 })
                .hexpand(true)
                .single_line_mode(true)
                .ellipsize(pango::EllipsizeMode::End)
                .build()
        };
        let name = label();
        if grid {
            name.set_single_line_mode(false);
            name.set_justify(gtk::Justification::Center);
            name.set_wrap(true);
            name.set_wrap_mode(pango::WrapMode::WordChar);
            name.set_lines(2);
            name.set_max_width_chars(12);
        }
        name.add_css_class("name");
        labels.append(&name);
        let app_name = label();
        app_name.add_css_class("hint");
        labels.append(&app_name);
        row.append(&labels);
        let badge = gtk::Label::builder()
            .max_width_chars(24)
            .ellipsize(pango::EllipsizeMode::End)
            .valign(gtk::Align::Center)
            .build();
        badge.add_css_class("hint");
        row.append(&badge);
        // GTK single-click mode also selects on hover. A stationary pointer
        // over new results must never change Enter's target or arm a command.
        let click = gtk::GestureClick::new();
        let pressed = Rc::new(glib::WeakRef::new());
        let context = gtk::GestureClick::builder()
            .button(gdk::BUTTON_SECONDARY)
            .build();
        context.connect_pressed(glib::clone!(
            #[weak]
            item,
            move |gesture, _, x, y| {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                request_actions(&item, x, y);
            }
        ));
        row.add_controller(context);
        let hold = gtk::GestureLongPress::new();
        // GestureClick stops tracking before the long-press delay expires.
        // Remember the original target independently until hold or cancel.
        let held = Rc::new(glib::WeakRef::new());
        hold.connect_begin(glib::clone!(
            #[weak]
            item,
            #[strong]
            held,
            move |_, _| held.set(item.item().as_ref())
        ));
        hold.connect_pressed(glib::clone!(
            #[weak]
            item,
            #[strong]
            pressed,
            move |gesture, x, y| {
                if let Some(target) = held.upgrade()
                    && Some(target) == item.item()
                {
                    pressed.set(None);
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                    request_actions(&item, x, y);
                }
            }
        ));
        row.add_controller(hold);
        click.connect_pressed(glib::clone!(
            #[weak]
            item,
            #[strong]
            pressed,
            move |_, _, _, _| pressed.set(item.item().as_ref())
        ));
        click.connect_stopped(glib::clone!(
            #[strong]
            pressed,
            move |_| pressed.set(None)
        ));
        click.connect_released(glib::clone!(
            #[weak]
            item,
            #[strong]
            dragging,
            move |_, count, x, y| {
                if count == 1
                    && !dragging.get()
                    && let Some(target) = pressed.upgrade()
                    && Some(target) == item.item()
                    && let Some(row) = item.child()
                    && row.contains(x, y)
                {
                    let _ = row
                        .activate_action("list.activate-item", Some(&item.position().to_variant()));
                }
            }
        ));
        row.add_controller(click);
        install_drag(&row, item, dragging.clone());
        item.set_child(Some(&row));
    });
    let switches = Rc::new(RefCell::new(HashMap::new()));
    let bindings = switches.clone();
    let entry = entry.downgrade();
    factory.connect_bind(move |_, object| {
        let item = object.downcast_ref::<gtk::ListItem>().unwrap();
        if let Some(entry) = entry.upgrade() {
            active_descendant(item, &entry);
        }
        let data = item.item().and_downcast::<glib::BoxedAnyObject>().unwrap();
        let target = data.borrow::<Row>();
        let row = item.child().unwrap();
        let image = row.first_child().and_downcast::<gtk::Image>().unwrap();
        let labels = image.next_sibling().unwrap();
        let name = labels.first_child().and_downcast::<gtk::Label>().unwrap();
        let app_name = labels.last_child().and_downcast::<gtk::Label>().unwrap();
        app_name.set_visible(false);
        let badge = row.last_child().and_downcast::<gtk::Label>().unwrap();
        badge.set_visible(!matches!(*target, Row::App(..)));
        if matches!(*target, Row::App(..) | Row::Window(..)) {
            if let Some(icon) = target
                .application()
                .and_then(|(_, app)| icon(app, &gtk::IconTheme::for_display(&image.display())))
            {
                image.set_from_gicon(&icon);
            } else {
                image.set_icon_name(Some("application-x-executable"));
            }
        }

        item.set_accessible_label(target.title());
        item.set_accessible_description("");
        match &*target {
            Row::Menu(entry) => {
                row.add_css_class("menu-item");
                image.set_pixel_size(20);
                image.set_icon_name(Some(entry.icon));
                name.set_text(entry.title);
                row.set_tooltip_text(None);
                let hint = match &entry.target {
                    Target::View(_) => {
                        badge.add_css_class("arrow");
                        if row.direction() == gtk::TextDirection::Rtl {
                            "‹"
                        } else {
                            "›"
                        }
                    }
                    Target::Command(command) if command.is_toggle() => {
                        let title = entry.title;
                        let initialized = Cell::new(false);
                        let prefs = command.watch(glib::clone!(
                            #[weak]
                            item,
                            #[weak]
                            badge,
                            move |enabled| {
                                let state = if enabled { "On" } else { "Off" };
                                if enabled {
                                    badge.add_css_class("enabled");
                                } else {
                                    badge.remove_css_class("enabled");
                                }
                                badge.set_text(state);
                                item.set_accessible_description(state);
                                if initialized.replace(true)
                                    && item.is_selected()
                                    && badge.is_mapped()
                                {
                                    badge.announce(
                                        &format!("{title}, {state}"),
                                        gtk::AccessibleAnnouncementPriority::Medium,
                                    );
                                }
                            }
                        ));
                        if let Some(prefs) = prefs {
                            bindings.borrow_mut().insert(item.clone(), prefs);
                            badge.set_visible(true);
                            return;
                        }
                        "Unavailable"
                    }
                    _ => entry.hint,
                };
                badge.set_text(hint);
                badge.set_visible(!hint.is_empty());
                item.set_accessible_description(if badge.has_css_class("arrow") {
                    "Submenu"
                } else {
                    hint
                });
            }
            Row::Action(action) => {
                let (icon, title, hint) = action.presentation();
                image.set_icon_name(Some(icon));
                name.set_text(title);
                if let Action::File(file) = action {
                    name.set_ellipsize(pango::EllipsizeMode::Middle);
                    app_name.set_ellipsize(pango::EllipsizeMode::Start);
                    app_name.set_text(hint);
                    app_name.set_visible(!hint.is_empty());
                    badge.set_visible(false);
                    let path = gio::File::for_uri(&file.uri).parse_name();
                    item.set_accessible_description(&path);
                    row.set_tooltip_text(Some(&path));
                } else {
                    row.set_tooltip_text(None);
                    badge.set_text(hint);
                    item.set_accessible_description(hint);
                }
            }
            Row::Ask(line) => bind_line(item, line),
            Row::Web(line) => bind_line(item, line),
            Row::App(_, app) => {
                name.set_text(&app.name);
                let mut tooltip = app.name.clone();
                if app.duplicate {
                    app_name.set_text(&app.id);
                    app_name.set_ellipsize(pango::EllipsizeMode::Middle);
                    app_name.set_visible(true);
                    item.set_accessible_description(&app.id);
                    tooltip.push_str(&format!("\n{}", app.id));
                }
                if let Some(description) = &app.description {
                    tooltip.push_str(&format!("\n{description}"));
                }
                row.set_tooltip_text(Some(&tooltip));
            }
            Row::Window(window, linked) => {
                let (title, app) = window_labels(&window.title, &window.app_name);
                let app = if let Some((_, linked)) = linked
                    && linked.duplicate
                {
                    &linked.id
                } else {
                    app
                };
                name.set_text(title);
                app_name.set_text(app);
                app_name.set_visible(!app.is_empty());
                if window.workspace == 0 {
                    badge.set_text("All workspaces");
                } else {
                    badge.set_text(&format!("Workspace {}", window.workspace));
                }
                if app.is_empty() {
                    row.set_tooltip_text(Some(title));
                } else {
                    row.set_tooltip_text(Some(&format!("{title} — {app}")));
                }
                item.set_accessible_description(&format!("{app} {}", badge.text()));
            }
        }
    });
    factory.connect_unbind(move |_, object| {
        let item = object.downcast_ref::<gtk::ListItem>().unwrap();
        switches.borrow_mut().remove(item);
        let row = item.child().unwrap();
        let labels = row.first_child().unwrap().next_sibling().unwrap();
        for label in [labels.first_child(), labels.last_child()] {
            label
                .and_downcast::<gtk::Label>()
                .unwrap()
                .set_ellipsize(pango::EllipsizeMode::End);
        }
        if row.has_css_class("menu-item") {
            row.remove_css_class("menu-item");
            row.remove_css_class("dim");
            let name = labels.first_child().and_downcast::<gtk::Label>().unwrap();
            // Only Ask wraps names in the list. The grid never shows it.
            if name.wraps() {
                name.set_wrap(false);
                name.set_lines(-1);
                name.set_single_line_mode(true);
            }
            let badge = row.last_child().unwrap();
            badge.remove_css_class("arrow");
            badge.remove_css_class("enabled");
            let image = row.first_child().and_downcast::<gtk::Image>().unwrap();
            image.set_pixel_size(32);
            image.remove_css_class("picture");
        }
    });
    factory
}

#[test]
fn window_labels_keep_the_app_visible_once() {
    assert_eq!(
        window_labels("Outline — Editor", "Editor"),
        ("Outline", "Editor")
    );
    assert_eq!(
        window_labels("Open Editor", "Editor"),
        ("Open Editor", "Editor")
    );
    assert_eq!(window_labels("Files", "Files"), ("Files", ""));
    assert_eq!(window_labels("", "Files"), ("Files", ""));
    assert_eq!(window_labels("Draft", ""), ("Draft", ""));
    assert_eq!(window_labels("", ""), ("Untitled window", ""));
}

// Let GTK own the complete Wayland drag, including Escape and off-dock
// cancellation. The only payload is an installed application's desktop ID.
fn install_drag(row: &gtk::Box, item: &gtk::ListItem, dragging: Rc<Cell<bool>>) {
    let drag = gtk::DragSource::new();
    drag.set_actions(gdk::DragAction::COPY);
    drag.set_propagation_phase(gtk::PropagationPhase::Capture);
    drag.connect_prepare(glib::clone!(
        #[weak]
        item,
        #[upgrade_or]
        None,
        move |source, _, _| {
            let data = item.item().and_downcast::<glib::BoxedAnyObject>()?;
            let target = data.borrow::<Row>();
            let (_, app) = target.application()?;
            let id = &app.id;
            let widget = source.widget()?;
            let theme = gtk::IconTheme::for_display(&widget.display());
            let icon = icon(app, &theme)
                .unwrap_or_else(|| gio::ThemedIcon::new("application-x-executable").upcast());
            let image = theme.lookup_by_gicon(
                &icon,
                40,
                widget.scale_factor(),
                widget.direction(),
                gtk::IconLookupFlags::empty(),
            );
            source.set_icon(Some(&image), 20, 20);
            Some(gdk::ContentProvider::for_value(&id.as_str().to_value()))
        }
    ));
    let started = dragging.clone();
    drag.connect_drag_begin(move |_, _| {
        started.set(true);
        reveal_dock(true);
    });
    drag.connect_drag_end(move |_, _, _| {
        dragging.set(false);
        reveal_dock(false);
    });
    row.add_controller(drag);
}

fn reveal_dock(dragging: bool) {
    if let Some(bus) = gio::Application::default().and_then(|app| app.dbus_connection()) {
        bus.call(
            Some("org.gnome.Shell"),
            "/org/a5os/Dock",
            "org.a5os.Dock",
            "Dragging",
            Some(&(dragging,).to_variant()),
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            1000,
            gio::Cancellable::NONE,
            |_| {},
        );
    }
}
