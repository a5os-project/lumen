//! What a person types, as the exact address that the browser opens.
use glib::{Uri, UriFlags};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

const LIMIT: usize = 900;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    /// Complete, ASCII and safe as one program argument.
    pub url: String,
    /// In ASCII, with brackets around IPv6.
    pub host: String,
    /// What a person sees: the host and any port. It stays in ASCII, so that a
    /// lookalike letter from another script cannot pass for a known site.
    pub label: String,
    path: String,
}

impl Address {
    pub fn parse(text: &str) -> Result<Self, &'static str> {
        let text = text.trim();
        if text.is_empty() {
            return Err("Enter a web address, such as example.com");
        }
        if text.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err("A web address has no spaces");
        }
        if text.len() > LIMIT {
            return Err("This address is too long");
        }
        let (scheme, rest) = match text.split_once("://") {
            Some((scheme, rest)) => (Some(scheme.to_ascii_lowercase()), rest),
            None => (None, text),
        };
        if scheme
            .as_deref()
            .is_some_and(|s| s != "http" && s != "https")
        {
            return Err("Use an address that starts with http or https");
        }
        let rest = encode(rest);
        // The scheme decides nothing about the parts, so parse with either.
        let parse = |scheme: &str| {
            let base = format!("{scheme}://{rest}");
            let flags = UriFlags::ENCODED | UriFlags::SCHEME_NORMALIZE;
            // Resolving also removes any dot segments, as a browser does.
            Uri::resolve_relative(Some(&base), &base, flags)
                .and_then(|url| Uri::parse(&url, flags))
                .map_err(|_| "This is not a valid web address")
        };
        let uri = parse(scheme.as_deref().unwrap_or("https"))?;
        if uri.userinfo().is_some() {
            return Err("Leave the name and password out of the address");
        }
        let typed = uri.host().unwrap_or_default().to_lowercase();
        let typed = Uri::unescape_string(&typed, None)
            .map(String::from)
            .unwrap_or(typed);
        let host = host(&typed).ok_or("Enter a complete address, such as example.com")?;
        let (scheme, uri) = match scheme {
            Some(scheme) => (scheme, uri),
            // Devices at home and servers in development rarely have a
            // certificate. Everything else gets the secure address.
            None if private(&host) => ("http".into(), parse("http")?),
            None => ("https".into(), uri),
        };
        let port = match (uri.port(), scheme.as_str()) {
            (-1, _) | (80, "http") | (443, "https") => String::new(),
            (0, _) => return Err("This is not a valid web address"),
            (port, _) => format!(":{port}"),
        };
        // A word alone is a search, not an address, unless it names a server.
        if !host.contains(['.', ':']) && host != "localhost" && port.is_empty() {
            return Err("Enter a complete address, such as example.com");
        }
        let path = match uri.path().as_str() {
            "" => "/".to_owned(),
            path => path.into(),
        };
        let mut url = format!("{scheme}://{host}{port}{path}");
        for (mark, part) in [('?', uri.query()), ('#', uri.fragment())] {
            if let Some(part) = part {
                url.push(mark);
                url.push_str(&part);
            }
        }
        Ok(Self {
            label: format!("{host}{port}"),
            url,
            host,
            path,
        })
    }

    pub fn secure(&self) -> bool {
        self.url.starts_with("https:")
    }

    /// The scheme, host and port, without a slash.
    pub fn origin(&self) -> &str {
        let start = self.url.find("://").map_or(0, |i| i + 3);
        let end = self.url[start..]
            .find('/')
            .map_or(self.url.len(), |i| start + i);
        &self.url[..end]
    }

    /// How Chromium names an app window, as `chrome-HOST_PATH-PROFILE`. The
    /// port and the query are not part of it. It ignores `--class` on Wayland,
    /// so the launcher has to match this name instead.
    pub fn window_class(&self, profile: &str) -> String {
        format!("chrome-{}_{}-{profile}", self.host, self.path)
            .chars()
            .map(|c| match c {
                '/' | ':' | '*' | '|' | '\\' | '<' | '>' | '"' | '?' | ' ' => '_',
                c => c,
            })
            .collect()
    }

    /// A name for a site that does not say its own.
    pub fn name(&self) -> String {
        if self.host.parse::<Ipv4Addr>().is_ok() || !self.host.contains('.') {
            return self.label.clone();
        }
        let host = glib::hostname_to_unicode(&self.host).map(String::from);
        let host = host.unwrap_or_else(|| self.host.clone());
        let labels: Vec<_> = host.split('.').collect();
        let word = labels
            .iter()
            .find(|label| !matches!(**label, "www" | "app" | "web" | "my" | "m" | ""))
            .unwrap_or(&labels[0]);
        let mut letters = word.chars();
        letters
            .next()
            .map(|first| first.to_uppercase().chain(letters).collect())
            .unwrap_or_default()
    }

    /// Whether a page there speaks for this address after a redirect.
    pub(crate) fn same_site(&self, other: &Self) -> bool {
        let [a, b] = [self, other].map(|a| a.host.strip_prefix("www.").unwrap_or(&a.host));
        a == b || a.ends_with(&format!(".{b}")) || b.ends_with(&format!(".{a}"))
    }
}

