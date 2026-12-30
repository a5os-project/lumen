// Some launchers specify an absolute file. Prefer an installed
// desktop-ID icon when available, preserving the original in other themes.
use gtk::{gio, prelude::*};

pub fn resolve(icon: gio::Icon, id: &str, theme: &gtk::IconTheme) -> gio::Icon {
    if icon.is::<gio::FileIcon>()
        && let Some(name) = id.strip_suffix(".desktop")
        && theme.has_icon(name)
    {
        return gio::ThemedIcon::new(name).upcast();
    }
    icon
}
