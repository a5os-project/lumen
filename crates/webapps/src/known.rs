//! Suggestions for an empty address field. Sites change their pages, so a name
//! here also wins over a sign-in page or a bot check that answers instead.
use crate::Address;

pub struct Known {
    pub name: &'static str,
    pub url: &'static str,
    /// Only for a site that offers no icon until you sign in.
    pub icon: Option<&'static str>,
}

const fn site(name: &'static str, url: &'static str) -> Known {
    Known {
        name,
        url,
        icon: None,
    }
}

pub const KNOWN: [Known; 8] = [
    site("ChatGPT", "https://chatgpt.com/"),
    site("Claude", "https://claude.ai/"),
    site("GitHub", "https://github.com/"),
    site("Linear", "https://linear.app/"),
    site("Discord", "https://discord.com/app"),
    site("YouTube Music", "https://music.youtube.com/"),
    Known {
        name: "Google Calendar",
        url: "https://calendar.google.com/",
        icon: Some("https://www.gstatic.com/images/branding/product/2x/calendar_2020q4_96dp.png"),
    },
    site("Home Assistant", "http://homeassistant.local:8123/"),
];

pub(crate) fn find(address: &Address) -> Option<&'static Known> {
    KNOWN
        .iter()
        .find(|known| Address::parse(known.url).is_ok_and(|site| site.host == address.host))
}

#[test]
fn suggestions_are_valid_and_match_by_host() {
    for known in &KNOWN {
        let address = Address::parse(known.url).unwrap();
        assert_eq!(address.url, known.url);
        assert_eq!(find(&address).unwrap().name, known.name);
    }
    assert!(find(&Address::parse("google.com").unwrap()).is_none());
}
