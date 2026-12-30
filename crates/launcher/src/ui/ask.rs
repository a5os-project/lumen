//! Ask: what `?` sends, the wait and the reply. Each state is a list of rows
//! with notes above and below. Typing never contacts anything.
mod desktop;
mod line;
pub(super) mod notes;
mod review;
mod setup;
mod steps;

pub use line::{Choice, Line};

use super::*;
use desktop::Refusal;
use lumen_ask::{Context, Failure, Plan, Request, TIME_LIMIT};
use notes::{Note, Notes};
use review::{Matches, Review};
use setup::{Missing, Setup};
use std::cell::OnceCell;

/// The length of the search field, including `?`. A request that reaches it may
/// have been cut, which can reverse its meaning.
pub(super) const LIMIT: usize = 1000;
/// An Enter this soon after the rows changed was meant for the rows before.
const TOO_SOON: i64 = 400_000;

pub(super) struct Ask {
    pub(super) head: Notes,
    pub(super) foot: Notes,
    settings: OnceCell<Option<gio::Settings>>,
    setup: RefCell<Option<Rc<Setup>>>,
    loading: Cell<bool>,
    /// A search without results waits to offer the client.
    offer: Cell<bool>,
    state: RefCell<State>,
    attached: RefCell<Attached>,
    lines: RefCell<Vec<Line>>,
    /// Aborting it stops the client.
    task: RefCell<Option<glib::JoinHandle<()>>>,
    /// The run that the person approved. Dismissal does not stop it.
    approved: RefCell<Option<String>>,
    changed_at: Cell<i64>,
    /// Enter is down, so another press is the keyboard repeating it.
    pub(super) enter_down: Cell<bool>,
}

#[derive(Default)]
enum State {
    #[default]
    Off,
    Composing,
    Waiting,
    Answer(Plan),
    /// A file search is not a step. Its results are for the person.
    Files(String, Matches),
    Review(Review),
    Failed(Problem),
}

#[derive(Default)]
struct Attached {
    window: bool,
    text: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Problem {
    Client(Failure),
    /// There is no Shell bridge or no broker.
    Desktop,
    /// The bridge is older than this program.
    OldDesktop,
    Refused(Refusal),
}

/// Everything a state shows.
#[derive(Default)]
struct Page {
    head: Vec<Note>,
    lines: Vec<Line>,
    foot: Vec<Note>,
    selected: u32,
    /// Spoken when the state appears.
    announce: String,
}

impl Ask {
    pub(super) fn new() -> Self {
        Self {
            head: Notes::new("above"),
            foot: Notes::new("below"),
            settings: OnceCell::new(),
            setup: RefCell::default(),
            loading: Cell::default(),
            offer: Cell::default(),
            state: RefCell::default(),
            attached: RefCell::default(),
            lines: RefCell::default(),
            task: RefCell::default(),
            approved: RefCell::default(),
            changed_at: Cell::default(),
            enter_down: Cell::default(),
        }
    }

    pub(super) fn active(&self) -> bool {
        !matches!(*self.state.borrow(), State::Off)
    }

    /// A run goes on while Start is hidden.
    pub(super) fn running(&self) -> bool {
        self.approved.borrow().is_some()
    }

    fn settings(&self) -> Option<&gio::Settings> {
        self.settings
            .get_or_init(setup::settings)
            .as_ref()
            .filter(|settings| settings.boolean("ask-enabled"))
    }

