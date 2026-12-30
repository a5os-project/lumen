//! Keep the shell's complete favorites list, including apps on offline media.
pub const PINS: &str = "favorite-apps";

// Render existing GNOME favorites using the same ID as the running GTK app.
// Keep their original IDs on disk so removing A5OS restores those favorites.
pub const REDIRECTS: [(&str, &str); 4] = [
    (
        "org.gnome.Calculator.desktop",
        "org.a5os.Calculator.desktop",
    ),
    ("org.gnome.DiskUtility.desktop", "org.a5os.Disks.desktop"),
    ("org.gnome.Resources.desktop", "org.a5os.Monitor.desktop"),
    ("org.gnome.Settings.desktop", "org.a5os.Settings.desktop"),
];

pub fn display_id(id: &str) -> &str {
    REDIRECTS
        .iter()
        .find(|(old, _)| id == *old)
        .map_or(id, |(_, new)| *new)
}

pub fn candidate(id: &str) -> bool {
    id.len() <= 255
        && id.len() > ".desktop".len()
        && id.ends_with(".desktop")
        && !id.contains(['/', '\\', ':'])
        && !id.chars().any(char::is_control)
        && !matches!(
            id,
            "io.github.lumen.Launcher.desktop" | "org.a5os.Dock.desktop" | "a5os-dock.desktop"
        )
}
