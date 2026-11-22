//! MCP tools for the project's surface material library: list it, edit a
//! material, and assign one to scene objects. Each calls the same Steelgum
//! operations the editor uses, so validation and stale checks match.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use steelgum::materials::{
    MATERIALS_FILE, MaterialLibrary, SurfaceMaterial, check_references, save_material,
};
use steelgum::scene_edit::{SceneEdit, apply_scene_edit};
use steelgum::scene_links::read_scene;

use super::manifest;
use crate::editor::scene_sha256;

pub(super) const MATERIALS_TOOL: &str = "steelgum_materials";
pub(super) const EDIT_MATERIAL_TOOL: &str = "steelgum_edit_material";
pub(super) const ASSIGN_MATERIAL_TOOL: &str = "steelgum_assign_material";

/// Whether `name` is one of the material tools.
pub(super) fn handles(name: &str) -> bool {
    [MATERIALS_TOOL, EDIT_MATERIAL_TOOL, ASSIGN_MATERIAL_TOOL].contains(&name)
}

/// Run a material tool, or return `None` for another tool's name.
pub(super) fn call(name: &str, arguments: Value, root: Result<&Path>) -> Option<Result<Value>> {
    use super::parse;
    Some(match name {
        MATERIALS_TOOL => parse(arguments).and_then(|args| list(root?, args)),
        EDIT_MATERIAL_TOOL => parse(arguments).and_then(|args| edit(root?, args)),
        ASSIGN_MATERIAL_TOOL => parse(arguments).and_then(|args| assign(root?, args)),
        _ => return None,
    })
}

/// The Agent Access activity line for a successful material change.
pub(super) fn summary(name: &str, value: &Value) -> Option<String> {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    match name {
        EDIT_MATERIAL_TOOL => Some(format!(
            "{} material {}",
            if value["created"] == true {
                "Added"
            } else {
                "Edited"
            },
            text(&value["material"]["id"])
        )),
        ASSIGN_MATERIAL_TOOL => Some(format!(
            "Set the material of {} object(s) in {} to {}",
            value["object_ids"].as_array().map_or(0, Vec::len),
            text(&value["scene"]),
            value["material"].as_str().unwrap_or("none")
        )),
        _ => None,
    }
}

/// Report material reference errors for one scene, for `steelgum_validate`.
pub(super) fn scene_errors(
    library: &Result<Option<MaterialLibrary>, String>,
    scene_path: &Path,
    scene: &steelgum::Scene,
) -> Option<Value> {
    let library = library.as_ref().ok()?;
    check_references(library.as_ref(), scene).err().map(
        |error| json!({"scene": scene_path, "kind": "materials", "message": error.to_string()}),
    )
}

/// Load the library for `steelgum_validate`, reporting a bad library once.
pub(super) fn load_for_validation(root: &Path) -> Result<Option<MaterialLibrary>, String> {
    MaterialLibrary::load(root).map_err(|error| error.to_string())
}

