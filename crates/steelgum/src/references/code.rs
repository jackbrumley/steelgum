//! Exact string-literal matches of an ID in the game's code files.
//!
//! Game code is a Steelgum gap that agents port to authored data (see
//! `AGENTS.md`, "Games drive the engine"). Until it is ported, a rename
//! cannot change it, so code that spells an ID out is reported as a warning
//! and blocks a rename unless the caller allows it.
//!
//! The code files are the ones `scripts/game_audit_scan.py` counts in
//! `code_paths`: `.rs` files under the top-level `src`, `tests`, `benches`
//! and `examples` folders and a root `build.rs`, and scripts (`.py`, `.sh`,
//! `.ps1`, `.js`, `.mjs`, `.cjs`, `.ts`) anywhere, skipping the folders in
//! [`SKIPPED_FOLDERS`]. Keep the two rules the same.

use std::path::{Path, PathBuf};

use serde::Serialize;
use steelgum_platform::error_chain::ErrorChain;

/// Folders never searched, as in the game audit's `SKIPPED_DIRECTORIES`.
pub(crate) const SKIPPED_FOLDERS: [&str; 7] = [
    "target",
    ".git",
    "node_modules",
    "__pycache__",
    ".venv",
    "venv",
    ".claude",
];
const SCRIPT_EXTENSIONS: [&str; 7] = ["py", "sh", "ps1", "js", "mjs", "cjs", "ts"];
const RUST_FOLDERS: [&str; 4] = ["src", "tests", "benches", "examples"];
/// The longest line text a match reports.
const LINE_LIMIT: usize = 200;

/// One line of game code that spells an ID as a string literal.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CodeReference {
    pub id: String,
    /// The project-relative code file.
    pub file: PathBuf,
    /// The 1-based line number.
    pub line: usize,
    /// The line, trimmed.
    pub text: String,
}

/// Every code file in the project, project-relative and sorted.
pub(super) fn code_files(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    let mut pending = vec![PathBuf::new()];
    while let Some(folder) = pending.pop() {
        let entries = std::fs::read_dir(root.join(&folder)).map_err(|error| {
            format!(
                "could not list {}: {}",
                folder.display(),
                ErrorChain(&error)
            )
        })?;
        for entry in entries {
            let entry = entry.map_err(|error| format!("could not list: {}", ErrorChain(&error)))?;
            let kind = entry
                .file_type()
                .map_err(|error| format!("could not list: {}", ErrorChain(&error)))?;
            let name = entry.file_name();
            let path = folder.join(&name);
            // Like `os.walk`, a symbolic link to a folder is not followed.
            if kind.is_dir() {
                if !SKIPPED_FOLDERS.iter().any(|skipped| name == *skipped) {
                    pending.push(path);
                }
            } else if is_code(&path) {
                found.push(path);
            }
        }
    }
    found.sort();
    Ok(found)
}

fn is_code(path: &Path) -> bool {
    let Some(extension) = path.extension().and_then(|extension| extension.to_str()) else {
        return false;
    };
    if extension == "rs" {
        let top = path.components().next().map(|part| part.as_os_str());
        return path == Path::new("build.rs")
            || top.is_some_and(|top| RUST_FOLDERS.iter().any(|folder| top == *folder));
    }
    SCRIPT_EXTENSIONS.contains(&extension)
}

/// The lines of `text` that hold `id` as a whole string literal: `"id"` in
/// Rust, and `"id"`, `'id'` or `` `id` `` in scripts. Comments that quote the
/// ID match too.
pub(super) fn matches(file: &Path, text: &str, id: &str) -> Vec<CodeReference> {
    let rust = file.extension().is_some_and(|extension| extension == "rs");
    let quotes: &[char] = if rust { &['"'] } else { &['"', '\'', '`'] };
    let literals: Vec<String> = quotes
        .iter()
        .map(|quote| format!("{quote}{id}{quote}"))
        .collect();
    text.lines()
        .enumerate()
        .filter(|(_, line)| {
            literals
                .iter()
                .any(|literal| line.contains(literal.as_str()))
        })
        .map(|(index, line)| CodeReference {
            id: id.to_owned(),
            file: file.to_owned(),
            line: index + 1,
            text: line.trim().chars().take(LINE_LIMIT).collect(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_the_game_audit_code_files() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        for path in [
            "build.rs",
            "src/main.rs",
            "src/training/demos.rs",
            "tests/play.rs",
            "tools/export.py",
            "tools/web/app.ts",
            "crates/other/src/lib.rs",
            "target/debug/build/out.rs",
            "tools/node_modules/x.js",
            "scenes/room.json",
            "notes.md",
        ] {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        }
        let found = code_files(root).unwrap();
        let expected: Vec<PathBuf> = [
            "build.rs",
            "src/main.rs",
            "src/training/demos.rs",
            "tests/play.rs",
            "tools/export.py",
            "tools/web/app.ts",
        ]
        .iter()
        .map(PathBuf::from)
        .collect();
        assert_eq!(found, expected);
    }

    #[test]
    fn matches_whole_string_literals_with_their_lines() {
        let rust =
            "let a = \"door\";\nlet b = \"door-frame\";\nlet c = 'door';\n  // see \"door\"\n";
        let found = matches(Path::new("src/main.rs"), rust, "door");
        let lines: Vec<_> = found.iter().map(|found| found.line).collect();
        assert_eq!(lines, [1, 4]);
        assert_eq!(found[0].text, "let a = \"door\";");
        let script = matches(Path::new("tools/a.py"), "x = 'door'\n", "door");
        assert_eq!(script.len(), 1);
    }
}
