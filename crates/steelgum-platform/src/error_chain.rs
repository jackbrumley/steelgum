//! The one way Steelgum shows an error to a person or an agent.
//!
//! An error's `Display` describes its own level only, and its cause is
//! reached through `source()` (hygiene's `error-source-repeated` rule checks
//! this). [`ErrorChain`] prints the whole chain once, so CLI output, MCP
//! results, editor status lines and logs lose no cause and repeat none.

use std::error::Error;
use std::fmt;

/// Displays an error followed by each of its causes, joined by `": "`.
///
/// `format!("{}", ErrorChain(&error))` turns a read error into
/// `could not read scene.json: No such file or directory (os error 2)`.
#[derive(Clone, Copy)]
pub struct ErrorChain<'a>(pub &'a (dyn Error + 'static));

impl fmt::Display for ErrorChain<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)?;
        let mut cause = self.0.source();
        while let Some(error) = cause {
            write!(formatter, ": {error}")?;
            cause = error.source();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::ErrorChain;
    use std::io;

    #[derive(Debug, thiserror::Error)]
    enum Outer {
        #[error("could not read {path}")]
        Read {
            path: &'static str,
            source: io::Error,
        },
        #[error("could not load the project")]
        Project(#[source] Inner),
    }

    #[derive(Debug, thiserror::Error)]
    #[error("invalid scene")]
    struct Inner(#[source] io::Error);

    #[test]
    fn prints_each_level_once() {
        let error = Outer::Read {
            path: "scene.json",
            source: io::Error::new(io::ErrorKind::NotFound, "missing"),
        };
        assert_eq!(
            ErrorChain(&error).to_string(),
            "could not read scene.json: missing"
        );
    }

    #[test]
    fn walks_nested_sources() {
        let error = Outer::Project(Inner(io::Error::other("bad bytes")));
        assert_eq!(
            ErrorChain(&error).to_string(),
            "could not load the project: invalid scene: bad bytes"
        );
    }

    #[test]
    fn an_error_without_a_source_prints_alone() {
        let error = io::Error::other("stopped");
        assert_eq!(ErrorChain(&error).to_string(), "stopped");
    }
}
