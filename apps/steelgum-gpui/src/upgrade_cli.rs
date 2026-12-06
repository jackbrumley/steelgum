//! `steelgum --upgrade-project`: raise every authored file of a project to
//! its kind's current version as one change. It prints readable text, or
//! with `--json` the report of `steelgum::kinds::upgrade_project`, which
//! the MCP tool `steelgum_upgrade_project` and the editor command
//! `project.upgrade` also call.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::PathBuf;

use anyhow::{Context as _, Result, bail};
use steelgum::kinds::{ProjectUpgrade, upgrade_project};

pub(crate) const UPGRADE_FLAG: &str = "--upgrade-project";
pub(crate) const UPGRADE_USAGE: &str =
    "steelgum --upgrade-project [--project PATH] [--dry-run] [--json]";

/// `steelgum --upgrade-project`, given the arguments after the flag.
pub(crate) fn run_upgrade(arguments: &[OsString]) -> Result<()> {
    println!("{}", upgrade(arguments)?);
    Ok(())
}

fn upgrade(arguments: &[OsString]) -> Result<String> {
    let usage = format!("Usage: {UPGRADE_USAGE}");
    let mut project = None;
    let mut dry_run = false;
    let mut json = false;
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
            other => bail!("Unknown argument {other}\n{usage}"),
        }
    }
    let root = match project {
        Some(folder) => folder,
        None => std::env::current_dir().context("Could not read the current folder")?,
    };
    let root = root
        .canonicalize()
        .with_context(|| format!("Could not open {}", root.display()))?;
    let dependencies = crate::setup::saved_context()?;
    let upgrade = upgrade_project(&root, dry_run, &dependencies)
        .with_context(|| format!("Could not upgrade {}", root.display()))?;
    if json {
        return Ok(serde_json::to_string_pretty(&upgrade)?);
    }
    Ok(text(&upgrade))
}

/// The report as readable text, for the command line and the editor.
pub(crate) fn text(upgrade: &ProjectUpgrade) -> String {
    if upgrade.is_current() {
        return format!(
            "Every project file is at its current version ({} files).",
            upgrade.current
        );
    }
    let verb = if upgrade.dry_run {
        "Would upgrade"
    } else {
        "Upgraded"
    };
    let mut out = format!("{verb} {} files", upgrade.files.len());
    for file in &upgrade.files {
        let _ = write!(
            out,
            "\n  {}  {} {} → {}",
            file.path.display(),
            file.kind,
            file.from,
            file.to
        );
        if file.new_uuids > 0 {
            let _ = write!(out, ", {} new record UUIDs", file.new_uuids);
        }
    }
    if !upgrade.sidecars.is_empty() {
        let verb = if upgrade.dry_run {
            "Would write"
        } else {
            "Wrote"
        };
        let _ = write!(out, "\n{verb} {} sidecars", upgrade.sidecars.len());
        for sidecar in &upgrade.sidecars {
            let _ = write!(out, "\n  {}  {}", sidecar.file.display(), sidecar.uuid);
        }
    }
    let _ = write!(out, "\n{} files were already current.", upgrade.current);
    if upgrade.dry_run {
        out.push_str("\nNothing was written. Run without --dry-run to apply this plan.");
    } else {
        out.push_str("\nReview the change with Git before committing it.");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plans_then_upgrades_a_project_and_reports_it() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let root = folder.path().canonicalize()?;
        std::fs::create_dir_all(root.join("scenes"))?;
        std::fs::write(
            root.join("steelgum.json"),
            r#"{"version": 1, "uuid": "01900000-0000-7000-8000-000000000000", "name": "Old", "scene": "scenes/room.json", "runner": null, "assets": null}"#,
        )?;
        std::fs::write(
            root.join("scenes/room.json"),
            r#"{"version": 2, "objects": []}"#,
        )?;
        let arguments = |extra: &[&str]| -> Vec<OsString> {
            ["--project", root.to_str().unwrap_or_default()]
                .iter()
                .chain(extra)
                .map(OsString::from)
                .collect()
        };
        let planned = upgrade(&arguments(&["--dry-run"]))?;
        assert!(planned.starts_with("Would upgrade 2 files"), "{planned}");
        assert!(
            planned.contains("scenes/room.json  steelgum.scene 2 → 7"),
            "{planned}"
        );
        let report: serde_json::Value = serde_json::from_str(&upgrade(&arguments(&["--json"]))?)?;
        // Scenes go first: the manifest's step looks their labels up.
        assert_eq!(report["files"][0]["path"], "scenes/room.json");
        assert_eq!(report["files"][1]["path"], "steelgum.json");
        assert_eq!(report["dry_run"], false);
        let again = upgrade(&arguments(&[]))?;
        assert!(
            again.starts_with("Every project file is at its current version"),
            "{again}"
        );
        assert!(upgrade(&arguments(&["extra"])).is_err());
        Ok(())
    }
}
