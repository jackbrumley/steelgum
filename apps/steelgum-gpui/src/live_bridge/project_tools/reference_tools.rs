//! MCP tools that find every reference to a stable ID and rename one safely.
//! Both call `steelgum::references`, which the CLI and the editor also use.

use std::path::Path;

use anyhow::Result;
use serde_json::{Value, json};
use steelgum::references::{Query, RenameRequest, find_references, rename_id};

pub(in crate::live_bridge) const FIND_REFERENCES_TOOL: &str = "steelgum_find_references";
pub(in crate::live_bridge) const RENAME_ID_TOOL: &str = "steelgum_rename_id";

/// What a search cannot see, so an agent does not take an empty result as proof.
pub(crate) const SEARCH_NOTE: &str = "Game code is searched only for string literals equal to the ID, listed under code: other uses in code are not found. Untyped matches are exact strings in game data that may or may not mean this ID.";

/// Whether `name` is one of the reference tools.
pub(super) fn handles(name: &str) -> bool {
    [FIND_REFERENCES_TOOL, RENAME_ID_TOOL].contains(&name)
}

/// Run a reference tool, or return `None` for another tool's name.
pub(super) fn call(name: &str, arguments: Value, root: Result<&Path>) -> Option<Result<Value>> {
    use super::parse;
    Some(match name {
        FIND_REFERENCES_TOOL => parse(arguments).and_then(|query| find(root?, &query)),
        RENAME_ID_TOOL => parse(arguments).and_then(|request| rename(root?, &request)),
        _ => return None,
    })
}

/// The Agent Access activity line for a written rename.
pub(super) fn summary(name: &str, value: &Value) -> Option<String> {
    (name == RENAME_ID_TOOL && value["written"] == true).then(|| {
        format!(
            "Renamed {} to {} in {}",
            crate::live_bridge::activity::shown(&value["from"]),
            crate::live_bridge::activity::shown(&value["to"]),
            crate::live_bridge::activity::shown(&value["file"]["file"])
        )
    })
}

pub(crate) fn find(root: &Path, query: &Query) -> Result<Value> {
    let report = find_references(root, query)?;
    let mut value = serde_json::to_value(report)?;
    value["note"] = json!(SEARCH_NOTE);
    Ok(value)
}

pub(crate) fn rename(root: &Path, request: &RenameRequest) -> Result<Value> {
    let plan = rename_id(root, request)?;
    let mut value = serde_json::to_value(plan)?;
    value["note"] = json!(if request.dry_run {
        "Nothing was written. Pass dry_run false with expected_sha256 set to the file's sha256_before to apply exactly this plan. Code matches block the write unless allow_code_references is true."
    } else {
        "The file was written directly and an open Steelgum window reloads it from disk. Use Git to revert. Game code was not changed: fix any code matches by porting that code to Steelgum."
    });
    Ok(value)
}

