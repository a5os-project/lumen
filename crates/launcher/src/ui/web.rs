//! Install Web App: an address, one look at the site and a few choices. Nothing
//! is contacted before the first Enter and nothing is saved before Install.
//! The same page changes and removes an app later.
mod keys;

use super::*;
use crate::{catalog, favorites};
use ask::{
    Line,
    notes::{Note, Notes},
};
use lumen_webapps::{
    Address, Browser, Found, KNOWN, New, Trouble, WebApp, clean_name, installed, look_up,
};

#[derive(Clone, Debug, PartialEq)]
pub enum Choice {
    LookUp(String),
    Edit(String),
    Install,
    Open,
    Pin,
    Name,
    SetName,
    Profile,
    Shortcut,
    SetShortcut(Option<String>),
    Workspace,
    SetWorkspace(Option<u32>),
    Remove,
    Delete,
    Back,
}

pub(super) struct Web {
    pub(super) head: Notes,
    state: RefCell<State>,
    apps: RefCell<Vec<(WebApp, Option<gdk::Texture>)>>,
    browser: RefCell<Option<Browser>>,
    loaded: Cell<bool>,
    /// Aborting it ends a request to the site.
    task: RefCell<Option<glib::JoinHandle<()>>>,
}

#[derive(Default)]
enum State {
    #[default]
    Address,
    /// Contains the address.
    Waiting(String),
    Form(Box<Form>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Overview,
    Name,
    Shortcut,
    Workspace,
    Remove,
}

struct Form {
    stage: Stage,
    app: App,
    name: String,
    url: String,
    picture: Option<gdk::Texture>,
    shortcut: Option<String>,
    workspace: Option<u32>,
    note: Option<Note>,
    /// The next save, removal or launch is still running.
    busy: bool,
}

enum App {
    New {
        address: Address,
        icon: Vec<u8>,
        separate: bool,
        /// Another app has the same window name in the shared profile.
        twin: bool,
    },
    Installed(WebApp),
}

impl Web {
    pub(super) fn new() -> Self {
        Self {
            head: Notes::new("above"),
            state: RefCell::default(),
            apps: RefCell::default(),
            browser: RefCell::default(),
            loaded: Cell::default(),
            task: RefCell::default(),
        }
    }

    fn stage(&self) -> Option<Stage> {
        match &*self.state.borrow() {
            State::Form(form) => Some(form.stage),
            _ => None,
        }
    }

    pub(super) fn naming(&self) -> bool {
        self.stage() == Some(Stage::Name)
    }

    fn stop(&self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

fn picture(png: &[u8]) -> Option<gdk::Texture> {
    gdk::Texture::from_bytes(&glib::Bytes::from(png)).ok()
}

/// An app with its picture, read off the UI thread.
fn with_picture(app: WebApp) -> (WebApp, Option<gdk::Texture>) {
    let texture = std::fs::read(&app.icon).ok().and_then(|png| picture(&png));
    (app, texture)
}

fn host(url: &str) -> String {
    Address::parse(url).map_or_else(|_| url.into(), |address| address.label)
}

fn workspace_name(workspace: Option<u32>) -> String {
    workspace.map_or_else(|| "Any".into(), |n| n.to_string())
}

fn trouble(reason: Trouble, label: &str) -> Note {
    let why = match reason {
        Trouble::NoHost => format!("There is no site at {label}. Check the spelling."),
        Trouble::NoAnswer => format!("{label} did not answer."),
        Trouble::Certificate => format!("{label} has no valid certificate."),
        Trouble::NoCurl => "Install curl to read names and icons from sites.".into(),
    };
    Note::Warning(format!("{why} You can still install it."))
}

impl Launcher {
    /// Forgets the page. An installation that has started still finishes.
    pub(super) fn web_reset(&self) {
        self.web.stop();
        self.web.state.take();
        self.web.apps.take();
        self.web.loaded.set(false);
        self.web.head.show(vec![]);
        self.entry.set_editable(true);
    }

    pub(super) fn web_load(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let loaded = gio::spawn_blocking(|| {
                let apps: Vec<_> = installed().into_iter().map(with_picture).collect();
                (Browser::find(), apps)
            });
            let Ok((browser, apps)) = loaded.await else {
                return;
            };
            let Some(this) = weak.upgrade() else { return };
            if this.view.get() != View::WebApps {
                return;
            }
            this.web.browser.replace(browser);
            this.web.apps.replace(apps);
            this.web.loaded.set(true);
            if matches!(*this.web.state.borrow(), State::Address) {
                this.web_typed();
            }
        });
    }

