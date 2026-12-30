//! One plain PNG per app. The desktop never decodes the file from the site.
use gdk_pixbuf::{InterpType, Pixbuf, PixbufLoader, prelude::*};
use std::hash::{DefaultHasher, Hash, Hasher};

const SIDE: i32 = 512;
/// Smaller ones are a blur in the dock. A letter is easier to recognize.
const LEAST: i32 = 32;

/// Match the parsed host, never a site-supplied title or an editable app name.
pub(crate) fn bundled(host: &str) -> Option<(&'static str, &'static str)> {
    match host.strip_prefix("www.").unwrap_or(host) {
        "x.com" | "twitter.com" => Some(("X", "p2-x")),
        "chatgpt.com" => Some(("ChatGPT", "chatgpt")),
        "claude.ai" => Some(("Claude", "claude-desktop")),
        "discord.com" => Some(("Discord", "discord")),
        "open.spotify.com" => Some(("Spotify", "spotify")),
        "web.telegram.org" => Some(("Telegram", "telegram")),
        "app.slack.com" => Some(("Slack", "slack")),
        _ => None,
    }
}

pub(crate) fn artwork(id: &str) -> Option<Vec<u8>> {
    let path = format!("icons/A5OS/scalable/apps/{id}.svg");
    glib::system_data_dirs()
        .iter()
        .find_map(|dir| png(&std::fs::read(dir.join(&path)).ok()?))
}

/// The gdk-pixbuf in Debian decodes in a sandbox. Call this off the UI thread.
pub fn png(bytes: &[u8]) -> Option<Vec<u8>> {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]);
    let image = load(bytes, head.contains("<svg") || head.contains("<?xml"))?;
    (image.width().max(image.height()) >= LEAST).then_some(())?;
    image.save_to_bufferv("png", &[]).ok()
}

fn load(bytes: &[u8], vector: bool) -> Option<Pixbuf> {
    let loader = PixbufLoader::new();
    // Set the size before decoding, so a huge picture cannot fill the memory.
    loader.connect_size_prepared(move |loader, width, height| {
        let largest = width.max(height).max(1);
        if vector || largest > SIDE {
            let scale = |side: i32| (i64::from(side) * i64::from(SIDE) / i64::from(largest)).max(1);
            loader.set_size(scale(width) as i32, scale(height) as i32);
        }
    });
    let written = loader.write(bytes);
    let closed = loader.close();
    written.and(closed).ok()?;
    let image = loader.pixbuf()?;
    let largest = image.width().max(image.height());
    if largest <= SIDE {
        return Some(image);
    }
    // A loader may ignore the requested size.
    let scale = |side: i32| (side * SIDE / largest).max(1);
    image.scale_simple(
        scale(image.width()),
        scale(image.height()),
        InterpType::Bilinear,
    )
}

/// The first letter on a color of its own, for a site without a usable icon.
pub fn letter(name: &str, host: &str) -> Option<Vec<u8>> {
    const COLORS: [&str; 8] = [
        "#b4490f", "#a8324a", "#8a3f9e", "#5a4fc0", "#2467b5", "#11757c", "#2c7a3d", "#7a6312",
    ];
    let mut hash = DefaultHasher::new();
    host.hash(&mut hash);
    let color = COLORS[hash.finish() as usize % COLORS.len()];
    let letter = name
        .chars()
        .find(|c| c.is_alphanumeric())
        .map_or('W', |c| c.to_uppercase().next().unwrap_or(c));
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="512" height="512"><rect x="24" y="24" width="464" height="464" rx="104" fill="{color}"/><text x="256" y="358" font-family="Geist, sans-serif" font-weight="600" font-size="290" text-anchor="middle" fill="#fff">{letter}</text></svg>"##
    );
    png(svg.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(side: i32) -> Vec<u8> {
        let image = Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, true, 8, side, side).unwrap();
        image.fill(0x336699ff);
        image.save_to_bufferv("png", &[]).unwrap()
    }

    fn side(png: &[u8]) -> i32 {
        load(png, false).unwrap().width()
    }

    #[test]
    fn icons_become_a_png_of_bounded_size() {
        assert_eq!(side(&png(&picture(180)).unwrap()), 180);
        assert_eq!(side(&png(&picture(2000)).unwrap()), SIDE);
        assert!(png(&picture(16)).is_none());
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M0 0h16v16z"/></svg>"#;
        assert_eq!(side(&png(svg).unwrap()), SIDE);
        for bad in [&b""[..], b"<html>", b"\x89PNG\r\n\x1a\n", b"<svg"] {
            assert!(png(bad).is_none());
        }
    }

    #[test]
    fn a_letter_replaces_a_missing_icon() {
        let icons =
            ["Claude", "élan", "<&", "日本"].map(|name| letter(name, "example.com").unwrap());
        assert!(icons.iter().all(|icon| side(icon) == SIDE));
        assert_ne!(icons[0], icons[1], "The letters were not drawn");
        let hosts = ["a", "b", "c", "d", "e", "f", "g", "h"];
        let first = letter("A", hosts[0]);
        assert!(hosts.iter().any(|host| letter("A", host) != first));
    }
}
