//! The client side of the live transport: find the newest open window,
//! send it one request and wait for its answer, judged by its progress.

use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, ensure};
use serde_json::Value;

use super::{
    ENDPOINT, Endpoint, MAX_REQUEST_BYTES, MAX_RESPONSE_BYTES, POLL_INTERVAL, REQUEST,
    REQUEST_PREFIX, RESPONSE, Request, Response, SESSION_PREFIX, private_directory, read_json,
    write_json,
};

const NOT_RUNNING: &str = "Open a Steelgum window before using the live tools.";

/// Ask the newest open window in the person's Steelgum state directory.
pub(crate) fn query_live(request: &Request) -> Result<Value> {
    let state = crate::user_dirs::state().context("No Steelgum state directory is available")?;
    query_at(&state, request)
}

pub(crate) fn query_at(state: &Path, request: &Request) -> Result<Value> {
    query_window_at(state, request)?.context(NOT_RUNNING)
}

/// Ask the newest open window, or return `None` when no Steelgum window is running.
pub(crate) fn query_window_at(state: &Path, request: &Request) -> Result<Option<Value>> {
    let Some(directory) = open_window(state)? else {
        return Ok(None);
    };
    let folder = private_directory(&directory, REQUEST_PREFIX).context(NOT_RUNNING)?;
    write_json(&folder.path().join(REQUEST), request)?;
    let mut wait = Wait::Queued {
        since: Instant::now(),
    };
    loop {
        let path = folder.path().join(RESPONSE);
        match read_json::<Response>(&path, MAX_RESPONSE_BYTES) {
            Ok(response) => return response.result.map(Some).map_err(anyhow::Error::msg),
            Err(error)
                if error
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|error| error.kind() == std::io::ErrorKind::NotFound) => {}
            Err(error) => return Err(error),
        }
        ensure!(
            directory.is_dir(),
            "The Steelgum window closed before responding."
        );
        wait = wait.advance(folder.path())?;
        thread::sleep(POLL_INTERVAL);
    }
}

/// How long an open window may leave a request untaken. The window takes
/// requests every [`EDITOR_POLL_INTERVAL`], so this many seconds without a
/// pickup means its event loop is stalled, not merely slow on a loaded machine.
const PICKUP_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a window that took a request may work on it before the client
/// stops waiting. Only a frozen window reaches it: a capture waits a few
/// seconds for the viewport to settle, and an edit writes one scene file.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(120);

/// Where a sent request is, judged by the window's own progress: the window
/// renames `request.json` to `processing.json` when it takes the request.
#[derive(Clone, Copy, Debug)]
enum Wait {
    Queued { since: Instant },
    Processing { since: Instant },
}

impl Wait {
    /// Move to `Processing` once the window takes the request, and fail with
    /// the stalled step when a deadline passes.
    fn advance(self, request: &Path) -> Result<Self> {
        match self {
            // The window took the request; the answer clock starts now.
            Self::Queued { .. } if !request.join(REQUEST).exists() => Ok(Self::Processing {
                since: Instant::now(),
            }),
            Self::Queued { since } => {
                ensure!(
                    since.elapsed() < PICKUP_TIMEOUT,
                    "The Steelgum window did not take the request within {} seconds. Its window may be frozen: check it, or close and reopen it.",
                    PICKUP_TIMEOUT.as_secs()
                );
                Ok(self)
            }
            Self::Processing { since } => {
                ensure!(
                    since.elapsed() < ANSWER_TIMEOUT,
                    "The Steelgum window took the request but did not answer within {} seconds. Its window may be frozen: check it, or close and reopen it.",
                    ANSWER_TIMEOUT.as_secs()
                );
                Ok(self)
            }
        }
    }
}

