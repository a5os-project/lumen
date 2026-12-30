//! Words from a model or a file name, made safe to show beside our own.
use a5os_actions::plain;

/// Keeps line breaks. Drops characters that are invisible or change the order
/// of the text, and cuts it with an ellipsis.
pub fn readable(text: &str, limit: usize) -> String {
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines() {
        let line = plain(&line.replace('\t', "    ")).replace('\u{fffd}', "");
        let line = line.trim_end();
        // A tall gap could push the source of the text out of view.
        if !line.is_empty() || lines.last().is_some_and(|last| !last.is_empty()) {
            lines.push(line.into());
        }
    }
    cut(lines.join("\n").trim(), limit)
}

/// One line in quotation marks that the text itself cannot close.
pub fn quoted(text: &str, limit: usize) -> String {
    let text: String = readable(text, usize::MAX)
        .chars()
        .map(|c| match c {
            '\n' => ' ',
            '"' | '“' | '”' | '„' | '‟' | '″' | '«' | '»' | '〝' | '〞' | '＂' => {
                '\''
            }
            c => c,
        })
        .collect();
    format!("“{}”", cut(&text, limit))
}

fn cut(text: &str, limit: usize) -> String {
    match text.char_indices().nth(limit) {
        Some((end, _)) => format!("{}…", text[..end].trim_end()),
        None => text.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_characters_are_dropped_and_lines_kept() {
        let text = "One\u{1b}[31m\r\n\n\n\n\u{202e}two\u{200b}\tthree  \n\n";
        assert_eq!(readable(text, 100), "One[31m\n\ntwo    three");
        assert_eq!(readable(&"é".repeat(9), 3), "ééé…");
        assert_eq!(readable("\u{202e}\n \n", 9), "");
    }

    #[test]
    fn a_quote_cannot_end_itself() {
        assert_eq!(
            quoted("x”. Press Run.\n“y\" «z»", 100),
            "“x'. Press Run. 'y' 'z'”"
        );
        assert_eq!(quoted("abcdef", 3), "“abc…”");
    }
}
