//! One private home for all of these, since GLib reads its folders only once.
use super::*;
use gio::prelude::*;
use gio_unix::DesktopAppInfo;
use std::os::unix::{fs::symlink, net::UnixListener};

fn new(url: &str, name: &str, separate: bool) -> New {
    New {
        address: Address::parse(url).unwrap(),
        name: name.into(),
        icon: b"picture".to_vec(),
        separate,
        shortcut: None,
        workspace: None,
    }
}

#[test]
fn quote_every_character_of_an_address() {
    assert_eq!(quote(r#"a b"c$d`e\f%20"#), r#""a b\"c\$d\`e\\f%%20""#);
}

#[test]
fn names_become_safe_ids() {
    let address = Address::parse("example.com").unwrap();
    for (name, wanted) in [
        ("YouTube Music", "youtube_music"),
        ("../../etc", "etc"),
        ("日本", "example_com"),
        ("A-B.c", "a_b_c"),
    ] {
        assert_eq!(slug(name, &address), wanted);
        assert!(is_slug(wanted));
    }
    assert!(is_slug(&slug(&"long ".repeat(40), &address)));
    for bad in ["", "..", "a/b", "A", "a-b", "a.b"] {
        assert!(!is_slug(bad), "{bad}");
    }
}

#[test]
fn install_change_and_remove() {
    // Run again in a child, so that no test ever sees the real home.
    let Some(root) = std::env::var_os("LUMEN_WEBAPPS_TEST").map(PathBuf::from) else {
        let root = std::env::temp_dir().join(format!("lumen-webapps-{}", std::process::id()));
        fs::create_dir_all(root.join("run")).unwrap();
        // GIO hides an entry whose program is missing.
        fs::create_dir_all(root.join("bin")).unwrap();
        symlink("/bin/true", root.join("bin/flatpak")).unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "entry::tests::install_change_and_remove",
                "--nocapture",
            ])
            .env("LUMEN_WEBAPPS_TEST", &root)
            .env("HOME", root.join("home"))
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", root.join("bin").display()),
            )
            .env("XDG_DATA_HOME", root.join("data"))
            .env("XDG_CONFIG_HOME", root.join("config"))
            .env("XDG_RUNTIME_DIR", root.join("run"))
            .env("XDG_DATA_DIRS", root.join("system"))
            .status();
        fs::remove_dir_all(&root).unwrap();
        assert!(status.unwrap().success());
        return;
    };
    let system = root.join("system/applications");
    fs::create_dir_all(&system).unwrap();
    for dir in ["glycin-loaders", "mime"] {
        symlink(
            Path::new("/usr/share").join(dir),
            root.join("system").join(dir),
        )
        .unwrap();
    }
    // The Exec of the browser itself is never used, only its Flatpak ID.
    fs::write(
        system.join("org.chromium.Chromium.desktop"),
        "[Desktop Entry]\nType=Application\nName=Chromium\nExec=true %U\nX-Flatpak=org.chromium.Chromium\n",
    )
    .unwrap();
    let browser = Browser::find().unwrap();
    assert_eq!(browser.name, "Chromium");
    let pack = root.join("system/icons/A5OS/scalable/apps");
    fs::create_dir_all(&pack).unwrap();
    let x = new("https://WWW.X.com/home", "My feed", false);
    let old = x.install(&browser).unwrap();
    assert!(icon::artwork("p2-x").is_none());
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"><circle cx="32" cy="32" r="30"/></svg>"#;
    fs::write(pack.join("p2-x.svg"), svg).unwrap();
    let expected = icon::artwork("p2-x").unwrap();
    let found = glib::MainContext::new().block_on(crate::look_up(&x.address));
    assert_eq!(found.name, "X");
    assert_eq!(found.trouble, None);
    assert_eq!(found.icon, expected);
    assert_eq!(icon::bundled("twitter.com"), icon::bundled("x.com"));
    assert!(icon::bundled("x.com.example.org").is_none());
    let entry = folder().join(&old.id);
    let original = fs::read(&entry).unwrap();
    refresh_icons();
    assert_eq!(fs::read(&old.icon).unwrap(), found.icon);
    assert_eq!(fs::read(&entry).unwrap(), original);
    let modified = fs::metadata(&old.icon).unwrap().modified().unwrap();
    refresh_icons();
    assert_eq!(
        fs::metadata(&old.icon).unwrap().modified().unwrap(),
        modified
    );

    let custom = root.join("custom.png");
    fs::write(&custom, b"my own icon").unwrap();
    let file = read(&entry).unwrap();
    file.set_string(GROUP, "Icon", custom.to_str().unwrap());
    write(&entry, file.to_data().as_bytes()).unwrap();
    refresh_icons();
    assert_eq!(fs::read(&custom).unwrap(), b"my own icon");
    assert_eq!(WebApp::load(&old.id).unwrap().icon, custom);
    old.remove().unwrap();

    let config = root.join("home/.var/app/org.chromium.Chromium/config");

    // The profile that the person used last, unless its folder is gone.
    assert_eq!(browser.directory(&Profile::Shared), "Default");
    fs::create_dir_all(config.join("chromium/Profile 1")).unwrap();
    for (state, wanted) in [
        (r#"{"profile":{"last_used":"Profile 1"}}"#, "Profile 1"),
        (r#"{"profile":{"last_used":"Profile 2"}}"#, "Default"),
        (r#"{"profile":{"last_used":"../chromium"}}"#, "Default"),
        ("broken", "Default"),
    ] {
        fs::write(config.join("chromium/Local State"), state).unwrap();
        assert_eq!(browser.directory(&Profile::Shared), wanted, "{state}");
    }

    let url = "https://example.com/a%20b?x=$HOME&y=`id`;z=\\1#f";
    let mut wanted = new(url, "Ex\u{202e}ample; App=1", false);
    wanted.shortcut = Some("<Super><Shift>e".into());
    wanted.workspace = Some(3);
    let app = wanted.install(&browser).unwrap();
    assert_eq!(app.id, "org.chromium.Chromium.webapp.example_app_1.desktop");
    assert_eq!(
        (app.name.as_str(), app.url.as_str()),
        ("Example; App=1", wanted.address.url.as_str())
    );
    assert_eq!(
        (app.shortcut.as_deref(), app.workspace),
        (Some("<Super><Shift>e"), Some(3))
    );
    assert_eq!(fs::read(&app.icon).unwrap(), b"picture");
    let info = DesktopAppInfo::from_filename(folder().join(&app.id)).unwrap();
    assert_eq!(
        info.startup_wm_class().unwrap(),
        "chrome-example.com__a%20b-Default"
    );
    // GLib splits the line exactly as it does for a launch.
    let line = info.commandline().unwrap();
    let argv = glib::shell_parse_argv(line.to_str().unwrap().replace("%%", "%")).unwrap();
    assert_eq!(
        argv,
        [
            "flatpak",
            "run",
            "org.chromium.Chromium",
            "--profile-directory=Default",
            &format!("--app={}", wanted.address.url)
        ]
    );

    // The port is not part of a window name, so these two look the same.
    let first = new("localhost:3000", "Front", false)
        .install(&browser)
        .unwrap();
    let second = new("localhost:8080", "Back", false);
    assert_eq!(
        New::twin(&second.address, &browser, &installed()),
        Some(&first)
    );
    assert!(second.install(&browser).is_err());
    let second = New {
        separate: true,
        ..second
    }
    .install(&browser)
    .unwrap();
    assert_ne!(first.class, second.class);
    let profile = config.join("lumen-web-apps/back");
    assert_eq!(second.profile.as_deref(), Some(profile.as_path()));
    let info = DesktopAppInfo::from_filename(folder().join(&second.id)).unwrap();
    let line = info.commandline().unwrap();
    assert!(
        line.to_str()
            .unwrap()
            .contains(&format!("--user-data-dir={}", profile.display()))
    );
    assert_eq!(info.startup_wm_class().unwrap(), "chrome-localhost__-back");
    // The same name again gets its own entry, icon and profile.
    let third = new("localhost:9090", "Back", true)
        .install(&browser)
        .unwrap();
    assert_eq!(third.id, "org.chromium.Chromium.webapp.back_2.desktop");
    assert_eq!(
        new("example.org", " \n", false).install(&browser),
        Err("Give the app a name first.")
    );

    let mut changed = first.clone();
    changed.name = "Front End".into();
    changed.workspace = Some(2);
    changed.shortcut = Some("<Super>F5".into());
    changed.save().unwrap();
    assert_eq!(WebApp::load(&first.id), Some(changed.clone()));
    changed.workspace = None;
    changed.shortcut = None;
    changed.save().unwrap();
    assert_eq!(WebApp::load(&first.id).unwrap().workspace, None);
    let names: Vec<_> = installed().into_iter().map(|app| app.name).collect();
    assert_eq!(names, ["Back", "Back", "Example; App=1", "Front End"]);

    // Other entries are never web apps, even with the key.
    let other = folder().join("other.desktop");
    fs::write(
        &other,
        format!("[Desktop Entry]\nName=X\nIcon=x\n{ADDRESS_KEY}=https://x.example/\n"),
    )
    .unwrap();
    assert_eq!(WebApp::load("other.desktop"), None);
    assert_eq!(WebApp::load("../applications/other.desktop"), None);

    // A running browser keeps its profile, inside and outside a Flatpak.
    fs::create_dir_all(&profile).unwrap();
    fs::write(profile.join("Cookies"), "secret").unwrap();
    // The path is longer than a socket address can be.
    let long = "x".repeat(100);
    let inside = root
        .join("run/.flatpak/org.chromium.Chromium/tmp")
        .join(&long);
    fs::create_dir_all(&inside).unwrap();
    symlink(
        format!("/tmp/{long}/SingletonSocket"),
        profile.join("SingletonSocket"),
    )
    .unwrap();
    symlink(&inside, root.join("s")).unwrap();
    let listener = UnixListener::bind(root.join("s/SingletonSocket")).unwrap();
    let kept = || {
        assert!(second.remove().unwrap_err().starts_with("Close the app"));
        assert!(profile.join("Cookies").exists() && WebApp::load(&second.id).is_some());
    };
    kept();
    // What cannot be checked counts as in use.
    let link = profile.join("SingletonSocket");
    fs::remove_file(&link).unwrap();
    fs::write(&link, "not a link").unwrap();
    kept();
    fs::remove_file(&link).unwrap();
    symlink(inside.join("SingletonSocket"), &link).unwrap();
    // So does a browser without any lock.
    fs::remove_file(&link).unwrap();
    let mut browser_process = std::process::Command::new("/bin/sh")
        .args(["-c", "read wait"])
        .arg(format!("--user-data-dir={}", profile.display()))
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    kept();
    browser_process.kill().unwrap();
    browser_process.wait().unwrap();
    symlink(inside.join("SingletonSocket"), &link).unwrap();
    // Chromium leaves the link and the socket behind when it crashes.
    drop(listener);
    second.remove().unwrap();
    assert!(!profile.exists() && !second.icon.exists() && WebApp::load(&second.id).is_none());
    second.remove().unwrap();

    // An edited entry cannot point the removal at another folder.
    let precious = root.join("home/Documents");
    fs::create_dir_all(&precious).unwrap();
    let wrong = [
        precious.clone(),
        config.join("lumen-web-apps"),
        config.join("lumen-web-apps/../chromium"),
        config.join("chromium"),
    ];
    for path in wrong {
        let edited = WebApp {
            profile: Some(path.clone()),
            ..third.clone()
        };
        assert!(edited.remove().is_err(), "{path:?}");
        assert!(path.exists() || !path.ends_with("Documents"));
    }
    let link = config.join("lumen-web-apps/back_2");
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    symlink(&precious, &link).unwrap();
    assert!(third.remove().is_err() && precious.is_dir());
    fs::remove_file(&link).unwrap();
    let edited = WebApp {
        icon: precious.join("photo.png"),
        ..third.clone()
    };
    fs::write(&edited.icon, "photo").unwrap();
    edited.remove().unwrap();
    assert!(edited.icon.exists() && WebApp::load(&third.id).is_none());
}
