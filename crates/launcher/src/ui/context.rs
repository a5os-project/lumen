//! Pointer, keyboard and assistive-technology access to result actions.
use super::{Action, Intent, Launcher, Page, Row, View};
use crate::favorites;
use gtk::{accessible::Property, gdk, gio, glib, prelude::*};
use std::rc::Rc;

#[derive(Clone, Copy)]
enum Choice {
    Primary,
    Secondary,
    Pin(bool),
    Details,
    WebApp,
}

impl Launcher {
    pub(super) fn describe_selection(&self, row: Option<&Row>) {
        let input = self.entry.text();
        let query = input.trim_start();
        let scope = match self.view.get() {
            _ if self.ask.active() => "Ask",
            _ if self.web.naming() => "Name",
            View::Menu(Page::Home) if query.starts_with('@') => "Search windows",
            View::Menu(Page::Home | Page::Files) if query.starts_with('/') => "Search files",
            View::Menu(Page::Home) if query.starts_with('>') => "Terminal command",
            View::Menu(Page::Home | Page::Capture)
                if query
                    .get(..5)
                    .is_some_and(|s| s.eq_ignore_ascii_case("clip:")) =>
            {
                "Search saved text"
            }
            view => view.placeholder(),
        };
        let mut description = String::new();
        if let Some(row) = row {
            description.push_str(row.title());
            if let Some((_, app)) = row.application()
                && app.duplicate
            {
                description.push_str(&format!(", {}", app.id));
            }
            let detail = match row {
                Row::Ask(line) => line.description(),
                Row::Web(line) => line.description(),
                _ => String::new(),
            };
            if !detail.is_empty() {
                description.push_str(&format!(", {detail}"));
            }
            if let Some((primary, secondary)) = row.shortcuts(self.reviewing.get()) {
                let active = if self.alternate.get() {
                    secondary.unwrap_or(primary)
                } else {
                    primary
                };
                description.push_str(&format!(", Enter to {active}"));
                if secondary.is_some() {
                    description.push_str(", Shift+F10 for actions");
                }
            }
        }
        let properties = [Property::Label(scope), Property::Description(&description)];
        self.entry.update_property(&properties);
        if row.is_none() {
            self.entry
                .reset_relation(gtk::AccessibleRelation::ActiveDescendant);
        }
        if let Some(text) = self.entry.delegate().and_downcast::<gtk::Text>() {
            text.update_property(&properties);
            if row.is_none() {
                text.reset_relation(gtk::AccessibleRelation::ActiveDescendant);
            }
        }
    }

    pub(super) fn wire_context(self: &Rc<Self>) {
        let actions = gio::SimpleActionGroup::new();
        let open =
            gio::SimpleAction::new("actions", Some(&<(u32, i32, i32)>::static_variant_type()));
        let this = self;
        open.connect_activate(glib::clone!(
            #[weak]
            this,
            move |_, args| {
                if let Some((position, x, y)) = args.and_then(glib::Variant::get) {
                    this.open_context(position, Some((x, y)));
                }
            }
        ));
        actions.add_action(&open);
        self.scroller.insert_action_group("results", Some(&actions));
    }

    pub(super) fn close_context(&self) {
        let popup = self.popup.take();
        if let Some(popup) = popup {
            popup.popdown();
        }
    }

    // Keyboard invocation follows the selected item. GTK might not have
    // laid it out yet if the user moved through the list very quickly.
    fn context_position(&self) -> (i32, i32) {
        let mut child = self.scroller.child().and_then(|view| view.first_child());
        while let Some(widget) = child {
            if widget.state_flags().contains(gtk::StateFlags::SELECTED)
                && let Some(bounds) = widget.compute_bounds(&self.scroller)
            {
                return (bounds.center().x() as i32, bounds.center().y() as i32);
            }
            child = widget.next_sibling();
        }
        (self.scroller.width() / 2, self.scroller.height() / 2)
    }

