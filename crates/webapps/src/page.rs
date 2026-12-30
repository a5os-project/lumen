//! The name and the icons that a page offers. The input is untrusted and often
//! malformed, so this only collects a few attributes and never fails.
use crate::clean_name;
use glib::{Uri, UriFlags};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Icon {
    pub url: String,
    /// Larger is better. Icons for a home screen come before plain favicons.
    pub rank: u32,
}

#[derive(Debug, Default)]
pub struct Page {
    pub title: Option<String>,
    /// What the site calls itself, the most specific first.
    pub name: Option<String>,
    pub manifest: Option<String>,
    pub icons: Vec<Icon>,
}

const MAX_ICONS: usize = 64;

/// Only the web, and never from a secure page to an insecure address.
pub fn resolve(base: &str, link: &str) -> Option<String> {
    let link = link.trim();
    if link.is_empty() || link.len() > 2000 || link.chars().any(char::is_control) {
        return None;
    }
    let url = Uri::resolve_relative(Some(base), link, UriFlags::ENCODED).ok()?;
    let secure = url.starts_with("https://");
    (secure || url.starts_with("http://") && !base.starts_with("https://")).then(|| url.into())
}

/// The largest side in a `sizes` attribute.
fn size(sizes: &str) -> Option<u32> {
    sizes
        .split_ascii_whitespace()
        .filter_map(|size| size.to_ascii_lowercase().split_once('x')?.0.parse().ok())
        .max()
}

pub fn scan(html: &str, base: &str) -> Page {
    let mut page = Page::default();
    let mut names = [None, None, None];
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        rest = &rest[start + 1..];
        if let Some(comment) = rest.strip_prefix("!--") {
            rest = comment.split_once("-->").map_or("", |(_, after)| after);
            continue;
        }
        let end = rest
            .find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(rest.len());
        let tag = rest[..end].to_ascii_lowercase();
        rest = &rest[end..];
        match tag.as_str() {
            // Their text can look like tags. Drawings have titles of their own.
            "script" | "style" | "svg" | "template" | "noscript" => {
                rest = skip(rest, &tag);
            }
            "title" if page.title.is_none() => {
                let Some((_, after)) = rest.split_once('>') else {
                    break;
                };
                let text = after.split('<').next().unwrap_or_default();
                page.title = Some(clean_name(&decode(text))).filter(|s| !s.is_empty());
                rest = after;
            }
            "meta" => {
                let (attributes, after) = attributes(rest);
                rest = after;
                let get = |name| find(&attributes, name);
                let key = get("name").or_else(|| get("property")).unwrap_or_default();
                let place = match key.to_ascii_lowercase().as_str() {
                    "application-name" => 0,
                    "apple-mobile-web-app-title" => 1,
                    "og:site_name" => 2,
                    _ => continue,
                };
                let name = get("content").map(clean_name).filter(|s| !s.is_empty());
                names[place] = names[place].take().or(name);
            }
            "link" => {
                let (attributes, after) = attributes(rest);
                rest = after;
                link(&attributes, base, &mut page);
            }
            _ => {}
        }
    }
    page.name = names.into_iter().flatten().next();
    page
}

fn link(attributes: &[(String, String)], base: &str, page: &mut Page) {
    let get = |name| find(attributes, name).unwrap_or_default();
    let rel = get("rel").to_ascii_lowercase();
    let has = |word| rel.split_ascii_whitespace().any(|w| w == word);
    let Some(url) = resolve(base, get("href")) else {
        return;
    };
    if has("manifest") {
        page.manifest.get_or_insert(url);
        return;
    }
    let size = size(get("sizes"));
    let rank = if has("apple-touch-icon") || has("apple-touch-icon-precomposed") {
        // Always opaque, so it stays visible on a dark dock.
        size.unwrap_or(180).clamp(1, 512)
    } else if !has("icon") {
        return;
    } else if get("type") == "image/svg+xml"
        || url.split(['?', '#']).next().unwrap().ends_with(".svg")
    {
        150
    } else {
        size.unwrap_or(32).clamp(1, 512)
    };
    if page.icons.len() < MAX_ICONS {
        page.icons.push(Icon { url, rank });
    }
}

