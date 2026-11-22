//! MCP tools that read and edit a project folder without a running window.
//!
//! Each tool calls the same Steelgum operations as the editor: manifest
//! discovery, scene parsing, link and binding validation, and validated scene
//! edits that reject stale files.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, anyhow, ensure};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use steelgum::gameplay_bindings::validate_gameplay_bindings;
use steelgum::project::ProjectManifest;
use steelgum::scene_edit::{ObjectProperties, SceneEdit, apply_scene_edit};
use steelgum::scene_links::{LinkedScenes, read_scene};

use super::{PropertyChanges, Query, query_window_at};
use crate::editor::{capture_game, discover_scenes, playtest_routes, run_playtest, scene_sha256};
use crate::{agent_activity, review_flags};

pub(super) const PROJECT_TOOL: &str = "steelgum_project";
pub(super) const SCENE_TOOL: &str = "steelgum_scene";
pub(super) const VALIDATE_TOOL: &str = "steelgum_validate";
pub(super) const EDIT_TOOL: &str = "steelgum_edit_object";
pub(super) const FLAGS_TOOL: &str = "steelgum_flags";
pub(super) const RESOLVE_FLAG_TOOL: &str = "steelgum_resolve_flag";
pub(super) const RUN_PLAYTEST_TOOL: &str = "steelgum_run_playtest";
pub(super) const PLAY_TOOL: &str = "steelgum_play";

/// The project folder and local state that headless tools act on.
pub(crate) struct ProjectContext {
    root: Result<PathBuf, String>,
    state: Option<PathBuf>,
}

impl ProjectContext {
    /// Use an explicit project folder, or the folder the agent started the server in.
    pub(crate) fn new(project: Option<PathBuf>) -> Self {
        let root = project
            .map_or_else(std::env::current_dir, Ok)
            .map_err(|error| format!("Could not read the MCP server's folder: {error}"))
            .and_then(|folder| {
                let root = folder
                    .canonicalize()
                    .map_err(|error| format!("Could not open {}: {error}", folder.display()))?;
                match ProjectManifest::discover(&root) {
                    Ok(Some(_)) => Ok(root),
                    Ok(None) => Err(format!(
                        "{} has no steelgum.json. Start the MCP server in a game folder or pass --project PATH.",
                        root.display()
                    )),
                    Err(error) => Err(format!("{}: {error}", root.display())),
                }
            });
        Self {
            root,
            state: crate::editor::state_directory(),
        }
    }

    #[cfg(test)]
    pub(super) fn at(root: &Path, state: &Path) -> Self {
        Self {
            root: Ok(root.to_owned()),
            state: Some(state.to_owned()),
        }
    }

    fn root(&self) -> Result<&Path> {
        self.root.as_deref().map_err(|error| anyhow!("{error}"))
    }

    fn state(&self) -> Result<&Path> {
        self.state
            .as_deref()
            .context("No Steelgum state directory is available")
    }
}

/// Run a headless tool, or return `None` when the name belongs to another tool set.
pub(super) fn call(
    name: &str,
    arguments: Map<String, Value>,
    context: &ProjectContext,
) -> Option<Result<Value>> {
    let arguments = Value::Object(arguments);
    let root = || context.root();
    Some(match name {
        PROJECT_TOOL => no_arguments(&arguments).and_then(|()| project(root()?)),
        SCENE_TOOL => parse(arguments).and_then(|args| scene(root()?, args)),
        VALIDATE_TOOL => no_arguments(&arguments).and_then(|()| validate(root()?)),
        EDIT_TOOL => parse(arguments).and_then(|args| edit_object(root()?, context.state()?, args)),
        FLAGS_TOOL => parse(arguments).and_then(|args| flags(context, args)),
        RESOLVE_FLAG_TOOL => parse(arguments).and_then(|args| resolve_flag(context, args)),
        RUN_PLAYTEST_TOOL => parse(arguments).and_then(|args: PlaytestArgs| {
            run_playtest(root()?, context.state()?, &args.route, args.release)
        }),
        PLAY_TOOL => parse(arguments).and_then(|args: PlayArgs| {
            capture_game(
                root()?,
                context.state()?,
                args.scene.as_deref(),
                args.shots,
                args.release,
            )
        }),
        _ => return None,
    })
    .map(|result| log_activity(context, name, result))
}

