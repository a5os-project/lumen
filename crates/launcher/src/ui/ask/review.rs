//! The steps of a plan, with the real files, windows and apps that they mean.
use super::{Choice, Line, desktop::Refusal};
use a5os_actions::{
    Action, ActionId, Caller, Code, ReviewedStep, StepDescription, StepResult, Tier, plain,
};
use lumen_ask::{Lookup, Pick, Step, quoted};

/// Something on this computer that matches a lookup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// The address, number or ID that the broker gets.
    pub target: String,
    pub name: String,
    pub detail: String,
    /// When a file was last changed, in seconds.
    pub modified: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Matches {
    pub list: Vec<Found>,
    /// The search ran to its end.
    pub complete: bool,
}

pub struct Proposal {
    pub step: Step,
    pub matches: Matches,
    pub chosen: usize,
    /// The person chose this match over the first one.
    pub changed: bool,
    pub skipped: bool,
    /// What the broker says about the exact step, once it has answered.
    pub described: Option<Result<StepDescription, Refusal>>,
    /// `None` until the person approves the step.
    pub outcome: Option<Outcome>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Waiting,
    Running,
    Done,
    Failed(String),
    /// An earlier step failed, or the person stopped the run.
    NotRun,
}

/// One approved run. An approval works once, so a run is never repeated.
pub struct Run {
    pub id: String,
    pub active: bool,
    pub stopping: bool,
}

pub struct Review {
    pub steps: Vec<Proposal>,
    pub reply: String,
    /// The step whose other matches are listed.
    pub choosing: Option<usize>,
    pub run: Option<Run>,
    /// A step stopped the run because its file is gone or another one now.
    pub file_changed: bool,
}

impl Proposal {
    pub fn new(step: Step, mut matches: Matches) -> Self {
        if let Step::Find(
            _,
            Lookup::File {
                pick: Pick::Newest, ..
            },
        ) = step
        {
            matches.list.sort_by_key(|found| -found.modified);
        }
        Self {
            step,
            matches,
            chosen: 0,
            changed: false,
            skipped: false,
            described: None,
            outcome: None,
        }
    }

    pub fn choose(&mut self, index: usize) {
        self.chosen = index;
        self.changed = true;
        self.skipped = false;
        self.described = None;
    }

    /// `None` if nothing on this computer matches.
    pub fn exact(&self) -> Option<a5os_actions::Step> {
        match &self.step {
            Step::Exact(step) => Some(step.clone()),
            Step::Find(action, _) => {
                let found = self.matches.list.get(self.chosen)?;
                Some(Step::exact(*action, &found.target))
            }
        }
    }

    pub fn can_run(&self) -> bool {
        matches!(self.described, Some(Ok(_)))
    }

    pub fn included(&self) -> bool {
        self.can_run() && !self.skipped
    }

    /// The broker has not said yet what this step would do.
    fn checking(&self) -> bool {
        self.described.is_none() && self.exact().is_some()
    }

    pub fn has_choice(&self) -> bool {
        self.matches.list.len() > 1
    }

    fn action(&self) -> ActionId {
        match &self.step {
            Step::Exact(step) => ActionId::from_id(&step.action).expect("checked by the parser"),
            Step::Find(action, _) => *action,
        }
    }

    /// Always our words. A name from this computer or from the model appears
    /// only where the sentence marks it.
    pub fn title(&self) -> String {
        if let Some(Ok(description)) = &self.described {
            return plain(&description.title);
        }
        match (self.exact(), &self.step) {
            (Some(step), _) => {
                Action::parse(Caller::Person, &step.action, &step.arguments.to_string())
                    .map_or_else(|_| "Unknown step".into(), |action| action.title())
            }
            (None, Step::Find(_, lookup)) => {
                let kind = match lookup {
                    Lookup::File { .. } if !self.matches.complete => {
                        return format!("Found no file for {} in time", quoted(lookup.words(), 60));
                    }
                    Lookup::File { .. } => "file",
                    Lookup::Window(_) => "open window",
                    Lookup::App(_) => "app",
                };
                format!("No {kind} matches {}", quoted(lookup.words(), 60))
            }
            (None, Step::Exact(_)) => unreachable!("an exact step needs no match"),
        }
    }

