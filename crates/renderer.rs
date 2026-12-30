//! Keep small, mostly static surfaces off the 3D driver initialization path.
use gtk::{gdk, prelude::*};

pub fn configure() {
    // GTK 4.24's get_renderer_for_display() uses the inspector's per-display
    // override. Limit this private hook to that series. Using the process
    // environment instead would also change every application we launch.
    if gtk::major_version() == 4
        && gtk::minor_version() == 24
        && std::env::var_os("GSK_RENDERER").is_none()
        && let Some(display) = gdk::Display::default()
    {
        // SAFETY: GTK reads this key as a const char*. set_data boxes the
        // NUL-terminated byte array itself and owns it until replacement or
        // display destruction. This runs on the GTK thread before realization.
        unsafe { display.set_data("gsk-renderer", *b"cairo\0") };
    }
}
