//! What each MCP tool call adds to the agent activity log: a summary, the
//! scene and objects it touched or framed, and the images it saved with
//! their camera poses. See `crate::agent_activity` for the log itself.

use std::path::PathBuf;

use anyhow::Result;
use serde_json::{Value, json};

use super::authoring_tools::{DOCUMENTS_TOOL, EDIT_SCENE_TOOL};
use super::editor_tools::{LIST_COMMANDS_TOOL, RUN_COMMAND_TOOL};
use super::project_tools::{
    self, EDIT_TOOL, FLAGS_TOOL, PLAY_TOOL, PROJECT_TOOL, RENDER_TOOL, RESOLVE_FLAG_TOOL,
    RUN_PLAYTEST_TOOL, SCENE_TOOL, VALIDATE_TOOL,
};
use crate::agent_activity::{
    Camera, Client, NewEntry, NewImage, Session, StudioAsset, StudioClip, StudioSubject,
};
use steelgum_platform::error_chain::ErrorChain;

pub(super) const STATUS_TOOL: &str = "steelgum_status";
pub(super) const OBJECTS_TOOL: &str = "steelgum_list_objects";
pub(super) const CAPTURE_TOOL: &str = "steelgum_capture";
const MAX_CLIENT_CHARS: usize = 80;
const MAX_SUMMARY_CHARS: usize = 160;

/// This MCP server process, as the activity log names it.
pub(super) fn server_session() -> Session {
    Session {
        server_pid: std::process::id(),
        server_started: chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, false),
        parent_pid: client_pid(),
        client: None,
        agent: None,
        client_directory: client_directory(client_pid()),
    }
}

/// The folder the coding agent works in. On Linux it is read from the
/// client process. Elsewhere the server's own starting folder stands in,
/// since the client starts the server, and the supervisor its worker, in
/// the client's folder unless the MCP configuration names another. A folder
/// that cannot be read leaves the session unnamed by folder, and the error
/// goes to the server's log, which the client keeps.
#[cfg_attr(
    not(target_os = "linux"),
    expect(
        unused_variables,
        reason = "only Linux reads the client process's folder"
    )
)]
fn client_directory(client: Option<u32>) -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    if let Some(pid) = client {
        let link = format!("/proc/{pid}/cwd");
        match std::fs::read_link(&link) {
            Ok(folder) => return Some(folder),
            Err(error) => steelgum_platform::log::warn(format_args!(
                "Could not read the MCP client's folder from {link}: {}",
                ErrorChain(&error)
            )),
        }
    }
    match std::env::current_dir() {
        Ok(folder) => Some(folder),
        Err(error) => {
            steelgum_platform::log::warn(format_args!(
                "Could not read the MCP server's starting folder: {}",
                ErrorChain(&error)
            ));
            None
        }
    }
}

/// The coding agent's process. The MCP supervisor passes it to its worker,
/// whose own parent is the supervisor; a server run directly has the agent
/// as its parent.
fn client_pid() -> Option<u32> {
    match std::env::var(crate::mcp_supervisor::CLIENT_PID_ENV) {
        Ok(pid) => pid.parse().ok(),
        Err(_) => os_parent_pid(),
    }
}

#[cfg(unix)]
fn os_parent_pid() -> Option<u32> {
    Some(std::os::unix::process::parent_id())
}

/// The standard library has no parent process query on Windows, where the
/// supervisor always supplies the client PID.
#[cfg(not(unix))]
fn os_parent_pid() -> Option<u32> {
    None
}

/// The client named in `initialize`'s `clientInfo`, if it sent one.
pub(super) fn client_info(params: &Value) -> Option<Client> {
    let clean = |value: &Value| {
        let text: String = value
            .as_str()?
            .chars()
            .filter(|character| !character.is_control())
            .take(MAX_CLIENT_CHARS)
            .collect();
        (!text.trim().is_empty()).then_some(text)
    };
    let info = &params["clientInfo"];
    Some(Client {
        name: clean(&info["name"])?,
        version: clean(&info["version"]),
    })
}

