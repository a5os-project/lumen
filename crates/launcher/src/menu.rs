//! Native desktop destinations shared by the start menu and search. Building
//! a page is pure. Only a visible switch or an activation reads GSettings.
use crate::actions::{self, Action, Power};
use crate::places::Place;
use crate::routes;
use gtk::{gio, glib, prelude::*};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Home,
    Apps,
    Files,
    Capture,
    Toggle,
    Style,
    Setup,
    Update,
    About,
    System,
}

impl Page {
    pub fn title(self) -> &'static str {
        match self {
            Self::Home => "A5OS",
            Self::Apps => "Apps",
            Self::Files => "Files",
            Self::Capture => "Capture",
            Self::Toggle => "Toggle",
            Self::Style => "Style",
            Self::Setup => "Setup",
            Self::Update => "Update",
            Self::About => "About",
            Self::System => "System",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub title: &'static str,
    pub icon: &'static str,
    pub target: Target,
    pub hint: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Menu(Page),
    AllApps,
    Pinned,
    Recent,
    Frequent,
    WebApps,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    View(View),
    Prefix(&'static str),
    Place(Place),
    Action(Action),
    Command(Command),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Launch(&'static [&'static str]),
    DoNotDisturb,
    WindowGaps,
    Animations,
    ClockSeconds,
}

impl Command {
    // Only whole-app launches can be replaced by an equivalent catalog
    // result. A matching name alone could hide a section or a specific mode.
    pub fn desktop_id(&self) -> Option<&'static str> {
        match self {
            Self::Launch(["a5os-settings"]) => Some("org.a5os.Settings.desktop"),
            Self::Launch(["a5os-settings", "wallpaper"]) => Some("org.a5os.Wallpaper.desktop"),
            Self::Launch(["a5os-monitor"]) => Some("org.a5os.Monitor.desktop"),
            Self::Launch(["a5os-disks"]) => Some("org.a5os.Disks.desktop"),
            Self::Launch(["gnome-firmware"]) => Some("org.gnome.Firmware.desktop"),
            _ => None,
        }
    }

    pub fn is_toggle(&self) -> bool {
        !matches!(self, Self::Launch(_))
    }

    fn setting(
        &self,
        backend: Option<&gio::SettingsBackend>,
    ) -> Option<(gio::Settings, &'static str)> {
        let (name, key) = match self {
            Self::Launch(_) => return None,
            Self::DoNotDisturb => ("org.gnome.desktop.notifications", "show-banners"),
            Self::WindowGaps => ("org.a5os.tiling", "gaps-enabled"),
            Self::Animations => ("org.gnome.desktop.interface", "enable-animations"),
            Self::ClockSeconds => ("org.gnome.desktop.interface", "clock-show-seconds"),
        };
        // A standalone launcher can run without the A5OS schemas.
        let schema = gio::SettingsSchemaSource::default()?.lookup(name, true)?;
        if !schema.has_key(key) || schema.key(key).value_type() != glib::VariantTy::BOOLEAN {
            return None;
        }
        Some((gio::Settings::new_full(&schema, backend, None), key))
    }

    // Keep this binding alive only for the lifetime of the visible row.
    // Read through the connected instance so external changes are delivered.
    pub fn watch(&self, update: impl Fn(bool) + 'static) -> Option<gio::Settings> {
        let (prefs, key) = self.setting(gio::SettingsBackend::NONE)?;
        let command = *self;
        let update = std::rc::Rc::new(update);
        let changed = update.clone();
        prefs.connect_changed(Some(key), move |prefs, _| {
            changed(command.enabled(prefs, key))
        });
        update(self.enabled(&prefs, key));
        Some(prefs)
    }

    fn enabled(&self, prefs: &gio::Settings, key: &str) -> bool {
        // GNOME stores the positive "show banners" preference.
        prefs.boolean(key) != matches!(self, Self::DoNotDisturb)
    }

    pub fn run(&self) -> Result<(), &'static str> {
        if let Self::Launch(argv) = self {
            return actions::spawn(argv);
        }
        let (prefs, key) = self
            .setting(gio::SettingsBackend::NONE)
            .ok_or("This setting is unavailable on this desktop.")?;
        Self::flip(&prefs, key)
    }

    fn flip(prefs: &gio::Settings, key: &str) -> Result<(), &'static str> {
        if !prefs.is_writable(key) {
            return Err("This setting is locked by your administrator.");
        }
        prefs
            .set_boolean(key, !prefs.boolean(key))
            .map_err(|_| "Could not change this setting.")
    }
}

