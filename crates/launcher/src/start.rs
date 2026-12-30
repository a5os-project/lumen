//! Start shares Lumen's entry, list, keyboard handling and launch targets.
use std::sync::LazyLock;

use crate::{
    actions::{Action, Power},
    menu::{self, Item, Page, Target},
    routes::Rank,
};

pub use crate::menu::View;

impl View {
    pub fn nested(self) -> bool {
        !matches!(self, Self::Menu(Page::Home))
    }

    // Search shortcuts opened inside a section stay there so Escape
    // returns to that list. Other text filters the section's own rows.
    pub fn search_input(self, query: &str) -> bool {
        match self {
            Self::Menu(Page::Home) => !query.is_empty(),
            Self::Menu(Page::Files) => query.starts_with('/'),
            Self::Menu(Page::Capture) => query
                .get(..5)
                .is_some_and(|s| s.eq_ignore_ascii_case("clip:")),
            _ => false,
        }
    }

    pub fn placeholder(self) -> &'static str {
        match self {
            Self::Menu(Page::Home) => "Search apps and actions",
            Self::Menu(page) => page.title(),
            Self::AllApps => "Search all apps",
            Self::Pinned => "Search pinned apps",
            Self::Recent => "Search recent files",
            Self::Frequent => "Search frequent apps",
            Self::WebApps => "Enter a web address",
        }
    }
}

// Keep only labels and fixed actions here. Switch state is read at bind time,
// so searching never reads GSettings or contacts a service.
static ACTIONS: LazyLock<Vec<(Page, String, Item)>> = LazyLock::new(|| {
    let mut pages = vec![Page::Home];
    let mut actions = Vec::new();
    let mut next = 0;
    while let Some(&page) = pages.get(next) {
        next += 1;
        for entry in menu::items(page) {
            if let Target::View(View::Menu(child)) = entry.target
                && !pages.contains(&child)
            {
                pages.push(child);
            }
            let mut words = lumen_search::normalize(entry.title);
            // The same page also changes and removes them.
            if entry.target == Target::View(View::WebApps) {
                words.push_str(" web apps add manage remove uninstall website pwa");
            }
            actions.push((page, words, entry));
        }
    }
    actions
});

// Exact titles and strong panel hits precede generic app metadata. Matching
// an installed app by its actual name takes priority over a panel alias.
pub fn before_catalog(item: &Item, query: &str, exact_app: bool) -> bool {
    if let Target::Action(Action::Panel(panel, _)) = item.target {
        return !exact_app
            && (item.exact(query)
                || panel
                    .rank(&lumen_search::normalize(query))
                    .is_some_and(|rank| rank <= Rank::Prefix));
    }
    // Typing the exact name of the Files app should still launch it.
    item.exact(query)
        && !(exact_app && matches!(item.target, Target::View(View::Menu(Page::Files))))
}