    fn detail(&self) -> String {
        let description = match &self.described {
            Some(Ok(description)) => description,
            Some(Err(refusal)) => return refusal.message.clone(),
            None if self.exact().is_some() => return "Checking…".into(),
            None => return "Skipped".into(),
        };
        let mut parts = vec![];
        if self.action() == ActionId::SettingsSet && description.tier == Tier::Change {
            parts.push("Changes a setting".into());
        }
        parts.push(plain(&description.detail));
        if let (Step::Find(_, lookup), Some(found)) =
            (&self.step, self.matches.list.get(self.chosen))
        {
            if let Lookup::Window(_) = lookup {
                parts.push(format!("{} — {}", found.name, found.detail));
            }
            if let Lookup::File { .. } = lookup {
                parts.push(day(found.modified));
            }
            let count = self.matches.list.len();
            let count = format!("{count}{}", if self.matches.complete { "" } else { "+" });
            if self.changed {
                parts.push(format!("your choice of {count}"));
            } else if self.has_choice() {
                parts.push(match lookup {
                    Lookup::File {
                        pick: Pick::Newest, ..
                    } => format!("newest of {count}"),
                    _ => format!("first of {count}"),
                });
            }
        }
        parts.retain(|part| !part.is_empty());
        parts.join(" · ")
    }

    pub fn line(&self, index: usize) -> Line {
        let icon = match self.action() {
            _ if self.exact().is_none() => "action-unavailable-symbolic",
            ActionId::SettingsOpen | ActionId::SettingsSet => "preferences-system-symbolic",
            ActionId::WindowsFocus => "focus-windows-symbolic",
            ActionId::AppsLaunch => "view-app-grid-symbolic",
            ActionId::FilesReveal => "folder-symbolic",
            _ => "document-open-symbolic",
        };
        let mut line = Line::new(
            icon,
            format!("{}. {}", index + 1, self.title()),
            Choice::Step(index),
        );
        line.step = true;
        line.detail = self.detail();
        line.dim = !self.included();
        let toggle = if self.skipped { "Include" } else { "Skip" };
        line.enter = match (self.has_choice(), self.can_run()) {
            (true, true) => Some(("Choose another", Some(toggle))),
            (true, false) => Some(("Choose another", None)),
            (false, true) => Some((toggle, None)),
            (false, false) => None,
        };
        if self.skipped {
            line.hint = "Skipped".into();
        }
        line
    }

    /// The step while it runs and afterwards.
    fn progress(&self, index: usize) -> Line {
        let (icon, hint) = match &self.outcome {
            None => ("action-unavailable-symbolic", "Skipped"),
            Some(Outcome::Waiting) => ("content-loading-symbolic", "Waiting"),
            Some(Outcome::Running) => ("media-playback-start-symbolic", "Running"),
            Some(Outcome::Done) => ("object-select-symbolic", "Done"),
            Some(Outcome::Failed(_)) => ("dialog-error-symbolic", "Failed"),
            Some(Outcome::NotRun) => ("action-unavailable-symbolic", "Not run"),
        };
        let mut line = Line::new(
            icon,
            format!("{}. {}", index + 1, self.title()),
            Choice::Step(index),
        )
        .hint(hint);
        line.step = true;
        line.dim = matches!(self.outcome, None | Some(Outcome::NotRun));
        if let Some(Outcome::Failed(message)) = &self.outcome {
            line.detail = message.clone();
        }
        line
    }

    /// The other matches, for the list that replaces the review.
    pub fn choices(&self) -> Vec<Line> {
        let file = matches!(self.step, Step::Find(_, Lookup::File { .. }));
        self.matches
            .list
            .iter()
            .enumerate()
            .map(|(index, found)| {
                let mut line = Line::new(
                    if index == self.chosen {
                        "object-select-symbolic"
                    } else {
                        "document-open-symbolic"
                    },
                    &found.name,
                    Choice::Pick(index),
                )
                .enter("Choose");
                line.step = true;
                line.detail = found.detail.clone();
                if file {
                    line.detail = format!("{} · {}", found.detail, day(found.modified));
                }
                line
            })
            .collect()
    }
}

impl Review {
    pub fn lines(&self) -> Vec<Line> {
        self.steps
            .iter()
            .enumerate()
            .map(|(index, step)| match self.run {
                Some(_) => step.progress(index),
                None => step.line(index),
            })
            .collect()
    }

    /// Every step shows what the broker said about it. Before that, Run would
    /// approve something that the person has not seen.
    pub fn settled(&self) -> bool {
        !self.steps.iter().any(Proposal::checking)
    }

    /// The steps that the person approves, each with the description that is on
    /// the screen. Asking the broker again here could name another file.
    pub fn approve(&mut self) -> Vec<ReviewedStep> {
        if !self.settled() {
            return vec![];
        }
        let included = self.steps.iter_mut().filter(|step| step.included());
        included
            .filter_map(|step| {
                let reviewed = match (step.exact(), &step.described) {
                    (Some(exact), Some(Ok(shown))) => ReviewedStep::new(exact, shown),
                    _ => return None,
                };
                step.outcome = Some(Outcome::Waiting);
                Some(reviewed)
            })
            .collect()
    }