pub fn manifest(text: &str, base: &str) -> Option<Page> {
    let json: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    let object = json.as_object()?;
    let name = |key| {
        object
            .get(key)
            .and_then(Value::as_str)
            .map(clean_name)
            .filter(|name| !name.is_empty())
    };
    let icons: Vec<_> = object
        .get("icons")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(MAX_ICONS)
        .filter_map(|icon| {
            let text = |key| icon.get(key).and_then(Value::as_str).unwrap_or_default();
            let size = if text("sizes").eq_ignore_ascii_case("any") {
                512
            } else {
                size(text("sizes")).unwrap_or(64).clamp(1, 512)
            };
            let purpose = text("purpose").to_ascii_lowercase();
            let rank = if purpose.is_empty() || purpose.contains("any") {
                size
            } else if purpose.contains("maskable") {
                // The outer fifth is only background, for a phone to cut off.
                size / 3
            } else {
                return None;
            };
            Some(Icon {
                url: resolve(base, text("src"))?,
                rank,
            })
        })
        .collect();
    let (long, short) = (name("name"), name("short_name"));
    // The long name often adds a slogan. The short one is often cut hard.
    let name = match long {
        Some(long) if long.chars().count() <= 24 || short.is_none() => Some(long),
        _ => short,
    };
    (name.is_some() || !icons.is_empty()).then_some(Page {
        name,
        icons,
        ..Page::default()
    })
}

/// The part of a title that names the site, such as "Fastmail" in "Inbox –
/// Fastmail". Without a match on the host, titles start with the name.
pub fn short_title(title: &str, host: &str) -> String {
    let parts: Vec<_> = [" – ", " — ", " - ", " | ", " · ", " • ", ": "]
        .iter()
        .fold(vec![title], |parts, mark| {
            parts.iter().flat_map(|part| part.split(mark)).collect()
        });
    let plain = |text: &str| -> String {
        let letters = text.chars().filter(|c| c.is_alphanumeric());
        letters.flat_map(char::to_lowercase).collect()
    };
    let host = plain(host);
    let named = parts.iter().find(|part| {
        let part = plain(part);
        part.len() > 2 && host.contains(&part)
    });
    clean_name(named.unwrap_or(&parts[0]))
}

fn skip<'a>(text: &'a str, tag: &str) -> &'a str {
    let mut rest = text;
    while let Some(at) = rest.find("</") {
        rest = &rest[at + 2..];
        if rest
            .get(..tag.len())
            .is_some_and(|name| name.eq_ignore_ascii_case(tag))
        {
            return &rest[tag.len()..];
        }
    }
    ""
}

fn find<'a>(attributes: &'a [(String, String)], name: &str) -> Option<&'a str> {
    let found = attributes.iter().find(|(key, _)| key == name)?;
    Some(&found.1)
}

fn attributes(text: &str) -> (Vec<(String, String)>, &str) {
    let mut found = Vec::new();
    let mut rest = text;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/');
        if rest.is_empty() || rest.starts_with('>') || found.len() == 32 {
            return (found, rest);
        }
        let end = rest
            .find(|c: char| c.is_ascii_whitespace() || matches!(c, '=' | '>' | '/'))
            .unwrap_or(rest.len());
        // A stray "=" has no name. Step over it, or this would never end.
        let (name, after) = rest.split_at(end.max(1));
        rest = after.trim_start();
        let mut value = "";
        if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            (value, rest) = match after.chars().next() {
                Some(quote @ ('"' | '\'')) => {
                    after[1..].split_once(quote).unwrap_or((&after[1..], ""))
                }
                _ => after.split_at(
                    after
                        .find(|c: char| c.is_ascii_whitespace() || c == '>')
                        .unwrap_or(after.len()),
                ),
            };
        }
        found.push((name.to_ascii_lowercase(), decode(value)));
    }
}

