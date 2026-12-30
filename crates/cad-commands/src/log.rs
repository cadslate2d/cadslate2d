//! The command-line log: echoed input, prompts, and messages.

use std::collections::VecDeque;

/// A line of the log.
#[derive(Debug)]
struct Line {
    text: String,
    /// Whether it repeats a prompt and what was answered, rather than being
    /// something the program said.
    echo: bool,
}

/// A bounded scrollback. Lines are numbered from the start of the session so
/// the UI can ask for "everything after line N" and append, instead of
/// re-reading the whole log on every change.
#[derive(Debug)]
pub(crate) struct CommandLog {
    lines: VecDeque<Line>,
    /// Sequence number of `lines[0]`.
    first: u64,
}

impl CommandLog {
    /// Lines kept before the oldest are dropped.
    pub(crate) const CAPACITY: usize = 500;

    pub(crate) fn new() -> Self {
        Self {
            lines: VecDeque::new(),
            first: 0,
        }
    }

    /// Writes what the program says.
    pub(crate) fn push(&mut self, text: String) {
        self.write(Line { text, echo: false });
    }

    /// Writes a prompt and what was answered to it.
    pub(crate) fn echo(&mut self, text: String) {
        self.write(Line { text, echo: true });
    }

    fn write(&mut self, line: Line) {
        if self.lines.len() == Self::CAPACITY {
            self.lines.pop_front();
            self.first += 1;
        }
        self.lines.push_back(line);
    }

    /// Total number of lines ever written.
    pub(crate) fn total(&self) -> u64 {
        self.first + self.lines.len() as u64
    }

    /// Lines with sequence number `>= since`, oldest first. Lines that have
    /// already scrolled out of the buffer are skipped.
    pub(crate) fn since(&self, since: u64) -> impl Iterator<Item = &str> {
        let skip = since.saturating_sub(self.first) as usize;
        self.lines.iter().skip(skip).map(|line| line.text.as_str())
    }

    /// The last sentence the program said since, as for what it refused:
    /// never the echo of an answer, which may be a sentence too — a note on
    /// a sheet is (#597).
    pub(crate) fn said_since(&self, since: u64) -> Option<&str> {
        let skip = since.saturating_sub(self.first) as usize;
        self.lines
            .iter()
            .skip(skip)
            .rev()
            .find(|line| !line.echo && line.text.ends_with('.'))
            .map(|line| line.text.as_str())
    }
}

/// Why something was refused, as the log says it: the error's words as a
/// sentence. For the error a command hands on as text; one it logs at once
/// goes through `CommandContext::refuse`, which says it the same way (#623).
pub(crate) fn refusal(error: impl std::fmt::Display) -> String {
    sentence(&error.to_string())
}

/// `text` as a sentence of the log: a capital first, a period last. A
/// command's refusal must be one, for that is how the intent run tells its
/// reason from the rest of what it says (#369); a
/// `TransactionError`'s `Display` begins small and ends bare.
fn sentence(text: &str) -> String {
    let text = text.trim_end();
    let mut chars = text.chars();
    let mut out: String = chars
        .next()
        .map(char::to_uppercase)
        .into_iter()
        .flatten()
        .collect();
    out.extend(chars);
    if !out.is_empty() && !out.ends_with('.') {
        out.push('.');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_is_made_a_sentence_once() {
        let drawing = cad_document::Drawing::new();
        let taken = cad_document::TransactionError::DuplicateLayerName(drawing.current_layer());
        assert_eq!(
            sentence(&taken.to_string()),
            "Layer 0 already has that name."
        );
        // What is already a sentence is left as it is.
        assert_eq!(
            sentence("A layer name cannot contain \"*\"."),
            "A layer name cannot contain \"*\"."
        );
        assert_eq!(sentence("élan "), "Élan.");
        assert_eq!(sentence(""), "");
    }

    fn collect(log: &CommandLog, since: u64) -> Vec<&str> {
        log.since(since).collect()
    }

    #[test]
    fn lines_are_returned_from_a_sequence_number() {
        let mut log = CommandLog::new();
        for line in ["a", "b", "c"] {
            log.push(line.to_owned());
        }
        assert_eq!(log.total(), 3);
        assert_eq!(collect(&log, 0), vec!["a", "b", "c"]);
        assert_eq!(collect(&log, 2), vec!["c"]);
        assert_eq!(collect(&log, 3), Vec::<&str>::new());
        assert_eq!(collect(&log, 99), Vec::<&str>::new());
    }

    #[test]
    fn what_was_said_is_not_what_was_answered() {
        let mut log = CommandLog::new();
        log.push("There is no such layer.".to_owned());
        log.echo("Enter a note: All welds are 5 mm.".to_owned());
        log.push("<Snap on>".to_owned());
        assert_eq!(log.said_since(0), Some("There is no such layer."));
        assert_eq!(log.said_since(1), None);
        assert_eq!(collect(&log, 1).len(), 2);
    }

    #[test]
    fn the_oldest_lines_scroll_out_but_numbering_continues() {
        let mut log = CommandLog::new();
        for n in 0..CommandLog::CAPACITY + 10 {
            log.push(n.to_string());
        }
        assert_eq!(log.total(), (CommandLog::CAPACITY + 10) as u64);
        // Asking from before the retained window yields the whole window.
        assert_eq!(log.since(0).count(), CommandLog::CAPACITY);
        assert_eq!(log.since(0).next(), Some("10"));
        assert_eq!(
            collect(&log, log.total() - 1),
            vec![(CommandLog::CAPACITY + 9).to_string()]
        );
    }
}
