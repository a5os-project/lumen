use std::{
    env, fs,
    os::unix::fs::DirBuilderExt,
    path::PathBuf,
    process::{self, Command, Output},
    thread,
    time::{Duration, Instant, SystemTime},
};

// GIO caches its application registry and XDG paths per process. Isolate
// those caches and the session bus as well as the desktop files themselves.
struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = env::temp_dir().join(format!("lumen-{}-{nonce}", process::id()));
        fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
        let fixture = Self(path);
        for dir in [
            "user/applications",
            "system/applications",
            "config",
            "cache",
            "runtime",
        ] {
            fs::create_dir_all(fixture.0.join(dir)).unwrap();
        }
        fixture
    }

    fn desktop(&self, source: &str, id: &str, fields: &str) {
        fs::write(
            self.0.join(source).join("applications").join(id),
            format!("[Desktop Entry]\nType=Application\n{fields}\n"),
        )
        .unwrap();
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_lumen"));
        cmd.env_clear()
            .current_dir(&self.0)
            .env("HOME", &self.0)
            .env("PATH", "/usr/bin:/bin")
            .env("LANG", "C.UTF-8")
            .env("XDG_CURRENT_DESKTOP", "GNOME")
            .env("XDG_DATA_HOME", self.0.join("user"))
            .env("XDG_DATA_DIRS", self.0.join("system"))
            .env("XDG_CONFIG_HOME", self.0.join("config"))
            .env("XDG_CONFIG_DIRS", self.0.join("config"))
            .env("XDG_CACHE_HOME", self.0.join("cache"))
            .env("XDG_RUNTIME_DIR", self.0.join("runtime"));
        cmd
    }

    fn rejects_launch(&self, id: &str) {
        let output = self.command().args(["launch", id]).output().unwrap();
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains(id));
    }

    fn run(&self, args: &[&str]) -> String {
        success(self.command().args(args).output().unwrap())
    }
}

