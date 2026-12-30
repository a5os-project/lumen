//! From a plan to an approved run. Lookups are resolved here, on this
//! computer, before the person sees the steps.
use super::{
    Choice, Line, Note, Page, Problem, State, desktop,
    review::{Found, Matches, Proposal, Review, Run, steps},
};
use crate::{files::FileHit, ui::Launcher};
use a5os_actions::{StepResult, plain};
use gtk::{gio, glib, prelude::*};
use lumen_ask::{Lookup, Plan, Step, quoted};
use lumen_search::Match;
use std::rc::Rc;

const MATCHES: usize = 24;
/// Files listed for a search, so that Cancel stays in view.
const LISTED: usize = 5;

impl Launcher {
    /// What the person sees for a plan.
    pub(super) async fn ask_prepare(
        self: &Rc<Self>,
        bus: &gio::DBusConnection,
        plan: Plan,
    ) -> Result<State, Problem> {
        if plan.steps.is_empty() {
            return Ok(State::Answer(plan));
        }
        if let [step] = &plan.steps[..]
            && let Some(words) = step.search()
        {
            let matches = desktop::find_files(bus, words, true).await;
            return Ok(State::Files(words.into(), matches));
        }
        let mut proposals = Vec::with_capacity(plan.steps.len());
        for step in plan.steps {
            let matches = match &step {
                Step::Exact(_) => Matches::default(),
                Step::Find(action, Lookup::File { find, .. }) => {
                    let folders = *action == a5os_actions::ActionId::FilesReveal;
                    desktop::find_files(bus, find, folders).await
                }
                Step::Find(_, lookup) => self.ask_matches(lookup),
            };
            let mut proposal = Proposal::new(step, matches);
            if let Some(step) = proposal.exact() {
                proposal.described = Some(desktop::describe(bus, &step).await?);
            }
            proposals.push(proposal);
        }
        Ok(State::Review(Review {
            steps: proposals,
            reply: plan.reply,
            choosing: None,
            run: None,
            file_changed: false,
        }))
    }

    /// Windows and apps come from the lists that this opening already has.
    fn ask_matches(&self, lookup: &Lookup) -> Matches {
        let catalog = self.catalog.borrow();
        let Some(catalog) = catalog.as_ref() else {
            return Matches::default();
        };
        let windows = self.windows.borrow();
        let list = match lookup {
            // The space makes a number part of the words, not a workspace.
            Lookup::Window(words) => catalog
                .index
                .search_all(&format!("@ {words}"), &windows)
                .into_iter()
                .filter_map(|hit| match hit {
                    Match::Window { index, .. } => Some(&windows.entries()[index]),
                    Match::App(_) => None,
                })
                .map(|window| Found {
                    target: window.id.clone(),
                    name: plain(&window.title),
                    detail: plain(&window.app_name),
                    modified: 0,
                })
                .take(MATCHES)
                .collect(),
            Lookup::App(words) => catalog
                .index
                .search(words)
                .into_iter()
                .map(|hit| &catalog.apps[hit.index])
                .map(|app| Found {
                    target: app.id.clone(),
                    name: plain(&app.name),
                    detail: plain(app.description.as_deref().unwrap_or(&app.id)),
                    modified: 0,
                })
                .take(MATCHES)
                .collect(),
            Lookup::File { .. } => vec![],
        };
        Matches {
            list,
            complete: true,
        }
    }

    pub(super) fn ask_step(self: &Rc<Self>, index: usize, alternate: bool) {
        if let State::Review(review) = &mut *self.ask.state.borrow_mut()
            && let Some(step) = review.steps.get_mut(index)
        {
            if step.has_choice() && !alternate {
                review.choosing = Some(index);
            } else if step.can_run() {
                step.skipped = !step.skipped;
            }
        }
        self.ask_show(true);
    }

