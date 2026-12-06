//! Asset commands. `assets.import` runs the same operation as
//! `steelgum_import_asset` and `steelgum --import-asset`; the Assets panel's
//! import form submits it.

use anyhow::Result;
use serde_json::Value;

use super::table::project_open;
use super::{Argument, Arguments, Command};
use crate::asset_import::ImportArgs;
use crate::editor::ReviewWindow;

pub(super) static COMMANDS: &[Command] = &[Command::new(
    "assets.import",
    "Import Asset",
    import_available,
    |view, arguments, _, cx| view.start_import(import_args(arguments)?, cx),
)
.arguments(&[
    Argument {
        name: "file",
        required: false,
        description: "Absolute path of a .glb or .gltf model, a .png texture or a .wav sound to copy in. Give file, texture_set or asset.",
    },
    Argument {
        name: "texture_set",
        required: false,
        description: "Absolute paths of PNG maps by role: {\"base_color\": ..., \"normal\": ..., \"orm\": ...}.",
    },
    Argument {
        name: "asset",
        required: false,
        description: "A project-relative file in the assets folder whose provenance to record or correct, copying nothing.",
    },
    Argument {
        name: "folder",
        required: false,
        description: "Folder inside the assets folder that receives the files.",
    },
    Argument {
        name: "source",
        required: true,
        description: "Where the file came from: its download or store URL, or the original path.",
    },
    Argument {
        name: "author",
        required: true,
        description: "Who made the file.",
    },
    Argument {
        name: "licence",
        required: true,
        description: "SPDX license expression such as CC0-1.0, or LicenseRef-NAME with purchase for a bought file.",
    },
    Argument {
        name: "imported",
        required: true,
        description: "The day the file is imported, YYYY-MM-DD.",
    },
    Argument {
        name: "purchase",
        required: false,
        description: "For a bought file: the store and order or receipt.",
    },
])];

fn import_available(view: &ReviewWindow) -> Option<&'static str> {
    project_open(view).or_else(|| {
        view.importing_asset()
            .then_some("An asset import is already running")
    })
}

fn import_args(arguments: &Arguments) -> Result<ImportArgs> {
    Ok(serde_json::from_value(Value::Object(arguments.clone()))?)
}

#[cfg(test)]
mod tests {
    use serde_json::{Map, json};

    use super::*;

    #[test]
    fn arguments_become_an_import_request() {
        let arguments: Map<String, Value> = serde_json::from_value(json!({
            "texture_set": {"orm": "/in/rock_orm.png"},
            "source": "https://x", "author": "A", "licence": "CC0-1.0",
            "imported": "2026-12-06"
        }))
        .unwrap();
        let args = import_args(&arguments).unwrap();
        assert_eq!(args.texture_set.unwrap().len(), 1);
        let mut unknown = arguments.clone();
        unknown.insert("colour".into(), json!("red"));
        assert!(import_args(&unknown).is_err());
        let mut undated = arguments.clone();
        undated.remove("imported");
        assert!(import_args(&undated).is_err());
    }
}