pub(super) fn definitions() -> Vec<Value> {
    let kinds = json!([
        "object",
        "material",
        "scene",
        "asset",
        "preview_model",
        "input_action",
        "input_context",
        "screen",
        "screen_action",
        "hud_value",
        "object_property",
        "game_setting",
        "gameplay_role",
        "data_document"
    ]);
    vec![
        json!({
            "name": FIND_REFERENCES_TOOL,
            "description": "Find every definition of and reference to a stable ID or project file path: objects and groups (door targets, group members, scene exits and arrivals, structure glue, gameplay bindings, editor-only objects, preview models, enclosure grids, camera anchors, playtest expected objects in every scene the route reaches, playtest transition exits and arrivals), materials, scenes, assets, input actions and contexts, screens, screen actions, HUD bindings, object properties, game settings and data documents. Each result has its file, JSON Pointer and kind. Exact matches in registered game data and game-owned route fields are listed apart as untyped. Game code lines that spell the ID as a string literal are listed under code with file and line, as warnings that the code must be ported. Files that fail to load are listed as problems. id may be a record's UUID: the search then covers that one record, references that store its UUID and references by its label in its scene, and the report gives its label as id beside uuid. Every definition and reference that stores a UUID gives it beside id.",
            "inputSchema": {
                "type": "object", "additionalProperties": false,
                "required": ["id"],
                "properties": {
                    "id": {"type": "string", "minLength": 1, "description": "A label, a project-relative path for scenes and assets, or a record's UUID."},
                    "kind": {"type": "string", "enum": kinds, "description": "Only references to this kind of ID. Object covers groups too."},
                    "scene": {"type": "string", "minLength": 1, "description": "Only object and group references in this scene's ID space, plus those whose object no scene defines."},
                    "verbose": {"type": "boolean", "description": "List every game code file searched under searched.code.files. By default searched.code gives their count and the files that matched. Defaults to false."}
                }
            },
            "annotations": {"readOnlyHint": true},
        }),
        json!({
            "name": RENAME_ID_TOOL,
            "description": "Rename an object, group or material: a label edit in one field of one file. The record keeps its UUID, and every reference to it (inside scenes, other scenes' exits, steelgum.json, materials on objects, playtest routes) stores that UUID, so none changes. from is the label or the record's UUID. When several scenes define the label, give scene or the UUID. Call with dry_run true first: it returns the file to change with its sha256_before, the change (pointer, old and new label), the record's uuid and the references that keep naming it. Pass that sha256_before as expected_sha256 to apply exactly that plan; a changed file is rejected. Untyped matches in game data are reported and left unchanged. Game code that spells the old ID as a string literal is reported under code and blocks the write unless allow_code_references is true; code is never changed. Refuses a new label the record's scene (or the material library) already has, and a rename that leaves any file invalid.",
            "inputSchema": {
                "type": "object", "additionalProperties": false,
                "required": ["kind", "from", "to"],
                "properties": {
                    "kind": {"type": "string", "enum": ["object", "material"], "description": "object covers groups, which share the ID space."},
                    "scene": {"type": "string", "minLength": 1, "description": "The scene whose object or group labelled from to rename, when several scenes define that label. Materials take none."},
                    "from": {"type": "string", "minLength": 1, "description": "The current label, or the record's UUID."},
                    "to": {"type": "string", "pattern": "^[a-z0-9_-]+$"},
                    "expected_sha256": {"type": "string", "pattern": "^[a-f0-9]{64}$", "description": "The sha256_before a dry run reported for the file."},
                    "dry_run": {"type": "boolean", "description": "Plan and check without writing. Defaults to false."},
                    "allow_code_references": {"type": "boolean", "description": "Write even though game code spells the old ID as a string literal. The code is left unchanged. Defaults to false."},
                    "verbose": {"type": "boolean", "description": "List every game code file searched under searched.code.files. Defaults to false."}
                }
            },
            "annotations": {"readOnlyHint": false, "idempotentHint": false, "openWorldHint": false},
        }),
    ]
}

#[cfg(test)]
mod tests {
    use super::super::{ProjectContext, call as call_tool};
    use super::*;

    const ROOM: &str = r#"{"version": 2,
  "groups": [{"id": "doorway", "name": "Doorway", "members": ["door", "plate"]}],
  "objects": [
    {"id": "door", "center": [0, 1, 0], "size": [1, 2, 0.2], "color": [9, 9, 9], "solid": true},
    {"id": "plate", "center": [0, 0.05, 2], "size": [1, 0.1, 1], "color": [9, 9, 9], "solid": false,
     "behavior": {"kind": "open_door_on_enter", "target": "door", "lift": 2}}
  ]}