    /// Stops the client if one is running.
    pub(super) fn stop(&self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

fn terminal_line() -> Line {
    Line::new(
        "utilities-terminal-symbolic",
        "Continue in Terminal",
        Choice::Terminal,
    )
    .enter("Open Terminal")
}

fn terminal_note(name: &str) -> Note {
    Note::Ours(format!(
        "The terminal opens {name} with its own permission prompts. It can use everything that you can."
    ))
}

fn settings_line() -> Line {
    Line::new(
        "preferences-system-symbolic",
        "Open Settings → AI",
        Choice::Settings,
    )
    .enter("Open Settings")
}

/// An installation without the sandbox is missing a package or an update.
fn no_sandbox(name: &str) -> (String, Line) {
    let line = Line::new(
        "software-update-available-symbolic",
        "Open Settings → Updates",
        Choice::Updates,
    );
    (
        format!(
            "Ask needs the A5OS sandbox, which is not installed. {name} never answers outside it. Install the newest updates, or reinstall a5os-apps. Nothing was sent."
        ),
        line.enter("Open Settings"),
    )
}

impl Launcher {
    fn bus(&self) -> Option<gio::DBusConnection> {
        self.window.application()?.dbus_connection()
    }

    fn ask_text(&self) -> String {
        let text = self.entry.text();
        let text = text.trim();
        text.strip_prefix('?').unwrap_or(text).trim().into()
    }

    /// Whether `?` means Ask here.
    pub(super) fn ask_compose(self: &Rc<Self>) -> bool {
        match *self.ask.state.borrow() {
            State::Off | State::Composing => {}
            // The text is locked, so this is not a new request.
            _ => return true,
        }
        if self.ask.settings().is_none() {
            return false;
        }
        self.ask.state.replace(State::Composing);
        self.ask_load();
        self.ask_show(false);
        true
    }

    fn ask_load(self: &Rc<Self>) {
        let Some(settings) = self.ask.settings() else {
            return;
        };
        if self.ask.setup.borrow().is_some() || self.ask.loading.replace(true) {
            return;
        }
        let id = settings.string("default-client");
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let setup = gio::spawn_blocking(move || Setup::load(&id)).await;
            let Some(this) = weak.upgrade() else { return };
            this.ask.loading.set(false);
            // Dismissed in the meantime. The next opening reads it again.
            if !this.window.is_visible() {
                return;
            }
            this.ask.setup.replace(setup.ok().map(Rc::new));
            if matches!(*this.ask.state.borrow(), State::Composing) {
                this.ask_show(false);
            } else if this.ask.offer.take() {
                let selected = this.selection.selected_item();
                this.search(selected.and_downcast().as_ref());
            }
        });
    }

    /// The last row after a search without results, once a client is set.
    pub(super) fn ask_offer(self: &Rc<Self>, query: &str) -> Option<Line> {
        self.ask.settings()?;
        if self.ask.setup.borrow().is_none() {
            self.ask.offer.set(true);
            self.ask_load();
            return None;
        }
        let setup = self.ask.setup.borrow();
        let name = &setup.as_ref()?.client.as_ref()?.name;
        let title = format!("Ask {name}");
        let line = Line::new(
            "chat-message-new-symbolic",
            title,
            Choice::Compose(query.into()),
        );
        Some(line.enter("Write request"))
    }

    /// Back to an ordinary search. Forgets everything about the request.
    pub(super) fn ask_leave(&self) {
        self.ask.offer.set(false);
        if !self.ask.active() {
            return;
        }
        self.ask.stop();
        self.ask.state.take();
        self.ask.attached.take();
        self.ask.lines.take();
        self.ask.head.show(vec![]);
        self.ask.foot.show(vec![]);
        self.entry.set_editable(true);
        self.results.remove_all();
    }

    pub(super) fn ask_dismiss(&self) {
        self.ask_leave();
        self.ask.setup.take();
        self.ask.enter_down.set(false);
    }

    fn ask_enter(self: &Rc<Self>, state: State) {
        self.entry.set_editable(matches!(state, State::Composing));
        self.ask.state.replace(state);
        self.ask_show(true);
        self.entry.grab_focus_without_selecting();
        self.entry.set_position(-1);
    }

    /// Returns false if Escape should clear the text as usual.
    pub(super) fn ask_escape(self: &Rc<Self>) -> bool {
        let mut state = self.ask.state.borrow_mut();
        let run = match &mut *state {
            State::Off | State::Composing => return false,
            State::Review(review) => {
                if review.choosing.take().is_some() {
                    // Back to the steps, not to the request.
                    drop(state);
                    self.ask_show(false);
                    return true;
                }
                review.run.as_mut()
            }
            _ => None,
        };
        match run {
            None => {
                drop(state);
                self.ask.stop();
                self.ask_enter(State::Composing);
            }
            Some(run) if run.active => {
                if !std::mem::replace(&mut run.stopping, true)
                    && let Some(bus) = self.bus()
                {
                    desktop::cancel(&bus, &run.id);
                }
                drop(state);
                self.ask_show(true);
            }
            Some(_) => {
                drop(state);
                self.dismiss();
            }
        }
        true
    }

