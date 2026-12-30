//! One row of Ask or of a web app, as data.
use crate::files::FileHit;
use gtk::gdk;

#[derive(Clone, Debug, PartialEq)]
pub struct Line<C = Choice> {
    pub icon: &'static str,
    /// A picture of its own instead of the icon.
    pub image: Option<gdk::Texture>,
    pub title: String,
    pub detail: String,
    pub hint: String,
    /// What Enter does, and what it does after Tab.
    pub enter: Option<(&'static str, Option<&'static str>)>,
    pub choice: C,
    /// Shows its whole title, because the person approves it.
    pub step: bool,
    /// Will not run.
    pub dim: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Choice {
    /// Fill in the prefix after a search without results. Sends nothing.
    Compose(String),
    Send,
    Window,
    Clipboard,
    Cancel,
    Close,
    Retry,
    /// Settings → AI.
    Settings,
    /// Settings → Updates.
    Updates,
    Terminal,
    Copy,
    Step(usize),
    Pick(usize),
    Run,
    /// Review what did not run.
    Remaining,
    File(FileHit),
}

impl<C> Line<C> {
    pub fn new(icon: &'static str, title: impl Into<String>, choice: C) -> Self {
        Self {
            icon,
            image: None,
            title: title.into(),
            detail: String::new(),
            hint: String::new(),
            enter: None,
            choice,
            step: false,
            dim: false,
        }
    }

    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = hint.into();
        self
    }

    pub fn enter(mut self, action: &'static str) -> Self {
        self.enter = Some((action, None));
        self
    }

    /// What a screen reader adds to the title.
    pub fn description(&self) -> String {
        let parts = [&self.detail, &self.hint].map(String::as_str);
        parts
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

impl Line {
    pub fn cancel() -> Self {
        Self::new("go-previous-symbolic", "Cancel", Choice::Cancel)
            .hint("Esc")
            .enter("Cancel")
    }

    pub fn close() -> Self {
        Self::new("window-close-symbolic", "Close", Choice::Close)
            .hint("Esc")
            .enter("Close")
    }
}
