//! One look at the site, when a person asks for it. Curl keeps TLS and HTTP out
//! of the launcher. Nothing is sent anywhere but the site and its own icon host.
use crate::{Address, clean_name, icon, known, page};
use page::{Icon, Page};
use std::{cmp::Reverse, ffi::OsStr, time::Duration};

const TIME_LIMIT: Duration = Duration::from_secs(20);
/// An icon has to earn a request. After these, a letter is the better answer.
const TRIES: usize = 4;

/// Everything a new app needs. A site that does not answer still gets a name
/// and an icon, because the browser may reach it later or after a sign-in.
#[derive(Debug, PartialEq, Eq)]
pub struct Found {
    pub name: String,
    /// A PNG.
    pub icon: Vec<u8>,
    pub trouble: Option<Trouble>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    NoHost,
    NoAnswer,
    Certificate,
    NoCurl,
}

struct Response {
    status: u32,
    url: String,
    body: Vec<u8>,
}

/// Dropping the request ends curl.
struct Curl(gio::Subprocess);

impl Drop for Curl {
    fn drop(&mut self) {
        self.0.force_exit();
    }
}

async fn get(url: &str, limit: &str) -> Result<Response, Trouble> {
    // A secure page must not lead to an insecure one.
    let protocols = if url.starts_with("https://") {
        "=https"
    } else {
        "=http,https"
    };
    let argv = [
        "curl",
        "--disable",
        "--silent",
        "--globoff",
        "--compressed",
        "--location",
        "--max-redirs",
        "5",
        "--connect-timeout",
        "8",
        "--max-time",
        "15",
        "--proto",
        protocols,
        "--proto-redir",
        protocols,
        "--max-filesize",
        limit,
        "--user-agent",
        "Mozilla/5.0 (X11; Linux x86_64) Lumen",
        "--write-out",
        "%{stderr}%{http_code} %{url_effective}",
        "--url",
        url,
    ];
    let argv = argv.map(OsStr::new);
    let flags = gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_PIPE;
    let curl = Curl(gio::Subprocess::newv(&argv, flags).map_err(|_| Trouble::NoCurl)?);
    let (body, facts) = curl
        .0
        .communicate_future(None)
        .await
        .map_err(|_| Trouble::NoAnswer)?;
    match curl.0.has_exited().then(|| curl.0.exit_status()) {
        Some(0) => {}
        Some(6) => return Err(Trouble::NoHost),
        Some(35 | 51 | 58..=60 | 77 | 83 | 91) => return Err(Trouble::Certificate),
        _ => return Err(Trouble::NoAnswer),
    }
    let facts = facts.map(|b| String::from_utf8_lossy(&b).into_owned());
    let facts = facts.unwrap_or_default();
    let (status, url) = facts.split_once(' ').ok_or(Trouble::NoAnswer)?;
    Ok(Response {
        status: status.parse().unwrap_or(0),
        url: url.into(),
        body: body.map(|b| b.to_vec()).unwrap_or_default(),
    })
}

async fn found(url: &str, limit: &str) -> Option<Response> {
    get(url, limit).await.ok().filter(|r| r.status == 200)
}

async fn read_manifest(url: String) -> Option<Page> {
    let response = found(&url, "1000000").await?;
    page::manifest(&String::from_utf8_lossy(&response.body), &response.url)
}

async fn read_icon(url: String) -> Option<Vec<u8>> {
    let body = found(&url, "4000000").await?.body;
    gio::spawn_blocking(move || icon::png(&body)).await.ok()?
}

/// Names and icons, best first. `None` for the page if it speaks for another
/// site, such as a sign-in service, or for a bot check.
async fn read_site(address: &Address) -> Result<(Option<Page>, Option<Page>), Trouble> {
    let response = get(&address.url, "8000000").await?;
    let same = Address::parse(&response.url).is_ok_and(|url| address.same_site(&url));
    let page = (response.status == 200 && same)
        .then(|| page::scan(&String::from_utf8_lossy(&response.body), &response.url));
    if let Some(url) = page.as_ref().and_then(|page| page.manifest.clone()) {
        let manifest = read_manifest(url).await;
        return Ok((page, manifest));
    }
    // Several sites block the page but not their manifest.
    let places = ["manifest.json", "manifest.webmanifest", "site.webmanifest"].map(|name| {
        let url = format!("{}/{name}", address.origin());
        glib::MainContext::ref_thread_default().spawn_local(read_manifest(url))
    });
    let mut manifest = None;
    for place in places {
        manifest = manifest.or(place.await.ok().flatten());
    }
    Ok((page, manifest))
}

async fn read_icons(mut icons: Vec<Icon>, address: &Address) -> Option<Vec<u8>> {
    let mut add = |name: &str, rank| {
        let url = format!("{}/{name}", address.origin());
        if !icons.iter().any(|icon| icon.url == url) {
            icons.push(Icon { url, rank });
        }
    };
    add("apple-touch-icon.png", 120);
    add("favicon.ico", 31);
    icons.sort_by_key(|icon| Reverse(icon.rank));
    icons.dedup_by(|a, b| a.url == b.url);
    // The usual places are the last resort, and one of them always gets a try.
    let last = icons.pop();
    for icon in icons.into_iter().take(TRIES - 1).chain(last) {
        if let Some(png) = read_icon(icon.url).await {
            return Some(png);
        }
    }
    None
}