// Keep what is already encoded. Encode everything that a shell, a desktop entry
// or a header could read as something else.
fn encode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(bytes.len());
    for (i, &b) in bytes.iter().enumerate() {
        let escaped = b == b'%'
            && bytes
                .get(i + 1..i + 3)
                .is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit));
        if escaped || (b.is_ascii_graphic() && !b"%\"<>\\^`{|}".contains(&b)) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn host(typed: &str) -> Option<String> {
    if typed.contains(':') {
        return typed.parse::<Ipv6Addr>().ok().map(|ip| format!("[{ip}]"));
    }
    let host = glib::hostname_to_ascii(typed)?.to_string();
    // A browser reads "127.1" as 127.0.0.1. Only accept what looks the same.
    let last = host.rsplit('.').next()?;
    if last.bytes().all(|b| b.is_ascii_digit()) {
        return host.parse::<Ipv4Addr>().ok().map(|ip| ip.to_string());
    }
    let valid = !host.is_empty()
        && host.len() <= 253
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        });
    valid.then_some(host)
}

fn private(host: &str) -> bool {
    match host.trim_matches(['[', ']']).parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => ip.is_private() || ip.is_loopback() || ip.is_link_local(),
        Ok(IpAddr::V6(ip)) => {
            ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local()
        }
        Err(_) => {
            !host.contains('.')
                || [".local", ".localhost", ".lan", ".internal", ".home.arpa"]
                    .iter()
                    .any(|end| host.ends_with(end))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> String {
        Address::parse(text).unwrap().url
    }

    #[test]
    fn complete_what_a_person_types() {
        for (text, wanted) in [
            ("chatgpt.com", "https://chatgpt.com/"),
            (" HTTPS://GitHub.com/Login ", "https://github.com/Login"),
            ("http://example.com", "http://example.com/"),
            ("example.com:443", "https://example.com/"),
            (
                "example.com:8443/a?b=c#d",
                "https://example.com:8443/a?b=c#d",
            ),
            ("localhost:3000", "http://localhost:3000/"),
            ("nas:8080", "http://nas:8080/"),
            (
                "homeassistant.local:8123",
                "http://homeassistant.local:8123/",
            ),
            ("192.168.1.20", "http://192.168.1.20/"),
            ("8.8.8.8", "https://8.8.8.8/"),
            ("[::1]:3000", "http://[::1]:3000/"),
            ("example.com/a/../b/./c", "https://example.com/b/c"),
            (
                "bücher.example/ü|\"$HOME`",
                "https://xn--bcher-kva.example/%C3%BC%7C%22$HOME%60",
            ),
            ("example.com/100%/%2f", "https://example.com/100%25/%2F"),
        ] {
            assert_eq!(url(text), wanted, "{text}");
        }
        assert_eq!(
            Address::parse("bücher.example:81").unwrap().label,
            "xn--bcher-kva.example:81"
        );
        assert_eq!(
            Address::parse("https://example.com:8443/a")
                .unwrap()
                .origin(),
            "https://example.com:8443"
        );
    }

    #[test]
    fn refuse_what_is_not_a_web_address() {
        for text in [
            "",
            "chatgpt",
            "two words.com",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "mailto:me@example.com",
            "https://",
            "https:///path",
            "me:secret@example.com",
            "https://exa%2fmple.com",
            "example..com",
            "example.com:0",
            "example.com:99999",
            "--app=x",
            "127.0",
            "127.1",
            "1.2.3.4.5",
            "256.1.1.1",
            "2130706433:80",
            "example.com/\u{7}",
            "chrome://settings",
            "[::1",
        ] {
            assert!(
                Address::parse(text).is_err(),
                "{text}: {:?}",
                Address::parse(text)
            );
        }
        assert!(Address::parse(&format!("example.com/{}", "a".repeat(LIMIT))).is_err());
    }

    // Measured with Chromium 159 on GNOME 51. tests/gnome/webapps-chromium.sh
    // checks the same rule against the installed browser.
    #[test]
    fn window_names_follow_chromium() {
        for (text, profile, wanted) in [
            (
                "http://127.0.0.1:8765/",
                "Default",
                "chrome-127.0.0.1__-Default",
            ),
            (
                "http://127.0.0.1:8765/a/b/",
                "Default",
                "chrome-127.0.0.1__a_b_-Default",
            ),
            (
                "http://127.0.0.1:8765/a?x=1#f",
                "Default",
                "chrome-127.0.0.1__a-Default",
            ),
            (
                "http://127.0.0.1:8765/a%20b",
                "Default",
                "chrome-127.0.0.1__a%20b-Default",
            ),
            (
                "http://LOCALHOST:8766/Mixed.Case/~user",
                "Profile 1",
                "chrome-localhost__Mixed.Case_~user-Profile_1",
            ),
            (
                "http://localhost:8766/a:b/c@d,e;f",
                "Profile 1",
                "chrome-localhost__a_b_c@d,e;f-Profile_1",
            ),
            (
                "http://localhost:8766/_lead/trail_",
                "Profile 1",
                "chrome-localhost___lead_trail_-Profile_1",
            ),
        ] {
            assert_eq!(Address::parse(text).unwrap().window_class(profile), wanted);
        }
    }

    #[test]
    fn name_a_site_after_its_host() {
        for (text, wanted) in [
            ("claude.ai", "Claude"),
            ("www.example.co.uk", "Example"),
            ("app.fastmail.com", "Fastmail"),
            ("localhost:3000", "localhost:3000"),
            ("192.168.1.2:80", "192.168.1.2"),
            ("élan.fr", "Élan"),
        ] {
            assert_eq!(Address::parse(text).unwrap().name(), wanted);
        }
    }

    #[test]
    fn only_related_hosts_speak_for_an_address() {
        let same = |a, b| {
            Address::parse(a)
                .unwrap()
                .same_site(&Address::parse(b).unwrap())
        };
        assert!(same("example.com", "www.example.com") && same("example.com", "app.example.com"));
        assert!(!same("calendar.google.com", "accounts.google.com"));
        assert!(!same("example.com", "notexample.com"));
    }
}
