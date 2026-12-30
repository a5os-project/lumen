//! Ask requests, plans and client replies. The launcher owns the window.
mod plan;
mod reply;
mod run;
mod text;

pub use plan::{Lookup, MAX_REPLY, Pick, Plan, Step, action_count, instructions, schema};
pub use reply::{Failure, MAX_OUTPUT, Reply};
pub use run::{TIME_LIMIT, ask};
pub use text::{quoted, readable};

use serde_json::json;

/// Everything that leaves the computer, apart from the fixed instructions and
/// the schema.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub text: String,
    pub context: Vec<Context>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Context {
    Window { app: String, title: String },
    Text(String),
}

impl Context {
    /// The app name and the title share 200 characters. Characters that the
    /// preview could not show are left out.
    pub fn window(app: &str, title: &str) -> Self {
        let line = |text: &str| readable(text, usize::MAX).replace('\n', " ");
        let (app, title) = (line(app), line(title));
        let app: String = app.chars().take(80).collect();
        let title = title.chars().take(200 - app.chars().count()).collect();
        Self::Window { app, title }
    }
}

/// The client reads this from standard input. Attachments have their own list,
/// so that the instructions can say they are data.
pub fn input(request: &Request) -> Vec<u8> {
    let attachments: Vec<_> = request
        .context
        .iter()
        .map(|item| match item {
            Context::Window { app, title } => {
                json!({"type": "current-window", "app": app, "title": title})
            }
            Context::Text(text) => json!({"type": "text", "text": text}),
        })
        .collect();
    json!({"request": request.text, "attachments": attachments})
        .to_string()
        .into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_holds_the_request_and_marked_attachments() {
        let mut request = Request {
            text: "what is \"this\"?\nand that".into(),
            context: vec![],
        };
        assert_eq!(
            String::from_utf8(input(&request)).unwrap(),
            r#"{"attachments":[],"request":"what is \"this\"?\nand that"}"#
        );
        request.context = vec![
            Context::window("Editor", "notes.txt"),
            Context::Text("copied".into()),
        ];
        let sent: serde_json::Value = serde_json::from_slice(&input(&request)).unwrap();
        assert_eq!(
            sent["attachments"],
            json!([
                {"type": "current-window", "app": "Editor", "title": "notes.txt"},
                {"type": "text", "text": "copied"}
            ])
        );
        let Context::Window { app, title } = Context::window(&"é".repeat(300), &"ü".repeat(300))
        else {
            unreachable!()
        };
        assert_eq!((app.chars().count(), title.chars().count()), (80, 120));
        assert_eq!(
            Context::window("Mail\u{202e}", "In\u{200b}box\n(3)"),
            Context::window("Mail", "Inbox (3)")
        );
    }
}
