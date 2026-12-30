//! Typed launcher actions. Only the explicit terminal mode accepts shell text.
use crate::{calculate::Answer, files::FileHit, routes::Panel};
use gtk::gio;
use std::ffi::OsStr;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Copy(Answer),
    File(FileHit),
    Panel(&'static Panel, &'static str),
    BrowseClips,
    FindFiles(String),
    SearchAll(String),
    SearchSoftware(String),
    Power(Power),
    Terminal(String),
    Cancel,
    Save,
    Clip(String),
    Clear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    LockScreen,
    LogOut,
    Restart,
    ShutDown,
    Suspend,
    SwitchUser,
}

impl Power {
    pub fn from_query(query: &str) -> Option<Self> {
        match query.to_ascii_lowercase().as_str() {
            "lock" | "lock screen" => Some(Self::LockScreen),
            "suspend" | "sleep" => Some(Self::Suspend),
            "switch user" => Some(Self::SwitchUser),
            "restart" | "reboot" => Some(Self::Restart),
            "shutdown" | "shut down" | "power off" | "poweroff" => Some(Self::ShutDown),
            "logout" | "log out" => Some(Self::LogOut),
            _ => None,
        }
    }

    pub fn immediate(self) -> bool {
        !matches!(self, Self::LogOut | Self::Suspend)
    }

    pub fn presentation(self) -> (&'static str, &'static str) {
        match self {
            Self::LockScreen => ("system-lock-screen-symbolic", "Lock Screen"),
            Self::SwitchUser => ("system-switch-user-symbolic", "Switch User"),
            Self::Suspend => ("weather-clear-night-symbolic", "Suspend"),
            Self::LogOut => ("system-log-out-symbolic", "Log Out"),
            Self::Restart => ("system-reboot-symbolic", "Restart"),
            Self::ShutDown => ("system-shutdown-symbolic", "Shut Down"),
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::LockScreen => "lock-screen",
            Self::LogOut => "logout",
            Self::Restart => "restart",
            Self::ShutDown => "power-off",
            Self::Suspend => "suspend",
            Self::SwitchUser => "switch-user",
        }
    }

    // A standalone install without the Shell extension retains the previous
    // GNOME helpers. Check the exit status so a refusal stays visible.
    pub fn standalone(self) -> Option<&'static [&'static str]> {
        match self {
            Self::LockScreen => Some(&[
                "gdbus",
                "call",
                "--session",
                "--dest",
                "org.gnome.ScreenSaver",
                "--object-path",
                "/org/gnome/ScreenSaver",
                "--method",
                "org.gnome.ScreenSaver.Lock",
            ]),
            Self::LogOut => Some(&["gnome-session-quit", "--logout"]),
            Self::Restart => Some(&["gnome-session-quit", "--reboot"]),
            Self::ShutDown => Some(&["gnome-session-quit", "--power-off"]),
            Self::Suspend | Self::SwitchUser => None,
        }
    }
}

impl Action {
    pub fn presentation(&self) -> (&str, &str, &str) {
        match self {
            Self::Copy(answer) => (
                "accessories-calculator-symbolic",
                &answer.text,
                if answer.css {
                    "1 rem = 16 px"
                } else {
                    "Calculator"
                },
            ),
            Self::File(hit) => ("text-x-generic-symbolic", &hit.name, &hit.folder),
            Self::Panel(panel, _) => (panel.icon, panel.name, "Settings"),
            Self::BrowseClips => ("edit-paste-symbolic", "Search saved text", "clip:"),
            Self::FindFiles(_) => ("folder-symbolic", "Search in Files", "/"),
            Self::SearchAll(_) => ("folder-open-symbolic", "Search all in Files", ""),
            Self::SearchSoftware(_) => {
                ("system-software-install-symbolic", "Search in Software", "")
            }
            Self::Power(power) => {
                let (icon, label) = power.presentation();
                (
                    icon,
                    label,
                    if *power == Power::Suspend {
                        "Sleep"
                    } else {
                        "End session"
                    },
                )
            }
            Self::Terminal(command) => ("utilities-terminal-symbolic", command, "Terminal"),
            Self::Cancel => ("go-previous-symbolic", "Cancel", "Esc"),
            Self::Save => (
                "list-add-symbolic",
                "Save clipboard text once",
                "This session only",
            ),
            Self::Clip(text) => ("edit-paste-symbolic", text, "Saved text"),
            Self::Clear => (
                "edit-clear-all-symbolic",
                "Clear saved text",
                "This session",
            ),
        }
    }

    pub fn shortcuts(&self, review: bool) -> (&'static str, Option<&'static str>) {
        match self {
            Self::Copy(_) => ("Copy result", Some("Copy equation")),
            Self::File(_) => ("Open", Some("Show in Files")),
            Self::Panel(..) => ("Open Settings", None),
            Self::BrowseClips | Self::FindFiles(_) | Self::SearchSoftware(_) => ("Search", None),
            Self::SearchAll(_) => ("Open Files", None),
            Self::Power(power) if review || power.immediate() => (power.presentation().1, None),
            Self::Terminal(_) if review => ("Run in Terminal", None),
            Self::Power(_) | Self::Terminal(_) => ("Review", None),
            Self::Cancel => ("Cancel", None),
            Self::Save => ("Save once", None),
            Self::Clip(_) => ("Copy", Some("Remove")),
            Self::Clear => ("Clear all", None),
        }
    }

    // GSubprocess reaps the child without blocking the GTK thread. GNOME
    // handles session preferences, application inhibitors and authorization.
    pub fn launch(&self) -> Result<(), &'static str> {
        let argv: &[&str] = match self {
            Self::Panel(_, route) => &["a5os-settings", route],
            Self::SearchSoftware(query) => {
                return spawn(&["gnome-software", &format!("--search={query}")]);
            }
            Self::Terminal(text) => &[
                "ghostty",
                "--wait-after-command=true",
                "-e",
                "/bin/sh",
                "-c",
                text,
            ],
            _ => return Err("Unsupported action"),
        };
        spawn(argv)
    }
}

pub fn spawn(argv: &[&str]) -> Result<(), &'static str> {
    let args = argv.iter().map(OsStr::new).collect::<Vec<_>>();
    gio::Subprocess::newv(&args, gio::SubprocessFlags::NONE)
        .map(|_| ())
        .map_err(|_| "Could not start the application. Check that it is installed.")
}