pub fn matches(page: Page, query: &str) -> Vec<Item> {
    if query.is_empty() {
        return menu::items(page);
    }
    // Resolve session aliases to the same row in Start and in System.
    if matches!(page, Page::Home | Page::System)
        && let Some(action) = Power::from_query(query)
    {
        return vec![menu::power(action)];
    }
    let query = lumen_search::normalize(query);
    let all = page == Page::Home && query.chars().nth(1).is_some();
    let mut hits = Vec::new();
    for (section, title, item) in ACTIONS.iter() {
        if !all && *section != page {
            continue;
        }
        let mut item = item.clone();
        let rank = if item.exact(&query) {
            Rank::Title
        } else if let Target::Action(Action::Panel(panel, route)) = &mut item.target {
            let Some(rank) = panel.rank(&query) else {
                continue;
            };
            // A section title (e.g. System) beats a Settings alias; never
            // turn an arbitrary query into a Settings command-line argument.
            if let Some(alias) = panel.route(&query) {
                *route = alias;
            }
            if rank == Rank::Keyword && query.chars().count() < 3 {
                continue;
            }
            rank.max(Rank::Alias)
        } else if title.starts_with(&query) {
            Rank::Prefix
        } else if query.split_whitespace().all(|word| title.contains(word)) {
            Rank::Keyword
        } else {
            continue;
        };
        hits.push((rank, item));
    }
    hits.sort_by_key(|(rank, _)| *rank);
    hits.into_iter().map(|(_, item)| item).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_aliases_have_one_destination_and_stay_out_of_unrelated_sections() {
        for (query, action) in [
            ("lock screen", Power::LockScreen),
            ("lock", Power::LockScreen),
            ("suspend", Power::Suspend),
            ("sleep", Power::Suspend),
            ("Reboot", Power::Restart),
            ("restart", Power::Restart),
            ("shut down", Power::ShutDown),
            ("shutdown", Power::ShutDown),
            ("power off", Power::ShutDown),
            ("poweroff", Power::ShutDown),
            ("logout", Power::LogOut),
            ("log out", Power::LogOut),
        ] {
            for page in [Page::Home, Page::System] {
                let hits = matches(page, query);
                assert_eq!(hits, [menu::power(action)]);
                assert!(hits[0].exact(query));
            }
            // Shortcut settings can match terms such as "lock screen", but
            // filtering a Settings section must never arm a session action.
            assert!(
                matches(Page::Setup, query)
                    .iter()
                    .all(|item| matches!(item.target, Target::Action(Action::Panel(..))))
            );
        }
        assert!(matches(Page::System, "switch user").is_empty());
        assert!(matches(Page::Home, "switch user").is_empty());
        for query in ["rest", "down", "shut", "restárt"] {
            let hits = matches(Page::System, query);
            assert_eq!(hits.len(), 1);
            assert!(!hits[0].exact(query));
        }
    }

    #[test]
    fn find_panels_by_shared_keywords_in_home_and_sections() {
        for line in a5os_actions::panels::SEARCH_CASES
            .lines()
            .filter(|s| !s.starts_with('#'))
        {
            let mut fields = line.split('\t');
            let query = fields.next().unwrap();
            let expected = fields.next().unwrap();
            // Older versions of the shared catalog still list the retired Users panel.
            if expected == "users" {
                for page in [Page::Home, Page::Setup] {
                    assert_eq!(matches(page, query)[0].title, "System Settings");
                }
                continue;
            }
            let argument = fields.next().unwrap();
            let section = match fields.next().unwrap() {
                "Style" => Page::Style,
                "Setup" => Page::Setup,
                "Update" => Page::Update,
                "About" => Page::About,
                other => panic!("missing section {other}"),
            };
            for page in [Page::Home, section] {
                let hits = matches(page, query);
                let Target::Action(Action::Panel(panel, route)) = hits[0].target else {
                    panic!("wrong destination for {query} in {page:?}");
                };
                assert_eq!((panel.id, route), (expected, argument), "{query}");
                assert!(before_catalog(&hits[0], query, false), "{query}");
                assert!(!before_catalog(&hits[0], query, true), "{query}");
                assert_eq!(
                    hits.iter()
                        .filter(|h| matches!(h.target,
                    Target::Action(Action::Panel(p, _)) if p.id == expected))
                        .count(),
                    1,
                    "{query}"
                );
            }
        }
        assert_eq!(
            matches(Page::Home, "Update")[0].target,
            Target::View(View::Menu(Page::Update))
        );
        assert_eq!(
            matches(Page::Home, "Apps")[0].target,
            Target::View(View::Menu(Page::Apps))
        );
        assert_eq!(
            matches(Page::Home, "System")[0].target,
            Target::View(View::Menu(Page::System))
        );
        assert_eq!(matches(Page::Home, "wallpaper").len(), 1);
    }

    #[test]
    fn search_scopes_and_nested_destinations() {
        assert_eq!(
            matches(Page::Home, "CAPTURE")[0].target,
            Target::View(View::Menu(Page::Capture))
        );
        assert_eq!(
            matches(Page::Home, "do not disturb")[0].title,
            "Do Not Disturb"
        );
        assert!(matches(Page::Home, "night light").is_empty());
        assert!(matches(Page::Setup, "do not disturb").is_empty());
        for (query, view) in [
            ("All Apps", View::AllApps),
            ("Pinned", View::Pinned),
            ("Frequent", View::Frequent),
            ("Recent", View::Recent),
            ("install web app", View::WebApps),
            ("web app", View::WebApps),
            ("manage web apps", View::WebApps),
            ("remove web app", View::WebApps),
        ] {
            assert_eq!(matches(Page::Home, query)[0].target, Target::View(view));
        }
    }
}
