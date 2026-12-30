//! One shortcut for a web app, without taking a combination from anything else.
use gtk::{gdk, gio, glib, prelude::*};
use lumen_webapps::WebApp;

// Mutter also accepts key codes, which A5OS uses to resize tiles.
fn parse(accel: &str) -> Option<(gdk::Key, gdk::ModifierType)> {
    gtk::accelerator_parse(accel).or_else(|| {
        let display = gdk::Display::default()?;
        let (_, codes, mods) = gtk::accelerator_parse_with_keycode(accel, Some(&display))?;
        let keys = display.map_keycode(*codes.first()?)?;
        Some((keys.first()?.1, mods))
    })
}

pub fn label(accel: &str) -> String {
    let Some((key, mods)) = parse(accel) else {
        return accel.into();
    };
    let names = [
        (gdk::ModifierType::SUPER_MASK, "Super"),
        (gdk::ModifierType::CONTROL_MASK, "Ctrl"),
        (gdk::ModifierType::ALT_MASK, "Alt"),
        (gdk::ModifierType::SHIFT_MASK, "Shift"),
    ];
    let key = gtk::accelerator_get_label(key, gdk::ModifierType::empty());
    let held = names.iter().filter(|(mask, _)| mods.contains(*mask));
    held.map(|(_, name)| (*name).to_owned())
        .chain([key.into()])
        .collect::<Vec<_>>()
        .join("+")
}

/// The accelerator for these keys, or what to do instead.
pub fn choose(key: gdk::Key, mods: gdk::ModifierType, apps: &[WebApp]) -> Result<String, String> {
    let mods = mods & gtk::accelerator_get_default_mod_mask();
    let key = match key {
        gdk::Key::ISO_Left_Tab => gdk::Key::Tab,
        key => key.to_lower(),
    };
    // The shortcut works everywhere, so it must not take one that apps use
    // themselves, such as Ctrl+C or Ctrl+Shift+C.
    let both = gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK;
    if !(mods.contains(gdk::ModifierType::SUPER_MASK) || mods.contains(both))
        || !(gtk::accelerator_valid(key, mods) || key == gdk::Key::Tab)
    {
        return Err("Include Super, or both Ctrl and Alt.".into());
    }
    let accel = gtk::accelerator_name(key, mods);
    match owner((key, mods), apps) {
        Some(owner) => Err(format!("{} is already used by {owner}.", label(&accel))),
        None => Ok(accel.into()),
    }
}

fn owner(wanted: (gdk::Key, gdk::ModifierType), apps: &[WebApp]) -> Option<String> {
    let same = |accel: &str| parse(accel) == Some(wanted);
    if let Some(app) = apps
        .iter()
        .find(|app| app.shortcut.as_deref().is_some_and(same))
    {
        return Some(app.name.clone());
    }
    let source = gio::SettingsSchemaSource::default()?;
    let (ids, _) = source.list_schemas(true);
    let media = "org.gnome.settings-daemon.plugins.media-keys";
    for id in ids {
        // The same schemas that Settings → Shortcuts checks.
        if !(id.starts_with("org.a5os.") || id.ends_with(".keybindings") || id == media) {
            continue;
        }
        let Some(schema) = source.lookup(&id, true) else {
            continue;
        };
        let settings = gio::Settings::new_full(&schema, gio::SettingsBackend::NONE, None);
        for key in schema.list_keys() {
            let value = settings.value(&key).get::<Vec<String>>();
            if value.is_some_and(|accels| accels.iter().any(|accel| same(accel))) {
                let summary = schema.key(&key).summary();
                return Some(summary.map_or_else(|| key.replace('-', " "), Into::into));
            }
        }
        if id == media
            && let Some(custom) = source.lookup(&format!("{media}.custom-keybinding"), true)
        {
            for path in settings.strv("custom-keybindings") {
                if !path.starts_with('/') || !path.ends_with('/') || path.contains("//") {
                    continue;
                }
                let settings =
                    gio::Settings::new_full(&custom, gio::SettingsBackend::NONE, Some(&path));
                if same(&settings.string("binding")) {
                    return Some(settings.string("name").into());
                }
            }
        }
    }
    None
}

/// How many workspaces there are to choose from.
pub fn workspaces() -> u32 {
    let setting = |id: &str, key: &str| {
        let schema = gio::SettingsSchemaSource::default()?.lookup(id, true)?;
        let settings = gio::Settings::new_full(&schema, gio::SettingsBackend::NONE, None);
        schema.has_key(key).then(|| settings.value(key))
    };
    let dynamic = setting("org.gnome.mutter", "dynamic-workspaces")
        .and_then(|value: glib::Variant| value.get::<bool>());
    if dynamic == Some(true) {
        return 10;
    }
    setting("org.gnome.desktop.wm.preferences", "num-workspaces")
        .and_then(|value| value.get::<i32>())
        .map_or(4, |count| count.clamp(1, 36) as u32)
}
