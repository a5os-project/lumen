use gio_unix::DesktopAppInfo;
use gtk::{gio, glib, prelude::*};
use lumen_search::{Entry, Index, Reason, normalize};
use std::{collections::HashMap, path::PathBuf, sync::Arc};

const LAUNCHER: &str = "io.github.lumen.Launcher.desktop";

pub struct Catalog {
    pub apps: Vec<Arc<App>>,
    pub index: Index,
}

// DesktopAppInfo and Icon cannot cross threads. Keep just the presentation
// data for GTK and look up a launchable object only for the chosen app.
pub struct App {
    pub id: String,
    pub name: String,
    pub duplicate: bool,
    pub description: Option<String>,
    pub icon: Option<glib::Variant>,
    /// Installed by Lumen, so it can also be changed and removed here.
    pub web: bool,
    filename: PathBuf,
}

impl App {
    pub fn resolve(&self) -> Option<DesktopAppInfo> {
        // If a user override disappeared, don't launch its system fallback.
        desktop_entry(&self.id).filter(|app| app.filename().as_ref() == Some(&self.filename))
    }
}

// P2's X shortcut launches the first default-profile Chromium X app.
// Keep its stable, pinnable ID and avoid a second result for that same app.
fn chromium_x(id: &str, app: &DesktopAppInfo) -> bool {
    id.strip_prefix("chrome-")
        .and_then(|s| s.strip_suffix("-Default.desktop"))
        .is_some_and(|app| app.len() == 32 && app.bytes().all(|c| (b'a'..=b'p').contains(&c)))
        && app.name() == "X"
}

fn visible() -> Vec<(String, DesktopAppInfo)> {
    let mut apps: Vec<_> = gio::AppInfo::all()
        .into_iter()
        .filter(|app| app.should_show())
        .filter_map(|app| {
            let id = app.id()?;
            if id == LAUNCHER {
                return None;
            }
            Some((String::from(id), app.downcast::<DesktopAppInfo>().ok()?))
        })
        .collect();
    if apps.iter().any(|(id, app)| {
        id == "p2-x.desktop"
            && app.name() == "X"
            && app.executable().is_some_and(|path| {
                path.to_string_lossy()
                    .trim_matches('"')
                    .ends_with("/p2/x-launch")
            })
    }) && let Some((i, _)) = apps
        .iter()
        .enumerate()
        .filter(|(_, (id, app))| chromium_x(id, app))
        .min_by_key(|(_, (id, _))| id)
    {
        apps.swap_remove(i);
    }
    apps
}

fn desktop_entry(id: &str) -> Option<DesktopAppInfo> {
    if id == LAUNCHER || id.contains('/') {
        return None;
    }
    DesktopAppInfo::new(id)
        .filter(|app| app.should_show() && !app.is_hidden() && app.id().as_deref() == Some(id))
}

// GIO's direct lookup can skip a broken user override and return a system
// entry that enumeration masks. Only trust it for the first matching file.
// Dashes can denote subdirectories, so defer ambiguous cases to GIO as well.
pub fn lookup(id: &str) -> Option<DesktopAppInfo> {
    let app = desktop_entry(id)?;
    let filename = app.filename()?;
    if !chromium_x(id, &app) {
        for dir in std::iter::once(glib::user_data_dir()).chain(glib::system_data_dirs()) {
            let dir = dir.join("applications");
            let path = dir.join(id);
            if path == filename {
                return Some(app);
            }
            if path.symlink_metadata().is_ok()
                || id
                    .match_indices('-')
                    .any(|(i, _)| dir.join(&id[..i]).is_dir())
            {
                break;
            }
        }
    }
    visible()
        .into_iter()
        .find(|(key, _)| key == id)
        .map(|(_, app)| app)
}

fn index(apps: &[(String, DesktopAppInfo)]) -> Index {
    let entries = apps.iter().map(|(id, app)| {
        let name: String = app.display_name().into();
        let short = app.name();
        let keywords = app.keywords();
        let mut aliases = Vec::with_capacity(keywords.len() + 3);
        if short != name {
            aliases.push(short.into());
        }
        aliases.extend(keywords.into_iter().map(String::from));
        if let Some(generic) = app.generic_name() {
            aliases.push(generic.into());
        }
        if let Some(path) = app.executable()
            && let Some(exe) = path.file_name()
        {
            aliases.push(exe.to_string_lossy().into());
        }
        Entry {
            id: id.clone(),
            name,
            aliases,
        }
    });
    Index::new(entries.collect())
}

impl Catalog {
    pub fn load() -> Self {
        let apps = visible();
        let index = index(&apps);
        // Compare the localized labels that GTK actually displays. Only
        // collisions need a second line to distinguish their desktop IDs.
        let mut names = HashMap::new();
        for (_, app) in &apps {
            *names.entry(app.display_name()).or_insert(0) += 1;
        }
        let apps = apps
            .into_iter()
            .map(|(id, app)| {
                let name = app.display_name();
                Arc::new(App {
                    id,
                    duplicate: names[&name] > 1,
                    name: name.into(),
                    description: app.description().map(String::from),
                    icon: app.icon().and_then(|icon| icon.serialize()),
                    web: app.has_key(lumen_webapps::ADDRESS_KEY),
                    filename: app.filename().unwrap_or_default(),
                })
            })
            .collect();
        Self { apps, index }
    }
}

// CLI results need neither icons nor descriptions. For a plain listing,
// sort by the same normalized name and ID without indexing search aliases.
pub fn matches(query: &str) -> Vec<(String, String, Reason)> {
    let apps = visible();
    if query.is_empty() {
        let mut rows: Vec<_> = apps
            .into_iter()
            .map(|(id, app)| {
                let name = app.display_name();
                (normalize(&name), id, String::from(name))
            })
            .collect();
        rows.sort_unstable();
        return rows
            .into_iter()
            .map(|(_, id, name)| (id, name, Reason::Browse))
            .collect();
    }
    index(&apps)
        .search(query)
        .into_iter()
        .map(|hit| {
            let (id, app) = &apps[hit.index];
            (id.clone(), app.display_name().into(), hit.reason)
        })
        .collect()
}