    fn web_rows(self: &Rc<Self>, head: Vec<Note>, lines: Vec<Line<Choice>>, selected: usize) {
        self.web.head.show(head);
        self.show(lines.into_iter().map(Row::Web).collect(), "", None);
        self.select(selected as u32);
        self.web_fit();
    }

    /// The rows scroll on a short display. Our text above them never does.
    pub(super) fn web_fit(&self) {
        if self.view.get() != View::WebApps {
            return;
        }
        let head = self.web.head.height(self.window.default_width());
        let room = self.home.height.get() - 114 - head;
        self.scroller.set_max_content_height(
            room.clamp(2 * ROW_HEIGHT + LIST_PADDING, 9 * ROW_HEIGHT + LIST_PADDING),
        );
    }

    /// The field changed. It holds an address or a name.
    pub(super) fn web_typed(self: &Rc<Self>) {
        let text = self.entry.text();
        match &*self.web.state.borrow() {
            State::Address => {}
            State::Form(form) if form.stage == Stage::Name => {
                let name = clean_name(&text);
                let line = if name.is_empty() {
                    None
                } else {
                    let title = format!("Save “{name}”");
                    Some(Line::new("object-select-symbolic", title, Choice::SetName).enter("Save"))
                };
                let rows = line.into_iter().map(Row::Web).collect();
                self.web.head.show(vec![]);
                self.show(rows, "Type a name", None);
                return;
            }
            _ => return,
        }
        self.web.head.show(vec![]);
        if !self.web.loaded.get() {
            self.show(vec![], "Loading…", None);
            return;
        }
        let query = text.trim();
        let term = lumen_search::normalize(query);
        let mut lines = Vec::new();
        let address = Address::parse(query);
        let browser = self.web.browser.borrow().is_some();
        if let Ok(address) = &address
            && browser
        {
            let title = format!("Look up {}", address.label);
            let line = Line::new(
                "web-browser-symbolic",
                title,
                Choice::LookUp(address.url.clone()),
            );
            lines.push(line.enter("Look up"));
        }
        let apps = self.web.apps.borrow();
        let hosts: Vec<_> = apps.iter().map(|(app, _)| host(&app.url)).collect();
        for ((app, picture), host) in apps.iter().zip(&hosts) {
            // Part of the name or of the address, or the whole address.
            let same = address.as_ref().is_ok_and(|address| address.label == *host);
            if same
                || lumen_search::normalize(&app.name).contains(&term)
                || host.contains(&query.to_lowercase())
            {
                let choice = Choice::Edit(app.id.clone());
                let mut line = Line::new("web-browser-symbolic", &app.name, choice);
                line.image = picture.clone();
                line.detail = host.clone();
                lines.push(line.hint("Installed").enter("Settings"));
            }
        }
        for known in &KNOWN {
            let label = host(known.url);
            if browser
                && !hosts.contains(&label)
                && lumen_search::normalize(known.name).contains(&term)
            {
                let choice = Choice::LookUp(known.url.into());
                let line = Line::new("list-add-symbolic", known.name, choice);
                lines.push(line.hint(label).enter("Look up"));
            }
        }
        let mut rows: Vec<_> = lines.into_iter().map(Row::Web).collect();
        if !browser {
            // Installed apps can still be changed and removed.
            let note = "New web apps need Chromium or Google Chrome.";
            self.web.head.show(vec![Note::Warning(note.into())]);
            rows.push(Row::Action(Action::SearchSoftware("Chromium".into())));
        }
        self.show(rows, address.err().unwrap_or_default(), None);
        self.web_fit();
    }

