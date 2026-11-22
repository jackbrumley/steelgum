use serde_json::json;

use super::*;
use crate::agent_activity;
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
        r#"{"version":1,"name":"Test","scene":"scenes/room.json","runner":null,"assets":null,
  "object_properties":[{"id":"role","label":"Role","kind":"choice","choices":["shack"]}],
  "data_documents":[{"id":"arsenal","label":"Arsenal","path":"data/arsenal.json"}]}"#,
    )?;
    std::fs::write(root.join("scenes/room.json"), SCENE)?;
    std::fs::write(root.join("data/arsenal.json"), "{\n  \"weapons\": []\n}\n")?;
    let root = root.canonicalize()?;
    let context = ProjectContext::at(&root, &folder.path().join("state"));
    Ok((folder, context))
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
    assert_eq!(edited["created"], json!(["roof", "shack", "wall"]));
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
    let center: Vec<f64> = serde_json::from_value(roof["center"].clone())?;
    assert!(
        (center[0] - 2.).abs() < 1e-6 && (center[1] - 2.3).abs() < 1e-6,
        "{center:?}"
    );
    assert_eq!(roof["rotation"], json!([25., 0., 0.]));

    let activity = agent_activity::recent(context.state()?, context.root()?, 5)?;
    assert_eq!(
        activity[0].summary,
        "Edited scenes/room.json: 3 created, 0 changed, 0 deleted"
    );
    Ok(())
}

#[test]
fn reads_and_patches_registered_documents() -> Result<()> {
    let (_folder, context) = project()?;
    let listed = run(&context, DOCUMENTS_TOOL, json!({}))?;
    assert_eq!(listed["documents"][1]["document"], "arsenal");
    let read = run(&context, DOCUMENTS_TOOL, json!({"document": "arsenal"}))?;
    assert_eq!(read["value"], json!({"weapons": []}));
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
        "{\n  \"weapons\": [{\"id\": \"m4a1\", \"name\": \"M4A1\", \"cycle_ticks\": 4}]\n}\n"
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
            "document": "playtests/walk.json", "initial": {"scene": "scenes/room.json", "steps": []}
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
    .unwrap_err()
    .to_string();
    assert!(broken.contains("unsupported project version"), "{broken}");
    Ok(())
}
