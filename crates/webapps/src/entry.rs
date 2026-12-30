//! Desktop entries of web apps. Removing the entry removes the app, so a person
//! or another tool can also do it by hand.
use crate::{
    Address, Browser, Profile,
    browser::{delete, running},
    clean_name, icon,
};
use glib::{KeyFile, KeyFileFlags};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

pub const ADDRESS_KEY: &str = "X-Lumen-WebApp";
const PROFILE_KEY: &str = "X-Lumen-Profile";
const SHORTCUT_KEY: &str = "X-Lumen-Shortcut";
const WORKSPACE_KEY: &str = "X-Lumen-Workspace";
const GROUP: &str = "Desktop Entry";

const NOT_SAVED: &str = "Could not save the app. Check the free space in your home folder.";

/// What a person approved.
#[derive(Clone, Debug)]
pub struct New {
    pub address: Address,
    pub name: String,
    pub icon: Vec<u8>,
    pub separate: bool,
    pub shortcut: Option<String>,
    /// From 1. Without one, windows open where the person is.
    pub workspace: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebApp {
    /// The desktop ID.
    pub id: String,
    pub name: String,
    pub url: String,
    pub icon: PathBuf,
    /// The folder of a separate profile.
    pub profile: Option<PathBuf>,
    pub shortcut: Option<String>,
    pub workspace: Option<u32>,
    class: String,
}

fn folder() -> PathBuf {
    glib::user_data_dir().join("applications")
}

/// Every web app of this account, by name.
pub fn installed() -> Vec<WebApp> {
    let mut apps: Vec<_> = fs::read_dir(folder())
        .into_iter()
        .flatten()
        .filter_map(|file| WebApp::load(file.ok()?.file_name().to_str()?))
        .collect();
    apps.sort_by_cached_key(|app| (app.name.to_lowercase(), app.id.clone()));
    apps
}

/// Run once in a background worker when the launcher starts. Only replace
/// Lumen's own icons. The desktop entry and browser profile stay intact.
pub fn refresh_icons() {
    let mut rendered = std::collections::HashMap::new();
    for app in installed() {
        let generated = icons().join(Path::new(&app.id).with_extension("png"));
        let entry = folder().join(&app.id);
        if app.icon != generated || entry.is_symlink() || generated.is_symlink() {
            continue;
        }
        let Ok(address) = Address::parse(&app.url) else {
            continue;
        };
        let Some((_, id)) = icon::bundled(&address.host) else {
            continue;
        };
        let Some(png) = rendered.entry(id).or_insert_with(|| icon::artwork(id)) else {
            continue;
        };
        if fs::read(&generated).as_ref().ok() == Some(png) {
            continue;
        }
        // An app can be removed or edited while its SVG is being decoded.
        if WebApp::load(&app.id).as_ref() == Some(&app) && write(&generated, png).is_ok() {
            // Notify desktop entry monitors without rewriting any settings.
            let _ = fs::File::open(entry)
                .and_then(|file| file.set_modified(std::time::SystemTime::now()));
        }
    }
}

impl WebApp {
    pub fn load(id: &str) -> Option<Self> {
        id.rsplit_once(".webapp.")?
            .1
            .strip_suffix(".desktop")
            .filter(|slug| is_slug(slug))?;
        let file = read(&folder().join(id)).ok()?;
        let get = |key| {
            let value = file.string(GROUP, key).ok()?;
            Some(value.to_string()).filter(|value| !value.is_empty())
        };
        Some(Self {
            id: id.into(),
            name: get("Name")?,
            url: get(ADDRESS_KEY)?,
            icon: get("Icon")?.into(),
            profile: get(PROFILE_KEY).map(PathBuf::from),
            shortcut: get(SHORTCUT_KEY),
            workspace: get(WORKSPACE_KEY)
                .and_then(|n| n.parse().ok())
                .filter(|n| *n > 0),
            class: get("StartupWMClass").unwrap_or_default(),
        })
    }

    /// Saves the name, the shortcut and the workspace. The address and the
    /// profile stay, because the sign-ins and the window belong to them.
    pub fn save(&self) -> Result<(), &'static str> {
        let path = folder().join(&self.id);
        let file = read(&path).map_err(|_| "This web app is no longer installed.")?;
        file.set_string(GROUP, "Name", &self.name);
        choices(&file, self.shortcut.as_deref(), self.workspace);
        write(&path, file.to_data().as_bytes()).map_err(|_| NOT_SAVED)
    }

    /// A shared profile stays as it is. A separate one goes with the app.
    pub fn remove(&self) -> Result<(), &'static str> {
        if let Some(profile) = &self.profile {
            if running(profile) {
                return Err("Close the app first. Its profile is still in use.");
            }
            delete(profile)
                .map_err(|_| "Could not delete the profile. Nothing else was removed.")?;
        }
        // The entry goes last, so that a failure can be repeated.
        if self.icon.parent() == Some(&icons()) {
            let _ = fs::remove_file(&self.icon);
        }
        match fs::remove_file(folder().join(&self.id)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                Err("Could not remove the launcher.")
            }
            _ => Ok(()),
        }
    }
}