    pub(super) fn ask_pick(self: &Rc<Self>, choice: usize) {
        let mut picked = None;
        if let State::Review(review) = &mut *self.ask.state.borrow_mut()
            && let Some(index) = review.choosing.take()
        {
            review.steps[index].choose(choice);
            picked = Some(index as u32);
        }
        self.ask_show(false);
        // Show what changed. Running it still takes a move and an Enter.
        if let Some(index) = picked {
            self.select(index);
        }
        let Some(bus) = self.bus() else { return };
        self.ask.stop();
        let weak = Rc::downgrade(self);
        self.ask
            .task
            .replace(Some(glib::spawn_future_local(async move {
                // Another pick replaces this task, so look for every open step.
                while let Some(this) = weak.upgrade() {
                    let Some((index, step)) = this.ask_undescribed() else {
                        break;
                    };
                    let described = desktop::describe(&bus, &step).await;
                    match (described, &mut *this.ask.state.borrow_mut()) {
                        (Ok(described), State::Review(review)) => {
                            // Never describe one match and run another.
                            let proposal = &mut review.steps[index];
                            if proposal.exact().as_ref() == Some(&step) {
                                proposal.described = Some(described);
                            }
                        }
                        (Err(problem), state) => *state = State::Failed(problem),
                        _ => break,
                    }
                    // Run appears once every step says what it would do. That
                    // starts the time to read it, and must not move the person
                    // to another row.
                    let position = this.selection.selected();
                    let row = |lines: &[Line]| Some(lines.get(position as usize)?.choice.clone());
                    let before = row(&this.ask.lines.borrow());
                    this.ask_show(true);
                    if before.is_some() && row(&this.ask.lines.borrow()) == before {
                        this.select(position);
                    }
                }
            })));
    }

    /// Hands the approved steps to the broker, once and all together.
    pub(super) fn ask_run(self: &Rc<Self>) {
        let Some(bus) = self.bus() else { return };
        let state = self.ask.state.take();
        let State::Review(mut review) = state else {
            self.ask.state.replace(state);
            return;
        };
        let plan = review.approve();
        if plan.is_empty() {
            self.ask.state.replace(State::Review(review));
            return;
        }
        let id = glib::uuid_string_random().to_string();
        review.run = Some(Run {
            id: id.clone(),
            active: true,
            stopping: false,
        });
        self.ask.state.replace(State::Review(review));
        self.ask.approved.replace(Some(id.clone()));
        self.ask_show(false);
        // Not in the task slot: the person approved this, so it goes on when a
        // step takes the focus and Start hides.
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let current = weak.clone();
            let progress = desktop::progress(&bus, &id, {
                let id = id.clone();
                move |step, state| {
                    if let Some(this) = current.upgrade() {
                        this.ask_progress(&id, step, state);
                    }
                }
            });
            let results = desktop::run(&bus, &id, &plan).await;
            drop(progress);
            let Some(this) = weak.upgrade() else { return };
            this.ask.approved.take();
            this.ask_finished(&id, results);
            this.update_idle_exit();
        });
    }

    /// Runs `change` if the review of this run is still open.
    fn ask_run_shown(&self, id: &str, change: impl FnOnce(&mut Review)) -> bool {
        if let State::Review(review) = &mut *self.ask.state.borrow_mut()
            && review.run.as_ref().is_some_and(|run| run.id == id)
        {
            change(review);
            return true;
        }
        false
    }

    fn ask_progress(self: &Rc<Self>, id: &str, step: u32, state: &str) {
        if self.ask_run_shown(id, |review| review.advance(step, state)) {
            self.ask_show(true);
        }
    }

    fn ask_finished(self: &Rc<Self>, id: &str, results: Result<Vec<StepResult>, Problem>) {
        // A step that takes the focus hides Start. Say only what went wrong,
        // without names, because anyone can see a notification.
        let failure = match &results {
            Ok(results) => results
                .iter()
                .position(|result| matches!(result, StepResult::Failed { .. }))
                .map(|step| {
                    (
                        format!("Ask stopped at step {} of {}", step + 1, results.len()),
                        "Finished steps stay as they are.",
                    )
                }),
            Err(_) => Some((
                "Ask could not finish".into(),
                "The desktop did not run every approved step.",
            )),
        };
        let shown = match results {
            Ok(results) => {
                let shown = self.ask_run_shown(id, |review| {
                    review.finish(results);
                    review.run.as_mut().expect("just checked").active = false;
                });
                if shown {
                    self.ask_show(false);
                }
                shown
            }
            Err(problem) => {
                let shown = self.ask_run_shown(id, |_| {});
                if shown {
                    self.ask_enter(State::Failed(problem));
                }
                shown
            }
        };
        if let (false, Some((title, body)), Some(app)) = (shown, failure, self.window.application())
        {
            let notification = gio::Notification::new(&title);
            notification.set_body(Some(body));
            app.send_notification(Some("ask"), &notification);
        }
    }

    /// Looks everything up again. What failed may have moved.
    pub(super) fn ask_remaining(self: &Rc<Self>) {
        let steps = match &*self.ask.state.borrow() {
            State::Review(review) => review.remaining(),
            _ => return,
        };
        let Some(bus) = self.bus() else { return };
        let plan = Plan {
            reply: String::new(),
            longer: false,
            steps,
        };
        let weak = Rc::downgrade(self);
        self.ask
            .task
            .replace(Some(glib::spawn_future_local(async move {
                let Some(this) = weak.upgrade() else { return };
                let state = this.ask_prepare(&bus, plan).await;
                this.ask.task.take();
                this.ask_enter(state.unwrap_or_else(State::Failed));
            })));
    }

    fn ask_undescribed(&self) -> Option<(usize, a5os_actions::Step)> {
        let State::Review(review) = &*self.ask.state.borrow() else {
            return None;
        };
        review
            .steps
            .iter()
            .enumerate()
            .filter(|(_, step)| step.described.is_none())
            .find_map(|(index, step)| Some((index, step.exact()?)))
    }
}

