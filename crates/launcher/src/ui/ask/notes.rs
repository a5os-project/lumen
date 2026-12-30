//! Text above and below the rows. Words that are not ours always sit in a block
//! that names their source.
use gtk::prelude::*;
use std::cell::RefCell;

/// A line and a half, which shows that there is more.
const LEAST: i32 = 28;

#[derive(Clone, Debug, PartialEq)]
pub enum Note {
    Ours(String),
    Busy(String),
    Warning(String),
    Theirs { source: String, text: String },
}

pub struct Notes {
    pub area: gtk::Box,
    shown: RefCell<Vec<Note>>,
}

impl Notes {
    pub fn new(place: &str) -> Self {
        let area = gtk::Box::new(gtk::Orientation::Vertical, 8);
        area.set_css_classes(&["notes", place]);
        area.set_visible(false);
        Self {
            area,
            shown: RefCell::default(),
        }
    }

    pub fn show(&self, notes: Vec<Note>) {
        // Typing repeats the same notes. Leave their widgets and scroll
        // positions alone.
        if *self.shown.borrow() == notes {
            return;
        }
        while let Some(child) = self.area.first_child() {
            self.area.remove(&child);
        }
        for note in &notes {
            match note {
                Note::Ours(text) => self.area.append(&label(text)),
                Note::Busy(text) | Note::Warning(text) => {
                    let icon = match note {
                        Note::Busy(_) => "content-loading-symbolic",
                        _ => "dialog-warning-symbolic",
                    };
                    let line = gtk::Box::new(gtk::Orientation::Horizontal, 10);
                    line.append(&gtk::Image::from_icon_name(icon));
                    line.append(&label(text));
                    self.area.append(&line);
                }
                Note::Theirs { source, text } => {
                    let block = gtk::Box::new(gtk::Orientation::Vertical, 4);
                    let source = label(source);
                    source.add_css_class("source");
                    block.append(&source);
                    let words = label(text);
                    words.add_css_class("theirs");
                    let scroller = gtk::ScrolledWindow::builder()
                        .child(&words)
                        .focusable(false)
                        .hscrollbar_policy(gtk::PolicyType::Never)
                        .propagate_natural_height(true)
                        .build();
                    block.append(&scroller);
                    self.area.append(&block);
                }
            }
        }
        self.area.set_visible(!notes.is_empty());
        self.shown.replace(notes);
    }

    fn scrollers(&self) -> Vec<gtk::ScrolledWindow> {
        std::iter::successors(self.area.first_child(), |child| child.next_sibling())
            .filter_map(|block| block.last_child()?.downcast().ok())
            .collect()
    }

    /// Share a height between the blocks. The rows and our own text always
    /// stay in view.
    pub fn limit(&self, height: i32) {
        let scrollers = self.scrollers();
        for scroller in &scrollers {
            scroller.set_max_content_height((height / scrollers.len() as i32).max(LEAST));
        }
    }

    pub fn height(&self, width: i32) -> i32 {
        if !self.area.is_visible() {
            return 0;
        }
        self.area.measure(gtk::Orientation::Vertical, width).1
    }

    /// Page through the first text that does not fit.
    pub fn page(&self, direction: f64) -> bool {
        let Some(adjustment) = self
            .scrollers()
            .into_iter()
            .map(|scroller| scroller.vadjustment())
            .find(|a| a.upper() > a.page_size())
        else {
            return false;
        };
        adjustment.set_value(adjustment.value() + direction * adjustment.page_increment());
        true
    }
}

fn label(text: &str) -> gtk::Label {
    // Plain text, never markup.
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .build()
}
