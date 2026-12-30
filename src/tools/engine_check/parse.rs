//! Pure parsing of the engine's captured output into [`Message`] rows.
//!
//! `UZDoom` with `-norun -errorlog` prints three shapes the parser
//! knows (the errorlog file itself may never be created, so the
//! captured output is what gets read):
//!
//! - the inline error
//!   `badmap.wad:ZSCRIPT, line 2: '@property@Nosuch' is an unknown actor property`;
//! - `Script error, "bad.wad:ZSCRIPT" line 2:` — or `Script warning,` —
//!   with the message on the next line(s);
//! - the summary `1 errors, 0 warnings while compiling bad.wad:ZSCRIPT`,
//!   which carries no message of its own and is dropped.
//!
//! The file prefix is stripped — `project.wad:ZSCRIPT` gives lump
//! `ZSCRIPT`, and a `PK3` source keeps its inner path — and duplicate
//! messages are merged.

use alloc::collections::BTreeSet;
use alloc::string::String;
use alloc::vec::Vec;

use serde::Serialize;

/// The severity word the inline and `Script error` forms report.
pub(super) const SEVERITY_ERROR: &str = "error";

/// The severity word the `Script warning` form reports.
pub(super) const SEVERITY_WARNING: &str = "warning";

/// The `file:lump, line N: text` separator before the line number.
const INLINE_LINE_MARK: &str = ", line ";

/// The `line N: text` separator between the number and the text.
const TEXT_MARK: &str = ": ";

/// The `Script error, ` prefix of the error form.
const SCRIPT_ERROR_MARK: &str = "Script error, ";

/// The `Script warning, ` prefix of the warning form.
const SCRIPT_WARNING_MARK: &str = "Script warning, ";

/// The quote wrapping the `file:lump` prefix in the script forms.
const QUOTE: &str = "\"";

/// The ` line ` separator between the quoted prefix and the number.
const LINE_MARK: &str = " line ";

/// The colon closing the script form's header.
const COLON: &str = ":";

/// The mark every `N errors, M warnings while compiling ...` summary
/// carries.
const SUMMARY_MARK: &str = " while compiling ";

/// The head endings a summary line carries before [`SUMMARY_MARK`].
const SUMMARY_HEADS: [&str; 4] = [" error", " errors", " warning", " warnings"];

/// One parsed engine message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct Message {
    /// `"error"` or `"warning"`.
    pub severity: &'static str,
    /// The lump the message names, the file prefix stripped:
    /// `project.wad:ZSCRIPT` gives `ZSCRIPT`; a `PK3` source keeps its
    /// inner path. `None` when the line names no lump.
    pub lump: Option<String>,
    /// The line the message points at, when the form carries one.
    pub line: Option<u32>,
    /// The message text: the inline text, or the `Script error`
    /// continuation lines joined with newlines.
    #[expect(
        clippy::struct_field_names,
        reason = "the ticket fixes the parsed-message wire field name to `message`"
    )]
    pub message: String,
}

/// A `Script error`/`Script warning` header waiting for its continuation
/// lines: the header's message skeleton and the lines seen so far.
struct Pending {
    /// The header's message skeleton: severity, lump and line, with an
    /// empty message the continuation lines fill.
    head: Message,
    /// The continuation lines, in order.
    body: Vec<String>,
}

/// What one line started: a finished inline error, or a `Script
/// error`/`Script warning` header waiting for its continuation lines.
enum Start {
    /// The inline `file:lump, line N: text` error, finished.
    Inline(Message),
    /// The `Script error`/`Script warning` header, waiting.
    Script(Pending),
}

/// The line-by-line parser state: the messages finished so far and the
/// `Script error` message being accumulated, if any.
#[derive(Default)]
struct Parser {
    /// The finished messages, in first-seen order.
    messages: Vec<Message>,
    /// The pending `Script error`/`Script warning` message.
    pending: Option<Pending>,
}

/// Parses `output` into its message rows: every documented form, the
/// summary lines dropped and the duplicates merged.
#[must_use]
pub(super) fn parse_messages(output: &str) -> Vec<Message> {
    let mut parser = Parser::default();
    for line in output.lines() {
        parser.feed(line.trim_end());
    }
    parser.finish()
}