    /// `stay` keeps the selected row if the rows are still the same ones.
    fn ask_show(self: &Rc<Self>, stay: bool) {
        self.close_context();
        let page = self.ask_page();
        let old = self.ask.lines.replace(page.lines.clone());
        let same = old.len() == page.lines.len()
            && old
                .iter()
                .zip(&page.lines)
                .all(|(old, new)| old.choice == new.choice);
        if !same {
            self.ask.changed_at.set(glib::monotonic_time());
        }
        self.browse_controls();
        let position = self.selection.selected();
        if old != page.lines || self.results.n_items() != page.lines.len() as u32 {
            let items: Vec<_> = page
                .lines
                .into_iter()
                .map(|line| glib::BoxedAnyObject::new(Row::Ask(line)))
                .collect();
            self.results.splice(0, self.results.n_items(), &items);
        }
        let loading = self.results.n_items() == 0;
        self.empty.set_text("Loading…");
        self.empty.set_visible(loading);
        self.scroller.set_visible(!loading);
        self.ask.head.show(page.head);
        self.ask.foot.show(page.foot);
        self.ask_fit();
        let selected = if stay && same {
            position
        } else {
            page.selected
        };
        if selected == gtk::INVALID_LIST_POSITION {
            self.selection.set_selected(selected);
        } else {
            if !same {
                self.scroll(self.results.n_items().saturating_sub(1));
            }
            self.select(selected);
        }
        self.update_shortcuts(false);
        self.clear_button();
        if !same && !page.announce.is_empty() {
            self.scroller
                .announce(&page.announce, gtk::AccessibleAnnouncementPriority::Medium);
        }
    }

    /// Quoted text gives way to the rows, since those are what a person approves.
    /// On a very small display the rows scroll, and Cancel and Run stay visible.
    pub(super) fn ask_fit(&self) {
        if !self.ask.active() {
            return;
        }
        let width = self.window.default_width();
        let rows = self.results.n_items() as i32 * ROW_HEIGHT + LIST_PADDING;
        let room = self.home.height.get() - 114;
        let (head, foot) = (&self.ask.head, &self.ask.foot);
        for notes in [head, foot] {
            notes.limit(0);
        }
        let ours = head.height(width) + foot.height(width);
        let text = (room - ours - rows).clamp(0, 260);
        for notes in [head, foot] {
            notes.limit(text);
        }
        let rest = room - head.height(width) - foot.height(width);
        self.scroller.set_max_content_height(rest.clamp(
            2 * ROW_HEIGHT + LIST_PADDING,
            PAGE * ROW_HEIGHT + LIST_PADDING,
        ));
    }

    pub(super) fn ask_page_text(&self, direction: f64) -> bool {
        self.ask.head.page(direction) || self.ask.foot.page(direction)
    }