/// Describe a finished call for the log.
pub(super) fn describe(name: &str, arguments: &Value, result: &Result<Value>) -> NewEntry {
    let value = match result {
        Ok(value) => value,
        Err(error) => {
            let message = ErrorChain(error.as_ref()).to_string();
            let first = message
                .split_once('\n')
                .map_or(message.as_str(), |(first, _)| first);
            return NewEntry {
                tool: name.to_owned(),
                summary: clip(&format!("Failed: {first}")),
                error: Some(message),
                ..NewEntry::default()
            };
        }
    };
    let text = |value: &Value| value.as_str().map(str::to_owned);
    let strings = |value: &Value| -> Vec<String> {
        value
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(&text)
            .collect()
    };
    let path = |value: &Value| text(value).map(PathBuf::from);
    let mut entry = NewEntry {
        tool: name.to_owned(),
        summary: clip(&summary(name, arguments, value)),
        ..NewEntry::default()
    };
    match name {
        SCENE_TOOL => {
            entry.scene = path(&value["scene"]);
            if arguments.get("id_prefix").is_some() {
                entry.objects = ids(&value["objects"]);
            }
        }
        EDIT_TOOL => {
            entry.scene = path(&value["scene"]);
            entry.objects = text(&value["object_id"]).into_iter().collect();
        }
        EDIT_SCENE_TOOL => {
            entry.scene = path(&value["scene"]);
            entry.objects = ["created", "changed", "deleted"]
                .iter()
                .flat_map(|key| ids(&value[key]))
                .collect();
        }
        project_tools::ASSIGN_MATERIAL_TOOL => {
            entry.scene = path(&value["scene"]);
            entry.objects = ids(&value["objects"]);
        }
        FLAGS_TOOL => {
            entry.objects = value["flags"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|flag| text(&flag["object_id"]))
                .collect();
        }
        RESOLVE_FLAG_TOOL => {
            entry.scene = path(&value["flag"]["scene"]);
            entry.objects = text(&value["flag"]["object_id"]).into_iter().collect();
        }
        RENDER_TOOL | PLAY_TOOL => {
            if name == RENDER_TOOL {
                entry.studio = rendered_subject(arguments);
            }
            entry.scene = path(&arguments["scene"]);
            entry.objects = strings(&arguments["objects"]);
            entry.images = value["captures"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|capture| capture["saved"] != false)
                .filter_map(|capture| image(capture, &capture["name"]))
                .collect();
        }
        // A strip's grid image mixes several cameras, so it records none.
        project_tools::ANIMATION_STRIP_TOOL => {
            entry.studio = strip_subject(arguments);
            entry.images = image(value, &json!("strip")).into_iter().collect();
        }
        // A window or panel capture names its target and has no camera.
        CAPTURE_TOOL if value["target"].is_string() => {
            entry.images = image(value, &value["target"]).into_iter().collect();
        }
        CAPTURE_TOOL => {
            entry.scene = path(&value["project"]["scene"]);
            if value["framed_object"] == true {
                entry.objects = text(&value["object_id"]).into_iter().collect();
            }
            entry.images = image(value, &json!("viewport")).into_iter().collect();
        }
        project_tools::FIND_REFERENCES_TOOL => {
            entry.scene = path(&arguments["scene"]);
            entry.objects = text(&value["id"]).into_iter().collect();
        }
        project_tools::RENAME_ID_TOOL => {
            // An entry has one scene, so a rename across several records none.
            entry.scene = match strings(&value["scenes"]).as_slice() {
                [scene] => Some(PathBuf::from(scene)),
                _ => None,
            };
            if value["kind"] == "object" {
                // Only the new ID exists in the scene once the rename is written.
                entry.objects = text(
                    &value[if value["written"] == true {
                        "to"
                    } else {
                        "from"
                    }],
                )
                .into_iter()
                .collect();
            }
        }
        _ => {}
    }
    entry
}

/// A reply field as log text: a string as itself, and any other value as its
/// JSON, so a missing field shows as `null` instead of vanishing.
pub(super) fn shown(value: &Value) -> String {
    match value.as_str() {
        Some(text) => text.to_owned(),
        None => value.to_string(),
    }
}