    /// The outcomes of the steps that were approved, in order.
    fn outcomes(&mut self) -> impl Iterator<Item = &mut Outcome> {
        self.steps
            .iter_mut()
            .filter_map(|step| step.outcome.as_mut())
    }

    pub fn approved(&self) -> usize {
        let approved = |step: &&Proposal| step.outcome.is_some();
        self.steps.iter().filter(approved).count()
    }

    /// `step` counts only the steps that were approved.
    pub fn advance(&mut self, step: u32, state: &str) {
        if let Some(outcome) = self.outcomes().nth(step as usize) {
            *outcome = match state {
                "running" => Outcome::Running,
                "done" => Outcome::Done,
                // The reason follows with the result.
                "failed" => Outcome::Failed(String::new()),
                "skipped" => Outcome::NotRun,
                _ => return,
            };
        }
    }

    /// The failed step and those after it. An approval works once, so they
    /// need a new review.
    pub fn remaining(&self) -> Vec<Step> {
        self.steps
            .iter()
            .filter(|step| matches!(step.outcome, Some(Outcome::Failed(_) | Outcome::NotRun)))
            .map(|step| step.step.clone())
            .collect()
    }

    pub fn finish(&mut self, results: Vec<StepResult>) {
        let changed = |(step, result): (&Proposal, &StepResult)| {
            matches!(step.step, Step::Find(_, Lookup::File { .. }))
                && matches!(result, StepResult::Failed { error, .. } if error == Code::NotFound.id())
        };
        let approved = self.steps.iter().filter(|step| step.outcome.is_some());
        self.file_changed = approved.zip(&results).any(changed);
        for (outcome, result) in self.outcomes().zip(results) {
            *outcome = match result {
                StepResult::Done { .. } => Outcome::Done,
                StepResult::Failed { message, .. } => Outcome::Failed(plain(&message)),
                StepResult::Skipped => Outcome::NotRun,
            };
        }
    }

    pub fn failed(&self) -> Option<usize> {
        self.steps
            .iter()
            .position(|step| matches!(step.outcome, Some(Outcome::Failed(_))))
    }

    pub fn summary(&self) -> String {
        if let Some(index) = self.failed() {
            let mut text = format!(
                "Stopped at step {}. Finished steps stay as they are.",
                index + 1
            );
            // A row has room for one line. This reason must be readable.
            if self.file_changed
                && let Some(Outcome::Failed(message)) = &self.steps[index].outcome
            {
                text = format!("{message} {text}");
            }
            return text;
        }
        let done = |step: &&Proposal| step.outcome == Some(Outcome::Done);
        let done = self.steps.iter().filter(done).count();
        if done == self.approved() {
            "Done.".into()
        } else {
            format!(
                "Stopped after {}. Finished steps stay as they are.",
                steps(done)
            )
        }
    }

    pub fn count(&self) -> usize {
        self.steps.iter().filter(|step| step.included()).count()
    }

    pub fn warnings(&self) -> Vec<String> {
        self.steps
            .iter()
            .enumerate()
            .filter(|(_, step)| step.included())
            .filter_map(|(index, step)| {
                let description = step.described.as_ref()?.as_ref().ok()?;
                let warning = plain(description.warning.as_deref()?);
                Some(format!("Step {}: {warning}", index + 1))
            })
            .collect()
    }
}

pub fn steps(count: usize) -> String {
    format!("{count} step{}", if count == 1 { "" } else { "s" })
}

