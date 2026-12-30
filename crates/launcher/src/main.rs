mod actions;
mod calculate;
mod catalog;
mod chrome;
mod clips;
mod favorites;
mod files;
mod menu;
mod places;
#[path = "../../renderer.rs"]
mod renderer;
use a5os_actions::panels as routes;
mod rows;
mod start;
mod ui;

use catalog::Catalog;
use gtk::{gio, glib, prelude::*};
use std::{
    io::{self, Write},
    time::Instant,
};

const APP_ID: &str = "io.github.lumen.Launcher";
const HELP: &str = "Lumen — application selector

  lumen                      Show the launcher
  lumen list                 List visible applications
  lumen search [--why] TEXT  Search applications
  lumen launch DESKTOP_ID    Launch an exact desktop entry
  lumen bench                Time the installed app index
  lumen quit                 Quit the background launcher";

fn main() -> glib::ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.is_empty() || args == ["--gapplication-service"] {
        return ui::run();
    }
    match cli(&args) {
        Ok(()) => glib::ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("lumen: {message}");
            glib::ExitCode::FAILURE
        }
    }
}

fn cli(args: &[String]) -> Result<(), String> {
    match (args[0].as_str(), &args[1..]) {
        ("help" | "--help" | "-h", []) => println!("{HELP}"),
        ("quit", []) => {
            let app = gio::Application::new(Some(APP_ID), gio::ApplicationFlags::default());
            app.register(gio::Cancellable::NONE)
                .map_err(|e| e.to_string())?;
            if app.is_remote() {
                app.activate_action("quit", None);
                if let Some(bus) = app.dbus_connection() {
                    bus.flush_sync(gio::Cancellable::NONE)
                        .map_err(|e| e.to_string())?;
                }
            }
        }
        ("list", []) | ("search", [_, ..]) => {
            let why = args.get(1).is_some_and(|s| s == "--why");
            let query = args[1 + usize::from(why)..].join(" ");
            if args[0] == "search" && query.trim().is_empty() {
                return Err("supply a search term".into());
            }
            let mut out = io::BufWriter::new(io::stdout().lock());
            for (id, name, reason) in catalog::matches(&query) {
                if why {
                    writeln!(out, "{id}\t{name}\t{reason}")
                } else {
                    writeln!(out, "{id}\t{name}")
                }
                .map_err(|e| e.to_string())?;
            }
            out.flush().map_err(|e| e.to_string())?;
        }
        ("launch", [id]) => {
            let app = catalog::lookup(id)
                .ok_or_else(|| format!("no visible application with desktop ID {id}"))?;
            app.launch(&[], gio::AppLaunchContext::NONE)
                .map_err(|e| e.to_string())?;
        }
        ("bench", []) => {
            let start = Instant::now();
            let catalog = Catalog::load();
            println!(
                "{} apps indexed in {:?}",
                catalog.apps.len(),
                start.elapsed()
            );
            let mut samples = Vec::new();
            for query in [
                "f", "term", "calc", "editor", "browser", "settings", "files", "music", "txt",
                "video",
            ]
            .into_iter()
            .cycle()
            .take(1000)
            {
                let start = Instant::now();
                std::hint::black_box(catalog.index.search(query));
                samples.push(start.elapsed());
            }
            samples.sort_unstable();
            println!(
                "1,000 warm queries: median {:?}, p95 {:?}",
                samples[499], samples[949]
            );
        }
        _ => return Err(HELP.into()),
    }
    Ok(())
}
