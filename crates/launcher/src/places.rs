//! XDG places and the explicit Recent Files view. File work runs off GTK.
use gtk::{gio, glib, prelude::*};
use std::{io::Read, path::PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Home,
    Downloads,
    Documents,
    Pictures,
}

impl Place {
    pub const ALL: [Self; 4] = [Self::Home, Self::Downloads, Self::Documents, Self::Pictures];

    pub fn label(self) -> (&'static str, &'static str) {
        match self {
            Self::Home => ("Home", "user-home-symbolic"),
            Self::Downloads => ("Downloads", "folder-download-symbolic"),
            Self::Documents => ("Documents", "folder-documents-symbolic"),
            Self::Pictures => ("Pictures", "folder-pictures-symbolic"),
        }
    }

    fn path(self) -> Option<PathBuf> {
        use glib::UserDirectory;
        let home = glib::home_dir();
        let kind = match self {
            Self::Home => return Some(home),
            Self::Downloads => UserDirectory::Downloads,
            Self::Documents => UserDirectory::Documents,
            Self::Pictures => UserDirectory::Pictures,
        };
        // An XDG directory set to HOME is disabled.
        glib::user_special_dir(kind).filter(|path| path != &home && path.is_dir())
    }

    pub fn available() -> Vec<(Self, PathBuf)> {
        glib::reload_user_special_dirs_cache();
        Self::ALL
            .into_iter()
            .filter_map(|place| Some((place, place.path()?)))
            .collect()
    }
}

pub async fn open(path: PathBuf, context: gio::AppLaunchContext) -> Result<(), &'static str> {
    let dir = gio::File::for_path(path);
    let kind = dir
        .query_info_future(
            "standard::type",
            gio::FileQueryInfoFlags::NONE,
            glib::Priority::DEFAULT,
        )
        .await
        .map_err(|_| "Folder unavailable. Reopen Start to refresh.")?
        .file_type();
    if kind != gio::FileType::Directory {
        return Err("That folder is no longer available.");
    }
    gio::AppInfo::launch_default_for_uri_future(&dir.uri(), Some(&context))
        .await
        .map_err(|_| "Could not open this folder in Files.")
}

// The glib-rs is_private wrapper returns Result<(), _> and drops the boolean.
// SAFETY: both borrowed values outlive this read-only call. GLib accepts a null
// error out-parameter. Only ask about URIs from this same bookmark file.
fn private(bookmarks: &glib::BookmarkFile, uri: &glib::GStr) -> bool {
    use glib::translate::{ToGlibPtr, mut_override};
    unsafe {
        glib::ffi::g_bookmark_file_get_is_private(
            mut_override(bookmarks.to_glib_none().0),
            uri.as_ptr(),
            std::ptr::null_mut(),
        ) != glib::ffi::GFALSE
    }
}

fn candidates(bookmarks: &glib::BookmarkFile, max_age: i32, now: i64) -> Vec<String> {
    if max_age == 0 {
        return vec![];
    }
    let mut files: Vec<_> = bookmarks
        .uris()
        .into_iter()
        .filter(|uri| uri.starts_with("file:///") && !private(bookmarks, uri.as_gstr()))
        .filter_map(|uri| {
            let time = bookmarks.modified_date_time(&uri).ok()?.to_unix();
            (max_age < 0 || time >= now - i64::from(max_age) * 86400).then_some((time, uri))
        })
        .collect();
    files.sort_unstable_by(|a, b| b.cmp(a));
    files
        .into_iter()
        .take(64)
        .filter(|(_, uri)| gio::File::for_uri(uri).path().is_some_and(|p| p.is_file()))
        .take(20)
        .map(|(_, uri)| uri.into())
        .collect()
}

pub fn recent(max_age: i32) -> Result<Vec<String>, &'static str> {
    const LIMIT: u64 = 4 * 1024 * 1024;
    let file = match std::fs::File::open(glib::user_data_dir().join("recently-used.xbel")) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(_) => return Err("Could not read recent files."),
        Ok(file) => file,
    };
    let mut data = Vec::new();
    file.take(LIMIT + 1)
        .read_to_end(&mut data)
        .map_err(|_| "Could not read recent files.")?;
    if data.len() as u64 > LIMIT {
        return Err("Recent history is too large. Open Files to continue.");
    }
    let mut bookmarks = glib::BookmarkFile::new();
    bookmarks
        .load_from_data(&data)
        .map_err(|_| "Could not read recent files.")?;
    Ok(candidates(
        &bookmarks,
        max_age,
        glib::real_time() / 1_000_000,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn history_excludes_private_remote_expired_and_unavailable_files() {
        let mut bookmarks = glib::BookmarkFile::new();
        let uri = gio::File::for_path(std::env::current_exe().unwrap()).uri();
        for path in [
            &*uri,
            "https://example.invalid/",
            "file:///missing-lumen-document",
        ] {
            bookmarks.add_application(path, Some("Test"), Some("true %u"));
        }
        let now = glib::real_time() / 1_000_000;
        assert_eq!(candidates(&bookmarks, 1, now), [uri.as_str()]);
        assert!(candidates(&bookmarks, 0, now).is_empty());
        assert!(candidates(&bookmarks, 1, now + 172800).is_empty());
        bookmarks.set_is_private(&uri, true);
        assert!(candidates(&bookmarks, -1, now).is_empty());
    }
}
