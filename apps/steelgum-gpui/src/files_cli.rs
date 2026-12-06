//! `steelgum --adopt-files`: give every file in a project folder a `.uid`
//! sidecar, so authored data can refer to it by UUID. It prints readable
//! text, or with `--json` the report of `steelgum::identity::files::adopt_files`.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use steelgum::identity::files::{Adoption, adopt_files};

pub(crate) const ADOPT_FLAG: &str = "--adopt-files";
pub(crate) const ADOPT_USAGE: &str =
    "steelgum --adopt-files [--project PATH] [--dry-run] [--json] FOLDER";

/// `steelgum --adopt-files`, given the arguments after the flag.
pub(crate) fn run_adopt(arguments: &[OsString]) -> Result<()> {
    println!("{}", adopt(arguments)?);
    Ok(())
}

fn adopt(arguments: &[OsString]) -> Result<String> {
    let usage = format!("Usage: {ADOPT_USAGE}");
    let mut project = None;
    let mut dry_run = false;
    let mut json = false;
    let mut folders = Vec::new();
    let mut arguments = arguments.iter();
    while let Some(argument) = arguments.next() {
        let text = argument
            .to_str()
            .with_context(|| format!("Arguments must be UTF-8\n{usage}"))?;
        match text {
            "--help" | "-h" => bail!("{usage}"),
            "--project" => {
                let value = arguments
                    .next()
                    .with_context(|| format!("--project needs a value\n{usage}"))?;
                project = Some(PathBuf::from(value));
            }
            "--dry-run" => dry_run = true,
            "--json" => json = true,
            flag if flag.starts_with("--") => bail!("Unknown option {flag}\n{usage}"),
            folder => folders.push(folder.to_owned()),
        }
    }
    let [folder] = folders.as_slice() else {
        bail!("{usage}");
    };
    let root = match project {
        Some(folder) => folder,
        None => std::env::current_dir().context("Could not read the current folder")?,
    };
    let root = root
        .canonicalize()
        .with_context(|| format!("Could not open {}", root.display()))?;
    let adoption = adopt_files(&root, Path::new(folder), dry_run)?;
    if json {
        return Ok(serde_json::to_string_pretty(&adoption)?);
    }
    Ok(text(&adoption))
}

fn text(adoption: &Adoption) -> String {
    let folder = if adoption.folder.as_os_str().is_empty() {
        "the project".to_owned()
    } else {
        adoption.folder.display().to_string()
    };
    let verb = if adoption.dry_run {
        "Would adopt"
    } else {
        "Adopted"
    };
    let mut out = format!("{verb} {} files in {folder}", adoption.adopted.len());
    for file in &adoption.adopted {
        let _ = write!(out, "\n  {}  {}", file.file.display(), file.uuid);
    }
    let _ = write!(
        out,
        "\n{} files already had a sidecar; {} Steelgum files keep their UUID inside the file",
        adoption.identified,
        adoption.own_format.len()
    );
    if adoption.dry_run && !adoption.adopted.is_empty() {
        out.push_str("\nThe UUIDs are provisional: a run without --dry-run mints others.");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adopts_a_folder_and_reports_each_file() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let root = folder.path().canonicalize()?;
        std::fs::create_dir_all(root.join("assets"))?;
        std::fs::write(root.join("assets/rock.png"), "png")?;
        let arguments = |extra: &[&str]| -> Vec<OsString> {
            ["--project", root.to_str().unwrap_or_default()]
                .iter()
                .chain(extra)
                .map(OsString::from)
                .collect()
        };
        let planned = adopt(&arguments(&["--dry-run", "assets"]))?;
        assert!(
            planned.starts_with("Would adopt 1 files in assets"),
            "{planned}"
        );
        assert!(!root.join("assets/rock.png.uid").exists());
        let report: serde_json::Value =
            serde_json::from_str(&adopt(&arguments(&["--json", "assets"]))?)?;
        assert_eq!(report["adopted"][0]["file"], "assets/rock.png");
        assert!(root.join("assets/rock.png.uid").exists());
        assert!(adopt(&arguments(&[])).is_err(), "a folder is required");
        Ok(())
    }
}
