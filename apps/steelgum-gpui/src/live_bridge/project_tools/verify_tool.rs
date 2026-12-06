//! `steelgum_verify_game`: the `cargo dev verify-game` sequence through MCP.

use std::path::Path;

use anyhow::{Context as _, Result, anyhow};
use serde::Deserialize;
use serde_json::{Value, json};
use steelgum::job::JobControl;
use steelgum::verify_game::{Options, STEPS, select_steps, verify};

pub(in crate::live_bridge) const VERIFY_GAME_TOOL: &str = "steelgum_verify_game";

/// The step selection and log detail, as `--only`, `--skip` and `--verbose`.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct VerifyArgs {
    #[serde(default)]
    only: Vec<String>,
    #[serde(default)]
    skip: Vec<String>,
    #[serde(default)]
    verbose: bool,
}

/// Run the selected steps against the project, checked by the Steelgum
/// checkout this server was built from. Like `steelgum_run_playtest`, the call
/// returns when the Cargo steps finish, which can take minutes.
pub(super) fn run(root: &Path, args: VerifyArgs) -> Result<Value> {
    let steps = select_steps(&args.only, &args.skip).map_err(|error| anyhow!(error))?;
    let options = Options {
        steps,
        verbose: args.verbose,
    };
    let engine = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let verification = verify(root, &engine, &options, &JobControl::default(), |_| {})
        .with_context(|| format!("Could not verify {}", root.display()))?;
    Ok(serde_json::to_value(verification)?)
}

pub(super) fn definition() -> Value {
    let step = json!({"type": "string", "enum": STEPS});
    json!({
        "name": VERIFY_GAME_TOOL,
        "description": "Verify the game against the Steelgum checkout this server was built from, as `cargo dev verify-game` does. Steps, in order: compatibility (the steelgum_validate report), steelgum-dependency (the game's steelgum path dependencies point at that checkout, with its branch and commit), format (cargo fmt --check), clippy (cargo clippy --all-targets -- -D warnings), test (cargo test) and sounds (the sound events the game's runner declares with --describe, each of which a project sound bank must define), with --locked when the game has a Cargo.lock. Every selected step runs; each returns passed and a summary. A failed Cargo step also returns location (the first error's file:line) and errors (the error lines and compiler errors); with verbose it also returns its last output lines. Builds can take minutes.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "only": {"type": "array", "items": step, "description": "Run only these steps. Default: every step."},
                "skip": {"type": "array", "items": step, "description": "Leave these steps out."},
                "verbose": {"type": "boolean", "description": "Echo and return the full Cargo log, not only the error lines. Default false."}
            },
            "additionalProperties": false
        },
        "annotations": {"readOnlyHint": true, "idempotentHint": true, "openWorldHint": false},
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(value: Value) -> VerifyArgs {
        serde_json::from_value(value).expect("verify arguments")
    }

    #[test]
    fn runs_only_the_selected_steps_and_rejects_unknown_ones() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let root = folder.path();
        std::fs::create_dir(root.join("scenes"))?;
        std::fs::write(
            root.join("steelgum.json"),
            r#"{"kind":"steelgum.project","version":2,"uuid":"01900000-0000-7000-8000-000000000000","name":"Test","scene":"2b07fb6b-87fe-5113-a764-17fb82174732"}"#,
        )?;
        std::fs::write(
            root.join("scenes/room.json"),
            steelgum::scene_fixture::upgrade(r#"{"version":5,"objects":[]}"#, "scenes/room.json"),
        )?;
        let result = run(root, args(json!({"only": ["compatibility"]})))?;
        assert_eq!(result["passed"], true, "{result}");
        assert_eq!(result["steps"].as_array().map(Vec::len), Some(1));
        assert_eq!(
            result["skipped"],
            json!(["steelgum-dependency", "format", "clippy", "test", "sounds"])
        );
        assert_eq!(result["compatibility"]["valid"], true);
        let error = run(root, args(json!({"skip": ["lint"]}))).unwrap_err();
        assert!(
            error.to_string().contains("unknown step \"lint\""),
            "{error}"
        );
        Ok(())
    }
}
