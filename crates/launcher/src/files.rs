//! Harbor SearchProvider2 uses local file URIs as result identities.
use gtk::{gio, glib, prelude::*};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::Duration,
};

pub const HARBOR: &str = "io.github.andershfranzen.Harbor";
const PATH: &str = "/io/github/andershfranzen/Harbor/SearchProvider";
const PROVIDER: &str = "org.gnome.Shell.SearchProvider2";
const LIMIT: usize = 6;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileHit {
    pub uri: String,
    pub name: String,
    pub folder: String,
}

type Metadata = HashMap<String, glib::Variant>;

async fn request<T: glib::variant::FromVariant>(
    bus: &gio::DBusConnection,
    method: &str,
    values: &[String],
) -> Result<T, &'static str> {
    bus.call_future(
        Some(HARBOR),
        PATH,
        PROVIDER,
        method,
        Some(&(values,).to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        3500,
    )
    .await
    .ok()
    .and_then(|v| v.get::<(T,)>())
    .map(|r| r.0)
    .ok_or("File search unavailable. Check that Files is installed.")
}

pub struct Results {
    pub hits: Vec<FileHit>,
    pub stale: bool,
}

// Recent files and provider hits use the same local-only identity rules.
// Deriving display data from the URI doesn't touch the filesystem.
pub fn recent(uri: String) -> Option<FileHit> {
    if !uri.starts_with("file:///") {
        return None;
    }
    let file = gio::File::for_uri(&uri);
    let path = file.path()?;
    let name = path.file_name()?.to_string_lossy().into_owned();
    let parent = path.parent()?;
    let folder = parent
        .strip_prefix(glib::home_dir())
        .map(|dir| Path::new("~").join(dir))
        .unwrap_or_else(|_| parent.to_owned());
    Some(FileHit {
        uri,
        name,
        folder: folder.to_string_lossy().into_owned(),
    })
}

// Show the shortest suffix that separates each folder from its peers,
// e.g. Europe/Invoices and Asia/Invoices, even for long directory trees.
pub fn distinguish(hits: &mut [FileHit]) {
    let folders: Vec<_> = hits.iter().map(|hit| PathBuf::from(&hit.folder)).collect();
    for (hit, path) in hits.iter_mut().zip(&folders) {
        let mut suffix = PathBuf::new();
        for part in path.components().rev() {
            let component = Path::new(part.as_os_str());
            suffix = if suffix.as_os_str().is_empty() {
                component.to_owned()
            } else {
                component.join(suffix)
            };
            if folders
                .iter()
                .all(|other| other == path || !other.ends_with(&suffix))
            {
                break;
            }
        }
        hit.folder = suffix.to_string_lossy().into_owned();
    }
}

fn terms(query: &str) -> Vec<String> {
    query.split_whitespace().map(str::to_owned).collect()
}

pub async fn launch_search(bus: gio::DBusConnection, query: String) -> Result<(), &'static str> {
    bus.call_future(
        Some(HARBOR),
        PATH,
        PROVIDER,
        "LaunchSearch",
        Some(&(terms(&query), 0u32).to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        3500,
    )
    .await
    .map(|_| ())
    .map_err(|_| "Could not continue the search in Files.")
}

pub async fn search(bus: gio::DBusConnection, query: String) -> Result<Results, &'static str> {
    glib::timeout_future(Duration::from_millis(100)).await;
    let terms = terms(&query);
    let candidates: Vec<String> = request(&bus, "GetInitialResultSet", &terms).await?;
    let mut ids = Vec::new();
    for id in candidates {
        if id.starts_with("file:///") && !ids.contains(&id) {
            ids.push(id);
            if ids.len() == LIMIT {
                break;
            }
        }
    }
    if ids.is_empty() {
        return Ok(Results {
            hits: vec![],
            stale: false,
        });
    }
    let metas: Vec<Metadata> = request(&bus, "GetResultMetas", &ids).await?;
    let mut hits = Vec::new();
    let count = ids.len();
    for uri in ids {
        let Some(mut hit) = recent(uri) else { continue };
        let name = metas
            .iter()
            .find(|m| m.get("id").and_then(|v| v.str()) == Some(&hit.uri))
            .and_then(|m| m.get("name")?.str())
            .filter(|name| !name.is_empty());
        if let Some(name) = name {
            hit.name = name.to_owned();
        } else {
            // Another client can replace Harbor's last-query cache before
            // GetResultMetas. Recover only the exact URI we were given.
            let file = gio::File::for_uri(&hit.uri);
            let Ok(Ok(info)) = glib::future_with_timeout(
                Duration::from_millis(250),
                file.query_info_future(
                    "standard::display-name",
                    gio::FileQueryInfoFlags::NONE,
                    glib::Priority::DEFAULT,
                ),
            )
            .await
            else {
                continue;
            };
            hit.name = info.display_name().into();
        }
        hits.push(hit);
    }
    distinguish(&mut hits);
    Ok(Results {
        stale: count != hits.len(),
        hits,
    })
}

impl FileHit {
    pub fn path(&self) -> glib::GString {
        gio::File::for_uri(&self.uri).parse_name()
    }

    pub async fn open(
        &self,
        bus: gio::DBusConnection,
        reveal: bool,
        context: gio::AppLaunchContext,
    ) -> Result<(), &'static str> {
        // Harbor's provider caches only the last search, shared with Shell.
        // Resolve the displayed URI directly even if another search ran.
        gio::File::for_uri(&self.uri)
            .query_info_future(
                "standard::type",
                gio::FileQueryInfoFlags::NONE,
                glib::Priority::DEFAULT,
            )
            .await
            .map_err(|_| "File unavailable. Search again to refresh.")?;
        if reveal {
            bus.call_future(
                Some("org.freedesktop.FileManager1"),
                "/org/freedesktop/FileManager1",
                "org.freedesktop.FileManager1",
                "ShowItems",
                Some(&(std::slice::from_ref(&self.uri), "").to_variant()),
                None,
                gio::DBusCallFlags::NONE,
                3000,
            )
            .await
            .map_err(|_| "Could not show this item in Files.")?;
        } else {
            gio::AppInfo::launch_default_for_uri_future(&self.uri, Some(&context))
                .await
                .map_err(|_| "Could not open this file with its default app.")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_distinct_folders_and_decoded_names() {
        let mut hits = [
            "North/Team/Reports",
            "South/Team/Reports",
            "Invoices",
            "Invoices",
        ]
        .map(|dir| recent(format!("file:///long/path/{dir}/Sales%202026.pdf")).unwrap());
        distinguish(&mut hits);
        assert_eq!(hits[0].name, "Sales 2026.pdf");
        assert_eq!(
            hits[0].path(),
            "/long/path/North/Team/Reports/Sales 2026.pdf"
        );
        assert_eq!(
            hits.map(|hit| hit.folder),
            [
                "North/Team/Reports",
                "South/Team/Reports",
                "Invoices",
                "Invoices"
            ]
        );
        assert!(recent("https://example.invalid/x".into()).is_none());
        assert!(recent("file://remote/path".into()).is_none());
    }
}
