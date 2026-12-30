//! Share the dock's ordered GNOME favorites without rewriting its aliases.
#[path = "../../pins.rs"]
mod pins;

use crate::Catalog;
use gtk::{gio, prelude::*};
use pins::{PINS, candidate, display_id};
use std::collections::HashSet;

pub fn settings() -> Option<gio::Settings> {
    let schema = gio::SettingsSchemaSource::default()?.lookup("org.gnome.shell", true)?;
    schema
        .has_key(PINS)
        .then(|| gio::Settings::new_full(&schema, gio::SettingsBackend::NONE, None))
}

pub fn pinned(id: &str) -> Option<bool> {
    let settings = settings()?;
    (candidate(id) && settings.is_writable(PINS)).then(|| {
        settings
            .strv(PINS)
            .iter()
            .any(|saved| display_id(saved) == display_id(id))
    })
}

fn edit(ids: &mut Vec<String>, id: &str, pin: bool) {
    let matches = |saved: &str| display_id(saved) == display_id(id);
    if !pin {
        ids.retain(|saved| !matches(saved));
    } else if !ids.iter().any(|saved| matches(saved)) {
        ids.push(id.into());
    }
}

pub fn set_pinned(id: &str, pin: bool) -> Result<(), &'static str> {
    let settings = settings().ok_or("Dock favorites are unavailable.")?;
    if !candidate(id) || !settings.is_writable(PINS) {
        return Err("Dock favorites cannot be changed.");
    }
    let mut ids = settings
        .strv(PINS)
        .iter()
        .map(ToString::to_string)
        .collect();
    edit(&mut ids, id, pin);
    settings
        .set_strv(PINS, ids)
        .map_err(|_| "Could not save your dock favorites.")
}

pub fn visible(catalog: &Catalog, ids: &[String]) -> Vec<usize> {
    let mut seen = HashSet::new();
    ids.iter()
        .map(|id| display_id(id))
        .filter(|id| candidate(id) && seen.insert(*id))
        .filter_map(|id| catalog.index.desktop_index(id))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn change_only_the_requested_pin() {
        let saved = [
            "missing.desktop",
            "org.gnome.Settings.desktop",
            "mail.desktop",
        ];
        let mut ids = saved.map(String::from).to_vec();
        edit(&mut ids, "org.a5os.Settings.desktop", true);
        assert_eq!(ids, saved);
        edit(&mut ids, "editor.desktop", true);
        edit(&mut ids, "editor.desktop", true);
        assert_eq!(ids[..3], saved);
        edit(&mut ids, "org.a5os.Settings.desktop", false);
        assert_eq!(ids, ["missing.desktop", "mail.desktop", "editor.desktop"]);
    }
}