    pub(super) fn open_context(self: &Rc<Self>, pos: u32, at: Option<(i32, i32)>) {
        if self.reviewing.get() || self.dragging.get() || self.popup.borrow().is_some() {
            return;
        }
        let Some(item) = self
            .results
            .item(pos)
            .and_downcast::<glib::BoxedAnyObject>()
        else {
            return;
        };
        let row = item.borrow::<Row>();
        let Some((primary, Some(secondary))) = row.shortcuts(false) else {
            return;
        };
        let (open_icon, other_icon) = match &*row {
            Row::Action(Action::File(_)) => ("document-open-symbolic", "folder-open-symbolic"),
            Row::Action(Action::Clip(_)) => ("edit-copy-symbolic", "list-remove-symbolic"),
            Row::Action(_) => ("edit-copy-symbolic", "accessories-calculator-symbolic"),
            _ => ("go-next-symbolic", "window-new-symbolic"),
        };
        let mut options = vec![
            (primary, open_icon, Choice::Primary),
            (secondary, other_icon, Choice::Secondary),
        ];
        if let Some((_, app)) = row.application() {
            if let Some(pinned) = favorites::pinned(&app.id) {
                options.push((
                    if pinned {
                        "Unpin from Dock"
                    } else {
                        "Pin to Dock"
                    },
                    if pinned {
                        "list-remove-symbolic"
                    } else {
                        "view-pin-symbolic"
                    },
                    Choice::Pin(!pinned),
                ));
            }
            if app.web {
                options.push(("Web App Settings", "emblem-system-symbolic", Choice::WebApp));
            } else if self.catalog.borrow().as_ref().is_some_and(|catalog| {
                catalog
                    .apps
                    .iter()
                    .any(|app| app.id == "org.a5os.Software.desktop")
            }) {
                options.push((
                    "App details in Software",
                    "system-software-install-symbolic",
                    Choice::Details,
                ));
            }
        }

        self.cancel_submit();
        self.selection.set_selected(pos);
        self.update_shortcuts(false);
        let popup = gtk::Popover::builder()
            .accessible_role(gtk::AccessibleRole::Menu)
            .build();
        popup.update_property(&[Property::Label("Result actions")]);
        let content = gtk::Box::new(gtk::Orientation::Vertical, 2);
        for (label, icon, choice) in options {
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            line.append(&gtk::Image::from_icon_name(icon));
            line.append(&gtk::Label::new(Some(label)));
            let button = gtk::Button::builder()
                .child(&line)
                .accessible_role(gtk::AccessibleRole::MenuItem)
                .build();
            button.add_css_class("flat");
            button.update_property(&[Property::Label(label)]);
            let this = self;
            button.connect_clicked(glib::clone!(
                #[weak]
                this,
                #[weak]
                popup,
                #[strong]
                item,
                move |_| {
                    popup.popdown();
                    // A catalog reload, new query or pointer target change
                    // must not redirect a command to a replacement row.
                    if this.window.is_visible()
                        && this.selection.selected_item().as_ref() == Some(item.upcast_ref())
                    {
                        this.context_choice(&item.borrow::<Row>(), choice);
                    }
                }
            ));
            content.append(&button);
        }
        popup.set_child(Some(&content));
        // The scroller also handles arrow keys. Keep navigation inside the
        // popover, including wrapping between the first and last actions.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            content,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| {
                let focus = content.focus_child();
                let next = match key {
                    gdk::Key::Down => focus
                        .and_then(|w| w.next_sibling())
                        .or_else(|| content.first_child()),
                    gdk::Key::Up => focus
                        .and_then(|w| w.prev_sibling())
                        .or_else(|| content.last_child()),
                    gdk::Key::Home => content.first_child(),
                    gdk::Key::End => content.last_child(),
                    _ => return glib::Propagation::Proceed,
                };
                if let Some(next) = next {
                    next.grab_focus();
                }
                glib::Propagation::Stop
            }
        ));
        popup.add_controller(keys);
        popup.set_parent(&self.scroller);
        let (x, y) = at.unwrap_or_else(|| self.context_position());
        popup.set_pointing_to(Some(&gdk::Rectangle::new(x, y, 1, 1)));
        let this = self;
        popup.connect_closed(glib::clone!(
            #[weak]
            this,
            move |popup| {
                if this.popup.borrow().as_ref() == Some(popup) {
                    this.popup.take();
                    this.entry.grab_focus_without_selecting();
                }
                let popup = popup.clone();
                let weak = Rc::downgrade(&this);
                glib::idle_add_local_once(move || {
                    popup.unparent();
                    // GTK can restore focus to the scroller after ::closed,
                    // especially if pinning rebuilt the visible result set.
                    if let Some(this) = weak.upgrade()
                        && this.window.is_visible()
                        && this.popup.borrow().is_none()
                        && (this.scroller.has_focus()
                            || gtk::prelude::GtkWindowExt::focus(&this.window).is_none())
                    {
                        this.entry.grab_focus_without_selecting();
                    }
                });
            }
        ));
        self.popup.replace(Some(popup.clone()));
        popup.popup();
        content.first_child().unwrap().grab_focus();
    }

    fn context_choice(self: &Rc<Self>, row: &Row, choice: Choice) {
        match choice {
            Choice::Primary | Choice::Secondary => {
                self.update_shortcuts(matches!(choice, Choice::Secondary));
                self.activate(self.selection.selected(), Intent::Open);
            }
            Choice::Pin(pinned) => {
                if let Some((_, app)) = row.application()
                    && let Err(message) = favorites::set_pinned(&app.id, pinned)
                {
                    self.error(message);
                }
            }
            Choice::WebApp => {
                if let Some((_, app)) = row.application() {
                    let id = app.id.clone();
                    self.set_view(View::WebApps);
                    self.web_edit(&id);
                }
            }
            Choice::Details => {
                if let Some((_, app)) = row.application() {
                    self.software_details(&app.id);
                }
            }
        }
    }

    fn software_details(self: &Rc<Self>, id: &str) {
        let Some(bus) = self
            .window
            .application()
            .and_then(|app| app.dbus_connection())
        else {
            self.error("Could not reach Software.");
            return;
        };
        // Same details action and desktop ID as Shell. Software resolves
        // AppStream metadata and owns any subsequent removal confirmation.
        let args = (
            "details",
            vec![(id, "").to_variant()],
            glib::VariantDict::new(None),
        )
            .to_variant();
        self.run_task(
            async move {
                bus.call_future(
                    Some("org.a5os.Software"),
                    "/org/a5os/Software",
                    "org.gtk.Actions",
                    "Activate",
                    Some(&args),
                    None,
                    gio::DBusCallFlags::NONE,
                    3500,
                )
                .await
                .map(|_| ())
                .map_err(|_| "Could not open app details in Software.")
            },
            |this, ()| this.dismiss(),
        );
    }
}
