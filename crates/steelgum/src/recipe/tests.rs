use std::path::Path;

use serde_json::{Value, json};

use super::*;
use crate::kinds::{self, KindContext, NamedFiles};

fn example() -> Value {
    let text = include_str!("../../../../schemas/steelgum.recipe/example.json");
    serde_json::from_str(text).expect("the committed example is JSON")
}

/// The JSON Pointers of every problem in a recipe, checked without opening files.
fn problems(value: Value) -> Vec<String> {
    problems_in(Path::new("."), value, NamedFiles::Skip)
}

fn problems_in(root: &Path, value: Value, named_files: NamedFiles) -> Vec<String> {
    match kinds::load::<Recipe>(
        value,
        &KindContext {
            root,
            document: Path::new("recipes/test.json"),
            named_files,
        },
    ) {
        Ok(_) => Vec::new(),
        Err(error) => error
            .problems
            .iter()
            .map(|problem| format!("{} {}", problem.pointer, problem.message))
            .collect(),
    }
}

fn has(problems: &[String], pointer: &str, words: &str) -> bool {
    problems
        .iter()
        .any(|problem| problem.starts_with(&format!("{pointer} ")) && problem.contains(words))
}

fn recipe(step: Value) -> Value {
    json!({"kind": "steelgum.recipe", "version": 1, "label": "Test", "timeout_seconds": 60, "step": step})
}

#[test]
fn the_example_is_a_valid_blockout_and_lists_its_output() {
    let recipe: Recipe = kinds::load(
        example(),
        &KindContext {
            root: Path::new("."),
            document: Path::new("recipes/crate.json"),
            named_files: NamedFiles::Skip,
        },
    )
    .expect("the example is valid");
    assert_eq!(recipe.step.name(), "blockout");
    let outputs = recipe.step.outputs();
    assert_eq!(outputs.len(), 1);
    assert_eq!(outputs[0].pointer, "/step/output");
    assert_eq!(outputs[0].path, Path::new("assets/models/crate.glb"));
    assert!(recipe.step.inputs().is_empty());
    let Step::Blockout(blockout) = &recipe.step else {
        panic!("a blockout");
    };
    assert!(blockout.is_tool("handle-slot") && !blockout.is_tool("strap"));
}

#[test]
fn schema_problems_name_the_field() {
    let mut value = example();
    value["step"]["type"] = json!("sculpt");
    assert!(!problems(value).is_empty());
    let mut value = example();
    value["step"]["parts"][0]["bevel"]["segments"] = json!(40);
    assert!(has(&problems(value), "/step/parts/0/bevel/segments", ""));
    let mut value = example();
    value["timeout_seconds"] = json!(0);
    assert!(has(&problems(value), "/timeout_seconds", ""));
    let mut value = example();
    value["step"]["parts"][2]["shape"]["segments"] = json!(2);
    assert!(has(&problems(value), "/step/parts/2/shape/segments", ""));
}

#[test]
fn blockout_references_are_checked() {
    let mut value = example();
    value["step"]["parts"][2]["material"] = json!("brass");
    value["step"]["parts"][2]["parent"] = json!("lid");
    value["step"]["parts"][0]["booleans"][0]["part"] = json!("body");
    value["step"]["materials"][1]["base_color"] = json!([1.5, 0, 0]);
    let found = problems(value);
    assert!(has(&found, "/step/parts/2/material", "brass"), "{found:?}");
    assert!(has(&found, "/step/parts/2/parent", "lid"), "{found:?}");
    assert!(
        has(&found, "/step/parts/0/booleans/0/part", "itself"),
        "{found:?}"
    );
    assert!(
        has(&found, "/step/materials/1/base_color", "0 to 1"),
        "{found:?}"
    );

    let mut value = example();
    value["step"]["parts"][0]["parent"] = json!("strap");
    let found = problems(value);
    assert!(
        found
            .iter()
            .any(|problem| problem.ends_with("the parents form a loop")),
        "{found:?}"
    );

    let mut value = example();
    value["step"]["parts"][2]["id"] = json!("body");
    assert!(has(&problems(value), "/step/parts/2/id", "repeats"));

    let mut value = example();
    value["step"]["parts"][2]["parent"] = json!("handle-slot");
    assert!(has(
        &problems(value),
        "/step/parts/2/parent",
        "boolean tool"
    ));
}

#[test]
fn outputs_are_new_files_of_the_right_type() {
    let found = problems(recipe(json!({
        "type": "uv_unwrap",
        "input": "assets/crate.glb",
        "output": "assets/crate.glb",
        "method": {"kind": "smart_project", "angle_limit_degrees": 66, "island_margin": 0.02}
    })));
    assert!(
        has(&found, "/step/output", "never changes its inputs"),
        "{found:?}"
    );

    let found = problems(recipe(json!({
        "type": "decimate",
        "input": "assets/crate.png",
        "output": "../crate.glb",
        "ratio": 0.5
    })));
    assert!(
        has(&found, "/step/input", "a .glb or .gltf file"),
        "{found:?}"
    );
    assert!(has(&found, "/step/output", "relative"), "{found:?}");

    let found = problems(recipe(json!({
        "type": "lods",
        "input": "assets/crate.glb",
        "levels": [
            {"ratio": 0.5, "output": "assets/crate.lod1.glb"},
            {"ratio": 0.6, "output": "assets/crate.lod1.glb"}
        ]
    })));
    assert!(has(&found, "/step/levels/1/ratio", "fewer"), "{found:?}");
    assert!(
        has(&found, "/step/levels/1/output", "already written"),
        "{found:?}"
    );
}

