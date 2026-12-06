//! `steelgum_import_asset`, `steelgum --import-asset` and the editor's
//! `assets.import` command: one request shape over
//! `steelgum::assets::import::import_asset`, with models checked by
//! `steelgum_model::import_check`.
//!
//! With `asset` in place of `file` or `texture_set`, the request records or
//! corrects the provenance of a file already in the assets folder through
//! `steelgum::assets::set_provenance`, copying nothing.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use steelgum::assets::import::{ImportRequest, ImportSource, ModelCheck, import_asset};
use steelgum::assets::{AssetType, TextureRole};
use steelgum_model::import_check::{self, ModelImport};
use steelgum_platform::error_chain::ErrorChain;

pub(crate) const TOOL: &str = "steelgum_import_asset";
pub(crate) const CLI_FLAG: &str = "--import-asset";
pub(crate) const USAGE: &str = "steelgum --import-asset [--project PATH] --source URL_OR_PATH --author NAME --licence SPDX --imported YYYY-MM-DD [--purchase NOTE] [--folder DIR] (FILE | --map ROLE=PNG... | --asset PROJECT_FILE)";

/// One import or provenance change, as the MCP tool, the command line and
/// the editor command give it.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct ImportArgs {
    /// An absolute path to one model, texture or sound file.
    pub(crate) file: Option<PathBuf>,
    /// Absolute paths to PNG maps by role.
    pub(crate) texture_set: Option<BTreeMap<TextureRole, PathBuf>>,
    /// A project-relative file already in the assets folder whose
    /// provenance to record or correct.
    pub(crate) asset: Option<PathBuf>,
    #[serde(default)]
    pub(crate) folder: PathBuf,
    pub(crate) source: String,
    pub(crate) author: String,
    pub(crate) licence: String,
    pub(crate) purchase: Option<String>,
    /// The day the file was imported, `YYYY-MM-DD`. Required, so the
    /// sidecar records the date the caller states and never a guess.
    pub(crate) imported: String,
}

/// Run an import or provenance change in the project at `root`.
pub(crate) fn run(root: &Path, args: ImportArgs) -> Result<Value> {
    let provenance = steelgum::assets::provenance(
        &args.source,
        &args.author,
        &args.licence,
        args.purchase.as_deref(),
        &args.imported,
    )?;
    let source = match (args.file, args.texture_set, args.asset) {
        (Some(file), None, None) => ImportSource::File(absolute(file)?),
        (None, Some(maps), None) => ImportSource::TextureSet(
            maps.into_iter()
                .map(|(role, path)| Ok((role, absolute(path)?)))
                .collect::<Result<_>>()?,
        ),
        (None, None, Some(asset)) => {
            ensure!(
                args.folder.as_os_str().is_empty(),
                "folder applies to an import, not to a provenance change"
            );
            let change = steelgum::assets::set_provenance(root, &asset, provenance)?;
            return Ok(serde_json::to_value(change)?);
        }
        _ => bail!("Give exactly one of file, texture_set or asset"),
    };
    let request = ImportRequest {
        source,
        folder: args.folder,
        provenance,
    };
    Ok(serde_json::to_value(import_asset(
        root,
        &request,
        check_model,
    )?)?)
}

fn absolute(path: PathBuf) -> Result<PathBuf> {
    ensure!(
        path.is_absolute(),
        "{} is relative; give the absolute path of the file to import",
        path.display()
    );
    Ok(path)
}

/// Load a model and summarise it, as the import checks it.
fn check_model(path: &Path) -> Result<ModelCheck<ModelImport>, String> {
    import_check::check(path)
        .map(|(report, files)| ModelCheck { report, files })
        .map_err(|error| ErrorChain(&error).to_string())
}

/// `steelgum --import-asset ...`, printing JSON.
pub(crate) fn run_cli(arguments: &[OsString]) -> Result<()> {
    let Some((project, args)) = parse_cli(arguments)? else {
        println!("Usage: {USAGE}");
        return Ok(());
    };
    let root = match project {
        Some(project) => project,
        None => std::env::current_dir().context("Could not read the current folder")?,
    };
    println!("{}", serde_json::to_string_pretty(&run(&root, args)?)?);
    Ok(())
}