    fn web_look_up(self: &Rc<Self>, url: &str) {
        let Ok(address) = Address::parse(url) else {
            return;
        };
        let label = address.label.clone();
        self.web.state.replace(State::Waiting(url.into()));
        self.entry.set_editable(false);
        self.entry.set_text(url);
        let cancel = Line::new("go-previous-symbolic", "Cancel", Choice::Back);
        let note = Note::Busy(format!("Looking up {label}…"));
        self.web_rows(vec![note], vec![cancel.hint("Esc").enter("Cancel")], 0);
        let apps: Vec<_> = self
            .web
            .apps
            .borrow()
            .iter()
            .map(|(app, _)| app.clone())
            .collect();
        let browser = self.web.browser.borrow().clone();
        self.web_task(
            async move {
                let Found {
                    name,
                    icon,
                    trouble,
                } = look_up(&address).await;
                gio::spawn_blocking(move || {
                    let twin = browser
                        .as_ref()
                        .and_then(|browser| New::twin(&address, browser, &apps))
                        .map(|app| app.name.clone());
                    (address, name, picture(&icon), icon, trouble, twin)
                })
                .await
                .map_err(|_| "Could not read the site.")
            },
            |this, (address, name, picture, icon, reason, twin)| {
                let note = match (&twin, reason) {
                    (_, Some(reason)) => Some(trouble(reason, &address.label)),
                    (Some(other), None) => Some(Note::Ours(format!(
                        "{other} already uses this address, so this app gets a separate profile."
                    ))),
                    _ => None,
                };
                let form = Form {
                    stage: Stage::Overview,
                    name,
                    url: address.url.clone(),
                    picture,
                    shortcut: None,
                    workspace: None,
                    note,
                    busy: false,
                    app: App::New {
                        address,
                        icon,
                        separate: twin.is_some(),
                        twin: twin.is_some(),
                    },
                };
                this.web.state.replace(State::Form(Box::new(form)));
                this.web_form(0);
            },
        );
    }

    /// Opens the page of an installed app, also from its menu in the results.
    pub(super) fn web_edit(self: &Rc<Self>, id: &str) {
        let id = id.to_owned();
        self.web_task(
            async move {
                gio::spawn_blocking(move || WebApp::load(&id).map(with_picture))
                    .await
                    .ok()
                    .flatten()
                    .ok_or("This web app is no longer installed.")
            },
            |this, (app, picture)| this.web_installed(app, picture, None),
        );
    }

    fn web_installed(
        self: &Rc<Self>,
        app: WebApp,
        picture: Option<gdk::Texture>,
        note: Option<Note>,
    ) {
        let form = Form {
            stage: Stage::Overview,
            name: app.name.clone(),
            url: app.url.clone(),
            picture,
            shortcut: app.shortcut.clone(),
            workspace: app.workspace,
            note,
            busy: false,
            app: App::Installed(app),
        };
        self.web.state.replace(State::Form(Box::new(form)));
        self.web_form(0);
    }

    fn web_task<T: 'static>(
        self: &Rc<Self>,
        work: impl Future<Output = Result<T, &'static str>> + 'static,
        finish: impl FnOnce(&Rc<Self>, T) + 'static,
    ) {
        self.web.stop();
        let weak = Rc::downgrade(self);
        let task = glib::spawn_future_local(async move {
            let result = work.await;
            let Some(this) = weak.upgrade() else { return };
            this.web.task.take();
            match result {
                Ok(value) => finish(&this, value),
                Err(message) => this.web_failed(message),
            }
        });
        self.web.task.replace(Some(task));
    }

    fn web_failed(self: &Rc<Self>, message: &str) {
        let mut state = self.web.state.borrow_mut();
        if let State::Form(form) = &mut *state {
            form.busy = false;
            form.stage = Stage::Overview;
            form.note = Some(Note::Warning(message.into()));
            drop(state);
            self.web_form(0);
        } else {
            drop(state);
            self.error(message);
        }
    }