fn summary(name: &str, arguments: &Value, value: &Value) -> String {
    let text = shown;
    let count = |value: &Value| value.as_array().map_or(0, Vec::len);
    match name {
        PROJECT_TOOL => "Read the project manifest".to_owned(),
        SCENE_TOOL => match arguments["id_prefix"].as_str() {
            Some(prefix) => format!(
                "Read {} object(s) matching {prefix:?} in {}",
                count(&value["objects"]),
                text(&value["scene"])
            ),
            None => format!(
                "Read {} ({} objects)",
                text(&value["scene"]),
                value["object_count"]
            ),
        },
        VALIDATE_TOOL if value["valid"] == true => format!(
            "Validated the project: valid, {} warning(s)",
            count(&value["warnings"])
        ),
        VALIDATE_TOOL => format!(
            "Validated the project: {} error(s), {} warning(s)",
            count(&value["errors"]),
            count(&value["warnings"])
        ),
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
        FLAGS_TOOL => format!("Listed {} review flag(s)", count(&value["flags"])),
        RESOLVE_FLAG_TOOL => format!(
            "Resolved {}: {}",
            text(&value["flag"]["id"]),
            text(&value["flag"]["resolution"]["note"])
        ),
        PLAY_TOOL if arguments["describe"] == true => {
            "Read the game's capture interface".to_owned()
        }
        PLAY_TOOL => format!("Captured {} game view(s)", count(&value["captures"])),
        RENDER_TOOL => format!("Rendered {} isolated view(s)", count(&value["captures"])),
        project_tools::ANIMATION_STRIP_TOOL => format!(
            "Drew clip {} at {} time(s)",
            text(&value["clip"]["name"]),
            count(&value["frames"])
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
        project_tools::MATERIALS_TOOL => "Read the material library".to_owned(),
        project_tools::INSPECT_ASSET_TOOL => match arguments["joint"].as_str() {
            Some(joint) => format!("Inspected joint {joint} of {}", text(&value["asset"])),
            None => format!("Inspected {}", text(&value["asset"])),
        },
        project_tools::VERIFY_GAME_TOOL => {
            let steps = value["steps"].as_array().map_or(&[][..], Vec::as_slice);
            let failed = steps.iter().filter(|step| step["passed"] != true).count();
            if value["passed"] == true {
                format!("Verified the game: all {} step(s) passed", steps.len())
            } else {
                format!(
                    "Verified the game: {failed} of {} step(s) failed",
                    steps.len()
                )
            }
        }
        DOCUMENTS_TOOL => match value["document"].as_str() {
            Some(document) => format!("Read document {document}"),
            None => format!("Listed {} document(s)", count(&value["documents"])),
        },
        STATUS_TOOL => "Read the open window's status".to_owned(),
        OBJECTS_TOOL => "Listed the open window's objects".to_owned(),
        CAPTURE_TOOL if value["target"] == "window" => "Captured the editor window".to_owned(),
        CAPTURE_TOOL if value["target"].is_string() => {
            format!("Captured the {} panel", text(&value["target"]))
        }
        CAPTURE_TOOL => match value["object_id"].as_str() {
            Some(id) if value["framed_object"] == true => format!(
                "Captured {id} in the viewport ({})",
                text(&value["project"]["revision"])
            ),
            _ => "Captured the viewport".to_owned(),
        },
        LIST_COMMANDS_TOOL => format!("Listed {} editor command(s)", count(&value["commands"])),
        RUN_COMMAND_TOOL => format!("Ran editor command {}", text(&value["command"])),
        project_tools::FIND_REFERENCES_TOOL => format!(
            "Found {} reference(s) to {}",
            count(&value["references"]) + count(&value["untyped"]),
            text(&value["id"])
        ),
        project_tools::RENAME_ID_TOOL if value["written"] != true => format!(
            "Planned renaming {} to {} in {} file(s)",
            text(&value["from"]),
            text(&value["to"]),
            count(&value["files"])
        ),
        project_tools::UPGRADE_PROJECT_TOOL if value["dry_run"] == true => format!(
            "Planned upgrading {} project file(s)",
            count(&value["files"])
        ),
        project_tools::ADOPT_ASSETS_TOOL if value["dry_run"] == true => format!(
            "Planned giving {} file(s) a .uid sidecar",
            count(&value["adopted"])
        ),
        _ => project_tools::change_summary(name, value).unwrap_or_else(|| format!("Called {name}")),
    }
}

/// The glTF models a `steelgum_render` call showed and their pose, so the
/// Asset Studio can open them. Scene objects, swatches and preview models
/// are not Asset Studio subjects.
fn rendered_subject(arguments: &Value) -> Option<StudioSubject> {
    let assets = match (&arguments["assets"], arguments["path"].as_str()) {
        (Value::Array(_), _) => assets(&arguments["assets"])?,
        (_, Some(path)) if path.ends_with(".glb") || path.ends_with(".gltf") => {
            vec![StudioAsset {
                path: path.into(),
                hide_joints: Vec::new(),
            }]
        }
        _ => return None,
    };
    let pose = &arguments["pose"];
    Some(StudioSubject {
        assets,
        clip: studio_clip(&pose["clip"]),
        time: pose["time"].as_f64().map_or(0., |time| time as f32),
        in_place: pose["in_place"] == true,
    })
}

/// The models and clip an animation strip played, at its first time.
fn strip_subject(arguments: &Value) -> Option<StudioSubject> {
    Some(StudioSubject {
        assets: assets(&arguments["assets"])?,
        clip: studio_clip(&arguments["clip"]),
        time: arguments["times"]
            .as_array()
            .and_then(|times| times.first())
            .and_then(Value::as_f64)
            .map_or(0., |time| time as f32),
        in_place: matches!(arguments["travel"].as_str(), Some("in_place" | "treadmill")),
    })
}

/// A tool's validated `assets` list; `None` when the call named none.
fn assets(value: &Value) -> Option<Vec<StudioAsset>> {
    let assets: Vec<StudioAsset> = serde_json::from_value(value.clone()).ok()?;
    (!assets.is_empty()).then_some(assets)
}

fn studio_clip(value: &Value) -> Option<StudioClip> {
    serde_json::from_value(value.clone()).ok()
}

/// Object IDs from a list of scene objects.
fn ids(objects: &Value) -> Vec<String> {
    objects
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|object| object["id"].as_str().map(str::to_owned))
        .collect()
}