/// The project folder and request a command line names, or `None` for `--help`.
fn parse_cli(arguments: &[OsString]) -> Result<Option<(Option<PathBuf>, ImportArgs)>> {
    let usage = || format!("Usage: {USAGE}");
    let current = std::env::current_dir().context("Could not read the current folder")?;
    let mut project = None;
    let mut args = ImportArgs::default();
    let mut maps = BTreeMap::new();
    let mut arguments = arguments.iter();
    let text = |value: Option<&OsString>| -> Result<String> {
        value
            .with_context(usage)?
            .to_str()
            .map(str::to_owned)
            .context("Arguments must be UTF-8 text")
    };
    while let Some(argument) = arguments.next() {
        match argument.to_str() {
            Some("--help" | "-h") => return Ok(None),
            Some("--project") => project = Some(PathBuf::from(text(arguments.next())?)),
            Some("--source") => args.source = text(arguments.next())?,
            Some("--author") => args.author = text(arguments.next())?,
            Some("--licence") => args.licence = text(arguments.next())?,
            Some("--purchase") => args.purchase = Some(text(arguments.next())?),
            Some("--imported") => args.imported = text(arguments.next())?,
            Some("--folder") => args.folder = PathBuf::from(text(arguments.next())?),
            Some("--asset") => args.asset = Some(PathBuf::from(text(arguments.next())?)),
            Some("--map") => {
                let map = text(arguments.next())?;
                let (role, path) = map
                    .split_once('=')
                    .with_context(|| format!("--map takes ROLE=PNG, not {map}"))?;
                let role: TextureRole = serde_json::from_value(json!(role)).with_context(|| {
                    format!("{role} is not a texture role: use base_color, normal or orm")
                })?;
                ensure!(
                    maps.insert(role, current.join(path)).is_none(),
                    "--map names {role:?} twice"
                );
            }
            Some(flag) if flag.starts_with("--") => bail!("Unknown option {flag}. {}", usage()),
            _ if args.file.is_none() => args.file = Some(current.join(argument)),
            _ => bail!(usage()),
        }
    }
    if !maps.is_empty() {
        args.texture_set = Some(maps);
    }
    ensure!(
        !args.imported.is_empty(),
        "Give --imported YYYY-MM-DD, the day the file is imported. {}",
        usage()
    );
    Ok(Some((project, args)))
}

/// The activity log line for an import.
pub(crate) fn summary(value: &Value) -> Option<String> {
    if let Some(files) = value["files"].as_array() {
        let first = files.first()?["path"].as_str()?;
        return Some(match files.len() {
            1 => format!("Imported {first}"),
            count => format!("Imported {first} and {} more files", count - 1),
        });
    }
    Some(format!("Set the provenance of {}", value["path"].as_str()?))
}

pub(crate) fn definition() -> Value {
    let types: Vec<String> = AssetType::ALL
        .iter()
        .map(|kind| format!("{} ({})", kind.id(), kind.extensions().join(", ")))
        .collect();
    let text =
        |description: &str| json!({"type": "string", "minLength": 1, "description": description});
    json!({
        "name": TOOL,
        "description": format!(
            "Copy an asset into the project's assets folder, check that it loads and record its provenance. Give file for one {}; texture_set for PBR maps by role; or asset, a project-relative file already in the assets folder, to record or correct its provenance without copying. A model is copied with the buffers and images it names at the same relative paths. Nothing is written for broken input and an existing file is never replaced. The reply lists the copied files and reports a model's bounds, meshes, joints, materials with their texture maps, UV sets and texture sizes; each texture's size; or a sound's channels, rate and length. Provenance (source, author, SPDX licence, an optional purchase note and the import date you give) goes in each file's .uid sidecar.",
            types.join(", ")
        ),
        "inputSchema": {
            "type": "object", "additionalProperties": false,
            "required": ["source", "author", "licence", "imported"],
            "properties": {
                "file": text("Absolute path of the model, texture or sound to import."),
                "texture_set": {
                    "type": "object", "additionalProperties": false, "minProperties": 1,
                    "description": "Absolute paths of 8-bit PNG maps by role.",
                    "properties": {
                        "base_color": text("Albedo in sRGB."),
                        "normal": text("Tangent-space normal map, OpenGL convention."),
                        "orm": text("Occlusion, roughness and metallic in red, green and blue.")
                    }
                },
                "asset": text("A project-relative file in the assets folder whose provenance to record or correct; copies nothing."),
                "folder": {"type": "string", "description": "Folder inside the assets folder that receives the files, such as props/crate. Defaults to the assets folder."},
                "source": text("Where the file came from: its download or store URL, or the original path."),
                "author": text("Who made the file."),
                "licence": text("SPDX license expression, such as CC0-1.0 or CC-BY-4.0. For a bought file use LicenseRef-NAME, such as LicenseRef-Fab-Standard, with purchase."),
                "purchase": text("For a bought file: the store and order or receipt, such as \"Fab, order 1234\"."),
                "imported": {"type": "string", "pattern": "^[0-9]{4}-[0-9]{2}-[0-9]{2}$", "description": "The day the file is imported, YYYY-MM-DD, such as today's date. Required: Steelgum never fills it in."}
            },
            "oneOf": [
                {"required": ["file"]},
                {"required": ["texture_set"]},
                {"required": ["asset"]}
            ]
        },
        "annotations": {"readOnlyHint": false, "destructiveHint": false, "openWorldHint": false},
    })
}

#[cfg(test)]
#[path = "asset_import_tests.rs"]
mod tests;
