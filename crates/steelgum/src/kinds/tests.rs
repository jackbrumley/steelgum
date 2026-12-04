use std::path::Path;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::*;
use crate::materials::MaterialLibrary;

/// A kind at version 3 that shipped as versions 1 and 2, to exercise migrations.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Profile {
    version: u32,
    /// Metres per second.
    #[schemars(range(min = 0.1, max = 20))]
    walk_speed: f32,
    stances: Vec<String>,
}

impl EngineKind for Profile {
    const ID: &'static str = "steelgum.test-profile";
    const VERSION: u32 = 3;
    const LABEL: &'static str = "Test profile";
    const DESCRIPTION: &'static str = "A kind for registry tests.";
    const LOCATION: Location = Location::Declared;

    fn migrations() -> Vec<Migration> {
        vec![
            // Version 1 called the walk speed `speed`.
            Migration {
                from: 1,
                upgrade: |value| {
                    let object = value.as_object_mut().ok_or("expected an object")?;
                    let speed = object.remove("speed").ok_or("missing speed")?;
                    object.insert("walk_speed".into(), speed);
                    Ok(())
                },
            },
            // Version 2 had a single `stance`.
            Migration {
                from: 2,
                upgrade: |value| {
                    let object = value.as_object_mut().ok_or("expected an object")?;
                    let stance = object.remove("stance").ok_or("missing stance")?;
                    object.insert("stances".into(), json!([stance]));
                    Ok(())
                },
            },
        ]
    }

    fn check(&self, _: &KindContext<'_>) -> Vec<Problem> {
        let mut problems = Vec::new();
        for (index, stance) in self.stances.iter().enumerate() {
            if self.stances[..index].contains(stance) {
                problems.push(Problem {
                    pointer: format!("/stances/{index}"),
                    message: format!("{stance:?} is listed twice"),
                });
            }
        }
        problems
    }
}

fn registry() -> KindRegistry {
    let mut registry = KindRegistry::default();
    registry.register::<Profile>().unwrap();
    registry
}

fn context() -> KindContext<'static> {
    KindContext {
        root: Path::new("."),
    }
}

#[test]
fn engine_kinds_register_with_checkable_schemas() {
    let kind = engine()
        .get(MaterialLibrary::ID)
        .expect("materials are registered");
    assert_eq!(kind.version(), 1);
    assert_eq!(kind.location(), Location::Fixed("materials.json"));
    assert_eq!(
        engine().fixed(Path::new("materials.json")).map(Kind::id),
        Some(MaterialLibrary::ID)
    );
    let schema = kind.schema();
    crate::json_schema::check_schema(schema).unwrap();
    assert_eq!(schema["properties"]["version"]["const"], 1);
    let material = &schema["$defs"]["SurfaceMaterial"];
    assert_eq!(material["properties"]["roughness"]["maximum"], 1.0);
    assert_eq!(material["additionalProperties"], false);
    assert!(
        material["properties"]["object_tint"]["description"]
            .as_str()
            .is_some_and(|text| text.contains("object's own `color`")),
        "doc comments become descriptions: {material}"
    );
    assert_eq!(kind.describe()["schema"], *schema);
}

#[test]
fn rejects_malformed_registrations() {
    let mut registry = registry();
    let error = registry.register::<Profile>().unwrap_err();
    assert!(error.contains("registered twice"), "{error}");

    #[derive(Serialize, Deserialize, JsonSchema)]
    struct Unversioned {
        name: String,
    }
    impl EngineKind for Unversioned {
        const ID: &'static str = "steelgum.unversioned";
        const VERSION: u32 = 1;
        const LABEL: &'static str = "Unversioned";
        const DESCRIPTION: &'static str = "";
        const LOCATION: Location = Location::Declared;
        fn check(&self, _: &KindContext<'_>) -> Vec<Problem> {
            Vec::new()
        }
    }
    let error = registry.register::<Unversioned>().unwrap_err();
    assert!(error.contains("version field"), "{error}");
}

#[test]
fn migrates_each_shipped_version_to_the_current_one() {
    let registry = registry();
    let kind = registry.get(Profile::ID).unwrap();
    let loaded = kind
        .load(
            json!({"version": 1, "speed": 4.5, "stance": "stand"}),
            &context(),
        )
        .unwrap();
    assert_eq!(
        loaded.value,
        json!({"version": 3, "walk_speed": 4.5, "stances": ["stand"]})
    );
    assert_eq!(loaded.migrated_from, Some(1));

    let current = json!({"version": 3, "walk_speed": 2, "stances": ["crouch"]});
    let loaded = kind.load(current.clone(), &context()).unwrap();
    assert_eq!(
        loaded,
        Loaded {
            value: current,
            migrated_from: None
        }
    );

    let failed = kind
        .load(json!({"version": 2, "walk_speed": 1}), &context())
        .unwrap_err();
    assert_eq!(failed.problems[0].pointer, "");
    assert!(
        failed.problems[0]
            .message
            .contains("upgrading version 2 to 3: missing stance"),
        "{failed}"
    );
}

#[test]
fn reports_each_problem_at_its_pointer() {
    let registry = registry();
    let kind = registry.get(Profile::ID).unwrap();
    let pointers = |value| -> Vec<String> {
        kind.load(value, &context())
            .unwrap_err()
            .problems
            .into_iter()
            .map(|problem| problem.pointer)
            .collect()
    };
    assert_eq!(pointers(json!({"version": 4})), ["/version"]);
    assert_eq!(pointers(json!({"walk_speed": 1})), ["/version"]);
    assert_eq!(pointers(json!({"version": 0})), ["/version"]);
    assert_eq!(
        pointers(json!({"version": 3, "walk_speed": 40, "stances": [], "extra": true})),
        ["/extra", "/walk_speed"]
    );
    assert_eq!(
        pointers(json!({"version": 3, "walk_speed": 1, "stances": ["a", "b", "a"]})),
        ["/stances/2"]
    );
}

#[test]
fn checks_material_rules_with_pointers() {
    let folder = tempfile::tempdir().unwrap();
    let context = KindContext {
        root: folder.path(),
    };
    let kind = engine_kind::<MaterialLibrary>();
    let library = |materials| json!({"version": 1, "materials": materials});
    let paint = json!({"id": "paint", "name": "Paint", "roughness": 0.5,
                       "uv": {"projection": "world_box", "tile_size": 1}});
    let problem = |value| kind.load(value, &context).unwrap_err().problems[0].clone();

    assert!(kind.load(library(json!([paint])), &context).is_ok());
    let mut rough = paint.clone();
    rough["roughness"] = json!(1.5);
    assert_eq!(
        problem(library(json!([rough]))).pointer,
        "/materials/0/roughness"
    );
    assert_eq!(
        problem(library(json!([paint, paint]))).pointer,
        "/materials/1/id"
    );
    let mut textured = paint.clone();
    textured["textures"] = json!({"normal": "textures/missing.png"});
    let missing = problem(library(json!([textured])));
    assert_eq!(missing.pointer, "/materials/0/textures/normal");

    let typed: MaterialLibrary = load(library(json!([paint])), &context).unwrap();
    assert_eq!(typed.materials[0].id, "paint");
}
