//! Run a playtest for an agent through the editor's own build, run and evaluation path.

use std::path::Path;

use anyhow::{Context as _, Result};
use serde_json::{Value, json};
use steelgum::project::{ProjectManifest, resolve_project_path};

use super::playtests::history;
use super::{JobControl, Program, Runner};

/// Build the project's runner, run one route, and save the result to the editor's history.
///
/// The result appears under **Build Game → Playtests → History** for that route.
pub(crate) fn run_playtest(
    worktree: &Path,
    state: &Path,
    route: &Path,
    release: bool,
) -> Result<Value> {
    let manifest =
        ProjectManifest::discover(worktree)?.context("The project's steelgum.json is missing")?;
    let runner = manifest
        .runner
        .context("This project does not declare a Cargo runner, so it has no playtests")?;
    let runner = Runner {
        program: Program::Cargo {
            manifest: resolve_project_path(worktree, &runner.manifest)?,
            binary: runner.binary,
            checkout_toolchain: false,
        },
        worktree: worktree.to_owned(),
        scene: None,
    };
    let control = JobControl::default();
    let outcome = runner
        .execute_playtest(route.to_owned(), release, &control)
        .with_context(|| format!("Playtest {} could not run", route.display()))?
        .context("The playtest was cancelled")?;
    let result = &outcome.result;
    let finished_at = chrono::Utc::now().timestamp_millis();
    let saved = history::write_run(
        &history::directory(state, worktree, route),
        result,
        finished_at,
        &Err("Agent playtests run without a viewport capture".to_owned()),
    );
    let result_json = serde_json::to_value(result)?;
    Ok(json!({
        "passed": result_json["passed"],
        "result": result_json,
        "log": control.output(),
        "history": match saved {
            Ok(path) => json!({"saved": path}),
            Err(error) => json!({"error": format!("{error:#}")}),
        },
    }))
}
