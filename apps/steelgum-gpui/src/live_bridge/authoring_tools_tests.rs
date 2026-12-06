use serde_json::json;

use super::*;
use crate::live_bridge::project_tools::{self, ProjectContext, SCENE_TOOL};

const SCENE: &str = r#"{"version":2,"objects":[
  {"id":"floor","center":[0,-0.15,0],"size":[10,0.3,10],"color":[9,9,9],"solid":true}
]}
"#;

fn project() -> Result<(tempfile::TempDir, ProjectContext)> {
    let folder = tempfile::tempdir()?;
    let root = folder.path().join("game");
    std::fs::create_dir_all(root.join("scenes"))?;
    std::fs::create_dir_all(root.join("data"))?;
    std::fs::write(
        root.join("steelgum.json"),
        r#"{"kind":"steelgum.project","version":2,"uuid":"01900000-0000-7000-8000-000000000000","name":"Test","scene":"2b07fb6b-87fe-5113-a764-17fb82174732","runner":null,"assets":null,
  "object_properties":[{"id":"role","label":"Role","kind":"choice","choices":["shack"]}],
  "game":{"id":"test","kinds":[{"id":"test.arsenal","version":1}]},
  "data_documents":[{"id":"arsenal","label":"Arsenal","path":"data/arsenal.json","kind":"test.arsenal"}]}"#,
    )?;
    std::fs::create_dir_all(root.join("schemas/test.arsenal"))?;
    std::fs::write(
        root.join("schemas/test.arsenal/v1.json"),
        r#"{"title": "Arsenal", "description": "The weapons a player can pick.",
  "type": "object", "required": ["kind", "version", "weapons"],
  "properties": {
    "kind": {"const": "test.arsenal", "description": "The document kind. Every Steelgum file names its kind."},
    "version": {"const": 1, "description": "The document version. Steelgum reads only this version; `steelgum --upgrade-project` raises older files."},
    "weapons": {"type": "array", "items": {"type": "object"}}
  }}"#,
    )?;
    std::fs::write(
        root.join("scenes/room.json"),
        steelgum::scene_fixture::upgrade(SCENE, "scenes/room.json"),
    )?;
    std::fs::write(
        root.join("data/arsenal.json"),
        "{\n  \"kind\": \"test.arsenal\",\n  \"version\": 1,\n  \"weapons\": []\n}\n",
    )?;
    let root = root.canonicalize()?;
    let context = ProjectContext::at(&root, &folder.path().join("state"));
    Ok((folder, context))
}

/// The labels of the `{id, uuid}` records a batch reply lists, each with a UUID.
fn ids(records: &Value) -> Vec<String> {
    let records = records.as_array().expect("a list of records");
    records
        .iter()
        .map(|record| {
            assert!(
                record["uuid"].as_str().is_some_and(|uuid| uuid.len() == 36),
                "{record}"
            );
            record["id"].as_str().expect("a label").to_owned()
        })
        .collect()
}

fn run(context: &ProjectContext, name: &str, arguments: Value) -> Result<Value> {
    let Value::Object(arguments) = arguments else {
        unreachable!("test arguments are objects")
    };
    project_tools::call(name, arguments, context).expect("a known tool")
}