fn success(output: Output) -> String {
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn discovery_honors_user_overrides_visibility_and_removal() {
    let f = Fixture::new();
    for id in ["editor.desktop", "hidden.desktop"] {
        f.desktop("system", id, "Name=System Editor\nExec=/bin/true");
    }
    f.desktop(
        "user",
        "editor.desktop",
        "Name=Local Editor\nExec=/bin/true\nIcon=no-such-icon",
    );
    f.desktop(
        "user",
        "hidden.desktop",
        "Name=Hidden\nExec=/bin/true\nHidden=true",
    );
    f.desktop(
        "system",
        "private.desktop",
        "Name=Private\nExec=/bin/true\nNoDisplay=true",
    );
    f.desktop(
        "system",
        "other.desktop",
        "Name=Other\nExec=/bin/true\nOnlyShowIn=KDE;",
    );
    f.desktop(
        "user",
        "io.github.lumen.Launcher.desktop",
        "Name=Lumen\nExec=/bin/true",
    );
    assert_eq!(f.run(&["list"]), "editor.desktop\tLocal Editor\n");
    fs::remove_file(f.0.join("user/applications/editor.desktop")).unwrap();
    assert_eq!(f.run(&["list"]), "editor.desktop\tSystem Editor\n");
    fs::remove_file(f.0.join("system/applications/editor.desktop")).unwrap();
    assert_eq!(f.run(&["list"]), "");
}

#[test]
fn search_uses_localized_names_and_metadata_without_an_icon() {
    let f = Fixture::new();
    f.desktop("user", "paint.desktop", "Name=Paint\nName[da]=Tegning\nExec=/bin/true\nGenericName=Art Studio\nKeywords=drawing;palette;");
    let output = f
        .command()
        .env("LANGUAGE", "da")
        .args(["search", "tegning"])
        .output()
        .unwrap();
    assert_eq!(success(output), "paint.desktop\tTegning\n");
    for term in ["palette", "art studio", "true"] {
        assert_eq!(f.run(&["search", term]), "paint.desktop\tPaint\n");
    }
    assert_eq!(
        f.run(&["search", "--why", "paint"]),
        "paint.desktop\tPaint\texact name\n"
    );
    assert_eq!(f.run(&["search", "unlikely-not-installed"]), "");
}

#[test]
fn launch_rejects_hidden_and_unknown_desktop_ids() {
    let f = Fixture::new();
    f.desktop(
        "user",
        "private.desktop",
        "Name=Private\nExec=/bin/true\nNoDisplay=true",
    );
    let hidden = "disabled.desktop";
    f.desktop("system", hidden, "Name=Disabled\nExec=/bin/true");
    // A deletion tombstone can omit Type and Exec. Direct GIO lookup alone
    // can then fall through to the system entry despite the user's override.
    fs::write(
        f.0.join("user/applications").join(hidden),
        "[Desktop Entry]\nHidden=true\n",
    )
    .unwrap();
    f.desktop(
        "user",
        "other.desktop",
        "Name=Other\nExec=/bin/true\nOnlyShowIn=KDE;",
    );
    f.desktop(
        "user",
        "io.github.lumen.Launcher.desktop",
        "Name=Lumen\nExec=/bin/true",
    );
    assert_eq!(f.run(&["list"]), "");
    for id in [
        hidden,
        "other.desktop",
        "io.github.lumen.Launcher.desktop",
        "private.desktop",
        "unknown.desktop",
    ] {
        f.rejects_launch(id);
    }
}

#[test]
fn launch_forwards_literal_desktop_entry_arguments() {
    let f = Fixture::new();
    fs::write(
        f.0.join("capture"),
        "printf '%s\\n' \"$#\" \"$@\" > args.tmp && mv args.tmp args\n",
    )
    .unwrap();
    f.desktop(
        "user",
        "capture.desktop",
        &format!(
            "Name=Capture\nPath={}\nExec=/bin/sh capture \"two words\" \"*\"",
            f.0.display()
        ),
    );
    f.run(&["launch", "capture.desktop"]);
    // GIO is free to return before the launched program finishes.
    let output = f.0.join("args");
    let start = Instant::now();
    while !output.exists() && start.elapsed() < Duration::from_secs(3) {
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(fs::read_to_string(output).unwrap(), "2\ntwo words\n*\n");
}

#[test]
fn list_uses_search_name_order_and_breaks_ties_by_desktop_id() {
    let f = Fixture::new();
    for (id, name) in [
        ("b.desktop", "Éditor"),
        ("a.desktop", "editor"),
        ("z.desktop", "Files"),
    ] {
        f.desktop("user", id, &format!("Name={name}\nExec=/bin/true"));
    }
    assert_eq!(
        f.run(&["list"]),
        "a.desktop\teditor\nb.desktop\tÉditor\nz.desktop\tFiles\n"
    );
}

#[test]
fn launch_and_list_skip_only_the_first_duplicate_chromium_app() {
    let f = Fixture::new();
    fs::create_dir(f.0.join("p2")).unwrap();
    std::os::unix::fs::symlink("/bin/true", f.0.join("p2/x-launch")).unwrap();
    f.desktop(
        "user",
        "p2-x.desktop",
        &format!("Name=X\nExec=\"{}/p2/x-launch\"", f.0.display()),
    );
    let first = "chrome-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-Default.desktop";
    let second = "chrome-bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb-Default.desktop";
    for id in [second, first] {
        f.desktop("user", id, "Name=X\nExec=/bin/true");
    }
    assert_eq!(f.run(&["list"]), format!("{second}\tX\np2-x.desktop\tX\n"));
    f.rejects_launch(first);
    f.run(&["launch", second]);
}

#[test]
fn launch_accepts_only_the_desktop_id_of_a_nested_app() {
    let f = Fixture::new();
    fs::create_dir(f.0.join("system/applications/vendor")).unwrap();
    f.desktop("system", "vendor/test.desktop", "Name=Test\nExec=/bin/true");
    assert_eq!(f.run(&["list"]), "vendor-test.desktop\tTest\n");
    f.rejects_launch("vendor/test.desktop");
    f.run(&["launch", "vendor-test.desktop"]);
}
