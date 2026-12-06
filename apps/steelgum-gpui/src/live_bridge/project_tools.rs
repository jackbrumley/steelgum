//! MCP tools that read and edit a project folder without a running window.
//!
//! Each tool calls the same Steelgum operations as the editor: manifest
//! discovery, scene parsing, link and binding validation, and validated scene
//! edits that reject stale files.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, anyhow, ensure};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use steelgum::job::JobControl;
use steelgum::playtest::{self, run_and_record};
use steelgum::project::ProjectManifest;
use steelgum::scene_links::read_scene;

use super::authoring_tools;
use crate::editor::{discover_scenes, scene_sha256};
use crate::review_flags;
use steelgum_platform::error_chain::ErrorChain;

#[cfg(test)]
mod animation_tests;
mod format_tools;
mod material_tools;
mod play_schema;
pub(crate) mod reference_tools;
mod verify_tool;

pub(super) use format_tools::{ADOPT_ASSETS_TOOL, UPGRADE_PROJECT_TOOL};
pub(super) use material_tools::{ASSIGN_MATERIAL_TOOL, MATERIALS_TOOL};
pub(super) use reference_tools::{FIND_REFERENCES_TOOL, RENAME_ID_TOOL};
pub(super) use verify_tool::VERIFY_GAME_TOOL;

pub(super) const PROJECT_TOOL: &str = "steelgum_project";
pub(super) const SCENE_TOOL: &str = "steelgum_scene";
pub(super) const VALIDATE_TOOL: &str = "steelgum_validate";
pub(super) const EDIT_TOOL: &str = "steelgum_edit_object";
pub(super) const FLAGS_TOOL: &str = "steelgum_flags";
pub(super) const RESOLVE_FLAG_TOOL: &str = "steelgum_resolve_flag";
pub(super) const RUN_PLAYTEST_TOOL: &str = "steelgum_run_playtest";
pub(super) const PLAY_TOOL: &str = "steelgum_play";
pub(super) const RENDER_TOOL: &str = crate::studio::TOOL;
pub(super) const INSPECT_ASSET_TOOL: &str = crate::studio::inspect::TOOL;
pub(super) const REBUILD_SKELETON_TOOL: &str = crate::studio::rebuild_skeleton::TOOL;
pub(super) const ANIMATION_STRIP_TOOL: &str = crate::studio::animation::TOOL;
pub(super) const RUN_RECIPE_TOOL: &str = crate::recipes::TOOL;
pub(super) const IMPORT_ASSET_TOOL: &str = crate::asset_import::TOOL;
pub(super) const LIST_CAPABILITIES_TOOL: &str = crate::capabilities::TOOL;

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
            .map_err(|error| {
                format!(
                    "Could not read the MCP server's folder: {}",
                    ErrorChain(&error)
                )
            })
            .and_then(|folder| {
                super::project_root::resolve(&folder).map_err(|failure| {
                    format!(
                        "{}. Start the MCP server in a game folder, pass --project PATH, or call steelgum_server with project.",
                        ErrorChain(failure.as_ref())
                    )
                })
            });
        Self {
            root,
            state: crate::user_dirs::state(),
        }
    }

    #[cfg(test)]
    pub(super) fn at(root: &Path, state: &Path) -> Self {
        Self {
            root: Ok(root.to_owned()),
            state: Some(state.to_owned()),
        }
    }

    pub(super) fn root(&self) -> Result<&Path> {
        self.root.as_deref().map_err(|message| anyhow!("{message}"))
    }

    pub(super) fn state(&self) -> Result<&Path> {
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
        verify_tool::VERIFY_GAME_TOOL => {
            parse(arguments).and_then(|args| verify_tool::run(root()?, args))
        }
        EDIT_TOOL => parse(arguments).and_then(|args| edit_object(root()?, context.state()?, args)),
        FLAGS_TOOL => parse(arguments).and_then(|args| flags(context, args)),
        RESOLVE_FLAG_TOOL => parse(arguments).and_then(|args| resolve_flag(context, args)),
        RUN_PLAYTEST_TOOL => parse(arguments).and_then(|args: PlaytestArgs| {
            let control = JobControl::default();
            let run = run_and_record(
                root()?,
                context.state()?,
                &args.route,
                args.release,
                args.trace_state,
                &control,
            )
            .with_context(|| format!("Playtest {} could not run", args.route.display()))?;
            Ok(serde_json::to_value(run)?)
        }),
        PLAY_TOOL => parse(arguments)
            .and_then(|args| crate::game_capture::play(root()?, context.state()?, args)),
        RENDER_TOOL => {
            root().and_then(|root| crate::studio::render(root, context.state()?, arguments))
        }
        INSPECT_ASSET_TOOL => root().and_then(|root| crate::studio::inspect::call(root, arguments)),
        IMPORT_ASSET_TOOL => {
            parse(arguments).and_then(|args| crate::asset_import::run(root()?, args))
        }
        LIST_CAPABILITIES_TOOL => crate::capabilities::call(arguments),
        REBUILD_SKELETON_TOOL => {
            root().and_then(|root| crate::studio::rebuild_skeleton::call(root, arguments))
        }
        ANIMATION_STRIP_TOOL => root()
            .and_then(|root| crate::studio::animation::call(root, context.state()?, arguments)),
        RUN_RECIPE_TOOL => {
            root().and_then(|root| crate::recipes::call(root, context.state()?, arguments))
        }
        _ if material_tools::handles(name) => material_tools::call(name, arguments, root())?,
        _ if reference_tools::handles(name) => reference_tools::call(name, arguments, root())?,
        _ if format_tools::handles(name) => format_tools::call(name, arguments, root())?,
        _ => authoring_tools::call(
            name,
            arguments,
            || Ok(root()?.to_owned()),
            || Ok(context.state()?.to_owned()),
        )?,
    })
}