/// Locate the newest window's request folder. A closed window leaves a stale endpoint.
fn open_window(state: &Path) -> Result<Option<PathBuf>> {
    let missing = |error: &anyhow::Error| {
        error
            .downcast_ref::<std::io::Error>()
            .is_some_and(|error| error.kind() == std::io::ErrorKind::NotFound)
    };
    let Ok(state) = state.canonicalize() else {
        return Ok(None);
    };
    let endpoint: Endpoint = match read_json(&state.join(ENDPOINT), MAX_REQUEST_BYTES) {
        Ok(endpoint) => endpoint,
        Err(error) if missing(&error) => return Ok(None),
        Err(error) => return Err(error.context("Could not read the Steelgum window address")),
    };
    let Ok(directory) = endpoint.directory.canonicalize() else {
        return Ok(None);
    };
    let temporary = std::env::temp_dir().canonicalize()?;
    ensure!(
        directory.parent() == Some(temporary.as_path())
            && directory
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with(SESSION_PREFIX)),
        "Invalid Steelgum live editor address."
    );
    Ok(Some(directory))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::json;

    use super::*;
    use crate::live_bridge::{PROCESSING, Query, Session, take_requests};

    /// A status request with no project expectation.
    fn status() -> Request {
        Request {
            query: Query::Status,
            expected_project: None,
        }
    }

    #[test]
    fn client_reads_a_reply_from_the_active_session() -> Result<()> {
        let state = tempfile::tempdir()?;
        let editor = Session::start(state.path())?;
        thread::scope(|scope| -> Result<()> {
            let client = scope.spawn(|| query_at(state.path(), &status()));
            // Answer once the request arrives. A client that gives up first
            // ends with its own error, which the join below reports.
            while !client.is_finished() {
                if let Some(request) = take_requests(editor.path())?.pop() {
                    assert!(matches!(request.request.query, Query::Status));
                    request.respond(Ok(json!({"project": "Groundsector"})))?;
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(client.join().unwrap()?, json!({"project": "Groundsector"}));
            Ok(())
        })
    }

    /// A moment `elapsed` ago, for driving a wait past its deadline.
    fn ago(elapsed: Duration) -> Instant {
        Instant::now()
            .checked_sub(elapsed)
            .expect("the clock reaches back past the deadline")
    }

    #[test]
    fn a_wait_starts_the_answer_clock_when_the_window_takes_the_request() -> Result<()> {
        let request = tempfile::tempdir()?;
        fs::write(request.path().join(REQUEST), "{}")?;
        let queued = Wait::Queued {
            since: ago(PICKUP_TIMEOUT - Duration::from_secs(1)),
        };
        assert!(matches!(
            queued.advance(request.path())?,
            Wait::Queued { .. }
        ));

        fs::rename(
            request.path().join(REQUEST),
            request.path().join(PROCESSING),
        )?;
        let Wait::Processing { since } = queued.advance(request.path())? else {
            panic!("a taken request is processing");
        };
        assert!(since.elapsed() < PICKUP_TIMEOUT);
        Ok(())
    }

    #[test]
    fn a_stalled_wait_names_the_step_that_stalled() -> Result<()> {
        let request = tempfile::tempdir()?;
        fs::write(request.path().join(REQUEST), "{}")?;
        let untaken = Wait::Queued {
            since: ago(PICKUP_TIMEOUT),
        };
        let problem = untaken.advance(request.path()).unwrap_err().to_string();
        assert!(problem.contains("did not take the request"), "{problem}");

        let unanswered = Wait::Processing {
            since: ago(ANSWER_TIMEOUT),
        };
        let problem = unanswered.advance(request.path()).unwrap_err().to_string();
        assert!(
            problem.contains("took the request but did not answer"),
            "{problem}"
        );
        Ok(())
    }

    #[test]
    fn an_ended_session_is_reported_as_closed() -> Result<()> {
        let state = tempfile::tempdir()?;
        drop(Session::start(state.path())?);
        let error = query_at(state.path(), &status()).unwrap_err();
        assert!(error.to_string().contains("Open a Steelgum window"));
        Ok(())
    }
}
