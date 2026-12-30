//! Window state comes from Shell. Applications publish their own operation
//! progress and counters using the LauncherEntry protocol.
use super::{Dock, Tile, model};
use gtk::{gio, glib, prelude::*};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

pub type Status = HashMap<String, (u32, bool, u32)>;

#[derive(Default)]
struct Entry {
    sender: String,
    progress: f64,
    show_progress: bool,
    count: u32,
    show_count: bool,
    urgent: bool,
}

impl Entry {
    fn update(&mut self, sender: &str, values: &HashMap<String, glib::Variant>) {
        // Updates can contain a single changed field. A replacement publisher
        // must never inherit the old process's visibility or urgency.
        if self.sender != sender {
            *self = Self {
                sender: sender.to_owned(),
                ..Self::default()
            };
        }
        let flag = |name: &str, old| {
            values
                .get(name)
                .and_then(|v| v.get::<bool>())
                .unwrap_or(old)
        };
        self.show_progress = flag("progress-visible", self.show_progress);
        self.show_count = flag("count-visible", self.show_count);
        self.urgent = flag("urgent", self.urgent);
        if let Some(value) = values.get("progress").and_then(|v| v.get::<f64>())
            && value.is_finite()
        {
            self.progress = value.clamp(0., 1.);
        }
        if let Some(value) = values.get("count").and_then(|v| v.get::<i64>()) {
            self.count = value.clamp(0, i64::from(u32::MAX)) as u32;
        }
    }

    fn badge(&self, notifications: u32, prefer_app: bool) -> u32 {
        if !self.show_count {
            notifications
        } else if prefer_app {
            self.count
        } else {
            self.count.saturating_add(notifications)
        }
    }
}

impl Dock {
    pub fn watch_entries(self: &Rc<Self>, app: &gtk::Application) {
        let Some(bus) = app.dbus_connection() else {
            return;
        };
        // Some launchers check for this name before publishing. Do not
        // replace an existing provider on the session bus.
        // GIO supplies no connection on bus loss. Use the nullable name-lost callback.
        let owner = RefCell::new(Some(gio::bus_own_name(
            gio::BusType::Session,
            "com.canonical.Unity",
            gio::BusNameOwnerFlags::DO_NOT_QUEUE,
            |_, _| {},
            |_, _| {},
            |_, _| {},
        )));
        app.connect_shutdown(move |_| {
            if let Some(id) = owner.take() {
                gio::bus_unown_name(id);
            }
        });
        let weak = Rc::downgrade(self);
        let updates = bus.subscribe_to_signal(
            None,
            Some("com.canonical.Unity.LauncherEntry"),
            Some("Update"),
            None,
            None,
            gio::DBusSignalFlags::NONE,
            move |signal| {
                let Some(dock) = weak.upgrade() else { return };
                let Some((uri, values)) = signal
                    .parameters
                    .get::<(String, HashMap<String, glib::Variant>)>()
                else {
                    return;
                };
                let Some(id) = uri.strip_prefix("application://") else {
                    return;
                };
                // Updates are display hints only. Never launch, pin, or
                // retain arbitrary desktop IDs received on the bus.
                if let Some(tile) = dock
                    .tiles
                    .borrow()
                    .iter()
                    .find(|t| t.id == model::display_id(id))
                {
                    tile.indicators
                        .entry
                        .borrow_mut()
                        .update(signal.sender_name, &values);
                    dock.update_status(tile);
                }
            },
        );
        let weak = Rc::downgrade(self);
        let departures = bus.subscribe_to_signal(
            Some("org.freedesktop.DBus"),
            Some("org.freedesktop.DBus"),
            Some("NameOwnerChanged"),
            Some("/org/freedesktop/DBus"),
            None,
            gio::DBusSignalFlags::NONE,
            move |signal| {
                let Some(dock) = weak.upgrade() else { return };
                let Some((name, _, new)) = signal.parameters.get::<(String, String, String)>()
                else {
                    return;
                };
                if !new.is_empty() || !name.starts_with(':') {
                    return;
                }
                for tile in &*dock.tiles.borrow() {
                    if tile.indicators.entry.borrow().sender == name {
                        tile.indicators.entry.take();
                        dock.update_status(tile);
                    }
                }
            },
        );
        let _ = self.subscriptions.set([updates, departures]);
    }

    pub fn update_feedback(&self) {
        for tile in &*self.tiles.borrow() {
            self.update_status(tile);
        }
    }