    /// Shows the current stage of the form.
    fn web_form(self: &Rc<Self>, selected: usize) {
        let state = self.web.state.borrow();
        let State::Form(form) = &*state else { return };
        let (text, placeholder) = match form.stage {
            Stage::Name => (form.name.clone(), "Name"),
            _ => (form.url.clone(), View::WebApps.placeholder()),
        };
        let naming = form.stage == Stage::Name;
        let head = form.note.clone().into_iter().collect();
        let lines = self.web_lines(form);
        drop(state);
        self.entry.set_placeholder_text(Some(placeholder));
        self.entry.set_editable(naming);
        if self.entry.text() != text {
            self.entry.set_text(&text);
        }
        if naming {
            self.web_typed();
            self.entry.grab_focus();
            return;
        }
        self.entry.grab_focus_without_selecting();
        self.entry.set_position(-1);
        self.web_rows(head, lines, selected);
    }

    fn web_lines(&self, form: &Form) -> Vec<Line<Choice>> {
        let name = &form.name;
        let shortcut = form.shortcut.as_deref().map(keys::label);
        match form.stage {
            Stage::Name => vec![],
            Stage::Shortcut => vec![
                Line::new("go-previous-symbolic", "Cancel", Choice::Back)
                    .hint("Esc")
                    .enter("Cancel"),
                Line::new(
                    "edit-clear-symbolic",
                    "No shortcut",
                    Choice::SetShortcut(None),
                )
                .enter("Remove the shortcut"),
            ],
            Stage::Workspace => (0..=keys::workspaces())
                .map(|n| {
                    let workspace = (n > 0).then_some(n);
                    let title = match workspace {
                        Some(n) => format!("Workspace {n}"),
                        None => "Any workspace".into(),
                    };
                    let choice = Choice::SetWorkspace(workspace);
                    let mut line =
                        Line::new("focus-windows-symbolic", title, choice).enter("Choose");
                    if workspace.is_none() {
                        line.detail = "Opens where you are".into();
                    }
                    if workspace == form.workspace {
                        line = line.hint("Current");
                    }
                    line
                })
                .collect(),
            Stage::Remove => vec![
                Line::new("go-previous-symbolic", "Cancel", Choice::Back)
                    .hint("Esc")
                    .enter("Cancel"),
                Line::new(
                    "user-trash-symbolic",
                    format!("Remove {name}"),
                    Choice::Delete,
                )
                .enter("Remove"),
            ],
            Stage::Overview => {
                let browser = self.web.browser.borrow();
                let browser = browser.as_ref().map_or("your browser", |b| b.name.as_str());
                let mut first = match &form.app {
                    App::New { .. } => {
                        let title = format!("Install {name}");
                        Line::new("web-browser-symbolic", title, Choice::Install).enter("Install")
                    }
                    App::Installed(_) => {
                        let title = format!("Open {name}");
                        Line::new("web-browser-symbolic", title, Choice::Open).enter("Open")
                    }
                };
                first.image = form.picture.clone();
                let mut lines = vec![first];
                if let App::Installed(app) = &form.app
                    && favorites::pinned(&app.id) == Some(false)
                {
                    lines.push(
                        Line::new("view-pin-symbolic", "Pin to Dock", Choice::Pin).enter("Pin"),
                    );
                }
                lines.push(
                    Line::new("document-edit-symbolic", "Name", Choice::Name)
                        .hint(name)
                        .enter("Change"),
                );
                let (separate, action) = match &form.app {
                    App::New { twin: true, .. } => (true, None),
                    App::New { separate: true, .. } => (true, Some("Share sign-ins")),
                    App::New { .. } => (false, Some("Use a separate profile")),
                    App::Installed(app) => (app.profile.is_some(), None),
                };
                let mut profile = Line::new("system-users-symbolic", "Profile", Choice::Profile);
                profile.detail = if separate {
                    "Its own sign-ins and extensions".into()
                } else {
                    format!("Uses your sign-ins from {browser}")
                };
                profile.enter = action.map(|action| (action, None));
                lines.push(profile.hint(if separate { "Separate" } else { "Shared" }));
                lines.push(
                    Line::new("input-keyboard-symbolic", "Shortcut", Choice::Shortcut)
                        .hint(shortcut.unwrap_or_else(|| "None".into()))
                        .enter("Change"),
                );
                lines.push(
                    Line::new("focus-windows-symbolic", "Workspace", Choice::Workspace)
                        .hint(workspace_name(form.workspace))
                        .enter("Change"),
                );
                lines.push(match &form.app {
                    App::New { .. } => Line::new("go-previous-symbolic", "Cancel", Choice::Back)
                        .hint("Esc")
                        .enter("Cancel"),
                    App::Installed(_) => Line::new(
                        "user-trash-symbolic",
                        format!("Remove {name}"),
                        Choice::Remove,
                    )
                    .enter("Review"),
                });
                lines
            }
        }
    }