#[test]
fn procedural_textures_need_a_mesh_for_edges_and_occlusion() {
    let step = json!({
        "type": "procedural_texture",
        "surface": {"kind": "plane"},
        "material": {"kind": "camo", "colors": [[0.2, 0.25, 0.1], [0.4, 0.35, 0.2]], "scale": 4, "roughness": 0.7},
        "wear": {"edge_scuffs": 0.5, "scratches": 0.2, "dirt": 0.3, "scuff_color": [0.6, 0.6, 0.6], "dirt_color": [0.2, 0.15, 0.1]},
        "size": 256,
        "seed": 3,
        "maps": [
            {"map": "base_color", "output": "assets/camo/base_color.png"},
            {"map": "ambient_occlusion", "output": "assets/camo/ao.png"},
            {"map": "base_color", "output": "assets/camo/again.png"}
        ]
    });
    let found = problems(recipe(step.clone()));
    assert!(
        has(&found, "/step/wear/edge_scuffs", "no edges"),
        "{found:?}"
    );
    assert!(has(&found, "/step/maps/1/map", "occlusion"), "{found:?}");
    assert!(
        has(&found, "/step/maps/2/map", "already baked"),
        "{found:?}"
    );

    let parsed: Recipe = serde_json::from_value(recipe(step)).expect("a recipe");
    let outputs = parsed.step.outputs();
    assert_eq!(
        outputs[0].format,
        FileFormat::Image {
            size: Some([256, 256])
        }
    );
}

#[test]
fn inputs_must_exist_when_files_are_checked() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    std::fs::create_dir(folder.path().join("assets"))?;
    std::fs::write(folder.path().join("assets/high.glb"), b"glTF")?;
    let value = recipe(json!({
        "type": "bake",
        "input": "assets/low.glb",
        "source": {"kind": "high_poly", "mesh": "assets/high.glb", "cage_extrusion": 0.05},
        "size": 512,
        "maps": [{"map": "roughness", "output": "assets/low_roughness.png"}]
    }));
    let found = problems_in(folder.path(), value.clone(), NamedFiles::Check);
    assert!(has(&found, "/step/input", ""), "{found:?}");
    assert!(!has(&found, "/step/source/mesh", ""), "{found:?}");
    assert!(has(&found, "/step/maps/0/map", "high_poly"), "{found:?}");
    let skipped = problems_in(folder.path(), value, NamedFiles::Skip);
    assert!(!has(&skipped, "/step/input", ""), "{skipped:?}");
    Ok(())
}

#[test]
fn every_step_type_parses_and_names_its_files() {
    let steps = [
        json!({"type": "decimate", "input": "a.glb", "output": "b.glb", "ratio": 0.5}),
        json!({"type": "decal", "input": "a.glb", "output": "b.glb", "base_color_output": "b.png", "size": 512,
        "decals": [
            {"content": {"kind": "text", "text": "07", "color": [1, 1, 1]},
             "placement": {"kind": "uv", "center": [0.5, 0.5], "size": [0.2, 0.1], "rotation_degrees": 0}},
            {"content": {"kind": "image", "image": "mark.png"},
             "placement": {"kind": "projector", "origin": [0, 1, 0], "rotation_degrees": [0, 0, 0], "size": [0.3, 0.3], "depth": 0.2}}
        ]}),
        json!({"type": "render_preview", "input": "a.glb", "output": "a.png", "size": [256, 96],
               "view": "right", "style": "silhouette", "background": {"kind": "transparent"}}),
        json!({"type": "bake", "input": "a.glb", "source": {"kind": "own_materials"}, "size": 64,
               "maps": [{"map": "base_color", "output": "a_color.png"}], "model": "a_baked.glb"}),
    ];
    let names: Vec<Vec<String>> = steps
        .into_iter()
        .map(|step| {
            let value = recipe(step);
            assert!(
                problems(value.clone()).is_empty(),
                "{:?}",
                problems(value.clone())
            );
            let parsed: Recipe = serde_json::from_value(value).expect("a recipe");
            parsed
                .step
                .files()
                .into_iter()
                .map(|file| format!("{:?} {}", file.role, file.pointer))
                .collect()
        })
        .collect();
    assert_eq!(names[0], ["Input /step/input", "Output /step/output"]);
    assert_eq!(
        names[1],
        [
            "Input /step/input",
            "Input /step/decals/1/content/image",
            "Output /step/output",
            "Output /step/base_color_output"
        ]
    );
    assert_eq!(names[2], ["Input /step/input", "Output /step/output"]);
    assert_eq!(
        names[3],
        [
            "Input /step/input",
            "Output /step/maps/0/output",
            "Output /step/model"
        ]
    );
}

#[test]
fn a_result_needs_its_header_and_version() {
    let ok = exchange::parse_result(
        r#"{"kind":"steelgum.recipe-result","version":1,"outcome":{"status":"failed","error":"no mesh"}}"#,
    )
    .expect("a result");
    assert_eq!(
        ok,
        exchange::Outcome::Failed {
            error: "no mesh".into()
        }
    );
    let newer = exchange::parse_result(
        r#"{"kind":"steelgum.recipe-result","version":2,"outcome":{"status":"failed","error":"x"}}"#,
    )
    .unwrap_err();
    let message = ErrorChain(&newer).to_string();
    assert!(message.contains("version 2"), "{message}");
    let headless = exchange::parse_result(r#"{"version":1}"#).unwrap_err();
    let message = ErrorChain(&headless).to_string();
    assert!(message.contains("kind"), "{message}");
}
