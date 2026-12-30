//! The browser that opens web apps, and the profiles that they use there.
use gio::prelude::*;
use gio_unix::DesktopAppInfo;
use serde_json::Value;
use std::{
    fs, io,
    os::{
        fd::AsRawFd,
        unix::{ffi::OsStrExt, net::UnixStream},
    },
    path::{Path, PathBuf},
};

/// Desktop entry and settings folder. These share one rule for window names.
/// Other browsers have their own, so their windows would lose their icon.
const BROWSERS: [(&str, &str); 5] = [
    ("org.chromium.Chromium.desktop", "chromium"),
    ("com.google.Chrome.desktop", "google-chrome"),
    ("chromium.desktop", "chromium"),
    ("chromium-browser.desktop", "chromium"),
    ("google-chrome.desktop", "google-chrome"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Browser {
    pub name: String,
    command: Vec<String>,
    /// Missing once the browser is gone, which hides its web apps.
    try_exec: Option<PathBuf>,
    flatpak: Option<String>,
    settings: PathBuf,
    separate: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Profile {
    /// The sign-ins and extensions of the browser itself.
    Shared,
    /// A folder of its own, named after the app.
    Separate(String),
}

impl Browser {
    /// The default browser if it can open web apps, or else another one.
    pub fn find() -> Option<Self> {
        let default = gio::AppInfo::default_for_uri_scheme("https").and_then(|app| app.id());
        let rank = |id: &str| default.as_deref() != Some(id);
        let mut known = BROWSERS;
        known.sort_by_key(|(id, _)| rank(id));
        known
            .iter()
            .find_map(|(id, folder)| Self::new(&DesktopAppInfo::new(id)?, folder))
    }

    fn new(app: &DesktopAppInfo, folder: &str) -> Option<Self> {
        let name = app.name().into();
        let home = glib::home_dir();
        if let Some(id) = app.string("X-Flatpak") {
            let settings = home.join(".var/app").join(&id).join("config");
            let exports = [
                PathBuf::from("/var/lib/flatpak"),
                glib::user_data_dir().join("flatpak"),
            ];
            return Some(Self {
                name,
                command: ["flatpak", "run", &id].map(String::from).into(),
                try_exec: exports
                    .map(|root| root.join("exports/bin").join(&id))
                    .into_iter()
                    .find(|path| path.exists()),
                separate: settings.join("lumen-web-apps"),
                settings: settings.join(folder),
                flatpak: Some(id.into()),
            });
        }
        let program = app.executable()?;
        let config = glib::user_config_dir();
        Some(Self {
            name,
            command: vec![program.to_str()?.trim_matches('"').into()],
            try_exec: Some(program),
            flatpak: None,
            settings: config.join(folder),
            separate: config.join("lumen/web-apps"),
        })
    }

    /// GNOME only links a window of a Flatpak to a launcher that starts with
    /// the ID of the Flatpak.
    pub(crate) fn prefix(&self) -> String {
        let owner = self.flatpak.as_deref().unwrap_or("io.github.lumen");
        format!("{owner}.webapp.")
    }

    pub(crate) fn try_exec(&self) -> Option<&Path> {
        self.try_exec.as_deref()
    }

    pub(crate) fn folder(&self, name: &str) -> PathBuf {
        self.separate.join(name)
    }

    /// The name of the profile folder, which is also part of the window name.
    pub(crate) fn directory(&self, profile: &Profile) -> String {
        match profile {
            Profile::Separate(name) => name.clone(),
            Profile::Shared => fs::read(self.settings.join("Local State"))
                .ok()
                .and_then(|text| serde_json::from_slice::<Value>(&text).ok())
                .and_then(|state| Some(state.pointer("/profile/last_used")?.as_str()?.to_owned()))
                .filter(|name| {
                    !name.is_empty()
                        && !name.contains(['/', '\\'])
                        && !name.starts_with('.')
                        && self.settings.join(name).is_dir()
                })
                .unwrap_or_else(|| "Default".into()),
        }
    }

    pub(crate) fn arguments(&self, profile: &Profile, directory: &str, url: &str) -> Vec<String> {
        let mut argv = self.command.clone();
        if let Profile::Separate(name) = profile {
            argv.push(format!("--user-data-dir={}", self.folder(name).display()));
            argv.push("--no-first-run".into());
            argv.push("--no-default-browser-check".into());
        }
        argv.push(format!("--profile-directory={directory}"));
        argv.push(format!("--app={url}"));
        argv
    }
}

/// Every place that can hold separate profiles, to check a path before use.
fn roots() -> Vec<PathBuf> {
    let apps = glib::home_dir().join(".var/app");
    let flatpak = |id: &str| {
        let id = id.strip_suffix(".desktop").unwrap_or(id);
        apps.join(id).join("config/lumen-web-apps")
    };
    let mut roots: Vec<_> = BROWSERS.iter().map(|(id, _)| flatpak(id)).collect();
    roots.push(glib::user_config_dir().join("lumen/web-apps"));
    roots
}

/// Whether this is a folder that we named, in a place that we use.
pub(crate) fn owned(folder: &Path) -> bool {
    let named = folder
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(crate::entry::is_slug);
    named
        && folder
            .parent()
            .is_some_and(|parent| roots().iter().any(|root| root == parent))
}

/// Whether a browser still uses this profile. Deleting it cannot be undone, so
/// two signs are checked and anything unexpected counts as in use.
pub(crate) fn running(folder: &Path) -> bool {
    started_with(folder) || answers(folder)
}

/// A process of this account that was started with the profile. This also sees
/// the browser inside a Flatpak.
fn started_with(folder: &Path) -> bool {
    let mut wanted = b"--user-data-dir=".to_vec();
    wanted.extend(folder.as_os_str().as_bytes());
    let Ok(processes) = fs::read_dir("/proc") else {
        return true;
    };
    processes
        .flatten()
        .filter(|entry| entry.file_name().as_bytes().iter().all(u8::is_ascii_digit))
        // Processes of others are not readable, and some end in the meantime.
        .filter_map(|entry| fs::read(entry.path().join("cmdline")).ok())
        .any(|line| line.split(|byte| *byte == 0).any(|arg| arg == wanted))
}

/// Chromium leaves its lock behind after a crash. Only a socket that refuses or
/// is gone means that nobody uses it.
fn answers(folder: &Path) -> bool {
    let socket = match fs::read_link(folder.join("SingletonSocket")) {
        Ok(socket) => socket,
        Err(error) => return error.kind() != io::ErrorKind::NotFound,
    };
    let mut places = vec![socket.clone()];
    // In a Flatpak the folder for temporary files is private.
    if let Ok(inside) = socket.strip_prefix("/tmp") {
        let instances = glib::user_runtime_dir().join(".flatpak");
        places.extend(
            BROWSERS
                .iter()
                .filter_map(|(id, _)| id.strip_suffix(".desktop"))
                .map(|id| instances.join(id).join("tmp").join(inside)),
        );
    }
    let gone = [io::ErrorKind::NotFound, io::ErrorKind::ConnectionRefused];
    places
        .iter()
        .any(|path| connect(path).map_or_else(|error| !gone.contains(&error.kind()), |_| true))
}

/// The path of a socket has at most 107 bytes. Going through the open folder
/// keeps it short.
fn connect(path: &Path) -> io::Result<UnixStream> {
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    let folder = fs::File::open(folder)?;
    let short = PathBuf::from(format!("/proc/self/fd/{}", folder.as_raw_fd()));
    UnixStream::connect(short.join(name))
}

/// Never follows a link out of the folder. A missing folder is already gone.
pub(crate) fn delete(folder: &Path) -> io::Result<()> {
    if !owned(folder) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    match fs::symlink_metadata(folder) {
        Ok(data) if data.is_dir() => fs::remove_dir_all(folder),
        Ok(_) => Err(io::ErrorKind::NotADirectory.into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}