    /// The row of a choice, to return to it after a change.
    fn web_position(&self, choice: &Choice) -> usize {
        let state = self.web.state.borrow();
        let State::Form(form) = &*state else { return 0 };
        self.web_lines(form)
            .iter()
            .position(|line| line.choice == *choice)
            .unwrap_or(0)
    }

    fn web_stage(self: &Rc<Self>, stage: Stage, note: Option<Note>) {
        let mut state = self.web.state.borrow_mut();
        let State::Form(form) = &mut *state else {
            return;
        };
        let selected = match stage {
            Stage::Workspace => form.workspace.unwrap_or(0) as usize,
            _ => 0,
        };
        form.stage = stage;
        form.note = note;
        drop(state);
        self.web_form(selected);
    }

    /// Applies a change and returns to the overview. An installed app saves it
    /// at once, so closing Start loses nothing.
    fn web_change(self: &Rc<Self>, row: Choice, change: impl FnOnce(&mut Form)) {
        let mut state = self.web.state.borrow_mut();
        let State::Form(form) = &mut *state else {
            return;
        };
        change(form);
        form.stage = Stage::Overview;
        form.note = None;
        let save = match &mut form.app {
            App::Installed(app) => {
                app.name.clone_from(&form.name);
                app.shortcut.clone_from(&form.shortcut);
                app.workspace = form.workspace;
                Some(app.clone())
            }
            App::New { .. } => None,
        };
        form.busy = save.is_some();
        drop(state);
        self.web_form(self.web_position(&row));
        if let Some(app) = save {
            self.web_task(
                async move {
                    gio::spawn_blocking(move || app.save())
                        .await
                        .unwrap_or(Err("Could not save the app."))
                },
                |this, ()| this.web_idle(),
            );
        }
    }

    fn web_idle(&self) {
        if let State::Form(form) = &mut *self.web.state.borrow_mut() {
            form.busy = false;
        }
    }

