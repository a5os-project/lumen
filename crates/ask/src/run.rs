//! One request to one client, in a transient unit of its own. Stopping the
//! unit ends every process the client started, and its time limit still
//! applies if Lumen crashes. The unit runs the client in the A5OS sandbox. If
//! that is not possible, nothing starts and nothing is sent.
use crate::{Failure, Plan, Reply, Request, input, instructions, schema};
use a5os_clients::{AskFormat, Client, Host, SANDBOX};
use gio::prelude::*;
use std::{
    ffi::{OsStr, OsString},
    fs::{self, DirBuilder, File, OpenOptions},
    io::{self, Read, Seek, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    time::Duration,
};

/// How long a person waits. The unit has ten seconds more.
pub const TIME_LIMIT: Duration = Duration::from_secs(60);
const MAX_ERRORS: u64 = 4096;

/// The unit, from its start until it is dropped. Dropping it is the only way
/// to stop: a reply, a failure, Cancel, dismissal and quitting all end here.
struct Unit {
    name: String,
    systemctl: PathBuf,
    child: gio::Subprocess,
    folder: PathBuf,
}

impl Drop for Unit {
    fn drop(&mut self) {
        // A killed systemd-run can no longer start the unit, but one that it
        // has started keeps running until systemd stops it.
        self.child.force_exit();
        let argv = [
            self.systemctl.as_os_str(),
            OsStr::new("--user"),
            OsStr::new("stop"),
            OsStr::new("--no-block"),
            OsStr::new(&self.name),
        ];
        let _ = gio::Subprocess::newv(&argv, gio::SubprocessFlags::STDERR_SILENCE);
        // systemd removes the folder with the unit, unless it never started.
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn unit_command(host: &Host, name: &str, folder: &Path) -> Vec<OsString> {
    let mut directory = OsString::from("--working-directory=");
    directory.push(folder);
    let mut argv = vec![host.system("/usr/bin/systemd-run").into_os_string()];
    argv.extend(
        [
            "--user",
            "--pipe",
            "--quiet",
            "--collect",
            "--expand-environment=no",
            "--description=A5OS Ask",
            "--property=RuntimeMaxSec=70",
            "--property=TimeoutStopSec=3",
            "--property=MemoryMax=2G",
            "--property=NoNewPrivileges=yes",
        ]
        .map(OsString::from),
    );
    argv.push(format!("--unit={name}").into());
    argv.push(format!("--property=RuntimeDirectory={name}").into());
    argv.push(directory);
    argv
}

/// The client in a sandbox that leaves nothing behind. The helper finds the
/// client and adds the options from the catalog and the instructions, so it
/// gets both as files. They hold only fixed text.
fn launch(host: &Host, client: &Client, folder: &Path) -> io::Result<Launch> {
    DirBuilder::new().mode(0o700).create(folder)?;
    let file = |name: &str| {
        let mut options = OpenOptions::new();
        options.read(true).write(true).create_new(true).mode(0o600);
        options.open(folder.join(name))
    };
    let write = |name: &str, text: &str| {
        file(name)?.write_all(text.as_bytes())?;
        Ok::<_, io::Error>(folder.join(name).into_os_string())
    };
    let schema = write("schema.json", &schema().to_string())?;
    let instructions = write("instructions.txt", &instructions())?;
    // The folder goes with the unit, so keep this file without its name.
    let errors = file("errors")?;
    fs::remove_file(folder.join("errors"))?;
    let ask = client.ask.as_ref().ok_or(io::ErrorKind::InvalidInput)?;
    Ok(Launch {
        argv: vec![
            "--".into(),
            host.system(SANDBOX).into(),
            "once".into(),
            client.id.clone().into(),
            "--schema".into(),
            schema,
            "--instructions".into(),
            instructions,
        ],
        format: ask.format,
        errors,
    })
}

struct Launch {
    /// Follows the options of the unit.
    argv: Vec<OsString>,
    format: AskFormat,
    /// What the helper says when it gives up.
    errors: File,
}

/// Nothing is sent unless the sandbox has a sign-in for this client. There is
/// no other way to run it.
async fn sandbox_ready(host: &Host, client: &Client) -> Result<(), Failure> {
    let (host, client) = (host.clone(), client.clone());
    let state = gio::spawn_blocking(move || host.sandbox_sign_in(&client)).await;
    match state {
        Ok(Some(Ok(true))) => Ok(()),
        Ok(Some(Ok(false))) => Err(Failure::SandboxSignedOut),
        Ok(Some(Err(a5os_clients::Failure::NoResponse))) => Err(Failure::SandboxSilent),
        Ok(Some(Err(_))) | Err(_) => Err(Failure::SandboxUnclear),
        Ok(None) => Err(Failure::SandboxMissing),
    }
}

/// Dropping the future stops the client. `limit` is [`TIME_LIMIT`], except in
/// tests.
pub async fn ask(
    host: &Host,
    client: &Client,
    request: &Request,
    limit: Duration,
) -> Result<Plan, Failure> {
    if !online().await {
        return Err(Failure::Offline);
    }
    sandbox_ready(host, client).await?;
    let name = format!("a5os-ask-{}", glib::uuid_string_random());
    let folder = glib::user_runtime_dir().join(&name);
    match launch(host, client, &folder) {
        Ok(launch) => {
            let work = run(host, &name, folder, launch, request);
            let result = glib::future_with_timeout(limit, work).await;
            result.unwrap_or(Err(Failure::TimedOut))
        }
        Err(_) => {
            let _ = fs::remove_dir_all(&folder);
            Err(Failure::Stopped(String::new()))
        }
    }
}

async fn online() -> bool {
    // Creating the monitor can wait for NetworkManager.
    gio::spawn_blocking(|| gio::NetworkMonitor::default().is_network_available())
        .await
        .unwrap_or(true)
}

async fn run(
    host: &Host,
    name: &str,
    folder: PathBuf,
    launch: Launch,
    request: &Request,
) -> Result<Plan, Failure> {
    let stopped = |_| Failure::Stopped(String::new());
    let mut argv = unit_command(host, name, &folder);
    argv.extend(launch.argv);
    let argv: Vec<_> = argv.iter().map(OsString::as_os_str).collect();
    let launcher = gio::SubprocessLauncher::new(
        gio::SubprocessFlags::STDIN_PIPE | gio::SubprocessFlags::STDOUT_PIPE,
    );
    let errors = launch.errors.try_clone().map_err(stopped)?;
    launcher.take_stderr_fd(Some(errors.into()));
    let child = launcher
        .spawn(&argv)
        .map_err(|_| Failure::Stopped(String::new()))?;
    let unit = Unit {
        name: format!("{name}.service"),
        systemctl: host.system("/usr/bin/systemctl"),
        child,
        folder,
    };
    let (Some(stdin), Some(stdout)) = (unit.child.stdin_pipe(), unit.child.stdout_pipe()) else {
        return Err(Failure::Unusable);
    };
    // A client that ends early closes the pipe. Its output says why.
    let _ = stdin
        .write_all_future(input(request), glib::Priority::DEFAULT)
        .await;
    let _ = stdin.close_future(glib::Priority::DEFAULT).await;
    let mut reply = Reply::new(launch.format);
    let mut silent = true;
    loop {
        let chunk = stdout
            .read_bytes_future(8192, glib::Priority::DEFAULT)
            .await
            .map_err(|_| Failure::Unusable)?;
        if chunk.is_empty() {
            if silent {
                return Err(Failure::Stopped(last_words(launch.errors)));
            }
            return reply.finish();
        }
        silent = false;
        if let Some(plan) = reply.push(&chunk)? {
            return Ok(plan);
        }
    }
}

/// The helper names itself first. The rest can repeat words of the client.
fn last_words(mut errors: File) -> String {
    let mut bytes = vec![];
    let _ = errors
        .rewind()
        .and_then(|()| errors.take(MAX_ERRORS).read_to_end(&mut bytes));
    let text = String::from_utf8_lossy(&bytes);
    let text = text.trim();
    crate::readable(text.strip_prefix("agent-sandbox:").unwrap_or(text), 300)
}
