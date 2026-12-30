//! Runs a mock client through a recording systemd-run. No unit, no network.
use a5os_clients::{Catalog, Client, Host};
use lumen_ask::{Context, Failure, Plan, Request, ask};
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    sync::LazyLock,
    thread,
    time::{Duration, Instant},
};

const STREAM: &str = include_str!("claude-stream.jsonl");
const LONG: Duration = Duration::from_secs(10);
/// Lumen takes the sandbox as installed while this exists.
const HELPER: &str = "usr/lib/a5os/agent-sandbox";

/// One folder for the process, because the runtime folder is fixed when GLib
/// first reads it. The tests share the folder one after another.
static ROOT: LazyLock<PathBuf> = LazyLock::new(|| {
    let root = std::env::temp_dir().join(format!("lumen-ask-{}", std::process::id()));
    let system = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/system");
    for dir in [
        "home/.local/bin",
        "usr/bin",
        "usr/lib/a5os",
        "run",
        "units",
        "mock",
    ] {
        fs::create_dir_all(root.join(dir)).unwrap();
    }
    fs::write(root.join(HELPER), "").unwrap();
    for name in ["systemd-run", "systemctl"] {
        symlink(system.join("systemd-run"), root.join("usr/bin").join(name)).unwrap();
    }
    symlink(
        system.join("agent-sandbox"),
        root.join("usr/bin/agent-sandbox"),
    )
    .unwrap();
    for name in ["claude", "codex"] {
        symlink(
            system.join("client"),
            root.join("home/.local/bin").join(name),
        )
        .unwrap();
    }
    root
});

struct Fixture {
    host: Host,
    catalog: Catalog,
}

impl Fixture {
    fn new(usr: PathBuf) -> Self {
        let catalog = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/clients.json");
        Self {
            host: Host {
                home: ROOT.join("home"),
                usr,
                path: "/usr/bin:/bin".into(),
                timeout: Duration::from_secs(5),
            },
            catalog: Catalog::parse(&fs::read_to_string(catalog).unwrap()).unwrap(),
        }
    }

    /// Installed and signed in as the person, which must not matter.
    fn client(&self, id: &str) -> &Client {
        let client = self.catalog.client(id).unwrap();
        self.host.find(client).unwrap();
        client
    }

    fn reset(&self) {
        for dir in ["units", "mock"] {
            fs::remove_dir_all(ROOT.join(dir)).unwrap();
            fs::create_dir(ROOT.join(dir)).unwrap();
        }
    }

    fn mock(&self, name: &str, text: &str) {
        fs::write(ROOT.join("mock").join(name), text).unwrap();
    }