fn library_sha256(text: Option<&str>) -> Option<String> {
    text.map(scene_sha256)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListArgs {
    scene: Option<PathBuf>,
}

fn list(root: &Path, args: ListArgs) -> Result<Value> {
    let loaded = MaterialLibrary::load_with_text(root)?;
    let scene_path = match args.scene {
        Some(path) => path,
        None => manifest(root)?.scene,
    };
    let file = read_scene(root, &scene_path)?;
    let mut users: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for object in file.scene.objects() {
        if let Some(material) = &object.material {
            users.entry(material).or_default().push(&object.id);
        }
    }
    let (library, text) = loaded.unzip();
    let missing = check_references(library.as_ref(), &file.scene)
        .err()
        .map(|error| error.to_string());
    Ok(json!({
        "file": MATERIALS_FILE,
        "working_sha256": library_sha256(text.as_deref()),
        "materials": library.as_ref().map(|library| &library.materials),
        "scene": scene_path,
        "scene_sha256": scene_sha256(&file.text),
        "objects_by_material": users,
        "reference_error": missing,
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EditArgs {
    /// The library's `working_sha256`, or `None` when the project has no library yet.
    expected_sha256: Option<String>,
    material: SurfaceMaterial,
}

fn edit(root: &Path, args: EditArgs) -> Result<Value> {
    // Read the raw text: replacing a material can repair a library whose texture is missing.
    let current = match std::fs::read_to_string(root.join(MATERIALS_FILE)) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => {
            return Err(error).with_context(|| format!("Could not read {MATERIALS_FILE}"));
        }
    };
    ensure!(
        library_sha256(current.as_deref()) == args.expected_sha256,
        "{MATERIALS_FILE} changed since it was read. Call steelgum_materials again and retry with its working_sha256."
    );
    let id = args.material.id.clone();
    let receipt = save_material(root, current.as_deref(), args.material)?;
    let library = MaterialLibrary::parse(&receipt.after)?;
    Ok(json!({
        "applied": true,
        "created": receipt.created,
        "file": MATERIALS_FILE,
        "working_sha256": scene_sha256(&receipt.after),
        "material": library.material(&id),
        "undo": "The file was written directly. Use Git to revert it.",
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AssignArgs {
    scene: PathBuf,
    expected_sha256: String,
    #[serde(default)]
    objects: Vec<String>,
    #[serde(default)]
    groups: Vec<String>,
    /// A material ID, or `None` to return the objects to their flat colour.
    material: Option<String>,
}

fn assign(root: &Path, args: AssignArgs) -> Result<Value> {
    let file = read_scene(root, &args.scene)?;
    ensure!(
        scene_sha256(&file.text) == args.expected_sha256,
        "{} changed since it was read. Call steelgum_scene again and retry with its working_sha256.",
        args.scene.display()
    );
    let mut ids = args.objects.clone();
    for group in &args.groups {
        ensure!(
            file.scene.group(group).is_some(),
            "{} has no group {group:?}",
            args.scene.display()
        );
        ids.extend(
            file.scene
                .group_objects(group)
                .into_iter()
                .map(|object| object.id.clone()),
        );
    }
    ensure!(!ids.is_empty(), "Name at least one object or group");
    let mut seen = std::collections::HashSet::new();
    ids.retain(|id| seen.insert(id.clone()));
    let receipt = apply_scene_edit(
        root,
        &args.scene,
        &file.text,
        SceneEdit::Material {
            ids: ids.clone(),
            material: args.material.clone(),
        },
    )?;
    Ok(json!({
        "applied": true,
        "scene": args.scene,
        "object_ids": ids,
        "material": args.material,
        "working_sha256": scene_sha256(&receipt.after),
        "changed": receipt.after != receipt.before,
        "undo": "The file was written directly; an open Steelgum window reloads it. Use Git to revert it.",
    }))
}

pub(super) fn definitions() -> Vec<Value> {
    let sha = json!({"type": "string", "pattern": "^[a-f0-9]{64}$"});
    let rgb = json!({"type": "array", "items": {"type": "integer", "minimum": 0, "maximum": 255}, "minItems": 3, "maxItems": 3});
    let texture = json!({"type": "string", "minLength": 1, "pattern": "\\.png$"});
    vec![
        json!({
            "name": MATERIALS_TOOL,
            "description": "List the project's surface materials from materials.json, with its working_sha256, and which objects in a scene use each one. Defaults to the starting scene.",
            "inputSchema": {
                "type": "object", "additionalProperties": false,
                "properties": {"scene": {"type": "string", "minLength": 1, "description": "Project-relative scene path."}}
            },
            "annotations": {"readOnlyHint": true},
        }),
        json!({
            "name": EDIT_MATERIAL_TOOL,
            "description": "Add a surface material to materials.json, or replace the one with the same id. The whole library, including every texture file, is validated before writing. Pass working_sha256 from steelgum_materials as expected_sha256, or null when the project has no materials.json yet. Check the result with steelgum_render's materials swatches.",
            "inputSchema": {
                "type": "object", "additionalProperties": false,
                "required": ["expected_sha256", "material"],
                "properties": {
                    "expected_sha256": {"anyOf": [sha, {"type": "null"}]},
                    "material": {
                        "type": "object", "additionalProperties": false,
                        "required": ["id", "name", "roughness", "uv"],
                        "properties": {
                            "id": {"type": "string", "pattern": "^[a-z0-9_-]+$"},
                            "name": {"type": "string", "minLength": 1, "maxLength": 128},
                            "base_color": {"description": "sRGB factor multiplied with the base colour texture. Default white.", "allOf": [rgb]},
                            "object_tint": {"type": "boolean", "description": "Also multiply by each object's own color, for painted surfaces."},
                            "roughness": {"type": "number", "minimum": 0, "maximum": 1, "description": "Multiplied with the ORM texture's green channel; use 1 with an ORM texture."},
                            "metallic": {"type": "number", "minimum": 0, "maximum": 1, "description": "Multiplied with the ORM texture's blue channel."},
                            "textures": {
                                "type": "object", "additionalProperties": false,
                                "description": "Project-relative 8-bit PNG files.",
                                "properties": {
                                    "base_color": {"description": "sRGB albedo.", "allOf": [texture]},
                                    "normal": {"description": "Tangent-space normal map, OpenGL convention (green up).", "allOf": [texture]},
                                    "orm": {"description": "Linear occlusion (R), roughness (G) and metallic (B).", "allOf": [texture]}
                                }
                            },
                            "uv": {
                                "type": "object", "additionalProperties": false,
                                "required": ["projection", "tile_size"],
                                "properties": {
                                    "projection": {"enum": ["world_box", "object_box"], "description": "world_box continues the pattern across neighbouring boxes; object_box measures from the object's corner so it moves with the object."},
                                    "tile_size": {"type": "number", "minimum": 0.01, "maximum": 1000, "description": "Metres covered by one texture repeat."}
                                }
                            }
                        }
                    }
                }
            },
            "annotations": {"readOnlyHint": false, "idempotentHint": true, "openWorldHint": false},
        }),
        json!({
            "name": ASSIGN_MATERIAL_TOOL,
            "description": "Set the surface material of scene objects, listed directly or through groups, in one edit. Pass the scene's working_sha256 from steelgum_scene; a changed file is rejected. material null returns the objects to their flat color. The scene is raised to version 5 if needed.",
            "inputSchema": {
                "type": "object", "additionalProperties": false,
                "required": ["scene", "expected_sha256", "material"],
                "properties": {
                    "scene": {"type": "string", "minLength": 1},
                    "expected_sha256": sha,
                    "objects": {"type": "array", "items": {"type": "string", "minLength": 1}},
                    "groups": {"type": "array", "items": {"type": "string", "minLength": 1}, "description": "Group IDs; every object inside them, including nested groups."},
                    "material": {"type": ["string", "null"], "description": "A material ID from steelgum_materials, or null."}
                }
            },
            "annotations": {"readOnlyHint": false, "idempotentHint": true, "openWorldHint": false},
        }),
    ]
}