fn item(title: &'static str, icon: &'static str, target: Target) -> Item {
    Item {
        title,
        icon,
        target,
        hint: "",
    }
}

fn section(page: Page, icon: &'static str) -> Item {
    item(page.title(), icon, Target::View(View::Menu(page)))
}

fn panel(panel: &'static routes::Panel) -> Item {
    let title = match panel.id {
        "system" => "System Settings",
        "users" => "Account",
        "updates" => "System Updates",
        "about" => "About A5OS",
        _ => panel.name,
    };
    item(
        title,
        panel.icon,
        Target::Action(Action::Panel(panel, panel.id)),
    )
}

fn command(title: &'static str, icon: &'static str, cmd: Command) -> Item {
    item(title, icon, Target::Command(cmd))
}

fn launch(title: &'static str, icon: &'static str, argv: &'static [&'static str]) -> Item {
    command(title, icon, Command::Launch(argv))
}

pub fn power(action: Power) -> Item {
    let (icon, title) = action.presentation();
    Item {
        title,
        icon,
        hint: if action.immediate() {
            "Immediately"
        } else {
            "Review"
        },
        target: Target::Action(Action::Power(action)),
    }
}

impl Item {
    pub fn exact(&self, query: &str) -> bool {
        match self.target {
            Target::Action(Action::Power(action)) => Power::from_query(query) == Some(action),
            _ => self.title.eq_ignore_ascii_case(query),
        }
    }
}

