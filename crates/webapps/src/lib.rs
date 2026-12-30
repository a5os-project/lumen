//! A web app is one desktop entry of this account. The entry holds the address,
//! the profile, the shortcut and the workspace, so there is no other state.
mod address;
mod browser;
mod entry;
mod fetch;
mod icon;
mod known;
mod page;

pub use address::Address;
pub use browser::{Browser, Profile};
pub use entry::{ADDRESS_KEY, New, WebApp, installed, refresh_icons};
pub use fetch::{Found, Trouble, look_up};
pub use known::{KNOWN, Known};

/// Text from a page or a person, as one short line for a launcher.
pub fn clean_name(text: &str) -> String {
    let line: String = text
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        // Direction marks could make a name read as another one.
        .filter(|c| {
            !c.is_control()
                && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
        })
        .collect();
    let words: Vec<_> = line.split_whitespace().collect();
    let name: String = words.join(" ").chars().take(60).collect();
    name.trim_end().into()
}

#[test]
fn names_are_one_plain_line() {
    assert_eq!(clean_name("  You\u{202e}Tube\n\tMusic\0 "), "YouTube Music");
    assert_eq!(clean_name(&"a".repeat(80)).len(), 60);
    assert_eq!(clean_name("\u{feff}\n"), "");
}