impl New {
    /// An app whose windows would look the same to the desktop. That is any
    /// app with this host and path in the shared profile, whatever its port.
    pub fn twin<'a>(
        address: &Address,
        browser: &Browser,
        apps: &'a [WebApp],
    ) -> Option<&'a WebApp> {
        let class = address.window_class(&browser.directory(&Profile::Shared));
        apps.iter().find(|app| app.class == class)
    }

    pub fn install(&self, browser: &Browser) -> Result<WebApp, &'static str> {
        let name = clean_name(&self.name);
        if name.is_empty() {
            return Err("Give the app a name first.");
        }
        if !self.separate && Self::twin(&self.address, browser, &installed()).is_some() {
            return Err("Another web app already uses this address. Choose a separate profile.");
        }
        let prefix = browser.prefix();
        let taken = |slug: &str| {
            [
                folder().join(format!("{prefix}{slug}.desktop")),
                browser.folder(slug),
            ]
            .iter()
            .any(|path| fs::symlink_metadata(path).is_ok())
        };
        let base = slug(&name, &self.address);
        let slug = std::iter::once(base.clone())
            .chain((2..1000).map(|n| format!("{base}_{n}")))
            .find(|slug| !taken(slug))
            .ok_or(NOT_SAVED)?;
        let id = format!("{prefix}{slug}.desktop");
        let icon = icons().join(format!("{prefix}{slug}.png"));
        let profile = if self.separate {
            Profile::Separate(slug.clone())
        } else {
            Profile::Shared
        };
        let directory = browser.directory(&profile);
        let argv = browser.arguments(&profile, &directory, &self.address.url);

        let file = KeyFile::new();
        let set = |key, value: &str| file.set_string(GROUP, key, value);
        set("Type", "Application");
        set("Name", &name);
        set("Comment", &self.address.label);
        set(
            "Exec",
            &argv
                .iter()
                .map(|arg| quote(arg))
                .collect::<Vec<_>>()
                .join(" "),
        );
        if let Some(path) = browser.try_exec() {
            set("TryExec", &path.to_string_lossy());
        }
        if self.icon.is_empty() {
            set("Icon", "web-browser");
        } else {
            set("Icon", &icon.to_string_lossy());
        }
        set("StartupWMClass", &self.address.window_class(&directory));
        file.set_boolean(GROUP, "StartupNotify", true);
        set("Categories", "Network;");
        set("Keywords", &format!("{};web app;", self.address.label));
        set(ADDRESS_KEY, &self.address.url);
        if self.separate {
            set(PROFILE_KEY, &browser.folder(&slug).to_string_lossy());
        }
        choices(&file, self.shortcut.as_deref(), self.workspace);

        // The icon comes first, so that the entry never shows without it.
        if !self.icon.is_empty() {
            write(&icon, &self.icon).map_err(|_| NOT_SAVED)?;
        }
        if write(&folder().join(&id), file.to_data().as_bytes()).is_err() {
            let _ = fs::remove_file(&icon);
            return Err(NOT_SAVED);
        }
        WebApp::load(&id).ok_or(NOT_SAVED)
    }
}

fn icons() -> PathBuf {
    glib::user_data_dir().join("lumen/web-apps")
}

fn read(path: &Path) -> Result<KeyFile, glib::Error> {
    let file = KeyFile::new();
    file.load_from_file(
        path,
        KeyFileFlags::KEEP_COMMENTS | KeyFileFlags::KEEP_TRANSLATIONS,
    )?;
    Ok(file)
}

fn choices(file: &KeyFile, shortcut: Option<&str>, workspace: Option<u32>) {
    for (key, value) in [
        (SHORTCUT_KEY, shortcut.map(String::from)),
        (WORKSPACE_KEY, workspace.map(|n| n.to_string())),
    ] {
        match value {
            Some(value) => file.set_string(GROUP, key, &value),
            None => {
                let _ = file.remove_key(GROUP, key);
            }
        }
    }
}

/// Replaces the file in one step, so the desktop never reads half of it.
fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    fs::create_dir_all(path.parent().unwrap())?;
    glib::file_set_contents(path, bytes).map_err(io::Error::other)
}

/// One argument of an Exec line. A percent sign starts a field code there.
fn quote(arg: &str) -> String {
    let mut out = String::from("\"");
    for c in arg.chars() {
        match c {
            '"' | '`' | '$' | '\\' => out.extend(['\\', c]),
            '%' => out.push_str("%%"),
            c => out.push(c),
        }
    }
    out + "\""
}

/// Dashes in a desktop ID can stand for folders, so there are none.
pub(crate) fn is_slug(text: &str) -> bool {
    (1..=48).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn slug(name: &str, address: &Address) -> String {
    let words = |text: &str| {
        let text: String = text
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    ' '
                }
            })
            .collect();
        let slug = text.split_whitespace().collect::<Vec<_>>().join("_");
        slug[..slug.len().min(40)].trim_end_matches('_').to_owned()
    };
    [words(name), words(&address.host)]
        .into_iter()
        .find(|slug| !slug.is_empty())
        .unwrap_or_else(|| "app".into())
}

#[cfg(test)]
mod tests;