/// The activity log line for a successful authoring, material or reference change.
pub(super) fn change_summary(name: &str, value: &Value) -> Option<String> {
    authoring_tools::summary(name, value)
        .or_else(|| material_tools::summary(name, value))
        .or_else(|| reference_tools::summary(name, value))
        .or_else(|| format_tools::summary(name, value))
        .or_else(|| crate::studio::rebuild_skeleton::summary(name, value))
        .or_else(|| crate::recipes::summary(name, value))
        .or_else(|| (name == IMPORT_ASSET_TOOL).then(|| crate::asset_import::summary(value))?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlaytestArgs {
    route: PathBuf,
    #[serde(default)]
    release: bool,
    #[serde(default)]
    trace_state: bool,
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
    let start = manifest.starting_scene(root)?;
    let scenes = discover_scenes(root, &start, &start)?;
    let playtests = playtest::routes(root)?;
    Ok(json!({
        "worktree": root,
        "starting_scene": start,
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
        None => manifest(root)?.starting_scene(root)?,
    };
    let file = read_scene(root, &path)?;
    // Without a prefix, every object matches.
    let objects: Vec<_> = file
        .scene
        .objects()
        .iter()
        .filter(|object| {
            args.id_prefix
                .as_deref()
                .is_none_or(|prefix| object.id.starts_with(prefix))
        })
        .collect();
    Ok(json!({
        "scene": path,
        "scene_uuid": file.scene.uuid(),
        "working_sha256": scene_sha256(&file.text),
        "object_count": file.scene.objects().len(),
        "objects": objects,
        "groups": file.scene.groups(),
    }))
}

/// The compatibility report shared with `cargo dev verify-game`.
fn validate(root: &Path) -> Result<Value> {
    Ok(serde_json::to_value(
        steelgum::compatibility::check_project(root),
    )?)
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
    blocks: Option<steelgum::CollisionLayers>,
    #[serde(default)]
    properties:
        std::collections::BTreeMap<String, Option<steelgum::object_properties::PropertyValue>>,
    /// Set, or clear with null. The scene batch they become checks them.
    #[serde(default, deserialize_with = "present")]
    behavior: Option<Value>,
    #[serde(default, deserialize_with = "present")]
    mover: Option<Value>,
    #[serde(default, deserialize_with = "present")]
    interactable: Option<Value>,
}

/// A field that is present, null or not, as opposed to absent.
fn present<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(deserializer).map(Some)
}

/// Change one object: a one-operation scene batch, through the open window
/// when it shows this scene.
fn edit_object(root: &Path, state: &Path, args: EditArgs) -> Result<Value> {
    let mut op = Map::new();
    let mut set = |key: &str, value: Value| op.insert(key.to_owned(), value);
    set("op", json!("set_object"));
    set("id", json!(args.object_id));
    for (key, value) in [
        ("center", args.center.map(|value| json!(value))),
        ("size", args.size.map(|value| json!(value))),
        ("color", args.color.map(|value| json!(value))),
        ("blocks", args.blocks.map(|value| json!(value))),
        ("behavior", args.behavior),
        ("mover", args.mover),
        ("interactable", args.interactable),
    ] {
        if let Some(value) = value {
            set(key, value);
        }
    }
    if !args.properties.is_empty() {
        set("properties", json!(args.properties));
    }
    ensure!(
        op.len() > 2,
        "Supply at least one of center, size, color, blocks, behavior, mover, interactable or properties"
    );
    let before = read_scene(root, &args.scene)?
        .scene
        .object(&args.object_id)
        .cloned()
        .with_context(|| {
            format!(
                "{} has no object {:?}",
                args.scene.display(),
                args.object_id
            )
        })?;
    let mut reply = authoring_tools::edit_scene(
        root,
        state,
        &args.scene,
        &args.expected_sha256,
        Value::Array(vec![Value::Object(op)]),
    )?;
    let after = match reply["objects"].get(0) {
        Some(after) => after.clone(),
        None => serde_json::to_value(&before)?,
    };
    reply["object_id"] = json!(args.object_id);
    reply["object_uuid"] = json!(before.uuid);
    reply["before"] = serde_json::to_value(before)?;
    reply["after"] = after;
    Ok(reply)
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
    let mut definitions = base_definitions();
    definitions.extend(authoring_tools::definitions());
    definitions
}

fn base_definitions() -> Vec<Value> {
    let no_arguments = json!({"type": "object", "additionalProperties": false});
    let read_only = json!({"readOnlyHint": true});
    let (mover, interactable) = authoring_tools::logic_schemas();
    let blocks = authoring_tools::blocks_schema();
    let mut definitions = vec![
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
            "description": "Check that the project loads with this Steelgum: steelgum.json, materials.json, every scene, playtest route and registered data document. Each error names its file, the JSON Pointer of the field and the reason, with kinds such as unknown_field and newer_version for files written for a newer engine, and reference for broken links, bindings and materials. Also lists warnings: coplanar faces, and no_provenance for each referenced file whose .uid sidecar records no source, author, licence and import date.",
            "inputSchema": no_arguments,
            "annotations": read_only,
        }),
        json!({
            "name": EDIT_TOOL,
            "description": "Change an object's center, size, color, blocks (the collision layers it blocks: movement, camera, projectiles), behavior, mover, interactable or typed properties in a saved scene; null clears a behavior, mover or interactable, which steelgum_edit_scene describes. Pass the working_sha256 from steelgum_scene; a changed file is rejected. If an open Steelgum window shows the scene, the edit goes through it and enters its Undo history; otherwise the file is written directly.",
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
                    "blocks": blocks,
                    "behavior": {"type": ["object", "null"]},
                    "mover": mover,
                    "interactable": interactable,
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
            "description": "Build the game with Cargo and run one playtest route from steelgum_project's playtests list. Returns pass or fail, the runner's report and the build and run log. Routes for games on Steelgum's runner hold input actions for fixed ticks and assert on the game's declared state (see steelgum_play describe); their reports include the final state and frame times. The result also appears in Steelgum under Build Game → Playtests → History. Routes run rules-only unless they set \"mode\": \"full\": no models, textures or audio load. Set trace_state for a per-tick timeline of the declared state values that changed, the input each step applied, and steps whose input changed nothing. Builds can take minutes.",
            "inputSchema": {
                "type": "object", "additionalProperties": false,
                "required": ["route"],
                "properties": {
                    "route": {"type": "string", "minLength": 1, "description": "Project-relative route, for example playtests/training-lane.json."},
                    "release": {"type": "boolean", "description": "Build with --release. Defaults to a debug build."},
                    "trace_state": {"type": "boolean", "description": "Add the report's state timeline even when the route does not set trace_state. Defaults to false."}
                }
            },
            "annotations": {"readOnlyHint": false, "idempotentHint": true, "openWorldHint": false},
        }),
        play_schema::definition(PLAY_TOOL),
        crate::studio::definition(),
        crate::studio::inspect::definition(),
        crate::asset_import::definition(),
        crate::capabilities::definition(),
        crate::studio::rebuild_skeleton::definition(),
        crate::studio::animation::definition(),
        crate::recipes::definition(),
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
    ];
    definitions.extend(material_tools::definitions());
    definitions.push(verify_tool::definition());
    definitions.extend(reference_tools::definitions());
    definitions.extend(format_tools::definitions());
    definitions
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
            r#"{"kind":"steelgum.project","version":2,"uuid":"01900000-0000-7000-8000-000000000000","name":"Test","scene":"2b07fb6b-87fe-5113-a764-17fb82174732","runner":null,"assets":null,
                "object_properties":[{"id":"cover","label":"Cover","kind":"choice","choices":["screen","shield"]}]}"#,
        )?;
        std::fs::write(
            root.join("scenes/room.json"),
            steelgum::scene_fixture::upgrade(SCENE, "scenes/room.json"),
        )?;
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
    fn serves_the_import_and_capability_tools() -> Result<()> {
        let (folder, context) = project_folder()?;
        let index = run(
            &context,
            LIST_CAPABILITIES_TOOL,
            json!({"asset_type": "audio"}),
        )?;
        assert!(index["count"].as_u64().is_some_and(|count| count > 0));
        let sound = folder.path().join("door.wav");
        std::fs::write(&sound, steelgum::audio::wav::tone(8_000, 0.1, 440.))?;
        let imported = run(
            &context,
            IMPORT_ASSET_TOOL,
            json!({"file": sound, "source": "https://example.com/door", "author": "A", "licence": "CC0-1.0", "imported": "2026-12-06"}),
        )?;
        assert_eq!(imported["files"][0]["path"], "assets/door.wav");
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
                object_uuid: None,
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
