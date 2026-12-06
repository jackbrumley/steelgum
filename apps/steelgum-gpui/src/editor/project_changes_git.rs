use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use anyhow::{Context as _, Result};
use steelgum::dependencies::{DependencyId, needs_setup};
use steelgum::project::{MANIFEST_FILE, ProjectManifest};

pub(super) struct ChangedFile {
    pub(super) path: PathBuf,
    pub(super) source: Option<PathBuf>,
    pub(super) status: [u8; 2],
}

impl ChangedFile {
    pub(super) fn label(&self) -> &'static str {
        if self.status.contains(&b'U') || matches!(&self.status, b"AA" | b"DD") {
            "Conflict"
        } else {
            match self.status[1] {
                b'?' => "Untracked",
                b'D' => "Deleted",
                b'R' => "Renamed",
                b'A' => "Added",
                b'T' => "Type changed",
                b'M' if self.source.is_some() => "Renamed and modified",
                b' ' => match self.status[0] {
                    b'D' => "Deleted",
                    b'R' => "Renamed",
                    b'A' => "Added",
                    b'T' => "Type changed",
                    _ => "Modified",
                },
                _ => "Modified",
            }
        }
    }
}

fn git_command(root: &Path) -> Command {
    let mut command = Command::new("git");
    command.current_dir(root).env("GIT_OPTIONAL_LOCKS", "0");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x08000000);
    }
    command
}

fn git(root: &Path, args: &[&str]) -> Result<Output> {
    git_command(root)
        .args(args)
        .output()
        .map_err(|error| needs_setup(DependencyId::Git, error))
        .context("Could not read the project's changes")
}

fn git_output(root: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let output = git(root, args)?;
    anyhow::ensure!(
        output.status.success(),
        "Git: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(output.stdout)
}

#[cfg(unix)]
fn git_path(bytes: &[u8]) -> Result<PathBuf> {
    use std::os::unix::ffi::OsStrExt as _;
    Ok(PathBuf::from(std::ffi::OsStr::from_bytes(bytes)))
}

#[cfg(not(unix))]
fn git_path(bytes: &[u8]) -> Result<PathBuf> {
    Ok(PathBuf::from(std::str::from_utf8(bytes)?))
}

fn parse_status(bytes: &[u8], prefix: &Path) -> Result<Vec<ChangedFile>> {
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    let mut records = bytes
        .strip_suffix(&[0])
        .context("Git omitted the status terminator")?
        .split(|byte| *byte == 0);
    let mut files = Vec::new();
    while let Some(record) = records.next() {
        anyhow::ensure!(
            record.len() > 3 && record[2] == b' ',
            "Git returned an invalid status record"
        );
        let status = [record[0], record[1]];
        let path = git_path(&record[3..])?;
        let source = if status.contains(&b'R') || status.contains(&b'C') {
            let raw = records.next().context("Git omitted the original path")?;
            Some(git_path(raw)?)
        } else {
            None
        };
        if let Ok(path) = path.strip_prefix(prefix) {
            let source =
                source.and_then(|source| source.strip_prefix(prefix).ok().map(Path::to_owned));
            files.push(ChangedFile {
                path: path.to_owned(),
                source,
                status,
            });
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

pub(super) fn snapshot(root: &Path) -> Result<(Vec<ChangedFile>, Option<ProjectManifest>)> {
    let prefix = git_output(root, &["rev-parse", "--show-prefix"])?;
    let prefix = git_path(prefix.strip_suffix(b"\n").unwrap_or(&prefix))?;
    let status = git_output(
        root,
        &[
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
            "--",
            ".",
        ],
    )?;
    let files = parse_status(&status, &prefix)?;
    let manifest = if files
        .iter()
        .any(|file| file.path == Path::new(MANIFEST_FILE))
    {
        let output = git(root, &["show", "HEAD:./steelgum.json"])?;
        if output.status.success() {
            Some(
                ProjectManifest::parse(Path::new(MANIFEST_FILE), &output.stdout)
                    .context("Could not read the HEAD screen definitions")?,
            )
        } else {
            None
        }
    } else {
        None
    };
    Ok((files, manifest))
}

pub(super) fn file_diff(root: &Path, path: &Path, previous: Option<&Path>) -> Result<String> {
    const MAX_BYTES: u64 = 16_384;
    let has_head = git(root, &["rev-parse", "--verify", "HEAD"])?
        .status
        .success();
    let mut command = git_command(root);
    command.args([
        "--literal-pathspecs",
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        "--no-color",
    ]);
    command
        .arg(if has_head { "HEAD" } else { "--cached" })
        .arg("--")
        .arg(path);
    if let Some(previous) = previous {
        command.arg(previous);
    }
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("Could not start Git diff")?;
    let mut bytes = Vec::new();
    let read = child
        .stdout
        .take()
        .context("Git diff gave no output pipe")?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes);
    let truncated = bytes.len() as u64 > MAX_BYTES;
    if truncated || read.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    read?;
    anyhow::ensure!(
        status.success() || truncated,
        "Git could not read the selected diff"
    );
    bytes.truncate(MAX_BYTES as usize);
    let diff = String::from_utf8_lossy(&bytes);
    let mut display: String = diff
        .chars()
        .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'))
        .collect();
    if truncated {
        display.push_str("\n… diff preview truncated");
    }
    Ok(display)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nul_status_with_renames_and_nested_projects() {
        let rows = parse_status(
            b"R  game/new name.json\0game/old name.json\0?? game/src/code.rs\0 M elsewhere\0",
            Path::new("game"),
        )
        .unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].path, Path::new("new name.json"));
        assert_eq!(rows[0].source.as_deref(), Some(Path::new("old name.json")));
        assert_eq!(rows[0].label(), "Renamed");
        assert_eq!(rows[1].label(), "Untracked");
    }

    #[test]
    fn loads_manifest_baseline_and_diff_including_working_tree_edits() -> Result<()> {
        let repo = tempfile::tempdir()?;
        let root = repo.path();
        let manifest = r#"{"kind":"steelgum.project","version":2,"uuid":"01900000-0000-7000-8000-000000000000","name":"From HEAD","scene":"2b07fb6b-87fe-5113-a764-17fb82174732"}"#;
        std::fs::write(root.join(MANIFEST_FILE), manifest)?;
        git_output(root, &["init", "-q"])?;
        git_output(root, &["add", MANIFEST_FILE])?;
        git_output(
            root,
            &[
                "-c",
                "user.name=Steelgum test",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "-qm",
                "Initial manifest",
            ],
        )?;
        std::fs::write(
            root.join(MANIFEST_FILE),
            manifest.replace("From HEAD", "Working copy"),
        )?;
        std::fs::write(root.join("notes"), "Untracked")?;
        let (files, original) = snapshot(root)?;
        assert_eq!(original.context("Missing HEAD manifest")?.name, "From HEAD");
        assert_eq!(files.len(), 2);
        let diff = file_diff(root, Path::new(MANIFEST_FILE), None)?;
        assert!(diff.contains("From HEAD") && diff.contains("Working copy"));
        Ok(())
    }
}