fn day(seconds: i64) -> String {
    let now = glib::DateTime::now_local();
    let Ok(date) = glib::DateTime::from_unix_local(seconds) else {
        return String::new();
    };
    let this_year = now.is_ok_and(|now| now.year() == date.year());
    date.format(if this_year { "%-d %b" } else { "%-d %b %Y" })
        .map_or_else(|_| String::new(), Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn file(name: &str, modified: i64) -> Found {
        Found {
            target: format!("file:///home/a/{name}"),
            name: name.into(),
            detail: "~".into(),
            modified,
        }
    }

    fn lookup(pick: Pick) -> Step {
        Step::Find(
            ActionId::FilesOpen,
            Lookup::File {
                find: "in”voice".into(),
                pick,
            },
        )
    }

    fn describe(title: &str) -> Option<Result<StepDescription, Refusal>> {
        Some(Ok(StepDescription {
            title: title.into(),
            detail: "~/Documents".into(),
            tier: Tier::Change,
            warning: None,
            file: None,
        }))
    }

    #[test]
    fn approval_passes_back_what_was_shown() {
        let matches = Matches {
            list: vec![file("a", 1), file("b", 2)],
            complete: true,
        };
        let bluetooth = Step::Exact(a5os_actions::Step {
            action: "settings.set".into(),
            arguments: json!({"key": "bluetooth.enabled", "value": false}),
        });
        let mut review = Review {
            steps: vec![
                Proposal::new(bluetooth, Matches::default()),
                Proposal::new(lookup(Pick::Best), matches),
            ],
            reply: String::new(),
            choosing: None,
            run: None,
            file_changed: false,
        };
        let shown = |title: &str, file: Option<&str>| {
            let mut description = describe(title).unwrap().unwrap();
            description.file = file.map(Into::into);
            Some(Ok(description))
        };
        review.steps[0].described = shown("Turn off Bluetooth", None);
        assert!(!review.settled() && review.approve().is_empty());
        review.steps[1].described = shown("Open a", Some("7:42"));
        assert!(review.settled());
        // Another choice needs another description, and nothing runs before it.
        review.steps[1].choose(1);
        assert!(!review.settled() && review.approve().is_empty());
        assert_eq!(review.approved(), 0);
        review.steps[1].described = shown("Open b", Some("7:43"));
        assert_eq!(
            json!(review.approve()),
            json!([
                {"action": "settings.set", "arguments": {"key": "bluetooth.enabled", "value": false}},
                {"action": "files.open", "arguments": {"uri": "file:///home/a/b"}, "file": "7:43"},
            ])
        );
        let failed = |error: &str| {
            let done = StepResult::Done { result: json!({}) };
            let (error, message) = (error.into(), "Changed.".into());
            vec![done, StepResult::Failed { error, message }]
        };
        review.finish(failed("failed"));
        assert!(!review.file_changed);
        review.finish(failed("not-found"));
        assert!(review.file_changed && review.failed() == Some(1));
        assert!(review.summary().starts_with("Changed. Stopped at step 2."));
    }

    #[test]
    fn the_newest_match_is_first_and_can_change() {
        let matches = Matches {
            list: vec![file("a", 1), file("b", 86_400 * 400), file("c", 2)],
            complete: false,
        };
        let mut step = Proposal::new(lookup(Pick::Newest), matches.clone());
        assert_eq!(
            step.exact().unwrap().arguments,
            json!({"uri": "file:///home/a/b"})
        );
        assert!(!step.included(), "nothing runs before it is described");
        assert_eq!(step.line(0).detail, "Checking…");
        step.described = describe("Open b");
        let line = step.line(1);
        assert_eq!(line.title, "2. Open b");
        assert!(line.detail.starts_with("~/Documents · "));
        assert!(
            line.detail.ends_with(" 1971 · newest of 3+"),
            "{}",
            line.detail
        );
        assert_eq!(line.enter, Some(("Choose another", Some("Skip"))));
        step.skipped = true;
        step.choose(2);
        assert!(!step.skipped && step.described.is_none());
        assert_eq!(
            step.exact().unwrap().arguments,
            json!({"uri": "file:///home/a/a"})
        );
        let best = Proposal::new(lookup(Pick::Best), matches);
        assert_eq!(best.exact().unwrap().arguments["uri"], "file:///home/a/a");
    }

    #[test]
    fn a_step_without_a_match_never_runs() {
        let matches = Matches {
            list: vec![],
            complete: true,
        };
        let step = Proposal::new(lookup(Pick::Best), matches);
        let line = step.line(0);
        // The model cannot end the quotation and continue in our voice.
        assert_eq!(line.title, "1. No file matches “in'voice”");
        assert_eq!((line.detail.as_str(), line.enter), ("Skipped", None));
        assert!(step.exact().is_none() && !step.included());
        let late = Proposal::new(lookup(Pick::Best), Matches::default());
        assert_eq!(late.title(), "Found no file for “in'voice” in time");
    }

    #[test]
    fn refused_steps_explain_themselves() {
        let exact = Step::Exact(a5os_actions::Step {
            action: "settings.set".into(),
            arguments: json!({"key": "bluetooth.enabled", "value": false}),
        });
        let mut step = Proposal::new(exact, Matches::default());
        assert_eq!(step.title(), "Turn off Bluetooth");
        step.described = Some(Err(Refusal {
            code: None,
            message: "There is no Bluetooth adapter.".into(),
        }));
        let line = step.line(0);
        assert_eq!(line.detail, "There is no Bluetooth adapter.");
        assert!(line.dim && line.enter.is_none());
        step.described = describe("Turn off Bluetooth");
        assert_eq!(step.line(0).enter, Some(("Skip", None)));
        assert!(step.line(0).detail.starts_with("Changes a setting · "));
        assert_eq!((steps(1), steps(2)), ("1 step".into(), "2 steps".into()));
    }
}