    fn ask_page(&self) -> self::Page {
        let setup = self.ask.setup.borrow();
        let name = setup
            .as_ref()
            .and_then(|setup| Some(setup.client.as_ref()?.name.clone()))
            .unwrap_or_default();
        match &*self.ask.state.borrow() {
            State::Off => self::Page::default(),
            State::Composing => match setup.as_ref() {
                Some(setup) => self.ask_composing(setup, &name),
                None => self::Page::default(),
            },
            State::Waiting => self::Page {
                head: vec![Note::Busy(format!(
                    "Asking {name}… This can take a minute."
                ))],
                lines: vec![Line::cancel()],
                announce: format!("Asking {name}. Cancel is selected."),
                ..Default::default()
            },
            State::Answer(plan) => {
                let theirs = Note::Theirs {
                    source: format!("{name} says"),
                    text: plan.reply.clone(),
                };
                let (ours, first) = if plan.longer {
                    (
                        Some("This needs a longer session in a terminal."),
                        Line::cancel(),
                    )
                } else {
                    let copy = Line::new("edit-copy-symbolic", "Copy answer", Choice::Copy);
                    (None, copy.enter("Copy"))
                };
                let mut head: Vec<_> = ours
                    .map(|text| Note::Ours(text.into()))
                    .into_iter()
                    .collect();
                if !plan.reply.is_empty() {
                    head.push(theirs);
                }
                self::Page {
                    announce: format!("{} {name} says: {}", ours.unwrap_or_default(), plan.reply),
                    head,
                    lines: vec![first, terminal_line()],
                    foot: vec![terminal_note(&name)],
                    ..Default::default()
                }
            }
            State::Files(words, matches) => steps::files_page(words, matches),
            State::Review(review) => steps::review_page(review, &name),
            State::Failed(problem) => failed(problem, &name),
        }
    }

    fn ask_composing(&self, setup: &Setup, name: &str) -> self::Page {
        let notice = |text: String, line: Line| self::Page {
            announce: text.clone(),
            head: vec![Note::Ours(text)],
            lines: vec![line],
            ..Default::default()
        };
        let client = match setup.ready() {
            Ok(client) => client,
            Err(Missing::Client) => {
                return notice("Choose an AI client to use Ask.".into(), settings_line());
            }
            Err(Missing::Answers) => {
                let text = format!("{name} cannot answer in Lumen. Choose another AI client.");
                return notice(text, settings_line());
            }
            Err(Missing::Program) => {
                return notice(format!("{name} is not installed."), settings_line());
            }
            Err(Missing::Sandbox) => {
                let (text, line) = no_sandbox(name);
                return notice(text, line);
            }
        };
        let attached = self.ask.attached.borrow();
        let state = |on: bool| if on { "On" } else { "Off" };
        let toggle = |on: bool| if on { "Remove" } else { "Add" };
        let mut lines = vec![
            Line::new(
                "chat-message-new-symbolic",
                format!("Ask {name}"),
                Choice::Send,
            )
            .hint(&client.provider)
            .enter("Ask"),
        ];
        let window = self.ask_window();
        if window.is_some() {
            lines.push(
                Line::new(
                    "focus-windows-symbolic",
                    "Add current window",
                    Choice::Window,
                )
                .hint(state(attached.window))
                .enter(toggle(attached.window)),
            );
        }
        lines.push(
            Line::new(
                "edit-paste-symbolic",
                "Add clipboard text",
                Choice::Clipboard,
            )
            .hint(state(attached.text.is_some()))
            .enter(toggle(attached.text.is_some())),
        );
        let mut foot = vec![];
        let mut sent = vec!["your request"];
        if let Some(Context::Window { app, title }) = window.filter(|_| attached.window) {
            sent.push("the name of the current window");
            foot.push(Note::Theirs {
                source: "Current window".into(),
                text: format!("{app} — {title}"),
            });
        }
        if let Some(text) = &attached.text {
            sent.push("the clipboard text");
            foot.push(Note::Theirs {
                source: "Clipboard text".into(),
                text: text.clone(),
            });
        }
        let count = lumen_ask::action_count();
        foot.push(Note::Ours(if self.ask_too_long() {
            format!("Use fewer than {LIMIT} characters. Nothing can be sent.")
        } else {
            format!(
                "Sends {} and a list of {count} desktop actions. {name} may add details about itself and this system.",
                sent.join(", ")
            )
        }));
        self::Page {
            lines,
            foot,
            announce: format!("Ask {name}. Nothing is sent until you press Enter."),
            ..Default::default()
        }
    }

    fn ask_too_long(&self) -> bool {
        self.entry.text().chars().count() >= LIMIT
    }

    /// The window that was in front when Start opened.
    fn ask_window(&self) -> Option<Context> {
        let windows = self.windows.borrow();
        let window = windows.entries().first()?;
        Some(Context::window(&window.app_name, &window.title))
    }