/// Record a successful change for the Agent Access page.
///
/// A logging failure is reported beside the result, because the change itself happened.
fn log_activity(context: &ProjectContext, name: &str, result: Result<Value>) -> Result<Value> {
    let mut value = result?;
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let summary = match name {
        EDIT_TOOL => format!(
            "Edited {} in {}{}",
            text(&value["object_id"]),
            text(&value["scene"]),
            if value["undo"]
                .as_str()
                .is_some_and(|undo| undo.contains("Undo history"))
            {
                " through the open window"
            } else {
                ""
            }
        ),
        RESOLVE_FLAG_TOOL => format!(
            "Resolved {}: {}",
            text(&value["flag"]["id"]),
            text(&value["flag"]["resolution"]["note"])
        ),
        PLAY_TOOL => format!(
            "Captured {} game view(s)",
            value["captures"].as_array().map_or(0, Vec::len)
        ),
        RUN_PLAYTEST_TOOL => format!(
            "Playtest {} {}",
            text(&value["result"]["route"]),
            if value["passed"] == true {
                "passed"
            } else {
                "failed"
            }
        ),
        _ => return Ok(value),
    };
    let recorded = context
        .root()
        .and_then(|root| agent_activity::record(context.state()?, root, name, summary));
    if let Err(error) = recorded {
        value["activity_log_error"] = json!(format!("{error:#}"));
    }
    Ok(value)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlayArgs {
    scene: Option<PathBuf>,
    shots: Vec<Value>,
    #[serde(default)]
    release: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlaytestArgs {
    route: PathBuf,
    #[serde(default)]
    release: bool,
}

fn no_arguments(arguments: &Value) -> Result<()> {
    ensure!(
        arguments.as_object().is_some_and(Map::is_empty),
        "This tool takes no arguments"
    );
    Ok(())
}

fn parse<T: for<'de> Deserialize<'de>>(arguments: Value) -> Result<T> {
    Ok(serde_json::from_value(arguments)?)
}

fn manifest(root: &Path) -> Result<ProjectManifest> {
    ProjectManifest::discover(root)?.context("The project's steelgum.json is missing")
}

fn project(root: &Path) -> Result<Value> {
    let manifest = manifest(root)?;
    let scenes = discover_scenes(root, &manifest.scene, &manifest.scene)?;
    let playtests = playtest_routes(root)?;
    Ok(json!({
        "worktree": root,
        "scenes": scenes,
        "playtests": playtests,
        "manifest": manifest,
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SceneArgs {
    scene: Option<PathBuf>,
    id_prefix: Option<String>,
}

fn scene(root: &Path, args: SceneArgs) -> Result<Value> {
    let path = match args.scene {
        Some(path) => path,
        None => manifest(root)?.scene,
    };
    let file = read_scene(root, &path)?;
    let prefix = args.id_prefix.unwrap_or_default();
    let objects: Vec<_> = file
        .scene
        .objects()
        .iter()
        .filter(|object| object.id.starts_with(&prefix))
        .collect();
    Ok(json!({
        "scene": path,
        "working_sha256": scene_sha256(&file.text),
        "object_count": file.scene.objects().len(),
        "objects": objects,
        "groups": file.scene.groups(),
    }))
}

fn validate(root: &Path) -> Result<Value> {
    let manifest = manifest(root)?;
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let rendering = manifest.rendering.clone();
    let hidden = |id: &str| {
        rendering
            .as_deref()
            .is_some_and(|rendering| rendering.editor_only(id))
    };
    for path in discover_scenes(root, &manifest.scene, &manifest.scene)? {
        match read_scene(root, &path) {
            Ok(file) => {
                if let Err(error) = steelgum::object_properties::validate_scene(
                    &manifest.object_properties,
                    &file.scene,
                ) {
                    errors.push(json!({
                        "scene": path,
                        "kind": "object_properties",
                        "message": error.to_string(),
                    }));
                }
                warnings.extend(file.scene.rendered_coplanar_overlaps(hidden).map(|[a, b]| {
                    json!({
                        "scene": path,
                        "kind": "coplanar_faces",
                        "objects": [a.id, b.id],
                        "message": "These boxes share an outward face on the same plane and can flicker.",
                    })
                }))
            }
            Err(error) => errors.push(json!({"scene": path, "message": error.to_string()})),
        }
    }
    match LinkedScenes::load(root, &manifest.scene) {
        Ok(linked) => {
            if let Err(error) =
                validate_gameplay_bindings(root, &manifest.gameplay_bindings, &linked)
            {
                errors.push(json!({"kind": "gameplay_binding", "message": error.to_string()}));
            }
        }
        Err(error) => errors.push(json!({
            "scene": manifest.scene,
            "kind": "scene_links",
            "message": error.to_string(),
        })),
    }
    Ok(json!({
        "valid": errors.is_empty(),
        "errors": errors,
        "warnings": warnings,
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EditArgs {
    scene: PathBuf,
    expected_sha256: String,
    object_id: String,
    center: Option<[f32; 3]>,
    size: Option<[f32; 3]>,
    color: Option<[u8; 3]>,
    solid: Option<bool>,
    #[serde(default)]
    properties:
        std::collections::BTreeMap<String, Option<steelgum::object_properties::PropertyValue>>,
}

/// Edit through the open window when it shows this scene, otherwise write the file.
fn edit_object(root: &Path, state: &Path, args: EditArgs) -> Result<Value> {
    let changes = PropertyChanges {
        center: args.center,
        size: args.size,
        color: args.color,
        solid: args.solid,
        properties: args.properties,
    };
    ensure!(
        !changes.is_empty(),
        "Supply at least one of center, size, color, solid, or properties"
    );
    let live = query_window_at(
        state,
        Query::EditObject {
            worktree: root.to_owned(),
            scene: args.scene.clone(),
            expected_sha256: args.expected_sha256.clone(),
            object_id: args.object_id.clone(),
            changes: changes.clone(),
        },
    )?;
    if let Some(reply) = live.filter(|reply| reply["applied"] == true) {
        return Ok(reply);
    }
    let file = read_scene(root, &args.scene)?;
    ensure!(
        scene_sha256(&file.text) == args.expected_sha256,
        "{} changed since it was read. Call steelgum_scene again and retry with its working_sha256.",
        args.scene.display()
    );
    let object = file.scene.object(&args.object_id).with_context(|| {
        format!(
            "{} has no object {:?}",
            args.scene.display(),
            args.object_id
        )
    })?;
    let mut properties = ObjectProperties::from(object);
    changes.apply(&mut properties);
    let receipt = apply_scene_edit(
        root,
        &args.scene,
        &file.text,
        SceneEdit::Properties {
            id: args.object_id.clone(),
            properties,
        },
    )?;
    let saved = steelgum::Scene::from_json(&receipt.after)?;
    Ok(json!({
        "applied": true,
        "scene": args.scene,
        "object_id": args.object_id,
        "working_sha256": scene_sha256(&receipt.after),
        "before": object,
        "after": saved.object(&args.object_id),
        "undo": "No Steelgum window showed this scene, so the file was written directly. Use Git to revert it.",
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FlagArgs {
    #[serde(default)]
    include_resolved: bool,
}

fn flags(context: &ProjectContext, args: FlagArgs) -> Result<Value> {
    let root = context.root()?;
    let flags: Vec<_> = review_flags::list(context.state()?, root)?
        .into_iter()
        .filter(|flag| args.include_resolved || flag.resolution.is_none())
        .collect();
    Ok(json!({"worktree": root, "flags": flags}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ResolveArgs {
    flag_id: String,
    resolution: String,
}

fn resolve_flag(context: &ProjectContext, args: ResolveArgs) -> Result<Value> {
    let flag = review_flags::resolve(
        context.state()?,
        context.root()?,
        &args.flag_id,
        &args.resolution,
    )?;
    Ok(json!({"flag": flag}))
}

pub(super) fn definitions() -> Vec<Value> {
    let no_arguments = json!({"type": "object", "additionalProperties": false});
    let read_only = json!({"readOnlyHint": true});
    vec![
        json!({
            "name": PROJECT_TOOL,
            "description": "Read the project's steelgum.json manifest, scene files, and playtest routes. Works without a Steelgum window.",
            "inputSchema": no_arguments,
            "annotations": read_only,
        }),
        json!({
            "name": SCENE_TOOL,
            "description": "Read a saved scene's objects, groups, and working_sha256. Defaults to the starting scene. Works without a Steelgum window.",
            "inputSchema": {
                "type": "object", "additionalProperties": false,
                "properties": {
                    "scene": {"type": "string", "minLength": 1, "description": "Project-relative scene path."},
                    "id_prefix": {"type": "string", "description": "Only return objects whose ID starts with this text."}
                }
            },
            "annotations": read_only,
        }),
        json!({
            "name": VALIDATE_TOOL,
            "description": "Validate every project scene, the links reachable from the starting scene, and gameplay bindings. Also lists coplanar face warnings.",
            "inputSchema": no_arguments,
            "annotations": read_only,
        }),
        json!({
            "name": EDIT_TOOL,
            "description": "Change an object's center, size, color, solid flag or typed properties in a saved scene. Pass the working_sha256 from steelgum_scene; a changed file is rejected. If an open Steelgum window shows the scene, the edit goes through it and enters its Undo history; otherwise the file is written directly.",
            "inputSchema": {
                "type": "object", "additionalProperties": false,
                "required": ["scene", "expected_sha256", "object_id"],
                "properties": {
                    "scene": {"type": "string", "minLength": 1},
                    "expected_sha256": {"type": "string", "pattern": "^[a-f0-9]{64}$"},
                    "object_id": {"type": "string", "minLength": 1},
                    "center": {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3},
                    "size": {"type": "array", "items": {"type": "number", "exclusiveMinimum": 0}, "minItems": 3, "maxItems": 3},
                    "color": {"type": "array", "items": {"type": "integer", "minimum": 0, "maximum": 255}, "minItems": 3, "maxItems": 3},
                    "solid": {"type": "boolean"},
                    "properties": {
                        "type": "object",
                        "description": "Typed property changes, keyed by property ID from steelgum_project's object_properties. A value sets the property; null removes it.",
                        "additionalProperties": {"type": ["number", "string", "boolean", "null"]}
                    }
                }
            },
            "annotations": {"readOnlyHint": false, "idempotentHint": true, "openWorldHint": false},
        }),
        json!({
            "name": FLAGS_TOOL,
            "description": "List objects a person flagged for review in Steelgum, with their notes and the copied review request. Open flags only unless include_resolved is true.",
            "inputSchema": {
                "type": "object", "additionalProperties": false,
                "properties": {"include_resolved": {"type": "boolean"}}
            },
            "annotations": read_only,
        }),
        json!({
            "name": RUN_PLAYTEST_TOOL,
            "description": "Build the game with Cargo and run one playtest route from steelgum_project's playtests list. Returns pass or fail, the runner's report and the build and run log. The result also appears in Steelgum under Build Game → Playtests → History. Builds can take minutes.",
            "inputSchema": {
                "type": "object", "additionalProperties": false,
                "required": ["route"],
                "properties": {
                    "route": {"type": "string", "minLength": 1, "description": "Project-relative route, for example playtests/training-lane.json."},
                    "release": {"type": "boolean", "description": "Build with --release. Defaults to a debug build."}
                }
            },
            "annotations": {"readOnlyHint": false, "idempotentHint": true, "openWorldHint": false},
        }),
        json!({
            "name": PLAY_TOOL,
            "description": "Build the game and show each shot in a real game window: the player at a position, facing a direction, optionally aiming. Returns a screenshot of each shot inline, with the real lighting, models and HUD. Use it to check how a change looks in game. A small game window opens briefly on the desktop. Builds can take minutes.",
            "inputSchema": {
                "type": "object", "additionalProperties": false,
                "required": ["shots"],
                "properties": {
                    "scene": {"type": "string", "minLength": 1, "description": "Project-relative scene. Defaults to the starting scene."},
                    "release": {"type": "boolean"},
                    "shots": {
                        "type": "array", "minItems": 1, "maxItems": 8,
                        "items": {
                            "type": "object", "additionalProperties": false,
                            "required": ["name", "position"],
                            "properties": {
                                "name": {"type": "string", "pattern": "^[a-z0-9-]+$", "description": "Screenshot file stem."},
                                "position": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2, "description": "Player feet as world [x, z]."},
                                "yaw_degrees": {"type": "number", "description": "0 faces -Z, 90 faces -X."},
                                "pitch_degrees": {"type": "number", "minimum": -88, "maximum": 88},
                                "aim": {"type": "boolean", "description": "Raise the weapon to the sights."},
                                "weapon": {"type": "string", "minLength": 1, "description": "Game catalogue weapon to equip for this shot, such as m4a1."},
                                "stance": {"type": "string", "enum": ["stand", "crouch", "prone"], "description": "The player's stance for this shot. Default stand."},
                                "orbit": {
                                    "type": "object",
                                    "additionalProperties": false,
                                    "required": ["yaw_degrees", "distance"],
                                    "description": "Show the player's body from a camera circling them instead of their own view. Yaw 0 looks at their front, 90 at their left side; with aim, the body shoulders the weapon.",
                                    "properties": {
                                        "yaw_degrees": {"type": "number"},
                                        "pitch_degrees": {"type": "number", "minimum": -80, "maximum": 80},
                                        "distance": {"type": "number", "minimum": 0.5, "maximum": 20}
                                    }
                                },
                                "wait_frames": {"type": "integer", "minimum": 1, "description": "Frames before the screenshot. Default 45; the first shot waits at least 240 while assets load."}
                            }
                        }
                    }
                }
            },
            "annotations": {"readOnlyHint": true, "openWorldHint": false},
        }),
        json!({
            "name": RESOLVE_FLAG_TOOL,
            "description": "Mark a review flag as handled, with a short note saying what changed.",
            "inputSchema": {
                "type": "object", "additionalProperties": false,
                "required": ["flag_id", "resolution"],
                "properties": {
                    "flag_id": {"type": "string", "minLength": 1},
                    "resolution": {"type": "string", "minLength": 1, "maxLength": review_flags::MAX_RESOLUTION_CHARS}
                }
            },
            "annotations": {"readOnlyHint": false, "idempotentHint": false, "openWorldHint": false},
        }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCENE: &str = r#"{"version":1,"objects":[
  {"id":"player-start","center":[0,0.5,0],"size":[1,1,1],"color":[1,2,3],"solid":false},
  {"id":"wall-north","center":[0,1,-5],"size":[10,2,1],"color":[9,9,9],"solid":true}
]}
"#;

    fn project_folder() -> Result<(tempfile::TempDir, ProjectContext)> {
        let folder = tempfile::tempdir()?;
        let root = folder.path().join("game");
        std::fs::create_dir_all(root.join("scenes"))?;
        std::fs::write(
            root.join("steelgum.json"),
            r#"{"version":1,"name":"Test","scene":"scenes/room.json","runner":null,"assets":null,
                "object_properties":[{"id":"cover","label":"Cover","kind":"choice","choices":["screen","shield"]}]}"#,
        )?;
        std::fs::write(root.join("scenes/room.json"), SCENE)?;
        let root = root.canonicalize()?;
        let context = ProjectContext::at(&root, &folder.path().join("state"));
        Ok((folder, context))
    }

    fn run(context: &ProjectContext, name: &str, arguments: Value) -> Result<Value> {
        let Value::Object(arguments) = arguments else {
            unreachable!("test arguments are objects")
        };
        call(name, arguments, context).expect("a project tool")
    }

    #[test]
    fn reads_the_project_scene_and_validation() -> Result<()> {
        let (_folder, context) = project_folder()?;
        let project = run(&context, PROJECT_TOOL, json!({}))?;
        assert_eq!(project["manifest"]["name"], "Test");
        assert_eq!(project["scenes"], json!(["scenes/room.json"]));

        let scene = run(&context, SCENE_TOOL, json!({"id_prefix": "wall-"}))?;
        assert_eq!(scene["object_count"], 2);
        assert_eq!(scene["objects"][0]["id"], "wall-north");

        let report = run(&context, VALIDATE_TOOL, json!({}))?;
        assert_eq!(report["valid"], true);
        Ok(())
    }

    #[test]
    fn edits_an_object_and_rejects_a_stale_fingerprint() -> Result<()> {
        let (_folder, context) = project_folder()?;
        let scene = run(&context, SCENE_TOOL, json!({}))?;
        let sha = scene["working_sha256"].clone();
        let edit = json!({
            "scene": "scenes/room.json", "expected_sha256": sha,
            "object_id": "wall-north", "size": [12, 2, 1], "color": [200, 0, 0]
        });
        let edited = run(&context, EDIT_TOOL, edit.clone())?;
        assert_eq!(edited["after"]["size"], json!([12.0, 2.0, 1.0]));
        assert_eq!(edited["after"]["color"], json!([200, 0, 0]));
        assert_ne!(edited["working_sha256"], sha);

        let stale = run(&context, EDIT_TOOL, edit).unwrap_err().to_string();
        assert!(stale.contains("changed since it was read"), "{stale}");

        let fresh = edited["working_sha256"].clone();
        let typed = |value: Value| {
            json!({"scene": "scenes/room.json", "expected_sha256": fresh,
                   "object_id": "wall-north", "properties": {"cover": value}})
        };
        let wrong = run(&context, EDIT_TOOL, typed(json!("glass")))
            .unwrap_err()
            .to_string();
        assert!(wrong.contains("one of screen, shield"), "{wrong}");
        let set = run(&context, EDIT_TOOL, typed(json!("shield")))?;
        assert_eq!(set["after"]["properties"]["cover"], "shield");
        assert_eq!(run(&context, VALIDATE_TOOL, json!({}))?["valid"], true);

        let activity = agent_activity::recent(context.state()?, context.root()?, 5)?;
        assert_eq!(
            activity.len(),
            2,
            "only the two successful edits are logged"
        );
        assert_eq!(activity[0].summary, "Edited wall-north in scenes/room.json");
        Ok(())
    }

    #[test]
    fn lists_and_resolves_flags_for_the_project() -> Result<()> {
        let (folder, context) = project_folder()?;
        let root = context.root()?.to_owned();
        review_flags::record(
            &folder.path().join("state"),
            &root,
            review_flags::NewFlag {
                scene: PathBuf::from("scenes/room.json"),
                object_id: "wall-north".to_owned(),
                note: "Too short".to_owned(),
                revision: "after",
                request: "Review North wall in Steelgum.".to_owned(),
                screenshot: None,
            },
        )?;
        let open = run(&context, FLAGS_TOOL, json!({}))?;
        assert_eq!(open["flags"][0]["note"], "Too short");

        run(
            &context,
            RESOLVE_FLAG_TOOL,
            json!({"flag_id": "flag-1", "resolution": "Lengthened it"}),
        )?;
        assert_eq!(run(&context, FLAGS_TOOL, json!({}))?["flags"], json!([]));
        let all = run(&context, FLAGS_TOOL, json!({"include_resolved": true}))?;
        assert_eq!(all["flags"][0]["resolution"]["note"], "Lengthened it");
        Ok(())
    }

    #[test]
    fn reports_a_folder_without_a_manifest() {
        let folder = tempfile::tempdir().unwrap();
        let context = ProjectContext::new(Some(folder.path().to_owned()));
        let error = run(&context, PROJECT_TOOL, json!({}))
            .unwrap_err()
            .to_string();
        assert!(error.contains("has no steelgum.json"), "{error}");
    }
}
