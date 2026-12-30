//! Which client answers. Read from local files only, when `?` is first typed.
use a5os_clients::{Catalog, Client, Host, Program};
use gtk::gio;

pub fn settings() -> Option<gio::Settings> {
    let schema = gio::SettingsSchemaSource::default()?.lookup("org.a5os.agents", true)?;
    Some(gio::Settings::new_full(
        &schema,
        gio::SettingsBackend::NONE,
        None,
    ))
}

pub struct Setup {
    pub host: Host,
    /// `None` until the person has chosen one.
    pub client: Option<Client>,
    pub program: Option<Program>,
    /// Whether the sandbox is installed. Its sign-in is checked before sending,
    /// because that takes a command.
    sandbox: bool,
}

impl Setup {
    /// Reads files, so keep it off the main thread.
    pub fn load(id: &str) -> Self {
        let host = Host::current();
        let client = Catalog::load(&host)
            .ok()
            .and_then(|catalog| catalog.client(id).cloned());
        let program = client.as_ref().and_then(|client| host.find(client));
        let sandbox = client
            .as_ref()
            .is_some_and(|client| host.has_sandbox(client));
        Self {
            sandbox,
            host,
            client,
            program,
        }
    }

    /// The client that can answer, or why there is none.
    pub fn ready(&self) -> Result<&Client, Missing> {
        let client = self.client.as_ref().ok_or(Missing::Client)?;
        if !client.can_ask() {
            return Err(Missing::Answers);
        }
        self.program.as_ref().ok_or(Missing::Program)?;
        if !self.sandbox {
            return Err(Missing::Sandbox);
        }
        Ok(client)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Missing {
    /// Nothing chosen.
    Client,
    /// The catalog has no way to ask it in the sandbox.
    Answers,
    /// Chosen, but not installed.
    Program,
    /// Ask has no other place to run a client.
    Sandbox,
}
