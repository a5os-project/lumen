//! Read a client's output as it arrives.
use crate::plan::{Plan, check};
use a5os_clients::AskFormat;
use serde_json::Value;

pub const MAX_OUTPUT: usize = 64 * 1024;
/// Claude Code adds this tool itself to return structured output.
const HELPER: &str = "StructuredOutput";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// Nothing was sent.
    Offline,
    /// The sandbox is not installed. Nothing was sent.
    SandboxMissing,
    /// The sandbox has no sign-in for this client. Nothing was sent.
    SandboxSignedOut,
    /// The sandbox did not say in time whether it has a sign-in. Nothing was
    /// sent.
    SandboxSilent,
    /// The sandbox could not say whether it has a sign-in. Nothing was sent.
    SandboxUnclear,
    /// The sandbox ended without any reply. These are its words, which can
    /// repeat some of the client's.
    Stopped(String),
    /// The client has tools, so it must stop at once.
    Tools,
    /// The client gave up and said why. These are not our words.
    Client(String),
    TimedOut,
    Unusable,
}

pub struct Reply {
    format: AskFormat,
    bytes: Vec<u8>,
    /// The start of the first line that is not complete yet.
    line: usize,
    /// The client has shown that it has no tools.
    checked: bool,
}

impl Reply {
    pub fn new(format: AskFormat) -> Self {
        Self {
            format,
            bytes: vec![],
            line: 0,
            checked: false,
        }
    }

    /// Returns the plan as soon as it is complete.
    pub fn push(&mut self, chunk: &[u8]) -> Result<Option<Plan>, Failure> {
        self.bytes.extend_from_slice(chunk);
        if self.bytes.len() > MAX_OUTPUT {
            return Err(Failure::Unusable);
        }
        if self.format == AskFormat::ClaudeStream {
            while let Some(length) = self.bytes[self.line..].iter().position(|b| *b == b'\n') {
                let line = &self.bytes[self.line..self.line + length];
                self.line += length + 1;
                let line = line.trim_ascii();
                if line.is_empty() {
                    continue;
                }
                let event = serde_json::from_slice(line).map_err(|_| Failure::Unusable)?;
                if let Some(plan) = event_plan(&mut self.checked, event)? {
                    return Ok(Some(plan));
                }
            }
        }
        Ok(None)
    }

    /// The output has ended.
    pub fn finish(self) -> Result<Plan, Failure> {
        match self.format {
            // The last event names the result. Without it the output was cut.
            AskFormat::ClaudeStream => Err(Failure::Unusable),
            AskFormat::CodexFile => {
                check(serde_json::from_slice(&self.bytes).map_err(|_| Failure::Unusable)?)
            }
        }
    }
}

