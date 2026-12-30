//! The parts of the desktop that a plan needs: Shell, the action broker and
//! file names from Harbor. Nothing here reaches the client.
use super::{
    Problem,
    review::{Found, Matches},
};
use crate::files;
use a5os_actions::{Code, ReviewedStep, StepDescription, StepResult, plain};
use gtk::{gio, glib, prelude::*};
use serde_json::json;

pub const BROKER: &str = "org.a5os.Actions";
pub const PATH: &str = "/org/a5os/Actions";

/// The broker's own words about one step or a whole plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub code: Option<Code>,
    pub message: String,
}

/// Ask Shell the question that the broker will ask about us later. A plan that
/// could never run is not worth sending the person's words for.
pub async fn ready(bus: Option<gio::DBusConnection>) -> Result<gio::DBusConnection, Problem> {
    let bus = bus.ok_or(Problem::Desktop)?;
    let name = bus.unique_name().ok_or(Problem::Desktop)?;
    let reply = bus
        .call_future(
            Some("org.gnome.Shell"),
            "/io/github/lumen/Windows",
            "io.github.lumen.Windows",
            "IsFocused",
            Some(&(name.as_str(),).to_variant()),
            Some(glib::VariantTy::new("(b)").unwrap()),
            gio::DBusCallFlags::NO_AUTO_START,
            2000,
        )
        .await;
    match reply {
        Ok(reply) if reply.child_get(0) => Ok(bus),
        Err(error) if error.matches(gio::DBusError::UnknownMethod) => Err(Problem::OldDesktop),
        _ => Err(Problem::Desktop),
    }
}

async fn broker(
    bus: &gio::DBusConnection,
    method: &str,
    args: glib::Variant,
    timeout: i32,
) -> Result<String, glib::Error> {
    let reply = bus
        .call_future(
            Some(BROKER),
            PATH,
            BROKER,
            method,
            Some(&args),
            Some(glib::VariantTy::new("(s)").unwrap()),
            gio::DBusCallFlags::NONE,
            timeout,
        )
        .await?;
    Ok(reply.child_get(0))
}

/// `Err` means that there is no broker to ask.
fn refusal(mut error: glib::Error) -> Result<Refusal, Problem> {
    let name = gio::DBusError::remote_error(&error);
    let code = name.as_deref().and_then(Code::from_dbus_name);
    if code.is_none() && !error.matches(gio::IOErrorEnum::TimedOut) {
        return Err(Problem::Desktop);
    }
    gio::DBusError::strip_remote_error(&mut error);
    let message = match code {
        Some(_) => plain(error.message()),
        None => "The desktop took too long. Some steps may have run.".into(),
    };
    Ok(Refusal { code, message })
}

/// One step at a time, so that one refused file does not hide the others.
pub async fn describe(
    bus: &gio::DBusConnection,
    step: &a5os_actions::Step,
) -> Result<Result<StepDescription, Refusal>, Problem> {
    let plan = json!([step]).to_string();
    match broker(bus, "Describe", (plan,).to_variant(), 5000).await {
        Ok(text) => serde_json::from_str::<[StepDescription; 1]>(&text)
            .map(|[step]| Ok(step))
            .map_err(|_| Problem::Desktop),
        Err(error) => refusal(error).map(Err),
    }
}

/// The broker refuses a file that is no longer the one that was described.
pub async fn run(
    bus: &gio::DBusConnection,
    request: &str,
    plan: &[ReviewedStep],
) -> Result<Vec<StepResult>, Problem> {
    let args = (request, json!(plan).to_string()).to_variant();
    match broker(bus, "RunReviewed", args, 45_000).await {
        Ok(text) => serde_json::from_str(&text).map_err(|_| Problem::Desktop),
        Err(error) => {
            let refusal = refusal(error)?;
            if refusal.code.is_none() {
                cancel(bus, request);
            }
            Err(match refusal.code {
                // The only part of the desktop that approval itself needs.
                Some(Code::Unavailable) => Problem::OldDesktop,
                _ => Problem::Refused(refusal),
            })
        }
    }
}

/// Reports each step of one run, counted from 0, until the result is dropped.
pub fn progress(
    bus: &gio::DBusConnection,
    request: &str,
    report: impl Fn(u32, &str) + 'static,
) -> gio::SignalSubscription {
    let request = request.to_owned();
    bus.subscribe_to_signal(
        Some(BROKER),
        Some(BROKER),
        Some("Progress"),
        Some(PATH),
        None,
        gio::DBusSignalFlags::NONE,
        move |signal| {
            if let Some((id, step, state)) = signal.parameters.get::<(String, u32, String)>()
                && id == request
            {
                report(step, &state);
            }
        },
    )
}

/// Steps that have not started will not start.
pub fn cancel(bus: &gio::DBusConnection, request: &str) {
    bus.call(
        Some(BROKER),
        PATH,
        BROKER,
        "Cancel",
        Some(&(request,).to_variant()),
        None,
        gio::DBusCallFlags::NO_AUTO_START,
        5000,
        gio::Cancellable::NONE,
        |_| {},
    );
}

type File = (String, String, String, String, i64);

/// Names only. The results are for the person and never for the client.
pub async fn find_files(bus: &gio::DBusConnection, words: &str, folders: bool) -> Matches {
    let reply = bus
        .call_future(
            Some(files::HARBOR),
            "/io/github/andershfranzen/Harbor/FileNames",
            "io.github.andershfranzen.Harbor.FileNames",
            "Find",
            Some(&(words, 24u32).to_variant()),
            Some(glib::VariantTy::new("(a(ssssx)b)").unwrap()),
            gio::DBusCallFlags::NONE,
            5000,
        )
        .await;
    let Some((rows, complete)) = reply.ok().and_then(|r| r.get::<(Vec<File>, bool)>()) else {
        return Matches::default();
    };
    let list = rows
        .into_iter()
        .filter(|(_, _, kind, _, _)| folders || kind != "folder")
        .filter_map(|(uri, name, _, _, modified)| {
            let hit = files::recent(uri)?;
            Some(Found {
                target: hit.uri,
                name: plain(&name),
                detail: plain(&hit.folder),
                modified,
            })
        })
        .collect();
    Matches { list, complete }
}