pub fn items(page: Page) -> Vec<Item> {
    use Page::*;
    match page {
        Home => vec![
            section(Apps, "view-app-grid-symbolic"),
            Item {
                hint: "@",
                ..item("Windows", "focus-windows-symbolic", Target::Prefix("@"))
            },
            section(Files, "folder-symbolic"),
            section(Capture, "camera-photo-symbolic"),
            section(Toggle, "checkbox-checked-symbolic"),
            section(Style, "preferences-desktop-appearance-symbolic"),
            section(Setup, "preferences-system-symbolic"),
            Item {
                hint: "Software",
                ..launch(
                    "Install",
                    "list-add-symbolic",
                    &["a5os-software", "--mode=overview"],
                )
            },
            Item {
                hint: "Software",
                ..launch(
                    "Remove",
                    "list-remove-symbolic",
                    &["a5os-software", "--mode=installed"],
                )
            },
            section(Update, "view-refresh-symbolic"),
            section(About, "help-about-symbolic"),
            section(System, "system-shutdown-symbolic"),
        ],
        Apps => vec![
            item(
                "All Apps",
                "view-list-symbolic",
                Target::View(View::AllApps),
            ),
            item("Pinned", "view-pin-symbolic", Target::View(View::Pinned)),
            item("Frequent", "starred-symbolic", Target::View(View::Frequent)),
            item(
                "Install Web App",
                "web-browser-symbolic",
                Target::View(View::WebApps),
            ),
        ],
        Files => vec![
            Item {
                hint: "/",
                ..item(
                    "Search Files",
                    "system-search-symbolic",
                    Target::Prefix("/"),
                )
            },
            item(
                "Recent",
                "document-open-recent-symbolic",
                Target::View(View::Recent),
            ),
        ]
        .into_iter()
        .chain(Place::ALL.map(|place| {
            let (title, icon) = place.label();
            item(title, icon, Target::Place(place))
        }))
        .collect(),
        Capture => vec![
            launch(
                "Take Screenshot",
                "camera-photo-symbolic",
                &["a5snap", "smart"],
            ),
            launch(
                "Select Region",
                "edit-select-symbolic",
                &["a5snap", "region"],
            ),
            launch(
                "Choose Window",
                "window-new-symbolic",
                &["a5snap", "windows"],
            ),
            launch(
                "Scrolling Capture",
                "view-continuous-symbolic",
                &["a5snap", "scroll"],
            ),
            launch(
                "Capture and Edit",
                "document-edit-symbolic",
                &["a5snap", "smart", "--edit"],
            ),
            Item {
                hint: "clip:",
                ..item(
                    "Search Saved Text",
                    "edit-paste-symbolic",
                    Target::Prefix("clip:"),
                )
            },
        ],
        Toggle => vec![
            command(
                "Do Not Disturb",
                "notifications-disabled-symbolic",
                Command::DoNotDisturb,
            ),
            command("Window Gaps", "view-grid-symbolic", Command::WindowGaps),
            command(
                "Animations",
                "media-playback-start-symbolic",
                Command::Animations,
            ),
            command(
                "Clock Seconds",
                "preferences-system-time-symbolic",
                Command::ClockSeconds,
            ),
        ],
        Style => vec![
            panel(&routes::APPEARANCE),
            launch(
                "Wallpaper",
                "preferences-desktop-wallpaper-symbolic",
                &["a5os-settings", "wallpaper"],
            ),
            panel(&routes::DOCK),
            panel(&routes::WORKSPACES),
        ],
        Setup => vec![
            launch(
                "Settings",
                "preferences-system-symbolic",
                &["a5os-settings"],
            ),
            panel(&routes::USERS),
            panel(&routes::NETWORK),
            panel(&routes::BLUETOOTH),
            panel(&routes::VPN),
            panel(&routes::DISPLAY),
            panel(&routes::HARDWARE),
            panel(&routes::PRINTERS),
            panel(&routes::COLOR),
            panel(&routes::SHORTCUTS),
            panel(&routes::APPLICATIONS),
            panel(&routes::AI),
            panel(&routes::PRIVACY),
            panel(&routes::REGION),
            panel(&routes::SYSTEM),
            panel(&routes::DEVELOPER),
        ],
        Update => vec![
            panel(&routes::UPDATES),
            launch(
                "App Updates",
                "system-software-install-symbolic",
                &["a5os-software", "--mode=updates"],
            ),
            launch(
                "Firmware",
                "application-x-firmware-symbolic",
                &["gnome-firmware"],
            ),
            launch(
                "Update History",
                "document-open-recent-symbolic",
                &["a5os-software", "--mode=updated"],
            ),
        ],
        About => vec![
            panel(&routes::ABOUT),
            launch(
                "System Monitor",
                "applications-system-symbolic",
                &["a5os-monitor"],
            ),
            launch("Disks", "drive-harddisk-symbolic", &["a5os-disks"]),
        ],
        System => vec![
            power(Power::LockScreen),
            power(Power::LogOut),
            power(Power::Restart),
            power(Power::ShutDown),
            power(Power::Suspend),
            power(Power::SwitchUser),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_lists_the_original_sections_alongside_windows_and_files() {
        assert_eq!(
            items(Page::Home)
                .iter()
                .map(|item| item.title)
                .collect::<Vec<_>>(),
            [
                "Apps", "Windows", "Files", "Capture", "Toggle", "Style", "Setup", "Install",
                "Remove", "Update", "About", "System"
            ]
        );
        assert_eq!(
            items(Page::Apps)
                .iter()
                .map(|item| item.title)
                .collect::<Vec<_>>(),
            ["All Apps", "Pinned", "Frequent", "Install Web App"]
        );
        assert_eq!(
            items(Page::Files)
                .iter()
                .map(|item| item.title)
                .collect::<Vec<_>>(),
            [
                "Search Files",
                "Recent",
                "Home",
                "Downloads",
                "Documents",
                "Pictures"
            ]
        );
    }

    #[test]
    fn software_destinations_only_open_views_and_session_actions_match_search() {
        let software: Vec<_> = items(Page::Home)
            .into_iter()
            .chain(items(Page::Update))
            .filter_map(|item| match item.target {
                Target::Command(Command::Launch(["a5os-software", mode])) => Some(*mode),
                _ => None,
            })
            .collect();
        assert_eq!(
            software,
            [
                "--mode=overview",
                "--mode=installed",
                "--mode=updates",
                "--mode=updated"
            ]
        );
        for item in items(Page::System) {
            assert_eq!(
                item.target,
                Target::Action(Action::Power(Power::from_query(item.title).unwrap()))
            );
        }
    }

    #[test]
    fn switches_round_trip_on_a_private_backend() {
        let backend = gio::memory_settings_backend_new();
        for item in items(Page::Toggle) {
            let Target::Command(cmd) = item.target else {
                panic!("expected switch")
            };
            assert!(cmd.is_toggle());
            let Some((prefs, key)) = cmd.setting(Some(&backend)) else {
                // Optional outside an A5OS session.
                assert!(matches!(cmd, Command::WindowGaps));
                continue;
            };
            prefs.set_boolean(key, true).unwrap();
            let before = cmd.enabled(&prefs, key);
            assert_eq!(before, cmd != Command::DoNotDisturb);
            Command::flip(&prefs, key).unwrap();
            assert_ne!(before, cmd.enabled(&prefs, key));
            Command::flip(&prefs, key).unwrap();
            assert_eq!(before, cmd.enabled(&prefs, key));
        }
    }
}