#[test]
fn builds_a_shack_in_one_batch_and_logs_it() -> Result<()> {
    let (_folder, context) = project()?;
    let sha = run(&context, SCENE_TOOL, json!({}))?["working_sha256"].clone();
    let batch = json!({"scene": "scenes/room.json", "expected_sha256": sha, "ops": [
        {"op": "create_object", "id": "wall", "center": [0, 1, 0], "size": [3, 2, 0.2]},
        {"op": "create_object", "id": "roof", "center": [0, 2.3, 0], "size": [3, 0.1, 2], "rotation": [25, 0, 0]},
        {"op": "create_group", "id": "shack", "name": "Shack", "members": ["wall", "roof"], "properties": {"role": "shack"}},
        {"op": "move", "ids": ["shack"], "offset": [2, 0, 0]}
    ]});
    let edited = run(&context, EDIT_SCENE_TOOL, batch.clone())?;
    assert_eq!(ids(&edited["created"]), ["roof", "shack", "wall"]);
    assert_eq!(edited["through_window"], false);
    assert_eq!(edited["groups"][0]["properties"]["role"], "shack");
    let stale = run(&context, EDIT_SCENE_TOOL, batch)
        .unwrap_err()
        .to_string();
    assert!(stale.contains("changed since it was read"), "{stale}");

    let scene = run(&context, SCENE_TOOL, json!({}))?;
    assert_eq!(scene["working_sha256"], edited["working_sha256"]);
    let roof = scene["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|object| object["id"] == "roof")
        .unwrap();
    // Values come back at the precision the scene stores, not as widened f32 noise.
    assert_eq!(roof["center"], json!([2., 2.3, 0.]));
    assert_eq!(roof["size"], json!([3., 0.1, 2.]));
    let reported = edited["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|object| object["id"] == "roof")
        .unwrap();
    assert_eq!(reported["center"], json!([2., 2.3, 0.]));
    assert_eq!(roof["rotation"], json!([25., 0., 0.]));
    Ok(())
}

#[test]
fn authors_a_door_mover_and_its_triggers_and_reports_bad_values_by_pointer() -> Result<()> {
    let (_folder, context) = project()?;
    let sha = run(&context, SCENE_TOOL, json!({}))?["working_sha256"].clone();
    let mover = json!({"kind": "door", "axis": "y", "distance": 2, "speed": 4, "easing": "smooth", "wait": 3});
    let batch = json!({"scene": "scenes/room.json", "expected_sha256": sha, "ops": [
        {"op": "create_object", "id": "door", "center": [0, 1, 0], "size": [2, 2, 0.2], "mover": mover},
        {"op": "create_object", "id": "plate", "center": [0, 0.05, 2], "size": [1, 0.1, 1], "blocks": [],
         "behavior": {"kind": "activate", "target": "door", "on": "enter"}},
        {"op": "create_object", "id": "lever", "center": [2, 1, 0], "size": [0.2, 0.5, 0.2],
         "interactable": {"action": "01900000-0000-7000-8000-0000000000a7", "prompt": "Open", "radius": 1.5},
         "behavior": {"kind": "activate", "target": "door", "on": "interact"}}
    ]});
    let edited = run(&context, EDIT_SCENE_TOOL, batch)?;
    assert_eq!(ids(&edited["created"]), ["door", "lever", "plate"]);
    let text = std::fs::read_to_string(context.root()?.join("scenes/room.json"))?;
    let scene = steelgum::Scene::from_json(&text)?;
    let door = scene.object("door").unwrap().uuid;
    assert_eq!(
        scene.object("plate").unwrap().behavior,
        Some(steelgum::Behavior::Activate {
            target: door,
            on: steelgum::logic::Activation::Enter
        }),
        "a label in a batch is stored as the UUID it names"
    );

    let sha = edited["working_sha256"].clone();
    let wrong = run(
        &context,
        project_tools::EDIT_TOOL,
        json!({"scene": "scenes/room.json", "expected_sha256": sha, "object_id": "door",
               "mover": {"kind": "door", "axis": "y", "distance": 2, "speed": -1, "easing": "linear"}}),
    )
    .unwrap_err()
    .to_string();
    assert!(wrong.contains("/objects/1/mover/speed"), "{wrong}");
    let cleared = run(
        &context,
        project_tools::EDIT_TOOL,
        json!({"scene": "scenes/room.json", "expected_sha256": sha, "object_id": "lever",
               "behavior": null, "interactable": null}),
    )?;
    assert!(cleared["after"].get("interactable").is_none(), "{cleared}");
    Ok(())
}

#[test]
fn reads_and_patches_registered_documents() -> Result<()> {
    let (_folder, context) = project()?;
    let listed = run(&context, DOCUMENTS_TOOL, json!({}))?;
    assert_eq!(listed["documents"][2]["document"], "arsenal");
    let read = run(&context, DOCUMENTS_TOOL, json!({"document": "arsenal"}))?;
    assert_eq!(
        read["value"],
        json!({"kind": "test.arsenal", "version": 1, "weapons": []})
    );
    let edited = run(
        &context,
        EDIT_DOCUMENT_TOOL,
        json!({
            "document": "arsenal", "expected_sha256": read["sha256"],
            "patch": [{"op": "add", "path": "/weapons/-", "value": {"id": "m4a1", "name": "M4A1", "cycle_ticks": 4}}]
        }),
    )?;
    // preserve_order keeps the agent's key order in the written file.
    let text = std::fs::read_to_string(context.root()?.join("data/arsenal.json"))?;
    assert_eq!(
        text,
        "{\n  \"kind\": \"test.arsenal\",\n  \"version\": 1,\n  \"weapons\": [{\"id\": \"m4a1\", \"name\": \"M4A1\", \"cycle_ticks\": 4}]\n}\n"
    );
    assert_eq!(edited["changed"], json!(["/weapons/-"]));
    let one = run(
        &context,
        DOCUMENTS_TOOL,
        json!({"document": "arsenal", "pointer": "/weapons/id=m4a1/cycle_ticks"}),
    )?;
    assert_eq!(one["value"], 4);

    let route = run(
        &context,
        EDIT_DOCUMENT_TOOL,
        json!({
            "document": "playtests/walk.json",
            "initial": {"kind": "steelgum.playtest-route", "version": 2,
                        "scene": steelgum::scene_fixture::scene("scenes/room.json"), "steps": []}
        }),
    )?;
    assert_eq!(route["created"], true);
    let manifest = run(
        &context,
        DOCUMENTS_TOOL,
        json!({"document": "steelgum.json"}),
    )?;
    let broken = run(
        &context,
        EDIT_DOCUMENT_TOOL,
        json!({
            "document": "steelgum.json", "expected_sha256": manifest["sha256"],
            "patch": [{"op": "replace", "path": "/version", "value": 9}]
        }),
    )
    .unwrap_err();
    let broken = format!("{broken:#}");
    assert!(
        broken.contains("/version: an edit cannot change \"version\""),
        "{broken}"
    );
    Ok(())
}

#[test]
fn dry_runs_check_without_writing() -> Result<()> {
    let (_folder, context) = project()?;
    let sha = run(&context, SCENE_TOOL, json!({}))?["working_sha256"].clone();
    let planned = run(
        &context,
        EDIT_SCENE_TOOL,
        json!({"scene": "scenes/room.json", "expected_sha256": sha, "dry_run": true,
               "ops": [{"op": "set_object", "id": "floor", "color": [1, 2, 3]}]}),
    )?;
    assert_eq!(planned["dry_run"], true);
    assert_eq!(planned["applied"], false);
    assert_eq!(planned["working_sha256"], sha);
    assert_ne!(planned["planned_sha256"], sha);
    assert_eq!(planned["before"]["objects"][0]["color"], json!([9, 9, 9]));
    assert_eq!(planned["objects"][0]["color"], json!([1, 2, 3]));
    assert_eq!(run(&context, SCENE_TOOL, json!({}))?["working_sha256"], sha);

    let material = json!({"id": "paint", "name": "Paint", "roughness": 0.5,
                          "uv": {"projection": "world_box", "tile_size": 1}});
    let planned = run(
        &context,
        EDIT_DOCUMENT_TOOL,
        json!({"document": "materials.json", "dry_run": true,
               "patch": [{"op": "add", "path": "/materials", "value": [material]}]}),
    )?;
    assert!(!context.root()?.join("materials.json").exists());
    assert_eq!(planned["changes"][0]["pointer"], "/materials");
    assert!(
        planned["text"]
            .as_str()
            .is_some_and(|text| text.contains("\"id\": \"paint\"")),
        "{planned}"
    );
    let minted = &planned["identity"][0];
    assert_eq!(
        (&minted["action"], &minted["id"], &minted["provisional"]),
        (&json!("minted"), &json!("paint"), &json!(true))
    );
    assert!(
        planned["text"]
            .as_str()
            .is_some_and(|text| text.contains(&format!("\"uuid\": {}", minted["uuid"])))
    );
    Ok(())
}

#[test]
fn lists_and_describes_document_kinds() -> Result<()> {
    let (_folder, context) = project()?;
    let listed = run(&context, DOCUMENTS_TOOL, json!({}))?;
    assert_eq!(listed["kinds"][0]["id"], "steelgum.surface-materials");
    assert_eq!(listed["documents"][1]["kind"], "steelgum.surface-materials");
    assert_eq!(listed["documents"][1]["exists"], false);
    let kind = run(
        &context,
        DOCUMENTS_TOOL,
        json!({"kind": "steelgum.surface-materials"}),
    )?;
    assert_eq!(kind["schema"]["properties"]["version"]["const"], 2);
    assert_eq!(kind["location"]["path"], "materials.json");
    let unknown = run(
        &context,
        DOCUMENTS_TOOL,
        json!({"kind": "steelgum.nothing"}),
    )
    .unwrap_err()
    .to_string();
    assert!(unknown.contains("No document kind"), "{unknown}");
    Ok(())
}