/// Events and fields that this does not know are ignored, because new versions
/// add them. The tools and the result are not optional.
fn event_plan(checked: &mut bool, mut event: Value) -> Result<Option<Plan>, Failure> {
    match (event["type"].as_str(), event["subtype"].as_str()) {
        (Some("system"), Some("init")) => {
            let tools = event["tools"].as_array().ok_or(Failure::Unusable)?;
            if tools.iter().any(|tool| tool != HELPER) {
                return Err(Failure::Tools);
            }
            *checked = true;
        }
        (Some("assistant"), _) => {
            let blocks = event["message"]["content"].as_array();
            let foreign = |block: &Value| {
                block["type"]
                    .as_str()
                    .is_some_and(|kind| kind.ends_with("tool_use"))
                    && block["name"] != HELPER
            };
            if blocks.is_some_and(|blocks| blocks.iter().any(foreign)) {
                return Err(Failure::Tools);
            }
        }
        // A failed sign-in or a used up quota also has the subtype "success".
        (Some("result"), subtype) => {
            if subtype != Some("success") || event["is_error"] != false {
                let words = match &event["errors"] {
                    Value::Array(errors) => {
                        let errors: Vec<_> = errors.iter().filter_map(Value::as_str).collect();
                        errors.join("\n")
                    }
                    _ => event["result"].as_str().unwrap_or_default().into(),
                };
                return Err(Failure::Client(crate::readable(&words, 300)));
            }
            if !*checked {
                return Err(Failure::Unusable);
            }
            return check(event["structured_output"].take()).map(Some);
        }
        _ => {}
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const STREAM: &str = include_str!("../tests/claude-stream.jsonl");

    /// Chunk borders fall anywhere, also inside a character.
    fn read(format: AskFormat, output: &str, size: usize) -> Result<Plan, Failure> {
        let mut reply = Reply::new(format);
        for chunk in output.as_bytes().chunks(size) {
            if let Some(plan) = reply.push(chunk)? {
                return Ok(plan);
            }
        }
        reply.finish()
    }

    fn stream(output: &str) -> Result<Plan, Failure> {
        read(AskFormat::ClaudeStream, output, 7)
    }

    #[test]
    fn documented_stream() {
        for size in [1, 100, MAX_OUTPUT] {
            let plan = read(AskFormat::ClaudeStream, STREAM, size).unwrap();
            assert_eq!(plan.steps.len(), 2);
            assert_eq!(
                plan.reply,
                "This turns off Bluetooth and opens your newest invoice."
            );
        }
    }

    #[test]
    fn any_tool_stops_the_client() {
        let tools = STREAM.replacen(
            r#""tools":["StructuredOutput"]"#,
            r#""tools":["StructuredOutput","Bash"]"#,
            1,
        );
        assert_ne!(tools, STREAM);
        let first = tools.find('\n').unwrap() + 1;
        let mut reply = Reply::new(AskFormat::ClaudeStream);
        // Before the model has said anything.
        assert_eq!(reply.push(&tools.as_bytes()[..first]), Err(Failure::Tools));
        let used = STREAM.replacen(r#""name":"StructuredOutput""#, r#""name":"Read""#, 1);
        assert_eq!(stream(&used), Err(Failure::Tools));
        let unknown = STREAM.replacen(r#""tools":["StructuredOutput"],"#, "", 1);
        assert_eq!(stream(&unknown), Err(Failure::Unusable));
        let result = STREAM.lines().last().unwrap();
        assert_eq!(stream(&format!("{result}\n")), Err(Failure::Unusable));
    }

    #[test]
    fn unknown_events_are_ignored_and_cut_output_is_not() {
        let more = format!(
            "\n{}\n{}\n{STREAM}",
            json!({"type": "system", "subtype": "api_retry", "attempt": 1}),
            json!({"type": "new", "tools": ["Bash"]})
        );
        assert!(stream(&more).is_ok());
        assert_eq!(stream(STREAM.trim_end()), Err(Failure::Unusable));
        assert_eq!(stream(&STREAM[..STREAM.len() / 2]), Err(Failure::Unusable));
        assert_eq!(stream(""), Err(Failure::Unusable));
        assert_eq!(
            stream(&format!("warning\n{STREAM}")),
            Err(Failure::Unusable)
        );
        let long = format!(
            "{}\n{STREAM}",
            json!({"type": "new", "x": "x".repeat(MAX_OUTPUT)})
        );
        assert_eq!(stream(&long), Err(Failure::Unusable));
    }

    #[test]
    fn errors_keep_the_words_of_the_client() {
        let error = |event: Value| stream(&format!("{event}\n"));
        assert_eq!(
            error(
                json!({"type": "result", "subtype": "success", "is_error": true,
                "result": "Session limit\u{1b} reached", "structured_output": {"reply": "x"}})
            ),
            Err(Failure::Client("Session limit reached".into()))
        );
        assert_eq!(
            error(
                json!({"type": "result", "subtype": "error_max_structured_output_retries",
                "is_error": true, "errors": ["No valid output", 3]})
            ),
            Err(Failure::Client("No valid output".into()))
        );
        let refused = STREAM.replacen(r#""structured_output""#, r#""other""#, 1);
        assert_eq!(stream(&refused), Err(Failure::Unusable));
    }

    #[test]
    fn a_reply_file_is_one_object() {
        let plan = json!({"reply": "Hello", "longer": false, "steps": []}).to_string();
        assert_eq!(read(AskFormat::CodexFile, &plan, 3).unwrap().reply, "Hello");
        for bad in ["", &plan[1..], &format!("{plan}{plan}"), "```json\n{}\n```"] {
            assert_eq!(read(AskFormat::CodexFile, bad, 9), Err(Failure::Unusable));
        }
    }
}
