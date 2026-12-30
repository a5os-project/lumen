use lumen_search::{Entry, Index, Match, Window, WindowIndex};

fn app(id: &str, name: &str, aliases: &[&str]) -> Entry {
    Entry {
        id: format!("{id}.desktop"),
        name: name.into(),
        aliases: aliases.iter().map(|s| s.to_string()).collect(),
    }
}

fn window(id: &str, desktop_id: &str, app_name: &str, title: &str, workspace: u32) -> Window {
    Window {
        id: id.into(),
        desktop_id: desktop_id.into(),
        app_name: app_name.into(),
        title: title.into(),
        workspace,
    }
}

fn hit(index: usize, app: Option<usize>) -> Match {
    Match::Window { index, app }
}

#[test]
fn browse_follows_mru_then_remaining_apps_and_skips_duplicate_windows() {
    let catalog = Index::new(vec![
        app("z", "Zoom", &[]),
        app("a", "Archiver", &[]),
        app("t", "Terminal", &[]),
    ]);
    let recent = window("b", "t.desktop", "Terminal", "Shell", 5);
    let windows = WindowIndex::new(vec![
        recent.clone(),
        window("a", "t.desktop", "Terminal", "Shell", 1),
        recent,
        window("", "z.desktop", "Zoom", "Meeting", 2),
    ]);
    let running = [hit(0, Some(2)), hit(1, Some(2))];
    assert_eq!(catalog.search_all("  @ ", &windows), running);
    assert_eq!(catalog.search_all("Term", &windows), running);
    assert_eq!(windows.entries()[0].workspace, 5);
    assert_eq!(windows.entries()[1].workspace, 1);
    assert_eq!(
        catalog.search_all("", &windows),
        [running[0], running[1], Match::App(1), Match::App(0)]
    );
    assert!(catalog.search_all("@Archiver", &windows).is_empty());
}

#[test]
fn workspace_filter_preserves_snapshot_positions_mru_and_sticky_windows() {
    let catalog = Index::new(vec![app("editor", "Editor", &["Notes"])]);
    let windows = WindowIndex::new(vec![
        window("a", "editor.desktop", "Editor", "Project 3", 1),
        window("b", "", "Viewer", "Résumé draft", 3),
        window("c", "", "Terminal", "Shell", 0),
        window("d", "editor.desktop", "Editor", "Résumé 2026", 3),
        window("e", "", "Browser", "3D design", 10),
    ]);
    assert_eq!(
        catalog.search_all("@3", &windows),
        [hit(1, None), hit(2, None), hit(3, Some(0))]
    );
    for query in [" @3   notes res ", "@2026"] {
        assert_eq!(catalog.search_all(query, &windows), [hit(3, Some(0))]);
    }
    assert_eq!(
        catalog.search_all("@10", &windows),
        [hit(2, None), hit(4, None)]
    );
    assert_eq!(catalog.search_all("@3D", &windows), [hit(4, None)]);
    assert_eq!(
        catalog.search_all("@ 3", &windows),
        [hit(4, None), hit(0, Some(0))]
    );
    assert!(catalog.search_all("@2 editor", &windows).is_empty());
}

#[test]
fn matching_spans_title_and_app_metadata_without_crossing_windows() {
    let catalog = Index::new(vec![app("editor", "Text Editor", &["gedit", "Notes"])]);
    let windows = WindowIndex::new(vec![
        window("a", "editor.desktop", "Writer", "Résumé draft", 1),
        window("b", "editor.desktop", "Writer", "Invoices", 2),
    ]);
    for query in [
        "RESUME",
        "draft gedit",
        "@notes rés",
        "writer draft",
        "te draft",
    ] {
        assert_eq!(
            catalog.search_all(query, &windows),
            [hit(0, Some(0))],
            "{query}"
        );
    }
    assert_eq!(catalog.search_all("@Invoices", &windows), [hit(1, Some(0))]);
    assert!(catalog.search_all("draft invoices", &windows).is_empty());
}

#[test]
fn app_name_beats_incidental_title_and_prevents_duplicate_launch_rows() {
    let catalog = Index::new(vec![
        app("firefox", "Firefox", &["browser"]),
        app("maps", "Maps", &[]),
    ]);
    let windows = WindowIndex::new(vec![
        window("book", "", "Manual", "Firefox", 1),
        window("new", "firefox.desktop", "Firefox", "Maps", 5),
        window("old", "firefox.desktop", "Firefox", "Browser", 3),
    ]);
    assert_eq!(
        catalog.search_all("Firefox", &windows),
        [hit(1, Some(0)), hit(2, Some(0)), hit(0, None)]
    );
    assert_eq!(
        catalog.search_all("browser", &windows),
        [hit(1, Some(0)), hit(2, Some(0))]
    );
    assert_eq!(
        catalog.search_all("Maps", &windows),
        [Match::App(1), hit(1, Some(0))]
    );
}

#[test]
fn only_exact_desktop_ids_associate_windows_with_launchable_apps() {
    let a = app("org.Example", "Editor", &[]);
    let b = app("other", "Editor", &[]);
    let windows = WindowIndex::new(vec![
        window("opaque", "org.Example.desktop", "Editor", "Project", 4),
        window("secret", "org.example.desktop", "Editor", "Draft", 2),
        window("cli", "unknown.desktop", "Editor", "Notes", 0),
    ]);
    let catalog = Index::new(vec![b.clone(), a.clone()]);
    assert_eq!(
        catalog.search_all("Editor", &windows),
        [hit(0, Some(1)), hit(1, None), hit(2, None), Match::App(0)]
    );
    assert!(catalog.search_all("secret", &windows).is_empty());
    assert!(catalog.search_all("unknown", &windows).is_empty());
    assert_eq!(
        catalog.search_all("org.Example.desktop", &windows),
        [hit(0, Some(1))]
    );
    let reordered = Index::new(vec![a, b]);
    assert_eq!(
        reordered.search_all("@project", &windows),
        [hit(0, Some(0))]
    );
    let removed = Index::new(vec![]);
    assert_eq!(removed.search_all("project", &windows), [hit(0, None)]);
}

#[test]
fn missing_window_provider_preserves_app_search_and_usage() {
    let mut catalog = Index::new(vec![app("a", "Editor", &[]), app("b", "Editor", &[])]);
    catalog.record_launch(1);
    let windows = WindowIndex::default();
    for query in ["", "editor", "dtr", "b.desktop", "missing"] {
        let expected: Vec<_> = catalog
            .search(query)
            .into_iter()
            .map(|h| Match::App(h.index))
            .collect();
        assert_eq!(catalog.search_all(query, &windows), expected);
    }
    assert!(catalog.search_all("@editor", &windows).is_empty());
}
