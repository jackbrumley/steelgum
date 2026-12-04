//! Read the output of a Cargo step: the readable log, the error lines and
//! where the first error is.
//!
//! Clippy and the tests run with `--message-format=json`, so compiler
//! diagnostics arrive as JSON with exact spans. Test failures and
//! `cargo fmt --check` differences arrive as text in their standard formats.

use std::path::Path;

use serde::Deserialize;

/// Error entries kept for one step. Later ones are counted, not kept.
const ERROR_LIMIT: usize = 20;

/// What a step's output says went wrong.
#[derive(Debug, Default, PartialEq)]
pub struct Findings {
    /// The first error's `file:line`, relative to the game when it is inside it.
    pub location: Option<String>,
    /// Error lines and rendered compiler errors, in output order.
    pub errors: Vec<String>,
    /// Errors beyond [`ERROR_LIMIT`].
    pub omitted: usize,
}

/// One output line, read.
#[derive(Debug, Default, PartialEq)]
pub struct Line {
    /// The text a person reads in the full log. JSON build records that are
    /// not diagnostics have none.
    pub log: Option<String>,
    /// The text to report as an error.
    pub error: Option<String>,
}

/// Reads one step's output line by line, from either stream.
pub struct OutputReader<'a> {
    game: &'a Path,
    findings: Findings,
    /// The line after a panic header holds the panic message.
    panic_message_next: bool,
}

#[derive(Deserialize)]
struct CargoMessage {
    reason: String,
    message: Option<Diagnostic>,
}

#[derive(Deserialize)]
struct Diagnostic {
    level: String,
    rendered: Option<String>,
    message: String,
    #[serde(default)]
    spans: Vec<Span>,
}

#[derive(Deserialize)]
struct Span {
    file_name: String,
    line_start: u64,
    is_primary: bool,
}

impl<'a> OutputReader<'a> {
    pub fn new(game: &'a Path) -> Self {
        Self {
            game,
            findings: Findings::default(),
            panic_message_next: false,
        }
    }

    pub fn finish(self) -> Findings {
        self.findings
    }

    /// Read one line of output and record any error it holds.
    pub fn read(&mut self, line: &str) -> Line {
        let read = if line.starts_with("{\"reason\":") {
            match serde_json::from_str::<CargoMessage>(line) {
                Ok(message) => self.json(message),
                Err(_) => self.text(line),
            }
        } else {
            self.text(line)
        };
        if let Some(error) = &read.error {
            if self.findings.errors.len() < ERROR_LIMIT {
                self.findings.errors.push(error.clone());
            } else {
                self.findings.omitted += 1;
            }
        }
        read
    }

    fn json(&mut self, message: CargoMessage) -> Line {
        let Some(diagnostic) = message
            .message
            .filter(|_| message.reason == "compiler-message")
        else {
            return Line::default();
        };
        let text = diagnostic
            .rendered
            .map(|rendered| rendered.trim_end().to_owned())
            .unwrap_or(diagnostic.message);
        let error = diagnostic.level.starts_with("error");
        // The rendered `--> file:line:column` is the place a person reads, and
        // the span list does not always put that span first.
        let shown = text
            .lines()
            .find_map(|line| line.trim_start().strip_prefix("--> "));
        if error && let Some(place) = shown {
            self.locate_text(place);
        } else if error && let Some(span) = diagnostic.spans.iter().find(|span| span.is_primary) {
            self.locate(&span.file_name, span.line_start);
        }
        Line {
            error: error.then(|| text.clone()),
            log: Some(text),
        }
    }

    fn text(&mut self, line: &str) -> Line {
        let log = Some(line.to_owned());
        let trimmed = line.trim_start();
        if std::mem::take(&mut self.panic_message_next) && !trimmed.is_empty() {
            return error_line(line);
        }
        if let Some(place) = panic_location(trimmed) {
            self.panic_message_next = true;
            self.locate_text(place);
            return error_line(line);
        }
        if let Some(place) = diff_location(trimmed) {
            self.locate_text(&place);
            return error_line(line);
        }
        let failed_test = trimmed.starts_with("test ") && trimmed.ends_with("... FAILED");
        if trimmed.starts_with("error") || trimmed.starts_with("test result: FAILED") || failed_test
        {
            return error_line(line);
        }
        Line { log, error: None }
    }

    /// Record `file:line[:column]` text as the first location if none is set.
    fn locate_text(&mut self, place: &str) {
        let mut parts = place.rsplitn(3, ':');
        let (last, middle, first) = (parts.next(), parts.next(), parts.next());
        let parsed = match (first, middle, last) {
            (Some(file), Some(line), Some(_column)) => line.parse().ok().map(|line| (file, line)),
            (None, Some(file), Some(line)) => line.parse().ok().map(|line| (file, line)),
            _ => None,
        };
        if let Some((file, line)) = parsed {
            self.locate(file, line);
        }
    }

