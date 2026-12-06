//! The widths a person dragged the editor's sidebars to, saved as
//! `layout.json` in the state folder.
//!
//! The file is the per-user kind `steelgum.editor-layout`. Version 1 was
//! two bare numbers in `sidebar-width.json` and `properties-width.json`;
//! when `layout.json` is missing they are read as one version 1 document,
//! which is upgraded and written back as `layout.json`, as recent projects
//! fold in `last-project.json`.

use std::path::Path;
use steelgum::kinds::TextLayout;

use anyhow::{Context as _, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use steelgum::kinds::per_user;
use steelgum::kinds::{
    EngineKind, KindContext, KindId, Location, Migration, Problem, Scope, Unheaded,
};
use steelgum_platform::error_chain::ErrorChain;

const LAYOUT_FILE: &str = "layout.json";
/// The version 1 files, one bare number each.
const NAVIGATION_FILE: &str = "sidebar-width.json";
const PROPERTIES_FILE: &str = "properties-width.json";

/// `layout.json`: sidebar widths in logical pixels. A width the person has
/// not dragged is left out, and the sidebar keeps its default.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LayoutFile {
    kind: String,
    version: u32,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "steelgum::json_text::stored_f32::optional"
    )]
    #[schemars(range(min = 1.0))]
    pub(crate) navigation_width: Option<f32>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "steelgum::json_text::stored_f32::optional"
    )]
    #[schemars(range(min = 1.0))]
    pub(crate) properties_width: Option<f32>,
}

impl Default for LayoutFile {
    fn default() -> Self {
        Self {
            kind: Self::ID.as_str().to_owned(),
            version: Self::VERSION,
            navigation_width: None,
            properties_width: None,
        }
    }
}

impl EngineKind for LayoutFile {
    const ID: KindId = KindId::new("steelgum.editor-layout");
    const VERSION: u32 = 2;
    const LABEL: &'static str = "Editor layout";
    const DESCRIPTION: &'static str = "The widths a person dragged the Steelgum editor's navigation and properties sidebars to, on this computer.";
    const LOCATION: Location = Location::UserState("Steelgum's state folder, layout.json");
    const SCOPE: Scope = Scope::PerUser;
    const UNHEADED: Unheaded = Unheaded::Bare { through: 1 };
    const LAYOUT: TextLayout = TextLayout::Indented;

    fn migrations() -> Vec<Migration> {
        // Version 1 was assembled from the two bare files; version 2 adds
        // only the header the registry writes.
        vec![Migration {
            from: 1,
            upgrade: |_, _| Ok(()),
        }]
    }

    fn check(&self, _: &KindContext<'_>) -> Vec<Problem> {
        Vec::new()
    }

    /// Per-user state names no project file.
    fn named_files(&self) -> Vec<steelgum::kinds::NamedFile> {
        Vec::new()
    }
}

impl LayoutFile {
    /// A layout with both sidebar widths set.
    pub(crate) fn new(navigation_width: f32, properties_width: f32) -> Self {
        Self {
            navigation_width: Some(navigation_width),
            properties_width: Some(properties_width),
            ..Self::default()
        }
    }

    /// The saved layout, with a notice when it was upgraded or could not be
    /// read. Without a state folder nothing is saved and nothing is read.
    pub(crate) fn load() -> (Self, Option<String>) {
        let Some(directory) = crate::user_dirs::state() else {
            return (Self::default(), None);
        };
        match Self::read(&directory) {
            Ok(loaded) => loaded,
            Err(error) => (
                Self::default(),
                Some(format!(
                    "Could not read the saved sidebar widths, so the defaults apply: {}",
                    ErrorChain(error.as_ref())
                )),
            ),
        }
    }

    fn read(directory: &Path) -> Result<(Self, Option<String>)> {
        let path = directory.join(LAYOUT_FILE);
        let value = match read_json(&path)? {
            Some(value) => value,
            None => match version_1(directory)? {
                Some(value) => value,
                None => return Ok((Self::default(), None)),
            },
        };
        let kind = crate::local_kinds::kind::<Self>()?;
        let loaded = per_user::load(kind, &path, value, Self::encode)?;
        Ok((loaded.document, loaded.notice))
    }

    /// Save the widths, replacing the file in one step.
    pub(crate) fn save(&self) -> Result<()> {
        let Some(directory) = crate::user_dirs::state() else {
            return Ok(());
        };
        let path = directory.join(LAYOUT_FILE);
        let text = self.encode()?;
        steelgum::file_edit::replace_local_state(&path, &text)
            .with_context(|| format!("Could not save {}", path.display()))
    }

    fn encode(&self) -> serde_json::Result<Vec<u8>> {
        let mut text = serde_json::to_vec_pretty(self)?;
        text.push(b'\n');
        Ok(text)
    }
}

/// The version 1 layout: the two bare-number files, or `None` when neither
/// exists.
fn version_1(directory: &Path) -> Result<Option<Value>> {
    let mut layout = Map::new();
    for (file, field) in [
        (NAVIGATION_FILE, "navigation_width"),
        (PROPERTIES_FILE, "properties_width"),
    ] {
        if let Some(width) = read_json(&directory.join(file))? {
            layout.insert(field.to_owned(), width);
        }
    }
    Ok((!layout.is_empty()).then_some(Value::Object(layout)))
}

fn read_json(path: &Path) -> Result<Option<Value>> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .with_context(|| format!("Could not parse {}", path.display()))
            .map(Some),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("Could not read {}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bare_width_files_become_one_headed_layout() -> Result<()> {
        let state = tempfile::tempdir()?;
        std::fs::write(state.path().join(NAVIGATION_FILE), "240\n")?;
        std::fs::write(state.path().join(PROPERTIES_FILE), "300.5\n")?;
        let (layout, notice) = LayoutFile::read(state.path())?;
        assert_eq!(layout.navigation_width, Some(240.));
        assert_eq!(layout.properties_width, Some(300.5));
        assert!(notice.is_some_and(|notice| notice.contains("version 1 to version 2")));
        let saved: Value = serde_json::from_slice(&std::fs::read(state.path().join(LAYOUT_FILE))?)?;
        assert_eq!(saved["kind"], LayoutFile::ID.as_str());
        assert_eq!(saved["navigation_width"].as_f64(), Some(240.));
        let (again, notice) = LayoutFile::read(state.path())?;
        assert_eq!(again, layout);
        assert!(notice.is_none());
        Ok(())
    }

    #[test]
    fn a_width_below_one_pixel_is_refused() -> Result<()> {
        let state = tempfile::tempdir()?;
        std::fs::write(
            state.path().join(LAYOUT_FILE),
            r#"{"kind": "steelgum.editor-layout", "version": 2, "navigation_width": 0}"#,
        )?;
        assert!(LayoutFile::read(state.path()).is_err());
        assert!(LayoutFile::read(tempfile::tempdir()?.path())?.0 == LayoutFile::default());
        Ok(())
    }
}
