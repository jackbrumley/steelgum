//! The game's own check command, run on a candidate file before a write.

use std::path::{Path, PathBuf};
use std::process::Command;

use super::{DataDocument, DocumentError, FILE_PLACEHOLDER};

/// The most output, in characters, an error or receipt carries.
const OUTPUT_LIMIT: usize = 4000;

/// Run the game's check against a candidate copy beside the real file.
pub(super) fn run_check(
    root: &Path,
    rules: &DataDocument,
    path: &Path,
    text: &str,
) -> Result<Option<String>, DocumentError> {
    let Some((program, arguments)) = rules.check.split_first() else {
        return Ok(None);
    };
    let io = |source| DocumentError::Io {
        path: path.to_owned(),
        source,
    };
    let folder = root.join(path.parent().unwrap_or(Path::new("")));
    std::fs::create_dir_all(&folder).map_err(io)?;
    let mut candidate = tempfile::Builder::new()
        .prefix(".steelgum-candidate-")
        .suffix(".json")
        .tempfile_in(&folder)
        .map_err(io)?;
    std::io::Write::write_all(&mut candidate, text.as_bytes()).map_err(io)?;
    let file = candidate.path().to_string_lossy().into_owned();
    let output = Command::new(program)
        .args(
            arguments
                .iter()
                .map(|argument| argument.replace(FILE_PLACEHOLDER, &file)),
        )
        .current_dir(root)
        .output()
        .map_err(|source| DocumentError::Io {
            path: PathBuf::from(program),
            source,
        })?;
    let mut report = String::from_utf8_lossy(&output.stdout).into_owned();
    report.push_str(&String::from_utf8_lossy(&output.stderr));
    let report = tail(&report.replace(&file, &path.to_string_lossy()));
    if !output.status.success() {
        return Err(DocumentError::Check {
            path: path.to_owned(),
            output: report,
        });
    }
    Ok(Some(report))
}

fn tail(text: &str) -> String {
    let text = text.trim();
    match text.char_indices().rev().nth(OUTPUT_LIMIT) {
        Some((at, _)) => format!("…{}", &text[at..]),
        None => text.to_owned(),
    }
}