pub(super) fn files_page(words: &str, matches: &Matches) -> Page {
    let words = quoted(words, 60);
    let text = match (matches.list.is_empty(), matches.complete) {
        (false, _) => format!("Files that match {words}"),
        (true, true) => format!("No file matches {words}"),
        (true, false) => format!("Found no file for {words} in time"),
    };
    let mut lines: Vec<_> = matches
        .list
        .iter()
        .take(LISTED)
        .map(|found| {
            let hit = FileHit {
                uri: found.target.clone(),
                name: found.name.clone(),
                folder: found.detail.clone(),
            };
            let mut line = Line::new("text-x-generic-symbolic", &found.name, Choice::File(hit));
            line.detail = found.detail.clone();
            line.enter = Some(("Open", Some("Show in Files")));
            line
        })
        .collect();
    lines.push(Line::cancel());
    Page {
        announce: format!("{text}. Cancel is selected."),
        selected: lines.len() as u32 - 1,
        head: vec![Note::Ours(text)],
        lines,
        ..Default::default()
    }
}

pub(super) fn review_page(review: &Review, name: &str) -> Page {
    if let Some(index) = review.choosing {
        let step = &review.steps[index];
        let mut lines = step.choices();
        lines.push(Line::cancel());
        return Page {
            head: vec![Note::Ours(format!(
                "Choose the match for step {}.",
                index + 1
            ))],
            selected: step.chosen as u32,
            announce: format!("Choose the match for step {}.", index + 1),
            lines,
            ..Default::default()
        };
    }
    if let Some(run) = &review.run {
        return run_page(review, run);
    }
    let mut lines = review.lines();
    let titles: Vec<_> = lines.iter().map(|line| line.title.clone()).collect();
    let selected = lines.len() as u32;
    lines.push(Line::cancel());
    let count = review.count();
    if count > 0 && review.settled() {
        lines.push(
            Line::new(
                "media-playback-start-symbolic",
                format!("Run {}", steps(count)),
                Choice::Run,
            )
            .enter("Run"),
        );
    }
    let mut foot: Vec<_> = review.warnings().into_iter().map(Note::Warning).collect();
    if !review.reply.is_empty() {
        foot.push(Note::Theirs {
            source: format!("{name} says"),
            text: review.reply.clone(),
        });
    }
    Page {
        lines,
        foot,
        selected,
        announce: format!(
            "Review {}. {}. Cancel is selected.",
            steps(titles.len()),
            titles.join(". ")
        ),
        ..Default::default()
    }
}

fn run_page(review: &Review, run: &Run) -> Page {
    let mut lines = review.lines();
    let selected = lines.len() as u32;
    let text = if run.active {
        lines.push(
            Line::new("media-playback-stop-symbolic", "Stop", Choice::Cancel)
                .hint("Esc")
                .enter("Stop"),
        );
        if run.stopping {
            "Stopping. The step that is running still finishes.".into()
        } else {
            format!("Running {}…", steps(review.approved()))
        }
    } else {
        lines.push(Line::close());
        let remaining = review.remaining().len();
        if review.failed().is_some() {
            let plural = if remaining == 1 { "" } else { "s" };
            lines.push(
                Line::new(
                    "view-refresh-symbolic",
                    format!("Review remaining step{plural}"),
                    Choice::Remaining,
                )
                .enter("Review"),
            );
        }
        if review.file_changed {
            let line = Line::new("go-previous-symbolic", "Ask again", Choice::Retry);
            lines.push(line.enter("Edit request"));
        }
        review.summary()
    };
    Page {
        announce: text.clone(),
        head: vec![if run.active {
            Note::Busy(text)
        } else {
            Note::Ours(text)
        }],
        lines,
        selected,
        ..Default::default()
    }
}