    pub(super) fn ask_activate(self: &Rc<Self>, choice: &Choice, alternate: bool) {
        if *choice == Choice::Cancel {
            self.ask_escape();
            return;
        }
        if glib::monotonic_time() - self.ask.changed_at.get() < TOO_SOON {
            return;
        }
        match choice {
            Choice::Cancel => {}
            Choice::Compose(query) => self.open_prefix(&format!("? {query}")),
            Choice::Send => self.ask_send(),
            Choice::Window => {
                let mut attached = self.ask.attached.borrow_mut();
                attached.window = !attached.window;
                drop(attached);
                self.ask_show(true);
            }
            Choice::Clipboard => self.ask_clipboard(),
            Choice::Close => self.dismiss(),
            Choice::Retry => {
                self.ask.stop();
                self.ask_enter(State::Composing);
            }
            Choice::Settings | Choice::Updates => {
                let panel = match choice {
                    Choice::Updates => &a5os_actions::panels::UPDATES,
                    _ => &a5os_actions::panels::AI,
                };
                match Action::Panel(panel, panel.id).launch() {
                    Ok(()) => self.dismiss(),
                    Err(message) => self.error(message),
                }
            }
            Choice::Step(index) => self.ask_step(*index, alternate),
            Choice::Pick(index) => self.ask_pick(*index),
            Choice::File(file) => self.perform(&Action::File(file.clone()), alternate),
            Choice::Run => self.ask_run(),
            Choice::Remaining => self.ask_remaining(),
            Choice::Terminal => self.ask_terminal(),
            Choice::Copy => {
                if let State::Answer(plan) = &*self.ask.state.borrow() {
                    self.entry.clipboard().set_text(&plan.reply);
                }
                self.dismiss();
            }
        }
    }

    fn ask_clipboard(self: &Rc<Self>) {
        self.error.set_visible(false);
        if self.ask.attached.borrow_mut().text.take().is_some() {
            self.ask_show(true);
            return;
        }
        // The shared task slot keeps Enter from sending before this is read.
        let clipboard = self.entry.clipboard();
        self.run_task(
            async move {
                let missing = "Copy plain text of up to 4 KiB first.";
                let text = clips::read(clipboard)
                    .await
                    .map_err(|refused| match refused {
                        clips::Refused::Private => "Private clipboard text cannot be added.",
                        clips::Refused::NotText => missing,
                    })?;
                // The preview shows exactly what is sent, so characters that
                // it cannot show stay here.
                let text = lumen_ask::readable(&text, usize::MAX);
                if text.is_empty() {
                    return Err(missing);
                }
                Ok(text)
            },
            |this, text| {
                this.ask.attached.borrow_mut().text = Some(text);
                this.ask_show(true);
            },
        );
    }

    fn ask_send(self: &Rc<Self>) {
        let text = self.ask_text();
        let setup = self.ask.setup.borrow().clone();
        let Some(setup) = setup.filter(|setup| setup.ready().is_ok()) else {
            return;
        };
        if text.is_empty() || self.ask_too_long() {
            return;
        }
        // An attachment lasts for one request.
        let attached = self.ask.attached.take();
        let context = self
            .ask_window()
            .filter(|_| attached.window)
            .into_iter()
            .chain(attached.text.map(Context::Text))
            .collect();
        let request = Request { text, context };
        self.error.set_visible(false);
        self.ask_enter(State::Waiting);
        let bus = self.bus();
        let weak = Rc::downgrade(self);
        let task = glib::spawn_future_local(async move {
            let state = async {
                let bus = desktop::ready(bus).await?;
                let client = setup.ready().map_err(|_| Problem::Desktop)?;
                let plan = lumen_ask::ask(&setup.host, client, &request, TIME_LIMIT)
                    .await
                    .map_err(Problem::Client)?;
                let this = weak.upgrade().ok_or(Problem::Desktop)?;
                this.ask_prepare(&bus, plan).await
            }
            .await;
            let Some(this) = weak.upgrade() else { return };
            this.ask.task.take();
            this.ask_enter(state.unwrap_or_else(State::Failed));
        });
        self.ask.task.replace(Some(task));
    }