    pub(super) fn web_activate(self: &Rc<Self>, choice: &Choice) {
        if let State::Form(form) = &*self.web.state.borrow()
            && form.busy
        {
            return;
        }
        match choice {
            Choice::LookUp(url) => self.web_look_up(url),
            Choice::Edit(id) => self.web_edit(id),
            Choice::Back => {
                self.web_escape();
            }
            Choice::Install => self.web_install(),
            Choice::Open => self.web_open(),
            Choice::Pin => {
                let id = self.web_app().map(|app| app.id);
                let result = id.map_or(Ok(()), |id| favorites::set_pinned(&id, true));
                let note = match result {
                    Ok(()) => Note::Ours("Pinned to the dock.".into()),
                    Err(message) => Note::Warning(message.into()),
                };
                self.web_stage(Stage::Overview, Some(note));
            }
            Choice::Name => self.web_stage(Stage::Name, None),
            Choice::SetName => {
                let name = clean_name(&self.entry.text());
                self.web_change(Choice::Name, |form| form.name = name);
            }
            Choice::Profile => {
                let state = self.web.state.borrow();
                let fixed = !matches!(
                    &*state,
                    State::Form(form) if matches!(form.app, App::New { twin: false, .. })
                );
                drop(state);
                if !fixed {
                    self.web_change(Choice::Profile, |form| {
                        if let App::New { separate, .. } = &mut form.app {
                            *separate = !*separate;
                        }
                    });
                }
            }
            Choice::Shortcut => self.web_stage(
                Stage::Shortcut,
                Some(Note::Ours("Press the keys, such as Super+Shift+C.".into())),
            ),
            Choice::SetShortcut(shortcut) => {
                let shortcut = shortcut.clone();
                self.web_change(Choice::Shortcut, |form| form.shortcut = shortcut);
            }
            Choice::Workspace => self.web_stage(Stage::Workspace, None),
            Choice::SetWorkspace(workspace) => {
                self.web_change(Choice::Workspace, |form| form.workspace = *workspace);
            }
            Choice::Remove => {
                let Some(app) = self.web_app() else { return };
                let text = if app.profile.is_some() {
                    format!(
                        "Remove {}? This also deletes its separate profile with all sign-ins, history and site data. You cannot undo this.",
                        app.name
                    )
                } else {
                    format!(
                        "Remove {}? Your sign-ins and site data stay in the browser.",
                        app.name
                    )
                };
                self.web_stage(Stage::Remove, Some(Note::Warning(text)));
            }
            Choice::Delete => self.web_delete(),
        }
    }

    fn web_app(&self) -> Option<WebApp> {
        match &*self.web.state.borrow() {
            State::Form(form) => match &form.app {
                App::Installed(app) => Some(app.clone()),
                App::New { .. } => None,
            },
            _ => None,
        }
    }

    fn web_install(self: &Rc<Self>) {
        let mut state = self.web.state.borrow_mut();
        let State::Form(form) = &mut *state else {
            return;
        };
        let App::New {
            address,
            icon,
            separate,
            ..
        } = &form.app
        else {
            return;
        };
        let Some(browser) = self.web.browser.borrow().clone() else {
            return;
        };
        let new = New {
            address: address.clone(),
            name: form.name.clone(),
            icon: icon.clone(),
            separate: *separate,
            shortcut: form.shortcut.clone(),
            workspace: form.workspace,
        };
        let picture = form.picture.clone();
        form.busy = true;
        drop(state);
        self.web_task(
            async move {
                gio::spawn_blocking(move || new.install(&browser))
                    .await
                    .unwrap_or(Err("Could not save the app."))
            },
            |this, app| {
                let text = format!("{} is installed.", app.name);
                this.web_installed(app, picture, Some(Note::Ours(text.clone())));
                this.scroller
                    .announce(&text, gtk::AccessibleAnnouncementPriority::Medium);
            },
        );
    }

    /// Shell knows a new launcher only after some seconds. A window that opens
    /// before that would belong to the browser, so the extension waits for it.
    fn web_open(self: &Rc<Self>) {
        let Some(app) = self.web_app() else { return };
        let bus = self.window.application().and_then(|a| a.dbus_connection());
        if let State::Form(form) = &mut *self.web.state.borrow_mut() {
            form.busy = true;
        }
        self.web
            .head
            .show(vec![Note::Busy(format!("Opening {}…", app.name))]);
        self.web_fit();
        let context = WidgetExt::display(&self.window).app_launch_context();
        self.web_task(
            async move {
                if let Some(bus) = bus {
                    let reply = bus.call_future(
                        Some("org.gnome.Shell"),
                        "/io/github/lumen/Windows",
                        "io.github.lumen.Windows",
                        "OpenWebApp",
                        Some(&(&app.id,).to_variant()),
                        Some(&<(bool,)>::static_variant_type()),
                        gio::DBusCallFlags::NO_AUTO_START,
                        12_000,
                    );
                    if reply.await.ok().and_then(|reply| reply.get()) == Some((true,)) {
                        return Ok(());
                    }
                }
                // Without the extension the app still opens.
                catalog::lookup(&app.id)
                    .ok_or("Could not open the app. Check that its browser is installed.")?
                    .launch(&[], Some(&context))
                    .map_err(|_| "Could not open the app.")
            },
            |this, ()| this.dismiss(),
        );
    }

