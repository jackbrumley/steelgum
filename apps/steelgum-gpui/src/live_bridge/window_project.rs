//! Keeps the live window tools on the MCP session's project.
//!
//! A session's project can differ from the project the open window shows,
//! for example after `steelgum_server` switched the session to a game
//! worktree while the window still shows the main checkout. Then a live
//! tool would read, capture or change the wrong project.
//!
//! The MCP worker attaches its project root to every live query with
//! [`request`]. The window checks it with [`refusal`] in the same step that
//! handles the query, so the project cannot change between the check and the
//! query. Tools that act on the window's project refuse with both folders
//! named. `steelgum_status` and `steelgum_list_commands` still answer and
//! report the mismatch through [`annotate`], and `project.open` with the
//! expected folder still runs, so an agent can open its own project there.
//! A scene batch is not refused: the window applies it only to the scene it
//! shows from the batch's own folder, and otherwise the worker writes the
//! session's file itself.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::{Query, Request};
use crate::editor::OPEN_PROJECT_COMMAND;

/// The live request for `query` from a session acting on `session`, or on
/// any project when the session has none.
pub(super) fn request(session: Option<&Path>, query: Query) -> Request {
    Request {
        query,
        expected_project: session.map(Path::to_owned),
    }
}

/// What the open window shows.
#[derive(Debug, PartialEq)]
pub(crate) enum ShownProject {
    /// No project is open, so there is nothing to confuse.
    Nothing,
    /// A project from a folder.
    Folder(PathBuf),
    /// The built-in example, which has no folder.
    Example,
}

impl ShownProject {
    /// A project from `root`, canonical so it compares with the expected
    /// root.
    pub(crate) fn folder(root: &Path) -> Self {
        match root.canonicalize() {
            Ok(canonical) => Self::Folder(canonical),
            // A folder that no longer exists cannot be the expected project,
            // so its path as given is enough to name it.
            Err(_) => Self::Folder(root.to_owned()),
        }
    }
}

/// Why the window must refuse `request`, or `None` when it may handle it.
pub(crate) fn refusal(request: &Request, shown: &ShownProject) -> Option<String> {
    let expected = request.expected_project.as_deref()?;
    match &request.query {
        Query::Status | Query::ListCommands | Query::EditScene { .. } => None,
        Query::RunCommand { id, arguments }
            if id == OPEN_PROJECT_COMMAND && opens(arguments.get("path"), expected) =>
        {
            None
        }
        _ => mismatch(expected, shown),
    }
}

/// Add the expected project and any mismatch to a status or command list,
/// which answer even when the window shows another project.
pub(crate) fn annotate(mut reply: Value, request: &Request, shown: &ShownProject) -> Value {
    if let (Some(expected), Some(object)) =
        (request.expected_project.as_deref(), reply.as_object_mut())
    {
        object.insert("session_project".to_owned(), json!(expected));
        object.insert(
            "project_mismatch".to_owned(),
            json!(mismatch(expected, shown)),
        );
    }
    reply
}

/// Why the window's project is not the expected one, or `None` when it is.
fn mismatch(expected: &Path, shown: &ShownProject) -> Option<String> {
    let window = match shown {
        ShownProject::Nothing => return None,
        ShownProject::Folder(folder) if folder == expected => return None,
        ShownProject::Folder(folder) => folder.display().to_string(),
        ShownProject::Example => "the built-in example".to_owned(),
    };
    Some(format!(
        "The open Steelgum window shows {window}, but this MCP session's project is {expected}, so this live tool would act on the wrong project. Open {expected} in the window (steelgum_run_command {OPEN_PROJECT_COMMAND} with that path), or point the session at the window's project with steelgum_server's project argument, then retry.",
        expected = expected.display()
    ))
}

/// Whether a `project.open` path names the expected project folder.
fn opens(path: Option<&Value>, expected: &Path) -> bool {
    path.and_then(Value::as_str)
        .and_then(|path| Path::new(path).canonicalize().ok())
        .is_some_and(|path| path == expected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Map;

    fn folders() -> anyhow::Result<(tempfile::TempDir, PathBuf, PathBuf)> {
        let folder = tempfile::tempdir()?;
        let main = folder.path().join("game");
        let branch = folder.path().join("game-branch");
        std::fs::create_dir_all(&main)?;
        std::fs::create_dir_all(&branch)?;
        Ok((folder, main.canonicalize()?, branch.canonicalize()?))
    }

    fn run(id: &str, path: &Path) -> Query {
        let mut arguments = Map::new();
        arguments.insert("path".to_owned(), json!(path));
        Query::RunCommand {
            id: id.to_owned(),
            arguments,
        }
    }

    #[test]
    fn refuses_window_tools_while_the_window_shows_another_project() -> anyhow::Result<()> {
        let (_folder, main, branch) = folders()?;
        let shown = ShownProject::folder(&main);
        for query in [
            Query::ListObjects,
            Query::Capture {
                object_id: None,
                revision: None,
            },
            Query::CaptureWindow { panel: None },
            run("object.select", &branch),
            run(OPEN_PROJECT_COMMAND, &main),
        ] {
            let text = refusal(&request(Some(&branch), query), &shown).unwrap_or_default();
            assert!(
                text.contains(&main.display().to_string())
                    && text.contains(&branch.display().to_string())
                    && text.contains("wrong project"),
                "{text}"
            );
        }
        let example = refusal(
            &request(Some(&main), Query::ListObjects),
            &ShownProject::Example,
        );
        assert!(example.is_some_and(|text| text.contains("the built-in example")));
        Ok(())
    }

    #[test]
    fn passes_the_same_project_no_expectation_and_opening_the_expected_one() -> anyhow::Result<()> {
        let (_folder, main, branch) = folders()?;
        let shown = ShownProject::folder(&main.join("."));
        let passes = |request: Request, shown: &ShownProject| refusal(&request, shown).is_none();
        assert!(passes(request(Some(&main), Query::ListObjects), &shown));
        assert!(passes(request(None, Query::ListObjects), &shown));
        assert!(passes(
            request(Some(&branch), Query::ListObjects),
            &ShownProject::Nothing
        ));
        assert!(passes(
            request(Some(&branch), run(OPEN_PROJECT_COMMAND, &branch)),
            &shown
        ));
        assert!(passes(request(Some(&branch), Query::Status), &shown));
        Ok(())
    }

    #[test]
    fn status_reports_the_mismatch_instead_of_refusing() -> anyhow::Result<()> {
        let (_folder, main, branch) = folders()?;
        let shown = ShownProject::folder(&main);
        let status = annotate(json!({}), &request(Some(&branch), Query::Status), &shown);
        assert_eq!(status["session_project"], json!(branch));
        assert!(
            status["project_mismatch"]
                .as_str()
                .is_some_and(|text| text.contains("wrong project"))
        );
        let same = annotate(json!({}), &request(Some(&main), Query::Status), &shown);
        assert_eq!(same["project_mismatch"], Value::Null);
        let anything = annotate(json!({}), &request(None, Query::Status), &shown);
        assert_eq!(anything, json!({}));
        Ok(())
    }
}