fn decode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let entity = rest[1..].split_once(';').and_then(|(name, after)| {
            let number = |digits, radix| u32::from_str_radix(digits, radix).ok();
            let c = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => ' ',
                "ndash" => '–',
                "mdash" => '—',
                "middot" => '·',
                _ => {
                    let digits = name.strip_prefix('#')?;
                    let code = match digits.strip_prefix(['x', 'X']) {
                        Some(hex) => number(hex, 16),
                        None => number(digits, 10),
                    };
                    char::from_u32(code?)?
                }
            };
            Some((c, after))
        });
        match entity {
            Some((c, after)) => {
                out.push(c);
                rest = after;
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "https://example.com/app/";

    #[test]
    fn collect_names_and_icons_from_a_real_shape() {
        let page = scan(
            r##"<!doctype html><!-- <title>No</title> --><HTML><head>
            <script>var x = "<title>Script</title>";</script>
            <svg><title>Drawing</title></svg>
            <TITLE lang=en>Linear &ndash; Plan &amp; build &#x27;it&#39;</TITLE>
            <meta property="og:site_name" content="Site"><meta content='App' name=application-name>
            <link rel="manifest" href="/pwa.webmanifest?v=4" crossorigin>
            <link rel="shortcut icon" href=/favicon.ico>
            <link rel="icon" sizes="16x16 96x96" href="i.png"><link rel="icon" href="//cdn.example/i.svg?2"/>
            <link rel="apple-touch-icon" href="touch.png">
            <link rel="mask-icon" href="mask.svg"><link rel="stylesheet" href="x.css">
            <link rel="icon" href="http://example.com/insecure.png">
            <link rel="icon" href="data:image/png;base64,AAAA"><title>Second</title>"##,
            BASE,
        );
        assert_eq!(page.title.as_deref(), Some("Linear – Plan & build 'it'"));
        assert_eq!(page.name.as_deref(), Some("App"));
        assert_eq!(
            page.manifest.as_deref(),
            Some("https://example.com/pwa.webmanifest?v=4")
        );
        let icons: Vec<_> = page
            .icons
            .iter()
            .map(|i| (i.url.as_str(), i.rank))
            .collect();
        assert_eq!(
            icons,
            [
                ("https://example.com/favicon.ico", 32),
                ("https://example.com/app/i.png", 96),
                ("https://cdn.example/i.svg?2", 150),
                ("https://example.com/app/touch.png", 180),
            ]
        );
    }

    #[test]
    fn broken_pages_end() {
        for html in [
            "<",
            "<title",
            "<title>",
            "<link",
            "<link =",
            "<link ===>",
            "<link rel='icon",
            "<!--",
            "<script>",
            "<meta name",
            "<link rel=icon href=",
            "&",
            "<title>&#xffffffff;&#0;&",
            "<svg></s",
            "<é><title>é</titlé>",
        ] {
            let page = scan(html, BASE);
            assert!(page.icons.is_empty() && page.manifest.is_none(), "{html}");
        }
        assert!(
            scan(&"<link rel=icon href=a>".repeat(500), BASE)
                .icons
                .len()
                <= MAX_ICONS
        );
    }

    #[test]
    fn read_a_manifest() {
        let page = manifest(
            r##"{"name":"YouTube Music","short_name":"YT Music","icons":[
            {"src":"a.png","sizes":"48x48 192x192"},{"src":"m.png","sizes":"512x512","purpose":"maskable"},
            {"src":"b.svg","sizes":"any","purpose":"any maskable"},{"src":"mono.png","purpose":"monochrome"},
            {"src":"file:///etc/passwd"},{"src":5},7]}"##,
            BASE,
        )
        .unwrap();
        assert_eq!(page.name.as_deref(), Some("YouTube Music"));
        let icons: Vec<_> = page
            .icons
            .iter()
            .map(|i| (i.url.as_str(), i.rank))
            .collect();
        assert_eq!(
            icons,
            [
                ("https://example.com/app/a.png", 192),
                ("https://example.com/app/m.png", 170),
                ("https://example.com/app/b.svg", 512),
            ]
        );
        let long = r#"{"name":"Example: the best way to do many things","short_name":"Example"}"#;
        assert_eq!(
            manifest(long, BASE).unwrap().name.as_deref(),
            Some("Example")
        );
        for text in ["", "[]", "{}", "<html>", r#"{"name":""}"#] {
            assert!(manifest(text, BASE).is_none(), "{text}");
        }
    }

    #[test]
    fn find_the_site_in_a_title() {
        for (title, host, wanted) in [
            ("Inbox – Fastmail", "app.fastmail.com", "Fastmail"),
            ("GitHub · Change is constant", "github.com", "GitHub"),
            ("Grafana", "stats.example.com", "Grafana"),
            ("Home | My Wiki", "10.0.0.2", "Home"),
        ] {
            assert_eq!(short_title(title, host), wanted);
        }
    }
}