    /// The client in Ghostty, as if the person had typed the request there.
    fn ask_terminal(self: &Rc<Self>) {
        let setup = self.ask.setup.borrow().clone();
        let Some(setup) = setup else { return };
        let (Some(client), Some(program)) = (&setup.client, &setup.program) else {
            return;
        };
        let ghostty = setup.host.system("/usr/bin/ghostty");
        let mut argv = vec![
            ghostty.as_os_str(),
            "--gtk-single-instance=false".as_ref(),
            "-e".as_ref(),
            program.path.as_os_str(),
        ];
        // One literal argument. The space keeps a request such as “update” or
        // “--help” from being read as a command or an option of the client.
        let text = format!(" {}", self.ask_text());
        if text != " " {
            argv.push(text.as_ref());
        }
        let launcher = gio::SubprocessLauncher::new(gio::SubprocessFlags::NONE);
        launcher.set_cwd(&setup.host.home);
        launcher.setenv("PATH", setup.host.search_path(), true);
        for (name, value) in &client.launch_env {
            launcher.setenv(name, value, true);
        }
        match launcher.spawn(&argv) {
            Ok(_) => self.dismiss(),
            Err(_) => self.error("Could not open Ghostty. Check that it is installed."),
        }
    }
}

fn failed(problem: &Problem, name: &str) -> Page {
    let retry = || {
        Line::new("go-previous-symbolic", "Try again", Choice::Retry)
            .hint("Esc")
            .enter("Edit request")
    };
    let settings = || vec![settings_line()];
    let either = || vec![retry(), settings_line()];
    let mut said = None;
    let mut quote = |source: String, text: &str| {
        said = (!text.is_empty()).then(|| Note::Theirs {
            source,
            text: text.into(),
        });
    };
    let (text, lines) = match problem {
        Problem::Client(Failure::SandboxMissing) => {
            let (text, line) = no_sandbox(name);
            (text, vec![line])
        }
        Problem::Client(Failure::SandboxSignedOut) => (
            format!(
                "Sign in once more to use Ask safely. {name} answers in a sandbox that never sees your own sign-in. Nothing was sent."
            ),
            settings(),
        ),
        Problem::Client(Failure::SandboxSilent) => (
            format!(
                "The sandbox did not respond, so {name} was not asked. Nothing was sent. A locked login keyring can cause this."
            ),
            either(),
        ),
        Problem::Client(Failure::SandboxUnclear) => (
            format!(
                "The sandbox could not check its sign-in for {name}. Nothing was sent. The login keyring may be unavailable."
            ),
            either(),
        ),
        Problem::Client(Failure::Offline) => {
            ("You are offline. Nothing was sent.".into(), vec![retry()])
        }
        Problem::Client(Failure::TimedOut) => (
            "No answer after 60 seconds. Nothing was changed.".into(),
            vec![retry()],
        ),
        Problem::Client(Failure::Stopped(words)) => {
            quote("The sandbox says".into(), words);
            (
                format!("The sandbox stopped before {name} answered. Nothing was changed."),
                either(),
            )
        }
        // A sign-in that the provider no longer accepts ends here too.
        Problem::Client(Failure::Client(words)) => {
            quote(format!("{name} says"), words);
            (
                format!("{name} gave no answer. Nothing was changed."),
                either(),
            )
        }
        Problem::Client(Failure::Tools | Failure::Unusable) => (
            format!("{name}’s reply could not be used. Nothing was changed."),
            vec![retry()],
        ),
        Problem::Refused(refusal) => (refusal.message.clone(), vec![retry()]),
        Problem::Desktop => (
            "Ask needs the A5OS desktop session.".into(),
            vec![Line::close()],
        ),
        Problem::OldDesktop => (
            "Sign out and back in to finish the update. Ask needs the new desktop session.".into(),
            vec![Line::close()],
        ),
    };
    let mut head = vec![Note::Ours(text.clone())];
    head.extend(said);
    self::Page {
        announce: text,
        head,
        lines,
        ..Default::default()
    }
}
