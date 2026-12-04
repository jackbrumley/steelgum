//! `steelgum_verify_game`: the `cargo dev verify-game` sequence through MCP.

use std::path::Path;

use anyhow::{Context as _, Result};
use serde_json::{Value, json};
use steelgum::job::JobControl;
use steelgum::verify_game::verify;

pub(in crate::live_bridge) const VERIFY_GAME_TOOL: &str = "steelgum_verify_game";

/// Run every step against the project, checked by the Steelgum checkout this
/// server was built from. Like `steelgum_run_playtest`, the call returns when
/// the Cargo steps finish, which can take minutes.
pub(super) fn run(root: &Path) -> Result<Value> {
    let engine = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let verification = verify(root, &engine, &JobControl::default(), |_| {})
        .with_context(|| format!("Could not verify {}", root.display()))?;
    Ok(serde_json::to_value(verification)?)
}

pub(super) fn definition() -> Value {
    json!({
        "name": VERIFY_GAME_TOOL,
        "description": "Verify the game against the Steelgum checkout this server was built from, as `cargo dev verify-game` does: the steelgum_validate compatibility report, a check that the game's steelgum path dependencies point at that checkout (with its branch and commit), then cargo fmt --check, cargo clippy --all-targets -- -D warnings and cargo test, with --locked when the game has a Cargo.lock. Every step runs; each returns passed, a summary and, when a Cargo step fails, its last output lines. Builds can take minutes.",
        "inputSchema": {"type": "object", "additionalProperties": false},
        "annotations": {"readOnlyHint": true, "idempotentHint": true, "openWorldHint": false},
    })
}