"#;

    fn project() -> Result<(tempfile::TempDir, ProjectContext)> {
        let folder = tempfile::tempdir()?;
        let root = folder.path().join("game");
        std::fs::create_dir_all(root.join("scenes"))?;
        std::fs::write(
            root.join("steelgum.json"),
            r#"{"kind":"steelgum.project","version":2,"uuid":"01900000-0000-7000-8000-000000000000","name":"Test","scene":"2b07fb6b-87fe-5113-a764-17fb82174732","runner":null,"assets":null,
                "gameplay_bindings":[{"scene":"2b07fb6b-87fe-5113-a764-17fb82174732","role":"exit","object":"aa88a9bb-d750-59cc-9d13-8ea77dd7ac6b"}]}"#,
        )?;
        std::fs::write(
            root.join("scenes/room.json"),
            steelgum::scene_fixture::upgrade(ROOM, "scenes/room.json"),
        )?;
        let root = root.canonicalize()?;
        let context = ProjectContext::at(&root, &folder.path().join("state"));
        Ok((folder, context))
    }

    fn run(context: &ProjectContext, name: &str, arguments: Value) -> Result<Value> {
        let Value::Object(arguments) = arguments else {
            unreachable!("test arguments are objects")
        };
        call_tool(name, arguments, context).expect("a project tool")
    }

    #[test]
    fn finds_references_with_pointers_and_kinds() -> Result<()> {
        let (_folder, context) = project()?;
        let found = run(&context, FIND_REFERENCES_TOOL, json!({"id": "door"}))?;
        assert_eq!(found["definitions"][0]["pointer"], "/objects/0/id");
        let kinds: Vec<_> = found["references"]
            .as_array()
            .unwrap()
            .iter()
            .map(|reference| reference["kind"].as_str().unwrap())
            .collect();
        assert_eq!(
            kinds,
            ["group_member", "trigger_target", "gameplay_binding_object"]
        );
        assert_eq!(found["references"][2]["file"], "steelgum.json");
        assert_eq!(found["problems"], json!([]));
        assert!(found["note"].as_str().unwrap().contains("string literals"));
        assert_eq!(found["code"], json!([]));

        let wrong = run(
            &context,
            FIND_REFERENCES_TOOL,
            json!({"id": "door", "kind": "door"}),
        );
        assert!(wrong.is_err());

        let uuid = found["definitions"][0]["uuid"].clone();
        assert_eq!(found["uuid"], uuid);
        let by_uuid = run(&context, FIND_REFERENCES_TOOL, json!({"id": uuid}))?;
        assert_eq!((&by_uuid["id"], &by_uuid["uuid"]), (&json!("door"), &uuid));
        assert_eq!(by_uuid["references"], found["references"]);
        assert_eq!(
            found["references"][0]["uuid"], uuid,
            "a member stores the UUID"
        );
        Ok(())
    }

    #[test]
    fn a_dry_run_rename_applies_with_its_fingerprints() -> Result<()> {
        let (_folder, context) = project()?;
        let rename = json!({"kind": "object", "scene": "scenes/room.json",
                            "from": "door", "to": "gate", "dry_run": true});
        let plan = run(&context, RENAME_ID_TOOL, rename)?;
        assert_eq!(plan["written"], false);
        assert_eq!(plan["scene"], "scenes/room.json");
        assert_eq!(plan["searched"]["code"]["count"], 0);
        assert!(plan["searched"]["code"].get("files").is_none());
        // The binding stores the door's UUID, so only the scene changes.
        assert_eq!(plan["file"]["file"], "scenes/room.json");
        let change = &plan["file"]["change"];
        assert_eq!(
            (&change["pointer"], &change["old"], &change["new"]),
            (&json!("/objects/0/id"), &json!("door"), &json!("gate"))
        );
        let manifest = std::fs::read_to_string(context.root()?.join("steelgum.json"))?;
        let apply = json!({"kind": "object", "from": "door", "to": "gate",
                           "expected_sha256": plan["file"]["sha256_before"]});
        let written = run(&context, RENAME_ID_TOOL, apply.clone())?;
        assert_eq!(written["written"], true);
        assert_eq!(
            std::fs::read_to_string(context.root()?.join("steelgum.json"))?,
            manifest
        );
        let room = std::fs::read_to_string(context.root()?.join("scenes/room.json"))?;
        assert_eq!(
            room.replace("\"gate\"", "\"door\""),
            steelgum::scene_fixture::upgrade(ROOM, "scenes/room.json")
        );

        let stale = run(&context, RENAME_ID_TOOL, apply)
            .unwrap_err()
            .to_string();
        assert!(stale.contains("defines no"), "{stale}");
        let logged =
            crate::live_bridge::activity::describe(RENAME_ID_TOOL, &json!({}), &Ok(written));
        assert_eq!(logged.summary, "Renamed door to gate in scenes/room.json");
        assert_eq!(logged.objects, ["gate"]);
        Ok(())
    }
}
