//! Keeps the live window tools on the MCP session's project.
//!
//! A session's project can differ from the project the open window shows,
//! for example after `steelgum_server` switched the session to a game
//! worktree while the window still shows the main checkout. Then a live
//! tool would read, capture or change the wrong project. Tools that act on
//! the window's project refuse with the two folders named. `steelgum_status`
//! and `steelgum_list_commands` still answer, so an agent can see the
//! mismatch, and `project.open` with the session's folder still runs, so an
//! agent can open its own project in the window.
//!
//! Scene batches through the window are not checked here: the window applies
//! one only to the scene it shows from the same folder, and otherwise the
//! worker writes the session's file.

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use serde_json::{Value, json};

use super::Query;
use crate::editor::OPEN_PROJECT_COMMAND;

/// Send `query` to the window, refusing it when the window shows another
/// project than `session`. With no session project, every query passes.
pub(super) fn query(
    session: Option<&Path>,
    query: Query,
    invoke: &mut impl FnMut(Query) -> Result<Value>,
) -> Result<Value> {
    let Some(session) = session else {
        return invoke(query);
    };
    match query {
        Query::Status => {
            let mut reply = invoke(Query::Status)?;
            let shown = shown_project(&reply["project"]);
            annotate(&mut reply, session, &shown);
            Ok(reply)
        }
        Query::ListCommands => {
            let mut reply = invoke(Query::ListCommands)?;
            let shown = shown_project(&reply["state"]["project"]);
            annotate(&mut reply, session, &shown);
            Ok(reply)
        }
        Query::RunCommand {
            ref id,
            ref arguments,
        } if id == OPEN_PROJECT_COMMAND && opens(arguments.get("path"), session) => invoke(query),
        query => {
            let status = invoke(Query::Status)?;
            if let Some(problem) = mismatch(session, &shown_project(&status["project"])) {
                bail!(problem);
            }
            invoke(query)
        }
    }
}

/// What the open window shows.
#[derive(Debug, PartialEq)]
enum Shown {
    /// No project is open, so there is nothing to confuse.
    Nothing,
    /// A project from a folder, canonical when the folder still exists.
    Folder(PathBuf),
    /// The built-in example, which has no folder.
    Example,
}

fn shown_project(project: &Value) -> Shown {
    if project.is_null() {
        return Shown::Nothing;
    }
    match project["worktree"].as_str() {
        Some(folder) => {
            let folder = PathBuf::from(folder);
            // A folder that no longer exists cannot be the session's project,
            // so its path as the window reports it is enough to name it.
            match folder.canonicalize() {
                Ok(canonical) => Shown::Folder(canonical),
                Err(_) => Shown::Folder(folder),
            }
        }
        None => Shown::Example,
    }
}

/// Why the window's project is not the session's, or `None` when it is.
fn mismatch(session: &Path, shown: &Shown) -> Option<String> {
    let window = match shown {
        Shown::Nothing => return None,
        Shown::Folder(folder) if folder == session => return None,
        Shown::Folder(folder) => folder.display().to_string(),
        Shown::Example => "the built-in example".to_owned(),
    };
    Some(format!(
        "The open Steelgum window shows {window}, but this MCP session's project is {session}, so this live tool would act on the wrong project. Open {session} in the window (steelgum_run_command {OPEN_PROJECT_COMMAND} with that path), or point the session at the window's project with steelgum_server's project argument, then retry.",
        session = session.display()
    ))
}

fn annotate(reply: &mut Value, session: &Path, shown: &Shown) {
    if let Some(object) = reply.as_object_mut() {
        object.insert("session_project".to_owned(), json!(session));
        object.insert(
            "project_mismatch".to_owned(),
            json!(mismatch(session, shown)),
        );
    }
}

/// Whether a `project.open` path names the session's project folder.
fn opens(path: Option<&Value>, session: &Path) -> bool {
    path.and_then(Value::as_str)
        .and_then(|path| Path::new(path).canonicalize().ok())
        .is_some_and(|path| path == session)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Map;

    /// A fake window showing `project`, which answers every other query with `ok`.
    fn window(project: Value) -> impl FnMut(Query) -> Result<Value> {
        move |query: Query| {
            Ok(match &query {
                Query::Status => json!({"project": project}),
                Query::ListCommands => json!({"commands": [], "state": {"project": project}}),
                _ => json!({"ok": true}),
            })
        }
    }

    fn folder_window(worktree: &Path) -> impl FnMut(Query) -> Result<Value> + use<> {
        window(json!({"name": "Game", "worktree": worktree}))
    }

    fn folders() -> Result<(tempfile::TempDir, PathBuf, PathBuf)> {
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
    fn refuses_window_tools_while_the_window_shows_another_project() -> Result<()> {
        let (_folder, main, branch) = folders()?;
        let mut invoke = folder_window(&main);
        for refused in [
            Query::ListObjects,
            Query::Capture {
                object_id: None,
                revision: None,
            },
            Query::CaptureWindow { panel: None },
            run("object.select", &branch),
            run(OPEN_PROJECT_COMMAND, &main),
        ] {
            let text = query(Some(&branch), refused, &mut invoke)
                .unwrap_err()
                .to_string();
            assert!(
                text.contains(&main.display().to_string())
                    && text.contains(&branch.display().to_string())
                    && text.contains("wrong project"),
                "{text}"
            );
        }
        Ok(())
    }

    #[test]
    fn passes_window_tools_on_the_same_project_or_with_no_session_project() -> Result<()> {
        let (_folder, main, branch) = folders()?;
        let mut invoke = folder_window(&main.join("."));
        assert_eq!(
            query(Some(&main), Query::ListObjects, &mut invoke)?["ok"],
            true
        );
        assert_eq!(query(None, Query::ListObjects, &mut invoke)?["ok"], true);
        // The agent may open its own project in the window.
        assert_eq!(
            query(
                Some(&branch),
                run(OPEN_PROJECT_COMMAND, &branch),
                &mut invoke
            )?["ok"],
            true
        );
        let mut closed = window(Value::Null);
        assert_eq!(
            query(Some(&branch), Query::ListObjects, &mut closed)?["ok"],
            true
        );
        Ok(())
    }

    #[test]
    fn status_and_command_lists_report_the_mismatch_instead_of_refusing() -> Result<()> {
        let (_folder, main, branch) = folders()?;
        let mut invoke = folder_window(&main);
        let status = query(Some(&branch), Query::Status, &mut invoke)?;
        assert_eq!(status["session_project"], json!(branch));
        assert!(
            status["project_mismatch"]
                .as_str()
                .is_some_and(|text| text.contains("wrong project"))
        );
        let listed = query(Some(&main), Query::ListCommands, &mut invoke)?;
        assert_eq!(listed["project_mismatch"], Value::Null);
        let mut example = window(json!({"name": "Door game", "worktree": null}));
        let text = query(Some(&main), Query::ListObjects, &mut example)
            .unwrap_err()
            .to_string();
        assert!(text.contains("the built-in example"), "{text}");
        Ok(())
    }
}