    fn web_delete(self: &Rc<Self>) {
        let Some(app) = self.web_app() else { return };
        if let State::Form(form) = &mut *self.web.state.borrow_mut() {
            form.busy = true;
        }
        let id = app.id.clone();
        let name = app.name.clone();
        self.web_task(
            async move {
                gio::spawn_blocking(move || app.remove())
                    .await
                    .unwrap_or(Err("Could not remove the app."))
            },
            move |this, ()| {
                // Its ID never comes back, so a pin would only be a leftover.
                if favorites::pinned(&id) == Some(true) {
                    let _ = favorites::set_pinned(&id, false);
                }
                this.web_leave_form(String::new());
                this.scroller.announce(
                    &format!("{name} is removed."),
                    gtk::AccessibleAnnouncementPriority::Medium,
                );
            },
        );
    }

    /// Back to the address field and a fresh list.
    fn web_leave_form(self: &Rc<Self>, text: String) {
        self.web_reset();
        self.web_load();
        self.entry
            .set_placeholder_text(Some(View::WebApps.placeholder()));
        if self.entry.text() == text {
            self.web_typed();
        } else {
            self.entry.set_text(&text);
        }
        self.entry.grab_focus_without_selecting();
        self.entry.set_position(-1);
    }

    /// Returns false if Escape should clear the text or leave as usual.
    pub(super) fn web_escape(self: &Rc<Self>) -> bool {
        let (stage, text) = match &*self.web.state.borrow() {
            State::Address => return false,
            State::Waiting(url) => (Stage::Overview, url.clone()),
            State::Form(form) => {
                let text = match &form.app {
                    App::New { .. } => form.url.clone(),
                    App::Installed(_) => String::new(),
                };
                (form.stage, text)
            }
        };
        let row = match stage {
            Stage::Overview => {
                self.web_leave_form(text);
                return true;
            }
            Stage::Name => Choice::Name,
            Stage::Shortcut => Choice::Shortcut,
            Stage::Workspace => Choice::Workspace,
            Stage::Remove => Choice::Remove,
        };
        self.web_stage(Stage::Overview, None);
        self.select(self.web_position(&row) as u32);
        true
    }

    /// Keys for a new shortcut, and an empty name that is not a way back.
    pub(super) fn web_key(
        self: &Rc<Self>,
        controller: &gtk::EventControllerKey,
        key: gdk::Key,
        state: gdk::ModifierType,
    ) -> Option<glib::Propagation> {
        use gdk::Key;
        match self.web.stage()? {
            Stage::Name if matches!(key, Key::BackSpace | Key::Left | Key::Right) => {
                return Some(glib::Propagation::Proceed);
            }
            Stage::Shortcut => {}
            _ => return None,
        }
        let modifier = controller
            .current_event()
            .and_then(|event| event.downcast::<gdk::KeyEvent>().ok())
            .is_some_and(|event| event.is_modifier());
        if modifier {
            return Some(glib::Propagation::Proceed);
        }
        let held = state & gtk::accelerator_get_default_mod_mask();
        if held.is_empty()
            && matches!(
                key,
                Key::Escape | Key::Return | Key::KP_Enter | Key::ISO_Enter | Key::Up | Key::Down
            )
        {
            return None;
        }
        let own = self.web_app().map(|app| app.id);
        let apps: Vec<_> = self
            .web
            .apps
            .borrow()
            .iter()
            .map(|(app, _)| app.clone())
            .filter(|app| Some(&app.id) != own.as_ref())
            .collect();
        match keys::choose(key, held, &apps) {
            Ok(accel) => self.web_activate(&Choice::SetShortcut(Some(accel))),
            Err(message) => self.web_stage(Stage::Shortcut, Some(Note::Warning(message))),
        }
        Some(glib::Propagation::Stop)
    }
}
