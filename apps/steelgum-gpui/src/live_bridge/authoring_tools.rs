//! MCP tools that author project data: scene batches and JSON documents.
//!
//! Each tool calls the `steelgum` command the editor uses
//! (`scene_ops::apply_scene_ops` and `documents::edit`), so an agent's edit
//! is validated, checked against the revision it read and written once.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use serde::Deserialize;
use serde_json::{Value, json};
use steelgum::documents;
use steelgum::json_patch::PatchOp;
use steelgum::scene_links::read_scene;
use steelgum::scene_ops::{SceneOp, SceneOpsReceipt, apply_scene_ops};

use super::client::query_window_at;
use super::{Query, window_project};
use crate::editor::scene_sha256;

mod dry_run;

pub(super) const EDIT_SCENE_TOOL: &str = "steelgum_edit_scene";
pub(super) const DOCUMENTS_TOOL: &str = "steelgum_documents";
pub(super) const EDIT_DOCUMENT_TOOL: &str = "steelgum_edit_document";

/// Run an authoring tool, or return `None` for another tool's name.
pub(super) fn call(
    name: &str,
    arguments: Value,
    root: impl FnOnce() -> Result<PathBuf>,
    state: impl FnOnce() -> Result<PathBuf>,
) -> Option<Result<Value>> {
    Some(match name {
        EDIT_SCENE_TOOL => parse(arguments).and_then(|args: EditSceneArgs| {
            if args.dry_run {
                return dry_run::plan_scene(&root()?, &args.scene, &args.expected_sha256, args.ops);
            }
            edit_scene(
                &root()?,
                &state()?,
                &args.scene,
                &args.expected_sha256,
                args.ops,
            )
        }),
        DOCUMENTS_TOOL => {
            parse(arguments).and_then(|args: DocumentsArgs| read_documents(&root()?, args))
        }
        EDIT_DOCUMENT_TOOL => parse(arguments).and_then(|args: EditDocumentArgs| {
            if args.dry_run {
                return dry_run::plan_document(
                    &root()?,
                    &args.document,
                    args.expected_sha256.as_deref(),
                    args.initial.as_ref(),
                    &args.patch,
                );
            }
            let receipt = documents::edit(
                &root()?,
                &args.document,
                args.expected_sha256.as_deref(),
                args.initial.as_ref(),
                &args.patch,
            )?;
            Ok(serde_json::to_value(receipt)?)
        }),
        _ => return None,
    })
}

fn parse<T: for<'de> Deserialize<'de>>(arguments: Value) -> Result<T> {
    Ok(serde_json::from_value(arguments)?)
}