    fn locate(&mut self, file: &str, line: u64) {
        if self.findings.location.is_none() {
            let path = Path::new(file);
            let shown = path.strip_prefix(self.game).unwrap_or(path);
            self.findings.location = Some(format!("{}:{line}", shown.display()));
        }
    }
}

fn error_line(line: &str) -> Line {
    Line {
        log: Some(line.to_owned()),
        error: Some(line.to_owned()),
    }
}

/// `thread 'name' (id) panicked at src/lib.rs:10:5:`, the same without the
/// thread ID, or the older `thread 'name' panicked at 'message', src/lib.rs:10:5`.
fn panic_location(line: &str) -> Option<&str> {
    if !line.starts_with("thread '") {
        return None;
    }
    let (_, rest) = line.split_once(" panicked at ")?;
    if rest.starts_with('\'') {
        return rest.rsplit_once(", ").map(|(_, place)| place);
    }
    Some(rest.strip_suffix(':').unwrap_or(rest))
}

/// `Diff in /game/src/main.rs:12:`, or the older `Diff in /game/src/main.rs at line 12:`.
fn diff_location(line: &str) -> Option<String> {
    let rest = line.strip_prefix("Diff in ")?.strip_suffix(':')?;
    Some(match rest.rsplit_once(" at line ") {
        Some((file, line)) => format!("{file}:{line}"),
        None => rest.to_owned(),
    })
    .filter(|_| !rest.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(lines: &[&str]) -> Findings {
        let mut reader = OutputReader::new(Path::new("/game"));
        for line in lines {
            reader.read(line);
        }
        reader.finish()
    }

    #[test]
    fn locates_the_first_compiler_error_from_json() {
        let warning = r#"{"reason":"compiler-message","message":{"level":"warning","message":"unused","rendered":"warning: unused\n","spans":[{"file_name":"src/a.rs","line_start":2,"is_primary":true}]}}"#;
        let error = r#"{"reason":"compiler-message","message":{"level":"error","message":"bad","rendered":"error: bad\n --> src/b.rs:7:1\n","spans":[{"file_name":"/game/src/b.rs","line_start":7,"is_primary":true}]}}"#;
        let artifact = r#"{"reason":"compiler-artifact","target":{}}"#;
        let mut reader = OutputReader::new(Path::new("/game"));
        assert_eq!(reader.read(artifact), Line::default());
        assert_eq!(reader.read(warning).error, None);
        assert_eq!(
            reader.read(error).log.as_deref(),
            Some("error: bad\n --> src/b.rs:7:1")
        );
        reader.read("error: could not compile `game` (lib) due to 1 previous error");
        let findings = reader.finish();
        assert_eq!(findings.location.as_deref(), Some("src/b.rs:7"));
        assert_eq!(findings.errors.len(), 2);
    }

    #[test]
    fn locates_a_test_panic_and_keeps_its_message() {
        let findings = read(&[
            "running 2 tests",
            "test fine ... ok",
            "test broken ... FAILED",
            "---- broken stdout ----",
            "thread 'broken' panicked at tests/rooms.rs:41:9:",
            "assertion failed: open",
            "note: run with `RUST_BACKTRACE=1`",
            "test result: FAILED. 1 passed; 1 failed",
        ]);
        assert_eq!(findings.location.as_deref(), Some("tests/rooms.rs:41"));
        assert_eq!(
            findings.errors,
            [
                "test broken ... FAILED",
                "thread 'broken' panicked at tests/rooms.rs:41:9:",
                "assertion failed: open",
                "test result: FAILED. 1 passed; 1 failed",
            ]
        );
        let old = read(&["thread 'main' panicked at 'boom', src/lib.rs:3:5"]);
        assert_eq!(old.location.as_deref(), Some("src/lib.rs:3"));
        let with_id = read(&["thread 'tests::x' (4021) panicked at src/lib.rs:8:9:"]);
        assert_eq!(with_id.location.as_deref(), Some("src/lib.rs:8"));
    }

    #[test]
    fn locates_a_format_difference() {
        let findings = read(&[
            "Diff in /game/src/main.rs:12:",
            " fn main() {",
            "-  x",
            "+ x",
        ]);
        assert_eq!(findings.location.as_deref(), Some("src/main.rs:12"));
        assert_eq!(findings.errors, ["Diff in /game/src/main.rs:12:"]);
        let old = read(&["Diff in /game/src/lib.rs at line 4:"]);
        assert_eq!(old.location.as_deref(), Some("src/lib.rs:4"));
    }

    #[test]
    fn counts_errors_past_the_limit() {
        let lines = vec!["error: x"; ERROR_LIMIT + 3];
        let findings = read(&lines);
        assert_eq!(findings.errors.len(), ERROR_LIMIT);
        assert_eq!(findings.omitted, 3);
    }
}
