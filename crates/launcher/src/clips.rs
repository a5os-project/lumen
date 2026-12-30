//! Manual saves only. No change listener, primary selection, or disk store.
use crate::actions::Action;
use gtk::{gdk, glib, prelude::*};

#[derive(Default)]
pub struct Clips(Vec<String>);

impl Clips {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn results(&self, term: &str) -> Vec<Action> {
        let term = term.trim().to_lowercase();
        let mut rows = self
            .0
            .iter()
            .filter(|s| s.to_lowercase().contains(&term))
            .cloned()
            .map(Action::Clip)
            .collect::<Vec<_>>();
        if term.is_empty() {
            rows.push(Action::Save);
            if !self.0.is_empty() {
                rows.push(Action::Clear);
            }
        }
        rows
    }

    pub fn remove(&mut self, text: &str) {
        self.0.retain(|s| s != text);
    }

    pub fn save(&mut self, text: String) {
        self.remove(&text);
        self.0.insert(0, text);
        self.0.truncate(20);
    }
}

fn sensitive(format: &str) -> bool {
    matches!(
        format.to_ascii_lowercase().as_str(),
        "x-kde-passwordmanagerhint"
            | "application/x-kde-passwordmanagerhint"
            | "x-kde-clipboard-privacy"
            | "application/x-keepassxc"
            | "org.nspasteboard.concealedtype"
            | "org.nspasteboard.transienttype"
    )
}

#[derive(Clone, Copy, Debug)]
pub enum Refused {
    /// Its owner marked it as a secret.
    Private,
    /// Not plain text, empty or longer than 4 KiB.
    NotText,
}

pub async fn read(clipboard: gdk::Clipboard) -> Result<String, Refused> {
    if clipboard
        .formats()
        .mime_types()
        .iter()
        .any(|f| sensitive(f))
    {
        return Err(Refused::Private);
    }
    let error = Refused::NotText;
    let (stream, _) = clipboard
        .read_future(
            &["text/plain;charset=utf-8", "text/plain"],
            glib::Priority::DEFAULT,
        )
        .await
        .map_err(|_| error)?;
    let mut data = Vec::new();
    while data.len() <= 4096 {
        let bytes = stream
            .read_bytes_future(4097 - data.len(), glib::Priority::DEFAULT)
            .await
            .map_err(|_| error)?;
        if bytes.is_empty() {
            let text = String::from_utf8(data).map_err(|_| error)?;
            return (!text.trim().is_empty() && !text.contains('\0'))
                .then_some(text)
                .ok_or(error);
        }
        data.extend_from_slice(&bytes);
    }
    Err(error)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn manual_history() {
        assert!(sensitive("x-kde-passwordManagerHint"));
        let mut clips = Clips::default();
        for n in 0..21 {
            clips.save(format!("Item {n}"));
        }
        clips.save("Item 1".into());
        assert_eq!(clips.results("item").len(), 20);
        assert!(clips.results("item 0").is_empty());
        clips.remove("Item 1");
        assert_eq!(clips.results("item").len(), 19);
    }
}