    fn noted(&self, kind: &str) -> Vec<Value> {
        fs::read_to_string(ROOT.join("mock").join(kind))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    /// The person's own copy of the client never started, and no unit did.
    fn assert_nothing_sent(&self, label: &str) {
        assert!(self.noted("calls").is_empty(), "{label}: ran outside");
        assert!(self.noted("input").is_empty(), "{label}: sent something");
        let units = fs::read_dir(ROOT.join("units")).unwrap().count();
        assert_eq!(units, 0, "{label}: started a unit");
        let left = fs::read_dir(ROOT.join("run")).unwrap().count();
        assert_eq!(left, 0, "{label}: left a folder");
    }

    fn unit(&self) -> PathBuf {
        let mut units: Vec<_> = fs::read_dir(ROOT.join("units")).unwrap().collect();
        assert_eq!(units.len(), 1);
        units.pop().unwrap().unwrap().path()
    }

    fn argv(&self) -> Vec<String> {
        serde_json::from_slice(&fs::read(self.unit().join("argv")).unwrap()).unwrap()
    }

    fn ask(&self, id: &str, limit: Duration) -> Result<Plan, Failure> {
        block_on(ask(&self.host, self.client(id), &request(), limit))
    }

    fn stopped(&self) {
        wait(|| self.unit().join("stopped").exists());
    }

    /// The whole process group has gone, not only the client.
    fn assert_stopped(&self) {
        self.stopped();
        let alive = ROOT.join("mock/alive");
        thread::sleep(Duration::from_millis(80));
        let before = fs::read(&alive).unwrap();
        thread::sleep(Duration::from_millis(120));
        assert_eq!(before, fs::read(&alive).unwrap(), "a child still runs");
    }
}

fn wait(ready: impl Fn() -> bool) {
    let start = Instant::now();
    while !ready() {
        assert!(start.elapsed() < LONG, "nothing happened");
        thread::sleep(Duration::from_millis(5));
    }
}

fn block_on<T>(work: impl Future<Output = T>) -> T {
    glib::MainContext::default().block_on(work)
}

fn request() -> Request {
    Request {
        text: "secret words $HOME %h".into(),
        context: vec![Context::Text("copied text".into())],
    }
}

/// One test, since the parts share the environment of the process.
#[test]
fn the_client_runs_alone_and_stops_completely() {
    // SAFETY: no other thread of this test binary reads the environment yet.
    unsafe {
        std::env::set_var("XDG_RUNTIME_DIR", ROOT.join("run"));
        std::env::set_var("ASK_UNITS", ROOT.join("units"));
        // Always connected, whatever this computer is.
        std::env::set_var("GIO_USE_NETWORK_MONITOR", "base");
    }
    let mut fixture = Fixture::new(ROOT.join("usr"));
    answers(&fixture);
    failures(&fixture);
    cancelled(&fixture);
    only_in_the_sandbox(&mut fixture);
    let left: Vec<_> = fs::read_dir(ROOT.join("run")).unwrap().collect();
    assert!(left.is_empty(), "{left:?}");
    let left: Vec<_> = fs::read_dir(ROOT.join("home")).unwrap().collect();
    assert_eq!(left.len(), 1, "the client's folder is the only one");
    fs::remove_dir_all(&*ROOT).unwrap();
}

fn answers(fixture: &Fixture) {
    let short = r#"{"reply": "Hello", "longer": false, "steps": []}"#;
    for (id, reply, steps) in [("claude", STREAM, 2), ("codex", short, 0)] {
        fixture.mock("reply", reply);
        fixture.mock(&format!("sandbox-{id}"), "");
        assert_eq!(fixture.ask(id, LONG).unwrap().steps.len(), steps, "{id}");
        fixture.stopped();
        assert!(fixture.noted("calls").is_empty(), "{id} ran outside");

        let argv = fixture.argv();
        let unit = fixture.unit();
        let name = unit.file_name().unwrap().to_str().unwrap();
        assert!(name.starts_with("a5os-ask-") && name.len() == 45);
        let folder = ROOT.join("run").join(name);
        for option in [
            "--user",
            "--pipe",
            "--collect",
            "--expand-environment=no",
            "--property=RuntimeMaxSec=70",
            "--property=MemoryMax=2G",
            "--property=NoNewPrivileges=yes",
            &format!("--property=RuntimeDirectory={name}"),
            &format!("--working-directory={}", folder.display()),
        ] {
            assert!(argv.iter().any(|a| a == option), "{option} is missing");
        }
        // The unit runs the helper and nothing else.
        let at = argv.iter().position(|arg| arg == "--").unwrap();
        let helper = ROOT.join("usr/bin/agent-sandbox");
        assert_eq!(argv[at + 1], helper.to_str().unwrap());
        let once = json!([
            "once",
            id,
            "--schema",
            folder.join("schema.json"),
            "--instructions",
            folder.join("instructions.txt")
        ]);
        let status = json!(["login", "--status", id]);
        assert_eq!(fixture.noted("sandbox"), [status, once]);
        // Other users can read arguments, so they hold only fixed text.
        for private in ["secret", "copied"] {
            assert!(!argv.iter().any(|arg| arg.contains(private)));
        }
        let input = String::from_utf8(lumen_ask::input(&request())).unwrap();
        assert_eq!(fixture.noted("input"), [Value::String(input)]);
        assert_eq!(
            fixture.noted("instructions"),
            [Value::String(lumen_ask::instructions())]
        );
        // No project to read, only the two files with fixed text.
        assert_eq!(
            fixture.noted("folder"),
            [json!([folder, ["instructions.txt", "schema.json"]])]
        );
        fixture.reset();
    }
}

fn failures(fixture: &Fixture) {
    let signed_in = || fixture.mock("sandbox-claude", "");
    // The helper ended without a reply, with and without a reason.
    for (said, words) in [
        ("", ""),
        (
            "Unprivileged user namespaces are off.\u{1b}[31m\n",
            "Unprivileged user namespaces are off.[31m",
        ),
        ("claude failed (1). Bad flag", "claude failed (1). Bad flag"),
    ] {
        signed_in();
        fixture.mock("broken", said);
        assert_eq!(
            fixture.ask("claude", LONG),
            Err(Failure::Stopped(words.into()))
        );
        fixture.stopped();
        fixture.reset();
    }

    // The client's own words are never taken for a state of the sandbox.
    let refused = r#"{"type":"result","subtype":"success","is_error":true,"result":"Log in"}"#;
    signed_in();
    fixture.mock("reply", &format!("{refused}\n"));
    assert_eq!(
        fixture.ask("claude", LONG),
        Err(Failure::Client("Log in".into()))
    );
    assert!(fixture.noted("calls").is_empty(), "asked the person's copy");
    fixture.stopped();
    fixture.reset();

    signed_in();
    fixture.mock("reply", "garbage\n");
    assert_eq!(fixture.ask("claude", LONG), Err(Failure::Unusable));
    fixture.stopped();
    fixture.reset();

    let tools = STREAM.replacen("[\"StructuredOutput\"]", "[\"Bash\"]", 1);
    signed_in();
    fixture.mock("reply", &tools);
    fixture.mock("hang", "");
    assert_eq!(fixture.ask("claude", LONG), Err(Failure::Tools));
    fixture.stopped();
    fixture.reset();

    signed_in();
    fixture.mock("hang", "");
    let start = Instant::now();
    let limit = Duration::from_millis(800);
    assert_eq!(fixture.ask("claude", limit), Err(Failure::TimedOut));
    assert!(start.elapsed() < Duration::from_secs(3));
    fixture.assert_stopped();
    fixture.reset();
}

/// Dropping the future is all that Lumen does for Cancel, dismissal and quit.
fn cancelled(fixture: &Fixture) {
    let client = fixture.client("claude");
    fixture.mock("sandbox-claude", "");
    fixture.mock("hang", "");
    let request = request();
    block_on(async {
        let work = ask(&fixture.host, client, &request, LONG);
        let started = async {
            while !ROOT.join("mock/alive").exists() {
                glib::timeout_future(Duration::from_millis(5)).await;
            }
        };
        let mut work = Box::pin(work);
        let mut started = Box::pin(started);
        std::future::poll_fn(|cx| {
            assert!(work.as_mut().poll(cx).is_pending());
            started.as_mut().poll(cx)
        })
        .await;
    });
    fixture.assert_stopped();
    fixture.reset();
}

/// Whatever is wrong with the sandbox, the client never starts outside it. Both
/// are installed and signed in as the person, and both would answer.
fn only_in_the_sandbox(fixture: &mut Fixture) {
    let helper = ROOT.join(HELPER);
    fixture.host.timeout = Duration::from_millis(400);
    for id in ["claude", "codex"] {
        for (label, state, expected) in [
            ("signed out", None, Failure::SandboxSignedOut),
            ("fails", Some("sandbox-fails"), Failure::SandboxUnclear),
            ("odd answer", Some("sandbox-odd"), Failure::SandboxUnclear),
            ("hangs", Some("sandbox-hangs"), Failure::SandboxSilent),
        ] {
            fixture.mock("reply", STREAM);
            if let Some(state) = state {
                // A sign-in that cannot be confirmed is no sign-in.
                fixture.mock(&format!("sandbox-{id}"), "");
                fixture.mock(state, "");
            }
            assert_eq!(fixture.ask(id, LONG), Err(expected), "{id} {label}");
            fixture.assert_nothing_sent(&format!("{id} {label}"));
            fixture.reset();
        }
        fixture.mock("reply", STREAM);
        fixture.mock(&format!("sandbox-{id}"), "");
        fs::remove_file(&helper).unwrap();
        assert_eq!(fixture.ask(id, LONG), Err(Failure::SandboxMissing));
        fixture.assert_nothing_sent(&format!("{id} without the helper"));
        assert!(fixture.noted("sandbox").is_empty());
        fs::write(&helper, "").unwrap();
        fixture.reset();
    }
    fixture.host.timeout = Duration::from_secs(5);
}

/// Starts disposable units of the person's own service manager, with the same
/// mock helper. Run it alone: `cargo test -p lumen-ask --test run -- --ignored`
#[test]
#[ignore = "needs a systemd user session"]
fn real_units_accept_the_options() {
    // SAFETY: this test runs alone, before anything reads the environment.
    unsafe { std::env::set_var("GIO_USE_NETWORK_MONITOR", "base") };
    let fixture = Fixture::new(ROOT.join("usr"));
    for name in ["systemd-run", "systemctl"] {
        let path = ROOT.join("usr/bin").join(name);
        fs::remove_file(&path).unwrap();
        symlink(Path::new("/usr/bin").join(name), path).unwrap();
    }
    // The link to the helper leads out of the folder that holds its orders.
    let helper = ROOT.join("usr/bin/agent-sandbox");
    let source = fs::canonicalize(&helper).unwrap();
    fs::remove_file(&helper).unwrap();
    fs::copy(source, &helper).unwrap();
    fixture.mock("sandbox-claude", "");
    fixture.mock("reply", STREAM);
    assert_eq!(fixture.ask("claude", LONG).unwrap().steps.len(), 2);
    let folder = PathBuf::from(fixture.noted("folder")[0][0].as_str().unwrap());
    wait(|| !folder.exists());
    fixture.reset();

    // The reason still arrives after systemd has deleted the folder.
    fixture.mock("sandbox-claude", "");
    fixture.mock("broken", "No sandbox here.");
    assert_eq!(
        fixture.ask("claude", LONG),
        Err(Failure::Stopped("No sandbox here.".into()))
    );
    fixture.reset();

    fixture.mock("sandbox-claude", "");
    fixture.mock("hang", "");
    let limit = Duration::from_millis(1500);
    assert_eq!(fixture.ask("claude", limit), Err(Failure::TimedOut));
    let folder = fixture.noted("folder")[0][0].as_str().unwrap().to_owned();
    wait(|| !Path::new(&folder).exists());
    let alive = ROOT.join("mock/alive");
    let before = fs::read(&alive).unwrap();
    thread::sleep(Duration::from_millis(120));
    assert_eq!(before, fs::read(&alive).unwrap(), "a child still runs");
    fs::remove_dir_all(&*ROOT).unwrap();
}
