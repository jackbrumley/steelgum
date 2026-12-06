//! The provenance an asset import records: building it from what a person
//! or agent typed, and storing it in a file's `.uid` sidecar through
//! `identity::files`, which owns the sidecars.
//!
//! [`set_provenance`] records or corrects the provenance of a file already
//! in the assets folder; `steelgum_import_asset` reaches it with `asset`
//! in place of `file`.

use std::path::{Path, PathBuf};

use serde::Serialize;

use super::{AssetError, directory, io_error};
use crate::identity::Uuid;
use crate::identity::files::{self, IsoDate, Licence, Provenance};
use steelgum_platform::error_chain::ErrorChain;

/// Build the provenance an import records. `source` is the download URL
/// or the original path; `licence` an SPDX expression such as `CC0-1.0`,
/// or `LicenseRef-NAME` with a `purchase` note for a bought file;
/// `imported` the day, `YYYY-MM-DD`.
pub fn provenance(
    source: &str,
    author: &str,
    licence: &str,
    purchase: Option<&str>,
    imported: &str,
) -> Result<Provenance, AssetError> {
    let invalid =
        |error: files::ProvenanceError| AssetError::Invalid(ErrorChain(&error).to_string());
    for (field, text) in [
        ("source", Some(source)),
        ("author", Some(author)),
        ("purchase", purchase),
    ] {
        if text.is_some_and(|text| text.contains(['\n', '\r'])) {
            return Err(AssetError::Invalid(format!(
                "Provenance {field} must be one line of text."
            )));
        }
    }
    let provenance = Provenance {
        source: source.trim().to_owned(),
        author: author.trim().to_owned(),
        licence: Licence::parse(licence.trim()).map_err(invalid)?,
        purchase: purchase.map(|note| note.trim().to_owned()),
        imported: IsoDate::parse(imported).map_err(invalid)?,
    };
    provenance.check().map_err(invalid)?;
    Ok(provenance)
}

/// Store `provenance` for the project file `file`, relative to the
/// canonical project folder `project`, in its `.uid` sidecar. Returns the
/// file's UUID.
pub(super) fn record(
    project: &Path,
    file: &Path,
    provenance: &Provenance,
) -> Result<Uuid, AssetError> {
    files::set_provenance(project, file, provenance.clone()).map_err(|source| {
        AssetError::Provenance {
            file: file.to_owned(),
            source: Box::new(source),
        }
    })
}

/// What [`set_provenance`] recorded.
#[derive(Debug, Serialize)]
pub struct ProvenanceChange {
    /// The project-relative file.
    pub path: PathBuf,
    pub uuid: Uuid,
    /// The provenance it had before, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous: Option<Provenance>,
    pub provenance: Provenance,
}

/// Record or correct the provenance of `file`, a project-relative file in
/// the assets folder, replacing what its sidecar held.
pub fn set_provenance(
    root: &Path,
    file: &Path,
    provenance: Provenance,
) -> Result<ProvenanceChange, AssetError> {
    let project = root
        .canonicalize()
        .map_err(io_error("open the project folder"))?;
    let assets = directory(root)?
        .canonicalize()
        .map_err(io_error("open the assets folder"))?;
    let resolved = crate::project::resolve_project_path(&project, file)?;
    if !resolved.starts_with(&assets) || !resolved.is_file() {
        return Err(AssetError::Invalid(format!(
            "{} is not a file in the assets folder.",
            file.display()
        )));
    }
    let provenance_error = |source| AssetError::Provenance {
        file: file.to_owned(),
        source: Box::new(source),
    };
    let previous = files::provenance(&project, file).map_err(provenance_error)?;
    let uuid = record(&project, file, &provenance)?;
    Ok(ProvenanceChange {
        path: file.to_owned(),
        uuid,
        previous,
        provenance,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_provenance_fields() {
        assert!(
            provenance(
                "https://www.fab.com/listings/1234",
                "Studio",
                "LicenseRef-Fab-Standard",
                Some("Fab, order 1234"),
                "2026-12-05"
            )
            .is_ok()
        );
        for (source, author, licence, purchase, date, expected) in [
            ("", "a", "CC0-1.0", None, "2026-12-05", "source is empty"),
            ("s", "two\nlines", "CC0-1.0", None, "2026-12-05", "author"),
            ("s", "a", "purchased: store", None, "2026-12-05", "SPDX"),
            (
                "s",
                "a",
                "CC0-1.0",
                Some(" "),
                "2026-12-05",
                "purchase is empty",
            ),
            ("s", "a", "CC0-1.0", None, "5/12/2026", "YYYY-MM-DD"),
        ] {
            let error = provenance(source, author, licence, purchase, date).unwrap_err();
            assert!(error.to_string().contains(expected), "{error}");
        }
    }

    #[test]
    fn sets_provenance_only_on_files_in_the_assets_folder() {
        let project = tempfile::tempdir().unwrap();
        let assets = directory(project.path()).unwrap();
        std::fs::write(assets.join("door.wav"), b"RIFF").unwrap();
        std::fs::write(project.path().join("notes.txt"), b"x").unwrap();
        let cc0 = provenance(
            "https://example.com/door",
            "Someone",
            "CC0-1.0",
            None,
            "2026-12-05",
        )
        .unwrap();
        let change =
            set_provenance(project.path(), Path::new("assets/door.wav"), cc0.clone()).unwrap();
        assert_eq!(change.provenance, cc0);
        assert_eq!(change.previous, None);
        let mut corrected = cc0.clone();
        corrected.author = "Someone Else".into();
        let again = set_provenance(
            project.path(),
            Path::new("assets/door.wav"),
            corrected.clone(),
        )
        .unwrap();
        assert_eq!(again.uuid, change.uuid);
        assert_eq!(again.previous, Some(cc0.clone()));
        assert_eq!(
            files::provenance(project.path(), Path::new("assets/door.wav")).unwrap(),
            Some(corrected)
        );
        for outside in ["notes.txt", "assets/missing.wav", "../x.wav", "assets"] {
            assert!(
                set_provenance(project.path(), Path::new(outside), cc0.clone()).is_err(),
                "{outside}"
            );
        }
    }
}
