//! Native window surface and desktop appearance preferences.
use gtk::prelude::*;

pub fn style(window: &gtk::ApplicationWindow) {
    window.add_css_class("lumen");
    // A hidden titlebar keeps GTK's client-side shadow and rounded input region.
    let titlebar = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    titlebar.set_visible(false);
    window.set_titlebar(Some(&titlebar));

    let display = WidgetExt::display(window);
    let load = |css: gtk::CssProvider, source: &str| {
        css.load_from_string(source);
        gtk::style_context_add_provider_for_display(
            &display,
            &css,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    };
    load(gtk::CssProvider::new(), include_str!("style.css"));
    // GTK 4.20 introduced media queries. Older standalone builds use
    // the system palette with the same layout.
    if gtk::check_version(4, 20, 0).is_none() {
        // Media queries use the provider's preferences, which GTK keeps
        // independent from the display settings unless explicitly bound.
        a5os_accent::install();
        let css = gtk::CssProvider::new();
        let settings = gtk::Settings::for_display(&display);
        for property in ["color-scheme", "contrast"] {
            settings
                .bind_property(
                    &format!("gtk-interface-{property}"),
                    &css,
                    &format!("prefers-{property}"),
                )
                .sync_create()
                .build();
        }
        load(css, include_str!("horizon.css"));
    }
}
