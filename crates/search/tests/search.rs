use lumen_search::{Entry, Index, Reason};

fn app(id: &str, name: &str, aliases: &[&str]) -> Entry {
    Entry {
        id: format!("{id}.desktop"),
        name: name.into(),
        aliases: aliases.iter().map(|s| s.to_string()).collect(),
    }
}

fn results(index: &Index, query: &str) -> Vec<usize> {
    index
        .search(query)
        .into_iter()
        .map(|hit| hit.index)
        .collect()
}

#[test]
fn ranking_survives_catalog_reordering_and_name_collisions() {
    let mut entries = vec![
        app("z", "Terminal", &[]),
        app("b", "Terminal Pro", &[]),
        app("a", "Terminal", &[]),
        app("c", "App Terminal", &[]),
    ];
    let first = Index::new(entries.clone());
    assert_eq!(results(&first, "terminal"), [2, 0, 1, 3]);
    assert_eq!(results(&first, "   "), [3, 2, 0, 1]);
    entries.reverse();
    assert_eq!(results(&Index::new(entries), "terminal"), [1, 3, 2, 0]);
}

#[test]
fn word_starts_outrank_substrings_and_subsequences() {
    let index = Index::new(vec![
        app("a", "Ascend", &[]),
        app("b", "Screen", &[]),
        app("c", "Keep-scenery", &[]),
        app("d", "Scent", &[]),
        app("e", "Sce", &[]),
    ]);
    let reasons: Vec<_> = index
        .search("sce")
        .into_iter()
        .map(|hit| hit.reason)
        .collect();
    use Reason::*;
    assert_eq!(reasons, [Exact, Prefix, WordStart, Substring, Fuzzy]);
}

#[test]
fn metadata_initials_unicode_and_multiword_queries() {
    let index = Index::new(vec![
        app(
            "com.microsoft.Code",
            "Visual Studio Code",
            &["vscode", "Text Editor"],
        ),
        app("org.gnome.Ptyxis", "Konsól", &["Terminal", "Shell"]),
        app("com.example.Maps", "地図", &["マップ"]),
        app("org.example.Language", "C++ Tools", &[]),
    ]);
    for (query, expected) in [
        ("vsc", 0),
        ("vscode", 0),
        ("microsoft.code", 0),
        ("editor  studio", 0),
        ("KONSOl", 1),
        ("Konso\u{301}l", 1),
        ("  terminal  ", 1),
        ("ptyxis", 1),
        ("org.gnome.Ptyxis.desktop", 1),
        ("マップ", 2),
        ("図", 2),
        ("C++", 3),
    ] {
        assert_eq!(results(&index, query), [expected], "{query}");
    }
    assert!(index.search("editor maps").is_empty());
    assert!(index.search("doesntexist").is_empty());
    assert!(Index::new(vec![]).search("app").is_empty());
}

#[test]
fn bounded_history_only_breaks_ties() {
    let mut index = Index::new(vec![
        app("one", "Files", &[]),
        app("two", "Files Manager", &[]),
        app("three", "Files Pro", &[]),
    ]);
    for _ in 0..1_000 {
        index.record_launch(2);
    }
    assert_eq!(results(&index, "Files"), [0, 2, 1]);
    assert_eq!(results(&index, ""), [0, 1, 2]);
    for _ in 0..8 {
        index.record_launch(1);
    }
    assert_eq!(results(&index, "Files"), [0, 1, 2]);
}

#[test]
fn representative_queries_surface_the_intended_app_in_the_top_three() {
    let index = Index::new(vec![
        app(
            "org.mozilla.firefox",
            "Firefox Web Browser",
            &["Internet", "www"],
        ),
        app(
            "org.gnome.TextEditor",
            "Text Editor",
            &["Text", "Editor", "gedit"],
        ),
        app("org.gnome.Nautilus", "Files", &["folder", "File Manager"]),
        app("org.gnome.Ptyxis", "Terminal", &["shell", "console"]),
        app(
            "org.gnome.Calculator",
            "Calculator",
            &["Arithmetic", "Math"],
        ),
        app(
            "org.gnome.Settings",
            "Settings",
            &["Preferences", "Control Center"],
        ),
        app("org.gnome.Calendar", "Calendar", &["Schedule", "Events"]),
        app("org.gnome.DiskUtility", "Disks", &["disk", "Storage"]),
        app("org.gnome.FileRoller", "Archive Manager", &["zip", "tar"]),
        app(
            "com.visualstudio.Code",
            "Visual Studio Code",
            &["Code", "Editor", "IDE"],
        ),
    ]);
    for (query, expected) in [
        ("fi", 0),
        ("frfx", 0),
        ("www", 0),
        ("editor", 1),
        ("gedit", 1),
        ("fil", 2),
        ("nautilus", 2),
        ("folder", 2),
        ("ter", 3),
        ("ptyxis", 3),
        ("calc", 4),
        ("math", 4),
        ("preferences", 5),
        ("settings", 5),
        ("calendar", 6),
        ("events", 6),
        ("disk", 7),
        ("zip", 8),
        ("vsc", 9),
        ("code", 9),
    ] {
        assert!(
            results(&index, query)
                .into_iter()
                .take(3)
                .any(|i| i == expected),
            "{query}"
        );
    }
}

#[test]
fn normalization_preserves_decomposition_at_ascii_boundaries() {
    for (input, expected) in [
        ("  APP 42  ", "app 42"),
        ("A\u{301}BC", "abc"),
        ("ÉDITOR — Report.TXT", "editor — report.txt"),
        ("A⑦B", "a7b"),
        ("\u{301}⑩\u{301}", "10"),
        ("QﬃLE", "qffile"),
        ("\u{3000}東京 Files\u{3000}", "東京 files"),
    ] {
        assert_eq!(lumen_search::normalize(input), expected, "{input:?}");
    }
}

#[test]
fn partial_matches_do_not_hide_a_better_word_or_alias() {
    let index = Index::new(vec![
        app("a", "Pixel", &["A reed", "reed", "reedwork"]),
        app("b", "Freed", &["A reed"]),
        app("c", "Freed Reed", &[]),
        app("d", "Freed", &["breed"]),
        app("e", "Texte édité", &[]),
    ]);
    let ranked: Vec<_> = index
        .search("reed")
        .into_iter()
        .map(|hit| (hit.index, hit.reason))
        .collect();
    assert_eq!(
        ranked,
        [
            (2, Reason::WordStart),
            (0, Reason::Alias),
            (1, Reason::AliasPrefix),
            (3, Reason::Substring),
        ]
    );
    let first = index.search("e")[0];
    assert_eq!((first.index, first.reason), (4, Reason::WordStart));
}

#[test]
fn approximate_filter_still_checks_order_repetition_and_field_boundaries() {
    let index = Index::new(vec![
        app("a", "Koala", &["Bear"]),
        app("b", "地球の地図", &["世界"]),
    ]);
    assert_eq!(index.search("kla")[0].reason, Reason::Fuzzy);
    assert_eq!(index.search("地地図")[0].reason, Reason::Fuzzy);
    assert_eq!(results(&index, "ko be"), [0]);
    for query in ["alk", "klla", "koab", "地図地", "地世", "地地"] {
        assert!(index.search(query).is_empty(), "{query}");
    }
}