fn image(capture: &Value, name: &Value) -> Option<NewImage> {
    Some(NewImage {
        name: name.as_str().unwrap_or("image").to_owned(),
        source: PathBuf::from(capture["png_path"].as_str()?),
        camera: serde_json::from_value::<Option<Camera>>(capture["camera"].clone())
            .ok()
            .flatten(),
    })
}

fn clip(text: &str) -> String {
    match text.char_indices().nth(MAX_SUMMARY_CHARS) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_and_checks_the_agent_argument() -> Result<()> {
        use crate::agent_activity::take_agent;
        use serde_json::Map;
        let mut arguments = Map::new();
        assert_eq!(take_agent(&mut arguments)?, None);
        arguments.insert("agent".to_owned(), json!("gs-1a/roof"));
        arguments.insert("scene".to_owned(), json!("scenes/a.json"));
        assert_eq!(take_agent(&mut arguments)?.as_deref(), Some("gs-1a/roof"));
        assert_eq!(arguments.len(), 1, "the tool never sees agent");
        arguments.insert("agent".to_owned(), json!(7));
        assert!(take_agent(&mut arguments).is_err());
        arguments.insert("agent".to_owned(), json!(""));
        assert!(take_agent(&mut arguments).is_err());
        Ok(())
    }

    #[test]
    fn reads_client_info() {
        let client =
            client_info(&json!({"clientInfo": {"name": "claude-code", "version": "2.1.0"}}));
        assert_eq!(
            client,
            Some(Client {
                name: "claude-code".to_owned(),
                version: Some("2.1.0".to_owned())
            })
        );
        assert_eq!(client_info(&json!({"clientInfo": {"version": "1"}})), None);
        assert_eq!(client_info(&json!({})), None);
    }

    #[test]
    fn records_the_models_and_pose_of_renders_and_strips() {
        let posed = json!({
            "assets": [{"path": "a/body.glb"}, {"path": "a/coat.glb", "hide_joints": ["spine"]}],
            "pose": {"clip": {"animation": "Walk"}, "time": 0.5, "in_place": true},
            "views": [],
        });
        let entry = describe(RENDER_TOOL, &posed, &Ok(json!({"captures": []})));
        let subject = entry.studio.expect("a posed render records its subject");
        assert_eq!(subject.assets[1].hide_joints, ["spine"]);
        assert_eq!(subject.clip.unwrap().animation.as_deref(), Some("Walk"));
        assert_eq!((subject.time, subject.in_place), (0.5, true));

        let single = json!({"path": "a/rifle.glb", "views": []});
        let subject = describe(RENDER_TOOL, &single, &Ok(json!({})))
            .studio
            .unwrap();
        assert_eq!(subject.assets[0].path, PathBuf::from("a/rifle.glb"));
        assert!(subject.clip.is_none());
        for other in [
            json!({"path": "a/crate.json", "views": []}),
            json!({"scene": "s.json", "objects": ["crate"], "views": []}),
        ] {
            assert!(
                describe(RENDER_TOOL, &other, &Ok(json!({})))
                    .studio
                    .is_none()
            );
        }

        let strip = json!({"assets": [{"path": "a/body.glb"}], "clip": {"file": "c/walk.clip.json"},
            "times": [0.25, 0.5], "travel": "treadmill", "views": []});
        let subject = describe(project_tools::ANIMATION_STRIP_TOOL, &strip, &Ok(json!({})))
            .studio
            .unwrap();
        assert_eq!(subject.time, 0.25);
        assert!(subject.in_place);
        assert_eq!(
            subject.clip.unwrap().file,
            Some(PathBuf::from("c/walk.clip.json"))
        );
    }

    #[test]
    fn describes_renders_with_images_objects_and_cameras() {
        let camera = json!({"eye": [0, 1, -3], "target": [0, 1, 0], "up": [0, 1, 0], "vertical_fov_degrees": 30});
        let result = Ok(json!({"captures": [
            {"name": "front", "png_path": "/tmp/front.png", "saved": true, "camera": camera},
            {"name": "side", "png_path": "/tmp/side.png", "saved": false}
        ]}));
        let arguments = json!({"scene": "scenes/range.json", "objects": ["roof-a"], "views": []});
        let entry = describe(RENDER_TOOL, &arguments, &result);
        assert_eq!(entry.summary, "Rendered 2 isolated view(s)");
        assert_eq!(entry.scene, Some(PathBuf::from("scenes/range.json")));
        assert_eq!(entry.objects, ["roof-a"]);
        assert_eq!(entry.images.len(), 1, "an unsaved view is skipped");
        assert_eq!(entry.images[0].name, "front");
        let camera = entry.images[0].camera.unwrap();
        assert_eq!(camera.vertical_fov_degrees, Some(30.));
    }

    #[test]
    fn describes_captures_edits_and_failures() {
        let capture = Ok(json!({
            "project": {"scene": "scenes/room.json", "revision": "after"},
            "object_id": "crate", "framed_object": true,
            "png_path": "/tmp/live.png", "camera": null
        }));
        let entry = describe(CAPTURE_TOOL, &json!({}), &capture);
        assert_eq!(entry.summary, "Captured crate in the viewport (after)");
        assert_eq!(entry.objects, ["crate"]);
        assert_eq!(entry.images[0].camera, None);

        let panel = Ok(json!({"target": "properties", "png_path": "/tmp/panel.png", "state": {}}));
        let entry = describe(CAPTURE_TOOL, &json!({"target": "properties"}), &panel);
        assert_eq!(entry.summary, "Captured the properties panel");
        assert_eq!(entry.images[0].name, "properties");
        assert_eq!(entry.images[0].camera, None);
        let window = Ok(json!({"target": "window", "png_path": "/tmp/window.png"}));
        assert_eq!(
            describe(CAPTURE_TOOL, &json!({}), &window).summary,
            "Captured the editor window"
        );
        let inspected = Ok(json!({"asset": "assets/body.glb", "joints": []}));
        assert_eq!(
            describe(
                project_tools::INSPECT_ASSET_TOOL,
                &json!({"joint": "head"}),
                &inspected
            )
            .summary,
            "Inspected joint head of assets/body.glb"
        );
        let ran = Ok(json!({"command": "panel.objects", "state": {}}));
        assert_eq!(
            describe(RUN_COMMAND_TOOL, &json!({}), &ran).summary,
            "Ran editor command panel.objects"
        );
        let renamed = Ok(
            json!({"kind": "object", "scene": "scenes/room.json", "from": "door",
                                "to": "gate", "written": true, "files": [{}, {}]}),
        );
        let entry = describe(project_tools::RENAME_ID_TOOL, &json!({}), &renamed);
        assert_eq!(entry.summary, "Renamed door to gate in 2 file(s)");
        assert_eq!(entry.objects, ["gate"]);

        let edit = Ok(
            json!({"scene": "scenes/room.json", "created": [{"id": "a"}], "changed": [{"id": "b"}], "deleted": [{"id": "c"}]}),
        );
        let entry = describe(EDIT_SCENE_TOOL, &json!({}), &edit);
        assert_eq!(entry.objects, ["a", "b", "c"]);
        assert_eq!(
            entry.summary,
            "Edited scenes/room.json: 1 created, 1 changed, 1 deleted"
        );

        let failed = describe(
            EDIT_TOOL,
            &json!({}),
            &Err(anyhow::anyhow!(
                "scenes/room.json changed since it was read\nmore"
            )),
        );
        assert_eq!(
            failed.summary,
            "Failed: scenes/room.json changed since it was read"
        );
        assert!(failed.error.unwrap().contains("more"));
        let verified = Ok(json!({"passed": false, "steps": [{"passed": true}, {"passed": false}]}));
        assert_eq!(
            describe(project_tools::VERIFY_GAME_TOOL, &json!({}), &verified).summary,
            "Verified the game: 1 of 2 step(s) failed"
        );
        assert_eq!(
            describe("steelgum_future", &json!({}), &Ok(json!({}))).summary,
            "Called steelgum_future"
        );
    }
}