impl Parser {
    /// Feeds one trimmed line: a summary or a new message start ends the
    /// pending message; a blank line ends it too; any other line extends
    /// it, and noise with nothing pending is skipped.
    fn feed(&mut self, line: &str) {
        if is_summary(line) {
            self.flush();
            return;
        }
        if let Some(start) = message_start(line) {
            self.flush();
            self.open(start);
            return;
        }
        if line.is_empty() {
            self.flush();
            return;
        }
        if let Some(pending) = self.pending.as_mut() {
            pending.body.push(line.to_owned());
        }
    }

    /// Adopts one message start: an inline message stands finished, a
    /// script header waits for its continuation lines.
    fn open(&mut self, start: Start) {
        match start {
            Start::Inline(message) => self.messages.push(message),
            Start::Script(pending) => self.pending = Some(pending),
        }
    }

    /// Finishes the pending message, joining its continuation lines with
    /// newlines; nothing pending leaves nothing to do.
    fn flush(&mut self) {
        let Some(Pending { mut head, body }) = self.pending.take() else {
            return;
        };
        if !body.is_empty() {
            head.message = body.join("\n");
        }
        self.messages.push(head);
    }

    /// The finished messages: the pending one closed, duplicates merged,
    /// in first-seen order.
    fn finish(mut self) -> Vec<Message> {
        self.flush();
        dedupe(self.messages)
    }
}

/// The message start `line` carries, `None` for any other line.
fn message_start(line: &str) -> Option<Start> {
    if let Some(message) = inline_message(line) {
        return Some(Start::Inline(message));
    }
    script_header(line).map(Start::Script)
}

/// The inline error `file:lump, line N: text`, if `line` is one. The
/// inline form is always an error.
fn inline_message(line: &str) -> Option<Message> {
    let (prefix, rest) = line.split_once(INLINE_LINE_MARK)?;
    let (number, text) = rest.split_once(TEXT_MARK)?;
    let line_no = number.trim().parse().ok()?;
    Some(Message {
        severity: SEVERITY_ERROR,
        lump: lump_of(prefix),
        line: Some(line_no),
        message: text.to_owned(),
    })
}

/// The `Script error`/`Script warning` header
/// `Script error, "file:lump" line N:`, if `line` is one.
fn script_header(line: &str) -> Option<Pending> {
    let (severity, quoted) = script_severity(line)?;
    let unquoted = quoted.strip_prefix(QUOTE)?;
    let (prefix, after_prefix) = unquoted.split_once(QUOTE)?;
    let after_line = after_prefix.strip_prefix(LINE_MARK)?;
    let (number, _) = after_line.split_once(COLON)?;
    let line_no = number.trim().parse().ok()?;
    Some(Pending {
        head: Message {
            severity,
            lump: lump_of(prefix),
            line: Some(line_no),
            message: String::new(),
        },
        body: Vec::new(),
    })
}

/// The severity word and the line's rest, if it opens with
/// `Script error, ` or `Script warning, `.
fn script_severity(line: &str) -> Option<(&'static str, &str)> {
    if let Some(rest) = line.strip_prefix(SCRIPT_ERROR_MARK) {
        return Some((SEVERITY_ERROR, rest));
    }
    let rest = line.strip_prefix(SCRIPT_WARNING_MARK)?;
    Some((SEVERITY_WARNING, rest))
}

/// The lump a `file:lump` prefix names: everything after the first `:`,
/// so a `PK3` source keeps its inner path. `None` when the prefix names
/// no lump.
fn lump_of(prefix: &str) -> Option<String> {
    let (_, rest) = prefix.split_once(':')?;
    let trimmed = rest.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// Whether `line` is the `N errors, M warnings while compiling ...`
/// summary, which carries no message of its own.
fn is_summary(line: &str) -> bool {
    let Some((head, _tail)) = line.split_once(SUMMARY_MARK) else {
        return false;
    };
    SUMMARY_HEADS.iter().any(|word| head.ends_with(word))
}

/// The messages with the duplicates merged: one row per distinct
/// (severity, lump, line, message), in first-seen order.
fn dedupe(messages: Vec<Message>) -> Vec<Message> {
    let mut seen = BTreeSet::new();
    let mut kept = Vec::with_capacity(messages.len());
    for message in messages {
        let key = (
            message.severity.to_owned(),
            message.lump.clone(),
            message.line,
            message.message.clone(),
        );
        if seen.insert(key) {
            kept.push(message);
        }
    }
    kept
}