    pub fn update_status(&self, tile: &Tile) {
        let (windows, attention, notices) = self
            .snapshot
            .borrow()
            .3
            .get(&tile.id)
            .copied()
            .unwrap_or_default();
        let hints = &tile.indicators;
        let entry = hints.entry.borrow();
        let emblems = self.settings.boolean("show-icons-emblems");
        let quiet = !self.notifications.boolean("show-banners");
        let count =
            if emblems && !quiet && self.settings.boolean("show-icons-notifications-counter") {
                entry.badge(
                    notices,
                    self.settings
                        .boolean("application-counter-overrides-notifications"),
                )
            } else {
                0
            };
        let progress = emblems && entry.show_progress;
        let urgent = !quiet && (attention || entry.urgent) && !tile.button.has_css_class("focused");
        hints.windows.set_visible(windows > 1);
        if windows > 1 {
            hints.windows.set_label(&windows.to_string());
        }
        hints.badge.set_visible(count > 0);
        if count > 0 {
            let text = if count > 99 {
                String::from("99+")
            } else {
                count.to_string()
            };
            hints.badge.set_label(&text);
        }
        hints.progress.set_visible(progress);
        if progress {
            hints.progress.set_fraction(entry.progress);
        }
        if urgent {
            tile.button.add_css_class("attention");
        } else {
            tile.button.remove_css_class("attention");
        }
        if urgent && self.settings.boolean("dance-urgent-applications") {
            tile.button.add_css_class("pulse");
        } else {
            tile.button.remove_css_class("pulse");
        }

        let mut details = Vec::new();
        if tile.button.has_css_class("pinned") {
            details.push(String::from("Pinned"));
        }
        match windows {
            0 => (),
            1 => details.push(String::from("Running")),
            n => details.push(format!("{n} windows")),
        }
        if urgent {
            details.push(String::from("Needs attention"));
        }
        if count > 0 {
            details.push(format!("Notifications: {count}"));
        }
        if progress {
            details.push(format!("{:.0}%", entry.progress * 100.));
        }
        let status = details.join(", ");
        let title = hints.title.borrow();
        // Never put a GTK tooltip over the live preview.
        let tooltip = (windows == 0).then(|| format!("{title} · {status}"));
        tile.button.set_tooltip_text(tooltip.as_deref());
        tile.button
            .update_property(&[gtk::accessible::Property::Description(&status)]);
    }
}

pub struct Indicators {
    pub title: RefCell<glib::GString>,
    pub indicator: gtk::Box,
    windows: gtk::Label,
    badge: gtk::Label,
    progress: gtk::ProgressBar,
    entry: RefCell<Entry>,
}

impl Indicators {
    pub fn new(overlay: &gtk::Overlay) -> Self {
        let indicator = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        indicator.add_css_class("indicator");
        indicator.set_can_target(false);
        overlay.add_overlay(&indicator);
        // Share the bottom edge so progress never paints over the count.
        let footer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        footer.set_valign(gtk::Align::End);
        footer.set_can_target(false);
        overlay.add_overlay(&footer);
        let windows = gtk::Label::builder()
            .valign(gtk::Align::End)
            .css_classes(["windows"])
            .can_target(false)
            .visible(false)
            .build();
        footer.append(&windows);
        let badge = gtk::Label::builder()
            .halign(gtk::Align::End)
            .valign(gtk::Align::Start)
            .css_classes(["counter"])
            .can_target(false)
            .visible(false)
            .build();
        overlay.add_overlay(&badge);
        let progress = gtk::ProgressBar::builder()
            .valign(gtk::Align::End)
            .hexpand(true)
            .margin_start(3)
            .margin_end(3)
            .margin_bottom(5)
            .can_target(false)
            .visible(false)
            .build();
        footer.append(&progress);
        Self {
            indicator,
            windows,
            badge,
            progress,
            entry: RefCell::default(),
            title: RefCell::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn running_apps_survive_a_client_upgrade_before_logout() {
        let reply = (vec!["editor.desktop"], "editor.desktop", 720).to_variant();
        let state = crate::read_snapshot(reply).unwrap();
        assert_eq!(state.3["editor.desktop"], (1, false, 0));
        assert_eq!(crate::read_snapshot(state.to_variant()), Some(state));
    }

    #[test]
    fn launcher_deltas_expire_and_do_not_mix_publishers() {
        let mut e = Entry::default();
        e.update(
            ":1.2",
            &HashMap::from([
                ("progress".into(), 1.5.to_variant()),
                ("progress-visible".into(), true.to_variant()),
                ("count".into(), 7i64.to_variant()),
            ]),
        );
        assert_eq!(e.progress, 1.);
        assert_eq!(e.badge(2, true), 2);
        e.update(
            ":1.2",
            &HashMap::from([
                ("progress".into(), f64::NAN.to_variant()),
                ("count-visible".into(), true.to_variant()),
            ]),
        );
        assert!(e.show_progress);
        assert_eq!(e.progress, 1.);
        assert_eq!(e.badge(2, true), 7);
        assert_eq!(e.badge(2, false), 9);
        e.update(
            ":1.3",
            &HashMap::from([("urgent".into(), true.to_variant())]),
        );
        assert!(e.urgent && !e.show_progress);
        assert_eq!(e.badge(2, true), 2);
    }
}
