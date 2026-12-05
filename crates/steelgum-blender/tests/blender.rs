//! Real headless Blender runs. They need Blender 4.2 or newer where
//! Steelgum's dependency check finds it (`PATH` or an installer's usual
//! place), so they are ignored by default:
//!
//! ```sh
//! cargo test -p steelgum-blender --test blender -- --ignored
//! ```

use std::path::Path;

use serde_json::{Value, json};
use steelgum::dependencies::{Context, Environment, Overrides, RustPin};
use steelgum::job::JobControl;
use steelgum_blender::{OutputFacts, Report, Request, run};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn run_recipe(recipe: &Value) -> Result<(tempfile::TempDir, Report), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let root = folder.path();
    std::fs::create_dir_all(root.join("recipes"))?;
    std::fs::write(
        root.join("steelgum.json"),
        json!({"version": 1, "name": "Recipes", "scene": "scenes/room.json",
               "data_documents": [{"id": "recipe", "label": "Recipe", "path": "recipes/recipe.json", "kind": "steelgum.recipe"}]})
            .to_string(),
    )?;
    std::fs::write(root.join("recipes/recipe.json"), recipe.to_string())?;
    let runs = root.join(".runs");
    let dependencies = Context {
        environment: Environment::current(),
        overrides: Overrides::new(),
        rust: RustPin::steelgum(),
    };
    let report = run(
        &Request {
            root,
            recipe: Path::new("recipes/recipe.json"),
            overwrite: false,
            dependencies: &dependencies,
            runs: &runs,
        },
        &JobControl::default(),
    )?;
    Ok((folder, report))
}

#[test]
#[ignore = "needs Blender 4.2 or newer installed"]
fn a_blockout_writes_a_model_steelgum_loads() -> TestResult {
    let example: Value = serde_json::from_str(include_str!(
        "../../../schemas/steelgum.recipe/example.json"
    ))?;
    let (folder, report) = run_recipe(&example)?;
    let model = steelgum_model::Model::load(&folder.path().join("assets/models/crate.glb"))?;
    let names: Vec<&str> = model.nodes.iter().map(|node| node.name.as_str()).collect();
    assert!(
        names.contains(&"body") && names.contains(&"strap"),
        "{names:?}"
    );
    assert!(
        !names.contains(&"handle-slot"),
        "the boolean tool is not written"
    );
    let OutputFacts::Model { triangles, .. } = report.written[0].facts else {
        panic!("a model");
    };
    assert!(
        triangles > 12,
        "the bevel and slot add triangles: {triangles}"
    );
    assert!(report.captures[0].png_path.is_file());
    Ok(())
}

#[test]
#[ignore = "needs Blender 4.2 or newer installed"]
fn a_procedural_texture_writes_png_maps() -> TestResult {
    let recipe = json!({
        "kind": "steelgum.recipe", "version": 1, "label": "Woodland camo", "timeout_seconds": 300,
        "step": {
            "type": "procedural_texture",
            "surface": {"kind": "plane"},
            "material": {"kind": "camo", "colors": [[0.05, 0.06, 0.03], [0.12, 0.16, 0.06], [0.25, 0.2, 0.1]],
                         "scale": 3, "roughness": 0.8},
            "wear": {"edge_scuffs": 0, "scratches": 0.4, "dirt": 0.5,
                     "scuff_color": [0.5, 0.5, 0.5], "dirt_color": [0.2, 0.15, 0.08]},
            "size": 128, "seed": 7,
            "maps": [{"map": "base_color", "output": "assets/camo/base_color.png"},
                     {"map": "roughness", "output": "assets/camo/roughness.png"},
                     {"map": "normal", "output": "assets/camo/normal.png"}]
        }
    });
    let (folder, report) = run_recipe(&recipe)?;
    for map in ["base_color", "roughness", "normal"] {
        let path = folder.path().join(format!("assets/camo/{map}.png"));
        assert_eq!(steelgum::materials::png_size(&path)?, [128, 128], "{map}");
    }
    assert_eq!(report.written.len(), 3);
    assert!(
        report
            .captures
            .iter()
            .all(|capture| capture.png_path.is_file())
    );
    Ok(())
}