pub async fn look_up(address: &Address) -> Found {
    let known = known::find(address);
    let bundled = icon::bundled(&address.host);
    if let Some((name, id)) = bundled
        && let Ok(Some(icon)) = gio::spawn_blocking(move || icon::artwork(id)).await
    {
        return Found {
            name: name.into(),
            icon,
            trouble: None,
        };
    }
    let mut name = known
        .map(|known| known.name)
        .or_else(|| bundled.map(|(name, _)| name))
        .map(str::to_owned);
    let mut trouble = None;
    let mut picture = None;
    let work = async {
        let (page, manifest) = match read_site(address).await {
            Ok(site) => site,
            Err(reason) => {
                trouble = Some(reason);
                return;
            }
        };
        let mut icons = Vec::new();
        for source in [manifest, page].into_iter().flatten() {
            name = name.take().or(source.name).or_else(|| {
                let title = source.title?;
                Some(page::short_title(&title, &address.host))
            });
            icons.extend(source.icons);
        }
        if let Some(url) = known.and_then(|known| known.icon) {
            icons.push(Icon {
                url: url.into(),
                rank: 200,
            });
        }
        picture = read_icons(icons, address).await;
    };
    if glib::future_with_timeout(TIME_LIMIT, work).await.is_err() {
        trouble = Some(Trouble::NoAnswer);
    }
    let name = name
        .map(|name| clean_name(&name))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| address.name());
    let icon = match picture {
        Some(icon) => icon,
        None => {
            let (name, host) = (name.clone(), address.host.clone());
            let letter = gio::spawn_blocking(move || icon::letter(&name, &host)).await;
            letter.ok().flatten().unwrap_or_default()
        }
    };
    Found {
        name,
        icon,
        trouble,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        collections::HashMap,
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        sync::{Arc, Mutex},
        thread,
    };

    type Seen = Arc<Mutex<Vec<String>>>;

    /// Answers each path once per connection. Unknown paths are 404.
    fn serve(pages: HashMap<&'static str, (u32, Vec<u8>)>) -> (Address, Seen) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Seen::default();
        let log = seen.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let path = lines.next().unwrap().unwrap();
                let path = path.split(' ').nth(1).unwrap().to_owned();
                while lines.next().is_some_and(|line| !line.unwrap().is_empty()) {}
                log.lock().unwrap().push(path.clone());
                let (status, body) = pages.get(path.as_str()).cloned().unwrap_or((404, vec![]));
                let place = if status == 302 {
                    format!("Location: {}\r\n", String::from_utf8_lossy(&body))
                } else {
                    String::new()
                };
                let head = format!(
                    "HTTP/1.1 {status} X\r\n{place}Content-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream
                    .write_all(head.as_bytes())
                    .and_then(|()| stream.write_all(&body));
            }
        });
        (
            Address::parse(&format!("http://127.0.0.1:{port}")).unwrap(),
            seen,
        )
    }

    fn look(address: &Address) -> Found {
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| context.block_on(look_up(address)))
            .unwrap()
    }

    fn picture(side: i32) -> Vec<u8> {
        let image = gdk_pixbuf::Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, false, 8, side, side);
        let image = image.unwrap();
        image.fill(side as u32 * 0x01010100);
        image.save_to_bufferv("png", &[]).unwrap()
    }

    #[test]
    fn prefer_the_manifest_and_its_best_icon() {
        let (address, seen) = serve(HashMap::from([
            ("/", (200, b"<title>Inbox</title><link rel=manifest href=/m.json><link rel=icon href=/small.png>".to_vec())),
            ("/m.json", (200, br#"{"name":"Mail","icons":[{"src":"broken.png","sizes":"512x512"},{"src":"good.png","sizes":"192x192"}]}"#.to_vec())),
            ("/broken.png", (200, b"not a picture".to_vec())),
            ("/good.png", (200, picture(192))),
        ]));
        let found = look(&address);
        assert_eq!((found.name.as_str(), found.trouble), ("Mail", None));
        assert_eq!(found.icon, icon::png(&picture(192)).unwrap());
        assert_eq!(
            *seen.lock().unwrap(),
            ["/", "/m.json", "/broken.png", "/good.png"]
        );
    }

    #[test]
    fn a_blocked_page_can_still_have_a_manifest() {
        let (address, _) = serve(HashMap::from([
            ("/", (403, b"<title>Just a moment...</title>".to_vec())),
            (
                "/manifest.json",
                (
                    200,
                    br#"{"name":"Claude","icons":[{"src":"/i.png","sizes":"64x64"}]}"#.to_vec(),
                ),
            ),
            ("/i.png", (200, picture(64))),
        ]));
        let found = look(&address);
        assert_eq!((found.name.as_str(), found.trouble), ("Claude", None));
        assert_eq!(found.icon, icon::png(&picture(64)).unwrap());
    }

    #[test]
    fn a_sign_in_service_does_not_name_the_app() {
        let (other, _) = serve(HashMap::from([(
            "/login",
            (
                200,
                b"<title>Sign in</title><link rel=icon sizes=256x256 href=/i.png>".to_vec(),
            ),
        )]));
        // The same machine under another name is another site.
        let elsewhere = other.url.replace("127.0.0.1", "localhost") + "login";
        let (address, _) = serve(HashMap::from([("/", (302, elsewhere.into_bytes()))]));
        let found = look(&address);
        assert_eq!(
            (found.name.as_str(), found.trouble),
            (address.label.as_str(), None)
        );
        assert_eq!(
            found.icon,
            icon::letter(&found.name, &address.host).unwrap()
        );
    }

    #[test]
    fn a_silent_site_still_gets_a_name_and_an_icon() {
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let address = Address::parse(&format!("localhost:{port}")).unwrap();
        let found = look(&address);
        assert_eq!(found.trouble, Some(Trouble::NoAnswer));
        assert_eq!(found.name, format!("localhost:{port}"));
        assert!(!found.icon.is_empty());
    }
}