/// The activity log line for a successful change.
pub(super) fn summary(name: &str, value: &Value) -> Option<String> {
    let text = super::activity::shown;
    let count = |value: &Value| value.as_array().map_or(0, Vec::len);
    if value["dry_run"] == true {
        return None;
    }
    match name {
        EDIT_SCENE_TOOL => Some(format!(
            "Edited {}: {} created, {} changed, {} deleted{}",
            text(&value["scene"]),
            count(&value["created"]),
            count(&value["changed"]),
            count(&value["deleted"]),
            if value["through_window"] == true {
                " through the open window"
            } else {
                ""
            }
        )),
        EDIT_DOCUMENT_TOOL => Some(format!(
            "{} {}",
            if value["created"] == true {
                "Created"
            } else {
                "Edited"
            },
            text(&value["path"])
        )),
        _ => None,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EditSceneArgs {
    scene: PathBuf,
    expected_sha256: String,
    ops: Value,
    #[serde(default)]
    dry_run: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DocumentsArgs {
    document: Option<String>,
    #[serde(default)]
    pointer: String,
    /// A registered kind ID, to describe that kind with its schema.
    kind: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EditDocumentArgs {
    document: String,
    expected_sha256: Option<String>,
    initial: Option<Value>,
    #[serde(default)]
    patch: Vec<PatchOp>,
    #[serde(default)]
    dry_run: bool,
}

/// Apply a scene batch through the open window when it shows the scene, so
/// it enters the window's Undo history, and otherwise write the file.
pub(crate) fn edit_scene(
    root: &Path,
    state: &Path,
    scene: &Path,
    expected_sha256: &str,
    ops: Value,
) -> Result<Value> {
    // Parse here too, so a malformed batch fails the same way with or without a window.
    let parsed: Vec<SceneOp> =
        serde_json::from_value(ops.clone()).context("Invalid scene operations")?;
    // The window applies the batch only when it shows this scene from this
    // project, and otherwise answers that it did not, so the file is written here.
    let request = window_project::request(
        Some(root),
        Query::EditScene {
            worktree: root.to_owned(),
            scene: scene.to_owned(),
            expected_sha256: expected_sha256.to_owned(),
            ops,
        },
    );
    if let Some(reply) = query_window_at(state, &request)?.filter(|reply| reply["applied"] == true)
    {
        return Ok(reply);
    }
    let file = read_scene(root, scene)?;
    anyhow::ensure!(
        scene_sha256(&file.text) == expected_sha256,
        "{} changed since it was read. Call steelgum_scene again and retry with its working_sha256.",
        scene.display()
    );
    let receipt = apply_scene_ops(root, scene, &file.text, &parsed)?;
    scene_ops_reply(scene, &receipt, false)
}

/// The reply to a scene batch: what changed and the new fingerprint.
pub(crate) fn scene_ops_reply(
    scene: &Path,
    receipt: &SceneOpsReceipt,
    through_window: bool,
) -> Result<Value> {
    let after = steelgum::Scene::from_json(&receipt.after)?;
    let before = steelgum::Scene::from_json(&receipt.before)?;
    let touched: Vec<_> = receipt
        .created
        .iter()
        .chain(&receipt.changed)
        .filter_map(|id| after.object(id))
        .collect();
    let groups: Vec<_> = receipt
        .created
        .iter()
        .chain(&receipt.changed)
        .filter_map(|id| after.group(id))
        .collect();
    Ok(json!({
        "applied": true,
        "scene": scene,
        "working_sha256": scene_sha256(&receipt.after),
        "scene_uuid": after.uuid(),
        "created": records(&after, &receipt.created)?,
        "changed": records(&after, &receipt.changed)?,
        "deleted": records(&before, &receipt.deleted)?,
        "emptied_groups": records(&before, &receipt.emptied_groups)?,
        "notes": receipt.notes(),
        "select": receipt.select,
        "objects": touched,
        "groups": groups,
        "dangling": receipt.dangling,
        "through_window": through_window,
        "undo": if through_window {
            "The open Steelgum window recorded this edit in its Undo history."
        } else {
            "No Steelgum window showed this scene, so the file was written directly. Use Git to revert it."
        },
    }))
}

/// Each object or group a batch named, as `{id, uuid}` from the scene
/// that holds it.
fn records(scene: &steelgum::Scene, labels: &[String]) -> Result<Vec<Value>> {
    labels
        .iter()
        .map(|label| {
            let uuid = scene
                .uuid_of(label)
                .with_context(|| format!("The batch reported {label:?}, which the scene lacks"))?;
            Ok(json!({"id": label, "uuid": uuid}))
        })
        .collect()
}

fn read_documents(root: &Path, args: DocumentsArgs) -> Result<Value> {
    let kinds = documents::project_kinds(root)?;
    if let Some(id) = args.kind {
        anyhow::ensure!(
            args.document.is_none(),
            "Pass either document or kind, not both"
        );
        return kinds
            .get(&id)
            .map(steelgum::kinds::Kind::describe)
            .with_context(|| format!("No document kind {id:?}. Call steelgum_documents without arguments to list the kinds"));
    }
    let Some(name) = args.document else {
        return Ok(json!({
            "documents": documents::list(root)?,
            "kinds": kinds.iter().map(steelgum::kinds::Kind::summary).collect::<Vec<_>>(),
        }));
    };
    let read = documents::read(root, &name)?;
    let value = read
        .node
        .pointer(&args.pointer)
        .with_context(|| format!("{name} has nothing at {:?}", args.pointer))?
        .to_value()?;
    Ok(json!({
        "document": read.document,
        "path": read.path,
        "kind": read.kind,
        "sha256": read.sha256,
        "pointer": args.pointer,
        "value": value,
    }))
}

/// The mover and interactable fields, from the engine's schemas; null clears one.
pub(super) fn logic_schemas() -> (Value, Value) {
    let nullable = |schema: Value| json!({"anyOf": [schema, {"type": "null"}]});
    (
        nullable(steelgum::logic::Mover::schema()),
        nullable(steelgum::interaction::InteractableInput::input_schema()),
    )
}

/// The collision layers an object blocks, as tool inputs give them.
pub(super) fn blocks_schema() -> Value {
    let mut schema = steelgum::json_schema::inline_schema::<steelgum::CollisionLayers>();
    schema["description"] = json!(
        "The collision layers the object blocks, each at most once: movement (characters and bodies collide), camera (camera probes stop), projectiles (fired things and hit rays stop). [] blocks nothing. Replaces the whole list."
    );
    schema
}

pub(super) fn definitions() -> Vec<Value> {
    let vector =
        json!({"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3});
    let ids = json!({"type": "array", "items": {"type": "string"}, "minItems": 1});
    let properties = json!({
        "type": "object",
        "description": "Typed properties declared in steelgum.json object_properties. In set_object and set_group, null removes one.",
        "additionalProperties": {"type": ["number", "string", "boolean", "null"]}
    });
    let color = json!({"type": "array", "items": {"type": "integer", "minimum": 0, "maximum": 255}, "minItems": 3, "maxItems": 3});
    let material = json!({"type": ["string", "null"], "description": "A surface material ID from steelgum_materials; null clears it."});
    let (mover, interactable) = logic_schemas();
    let blocks = blocks_schema();
    // Built apart from the tool, whose schema would exceed json!'s recursion limit.
    let op = json!({
        "type": "object", "required": ["op"],
        "properties": {
            "op": {"enum": ["create_object", "duplicate_object", "set_object", "delete_object",
                            "create_group", "set_group", "assign", "ungroup", "delete_group",
                            "duplicate_group", "move", "rotate", "set_environment"]},
            "id": {"type": "string"}, "new_id": {"type": "string"},
            "name": {"type": "string"},
            "center": vector, "size": vector, "offset": vector,
            "rotation": {"type": ["array", "null"], "items": {"type": "number"}, "minItems": 3, "maxItems": 3},
            "color": color,
            "blocks": blocks,
            "behavior": {"type": ["object", "null"]},
            "material": material,
            "mover": mover,
            "interactable": interactable,
            "light": {"type": ["object", "null"], "description": "A point or spot light cast from the object's centre; null clears it."},
            "environment": {"type": ["object", "null"], "description": "The scene's sun, ambient light, sky and fog; null removes it."},
            "properties": properties,
            "group": {"type": ["string", "null"]},
            "parent": {"type": "string"},
            "members": ids, "ids": ids,
            "yaw_degrees": {"type": "number"},
            "pivot": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2}
        }
    });
    vec![
        json!({
            "name": EDIT_SCENE_TOOL,
            "description": "Apply a batch of scene operations all or nothing. Pass working_sha256 from steelgum_scene; a changed file is rejected. Operations apply in order, each seeing the earlier ones. An operation fails on its own only when an ID it names is missing, a new ID is taken or invalid, or a group would hold itself; the error names the operation's index. The scene rules are checked once, on the whole result, before one write, so a batch may pass through an invalid scene: give a door a mover and switch its trigger to activate in one batch. Unchanged objects keep their exact text. Operations by `op`:\n\
        - create_object: id, center, size; optional name, color, blocks (default every layer), rotation, behavior, properties, material, mover, interactable, light, group\n\
        - duplicate_object: id; optional new_id, name, offset (default: beside it along X)\n\
        - set_object: id; any of name, center, size, color, blocks, rotation, behavior, properties, material, mover, interactable, light (null clears rotation, behavior, material, mover, interactable or light)\n\
        - delete_object: id. A delete must leave nothing naming the object: a trigger left in the result that opens it is refused from the deleter's side, and references in other documents (playtest routes, steelgum.json, other scenes' exits), found by the steelgum_find_references search, are listed under dangling and refuse the write until they are removed. A dry run lists them without refusing\n\
        - create_group: members; optional id, name, parent, properties\n\
        - set_group: id; optional name, properties\n\
        - assign: members, group (null takes them out of their groups)\n\
        - ungroup: group (members join its parent); delete_group: group (and everything in it)\n\
        - duplicate_group: group; optional offset, name\n\
        - move: ids, offset; rotate: ids, yaw_degrees, optional pivot [x, z] (default: their centre)\n\
        - set_environment: environment (null removes it, so the project's lighting applies)\n\
        rotation is [x, y, z] degrees applied as yaw (y), then pitch (x), then roll (z); size is along the rotated axes. blocks lists the collision layers an object stops, in any order and each once: \"movement\" (characters and bodies), \"camera\" (camera probes) and \"projectiles\" (fired things and hit rays); [] blocks nothing, and [\"camera\"] makes a ceiling the camera stops at but the player passes. Behaviors: {\"kind\":\"activate\",\"target\":ID,\"on\":\"enter\" or \"interact\"} activates the target's mover while the player is inside this object, which must not block movement, or each time the player uses this object's interactable; {\"kind\":\"open_door_on_enter\",\"target\":ID,\"lift\":M} lifts a target that blocks movement and has no mover at once; {\"kind\":\"enter_scene\",\"scene\":PATH,\"arrival\":ID}. A target, scene or arrival may be a label (or scene path) or a UUID; the scene stores UUIDs, so a batch can create a door and its trigger together. A mover moves its object and collider when activated; an interactable shows a prompt naming its input action's key and sends an interaction when the action is pressed; its action is an input action's label or UUID from steelgum.json's input section, stored as the UUID (their fields are in the schema). Lights: {\"kind\":\"point\",\"color\":RGB,\"intensity\":LUMENS,\"range\":M} or {\"kind\":\"spot\",...,\"cone_degrees\":D}, a spot shining along the object's local -Y. Environment: {\"sun\":{\"position\":{\"kind\":\"time_of_day\",\"hour\":H,\"latitude_degrees\":L,\"day_of_year\":N,\"north_degrees\":D} or {\"kind\":\"direction\",\"from\":[x,y,z]},\"color\":RGB,\"illuminance\":LUX,\"shadows\":B},\"ambient\":{\"color\":RGB,\"brightness\":N},\"sky\":{\"kind\":\"color\",\"color\":RGB} or {\"kind\":\"gradient\",\"zenith\":RGB,\"horizon\":RGB},\"fog\":{\"color\":RGB,\"start\":M,\"end\":M}}. Every object and group gets a UUID when created or duplicated; never send one. Problems name a JSON Pointer, such as /objects/3/mover/speed. If an open Steelgum window shows the scene, the batch enters its Undo history.",
            "inputSchema": {
                "type": "object", "additionalProperties": false,
                "required": ["scene", "expected_sha256", "ops"],
                "properties": {
                    "scene": {"type": "string", "minLength": 1},
                    "expected_sha256": {"type": "string", "pattern": "^[a-f0-9]{64}$"},
                    "ops": {
                        "type": "array", "minItems": 1, "maxItems": steelgum::scene_ops::MAX_SCENE_OPS,
                        "items": op
                    },
                    "dry_run": {"type": "boolean", "description": "Check the batch and return what it would change, with `before` beside the new `objects` and `groups`, without writing."}
                }
            },
            "annotations": {"readOnlyHint": false, "idempotentHint": false, "openWorldHint": false},
        }),
        json!({
            "name": DOCUMENTS_TOOL,
            "description": "List the project's editable JSON documents and the registered document kinds, read one document with its sha256, or describe one kind with its JSON Schema. Documents are steelgum.json, playtests/NAME.json routes, engine data assets of a registered kind (such as materials.json, or a file by a path its kind's name patterns match, such as assets/door.preview.json, which the list does not enumerate), and data listed in steelgum.json data_documents (by ID for a file, or FOLDER/NAME.json for a folder). Every data_documents entry names its files' registered kind: an engine kind such as steelgum.sound-bank, or a game kind GAME.NAME that steelgum.json declares under game.kinds, whose JSON Schema is schemas/GAME.NAME/v1.json in the project and whose files start with the header {\"kind\": \"GAME.NAME\", \"version\": 1}. pointer is an RFC 6901 JSON Pointer; inside arrays a token KEY=VALUE selects the item whose KEY field equals VALUE, for example /weapons/id=m4a1.",
            "inputSchema": {
                "type": "object", "additionalProperties": false,
                "properties": {
                    "document": {"type": "string", "minLength": 1},
                    "pointer": {"type": "string", "description": "Return only this part. Defaults to the whole document."},
                    "kind": {"type": "string", "minLength": 1, "description": "A kind ID from the list, such as steelgum.surface-materials: returns its version, location and schema, to author a new document."}
                }
            },
            "annotations": {"readOnlyHint": true},
        }),
        json!({
            "name": EDIT_DOCUMENT_TOOL,
            "description": "Patch a JSON document from steelgum_documents. Pass its sha256; a changed file is rejected. Omit expected_sha256 to create a new playtest route or folder document from initial, then patch. The result is checked with Steelgum's rules (steelgum.json must load, including input binding conflicts; a route's scene and objects must exist), then the game's check command, before one write that keeps unchanged text. A document of a registered kind is checked against its kind's schema and rules; an older version is refused and names steelgum --upgrade-project, and a patch that changes `kind` or `version` is refused. Identity: never send a `uuid` for a new record or a new file; every new record, and a new file of a kind that stores its own file `uuid` (such as a preview model), gets a minted UUID, listed under `identity` with action minted (provisional in a dry run, because the real edit mints its own). A patch that changes or removes an existing record's or file's `uuid`, or leaves a record without the `uuid` it had (such as an upsert of a whole record that omits it), is refused; a copied record must drop its `uuid` to get a new one. A reference field may hold a label or a UUID: a label is resolved to the UUID of the record it names (in the same document when the document defines that kind of record, such as an input action's context; a project file by its path through its .uid sidecar; anything else through the project index) and listed under `identity` with action resolved, giving id and uuid. Patch operations are RFC 6902 (add, remove, replace, move, copy, test) plus upsert {path, key, value}, which replaces the array item whose key matches or appends, and merge {path, value}, an RFC 7396 merge where null removes a field. The result lists each written value before and after in `changes`.",
            "inputSchema": {
                "type": "object", "additionalProperties": false,
                "required": ["document"],
                "properties": {
                    "document": {"type": "string", "minLength": 1},
                    "expected_sha256": {"type": "string", "pattern": "^[a-f0-9]{64}$"},
                    "initial": {"description": "The starting content of a new document. Defaults to {}, or {\"version\": N} for a registered kind."},
                    "dry_run": {"type": "boolean", "description": "Run every check and return `changes`, the planned text and planned_sha256 without writing."},
                    "patch": {
                        "type": "array",
                        "items": {
                            "type": "object", "required": ["op", "path"],
                            "properties": {
                                "op": {"enum": ["add", "remove", "replace", "move", "copy", "test", "upsert", "merge"]},
                                "path": {"type": "string"}, "from": {"type": "string"},
                                "key": {"type": "string"}, "value": {}
                            }
                        }
                    }
                }
            },
            "annotations": {"readOnlyHint": false, "idempotentHint": false, "openWorldHint": false},
        }),
    ]
}

#[cfg(test)]
#[path = "authoring_tools_tests.rs"]
mod tests;
