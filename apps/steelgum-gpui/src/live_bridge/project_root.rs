//! Which project folder an MCP session acts on.
//!
//! The worker resolves its `--project` folder here, and the supervisor
//! checks a `steelgum_server` `project` switch here before it starts a
//! worker on that folder, so both accept the same folders.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use steelgum::project::ProjectManifest;

/// The canonical root of the Steelgum project in `folder`: a folder with a
/// `steelgum.json` this build reads and validates.
pub(crate) fn resolve(folder: &Path) -> Result<PathBuf> {
    let root = folder
        .canonicalize()
        .with_context(|| format!("Could not open {}", folder.display()))?;
    ensure_manifest(&root)?;
    Ok(root)
}

fn ensure_manifest(root: &Path) -> Result<()> {
    if !root.is_dir() {
        bail!("{} is not a folder", root.display());
    }
    match ProjectManifest::discover(root)
        .with_context(|| format!("{} is not a valid Steelgum project", root.display()))?
    {
        Some(_) => Ok(()),
        None => bail!(
            "{} has no steelgum.json, so it is not a Steelgum project",
            root.display()
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use steelgum_platform::error_chain::ErrorChain;

    fn problem(folder: &Path) -> String {
        ErrorChain(resolve(folder).unwrap_err().as_ref()).to_string()
    }

    #[test]
    fn resolves_a_project_folder_to_its_canonical_root() -> Result<()> {
        let folder = tempfile::tempdir()?;
        std::fs::write(
            folder.path().join("steelgum.json"),
            r#"{"kind":"steelgum.project","version":2,"uuid":"01900000-0000-7000-8000-000000000000","name":"Test","scene":"2b07fb6b-87fe-5113-a764-17fb82174732"}"#,
        )?;
        let dotted = folder.path().join(".");
        assert_eq!(resolve(&dotted)?, folder.path().canonicalize()?);
        Ok(())
    }

    #[test]
    fn names_the_problem_with_a_folder_that_is_not_a_project() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let missing = folder.path().join("missing");
        assert!(
            problem(&missing).contains("Could not open"),
            "{}",
            problem(&missing)
        );
        let text = problem(folder.path());
        assert!(text.contains("has no steelgum.json"), "{text}");
        std::fs::write(folder.path().join("steelgum.json"), r#"{"version":99}"#)?;
        let text = problem(folder.path());
        assert!(
            text.contains("is not a valid Steelgum project") && text.contains("steelgum.json"),
            "{text}"
        );
        let file = folder.path().join("steelgum.json");
        assert!(
            problem(&file).contains("is not a folder"),
            "{}",
            problem(&file)
        );
        Ok(())
    }
}
