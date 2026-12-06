use crate::kinds::{KindId, TextLayout};
use std::path::Path;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::*;
use crate::materials::MaterialLibrary;

/// A kind at version 3 that shipped as versions 1 and 2, to exercise
/// migrations. Versions 1 and 2 stored `version` but no `kind`.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Profile {
    kind: String,
    version: u32,
    /// Metres per second.
    #[schemars(range(min = 0.1, max = 20))]
    walk_speed: f32,
    stances: Vec<String>,
}

impl EngineKind for Profile {
    const ID: KindId = KindId::new("steelgum.test-profile");
    const VERSION: u32 = 3;
    const LABEL: &'static str = "Test profile";
    const DESCRIPTION: &'static str = "A kind for registry tests.";
    const LOCATION: Location = Location::Declared;
    const SCOPE: Scope = Scope::Authored;
    const UNHEADED: Unheaded = Unheaded::VersionOnly { through: 2 };
    const LAYOUT: TextLayout = TextLayout::Indented;

    fn migrations() -> Vec<Migration> {
        vec![
            // Version 1 called the walk speed `speed`.
            Migration {
                from: 1,
                upgrade: |value, _| {
                    let object = value.as_object_mut().ok_or("expected an object")?;
                    let speed = object.remove("speed").ok_or("missing speed")?;
                    object.insert("walk_speed".into(), speed);
                    Ok(())
                },
            },
            // Version 2 had a single `stance`.
            Migration {
                from: 2,
                upgrade: |value, _| {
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

    fn named_files(&self) -> Vec<crate::kinds::NamedFile> {
        Vec::new()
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
        document: Path::new("profiles/walker.json"),
        named_files: crate::kinds::NamedFiles::Check,
    }
}

/// A current profile document.
fn current(walk_speed: f64, stances: Value) -> Value {
    json!({"kind": Profile::ID.as_str(), "version": 3, "walk_speed": walk_speed, "stances": stances})
}

#[test]
fn engine_kinds_register_with_checkable_schemas() {
    let kind = engine()
        .unwrap()
        .get(MaterialLibrary::ID.as_str())
        .expect("materials are registered");
    assert_eq!(kind.version(), 2);
    assert_eq!(kind.location(), Location::Fixed("materials.json"));
    assert_eq!(kind.scope(), Scope::Authored);
    assert_eq!(
        engine()
            .unwrap()
            .fixed(Path::new("materials.json"))
            .map(Kind::id),
        Some(MaterialLibrary::ID.as_str())
    );
    let schema = kind.schema();
    crate::json_schema::check_schema(schema).unwrap();
    assert_eq!(schema["properties"]["version"]["const"], 2);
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
fn a_headed_kind_requires_both_header_fields_as_constants() {
    let registry = registry();
    let schema = registry.get(Profile::ID.as_str()).unwrap().schema();
    assert_eq!(schema["properties"]["kind"]["const"], Profile::ID.as_str());
    assert_eq!(schema["properties"]["version"]["const"], 3);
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
        const ID: KindId = KindId::new("steelgum.unversioned");
        const VERSION: u32 = 1;
        const LABEL: &'static str = "Unversioned";
        const DESCRIPTION: &'static str = "";
        const LOCATION: Location = Location::Declared;
        const SCOPE: Scope = Scope::Authored;
        const UNHEADED: Unheaded = Unheaded::None;
        const LAYOUT: TextLayout = TextLayout::Indented;
        fn check(&self, _: &KindContext<'_>) -> Vec<Problem> {
            Vec::new()
        }

        fn named_files(&self) -> Vec<crate::kinds::NamedFile> {
            Vec::new()
        }
    }
    let error = registry.register::<Unversioned>().unwrap_err();
    assert!(error.contains("required top-level kind field"), "{error}");

    /// Version 2 with no step from version 1.
    #[derive(Serialize, Deserialize, JsonSchema)]
    struct Gapped {
        kind: String,
        version: u32,
    }
    impl EngineKind for Gapped {
        const ID: KindId = KindId::new("steelgum.gapped");
        const VERSION: u32 = 2;
        const LABEL: &'static str = "Gapped";
        const DESCRIPTION: &'static str = "";
        const LOCATION: Location = Location::Declared;
        const SCOPE: Scope = Scope::Authored;
        const UNHEADED: Unheaded = Unheaded::None;
        const LAYOUT: TextLayout = TextLayout::Indented;
        fn check(&self, _: &KindContext<'_>) -> Vec<Problem> {
            Vec::new()
        }

        fn named_files(&self) -> Vec<crate::kinds::NamedFile> {
            Vec::new()
        }
    }
    let error = registry.register::<Gapped>().unwrap_err();
    assert!(error.contains("no migration from version 1"), "{error}");
}

#[test]
fn upgrades_each_shipped_version_to_the_current_one() {
    let registry = registry();
    let kind = registry.get(Profile::ID.as_str()).unwrap();
    let upgraded = kind
        .upgrade(
            json!({"version": 1, "speed": 4.5, "stance": "stand"}),
            &context().migration(),
        )
        .unwrap();
    assert_eq!(upgraded.value, current(4.5, json!(["stand"])));
    assert_eq!(upgraded.migrated_from, Some(1));

    let document = current(2.0, json!(["crouch"]));
    let upgraded = kind
        .upgrade(document.clone(), &context().migration())
        .unwrap();
    assert_eq!(
        upgraded,
        Upgraded {
            value: document,
            migrated_from: None
        }
    );

    let failed = kind
        .upgrade(
            json!({"version": 2, "walk_speed": 1}),
            &context().migration(),
        )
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
fn loading_refuses_an_older_authored_document_and_names_the_upgrade() {
    let registry = registry();
    let kind = registry.get(Profile::ID.as_str()).unwrap();
    let older = json!({"version": 2, "walk_speed": 1, "stance": "stand"});
    let error = kind.load(older.clone(), &context()).unwrap_err();
    assert_eq!(error.problems[0].pointer, "/version");
    assert!(
        error.problems[0].message.contains(UPGRADE_COMMAND)
            && error.problems[0].message.contains("version 2"),
        "{error}"
    );
    let per_user = kind.upgrade_per_user(older, &context(), None).unwrap_err();
    assert!(
        per_user.to_string().contains("authored project data"),
        "{per_user}"
    );
    assert!(
        kind.load(current(2.0, json!(["crouch"])), &context())
            .is_ok()
    );
}

/// A per-user kind upgrades on load, so its owner can write it back.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Preferences {
    kind: String,
    version: u32,
    theme: String,
}

impl EngineKind for Preferences {
    const ID: KindId = KindId::new("steelgum.test-preferences");
    const VERSION: u32 = 2;
    const LABEL: &'static str = "Test preferences";
    const DESCRIPTION: &'static str = "A per-user kind for registry tests.";
    const LOCATION: Location = Location::Declared;
    const SCOPE: Scope = Scope::PerUser;
    // Version 1 stored neither header field.
    const UNHEADED: Unheaded = Unheaded::Bare { through: 1 };
    const LAYOUT: TextLayout = TextLayout::Indented;

    fn migrations() -> Vec<Migration> {
        vec![Migration {
            from: 1,
            upgrade: |value, _| {
                let object = value.as_object_mut().ok_or("expected an object")?;
                let dark = object.remove("dark").ok_or("missing dark")?;
                let theme = if dark == json!(true) { "dark" } else { "light" };
                object.insert("theme".into(), json!(theme));
                Ok(())
            },
        }]
    }

    fn check(&self, _: &KindContext<'_>) -> Vec<Problem> {
        Vec::new()
    }

    fn named_files(&self) -> Vec<crate::kinds::NamedFile> {
        Vec::new()
    }
}

#[test]
fn a_per_user_kind_upgrades_on_load() {
    let mut registry = KindRegistry::default();
    registry.register::<Preferences>().unwrap();
    let kind = registry.get(Preferences::ID.as_str()).unwrap();
    let upgraded = kind
        .upgrade_per_user(json!({"dark": true}), &context(), None)
        .unwrap();
    assert_eq!(
        upgraded.value,
        json!({"kind": Preferences::ID.as_str(), "version": 2, "theme": "dark"})
    );
    assert_eq!(upgraded.migrated_from, Some(1));
    let error = kind.load(json!({"dark": true}), &context()).unwrap_err();
    assert!(error.to_string().contains(UPGRADE_COMMAND), "{error}");
}

#[test]
fn identifies_a_document_by_its_header() {
    let registry = registry();
    let kind = registry.identify(&current(1.0, json!([]))).unwrap();
    assert_eq!(kind.id(), Profile::ID.as_str());
    assert_eq!(
        registry
            .identify(&json!({"kind": "steelgum.unknown", "version": 1}))
            .err(),
        Some(HeaderError::UnknownKind("steelgum.unknown".into()))
    );
    assert_eq!(
        registry.identify(&json!({"version": 1})).err(),
        Some(HeaderError::MissingKind)
    );
}

#[test]
fn reports_each_problem_at_its_pointer() {
    let registry = registry();
    let kind = registry.get(Profile::ID.as_str()).unwrap();
    let pointers = |value| -> Vec<String> {
        kind.load(value, &context())
            .unwrap_err()
            .problems
            .into_iter()
            .map(|problem| problem.pointer)
            .collect()
    };
    assert_eq!(
        pointers(json!({"kind": Profile::ID.as_str(), "version": 4})),
        ["/version"]
    );
    assert_eq!(pointers(json!({"walk_speed": 1})), ["/version"]);
    assert_eq!(pointers(json!({"version": 0})), ["/version"]);
    assert_eq!(pointers(json!({"version": 3, "walk_speed": 1})), ["/kind"]);
    assert_eq!(
        pointers(json!({"kind": "steelgum.other", "version": 3})),
        ["/kind"]
    );
    let mut extra = current(40.0, json!([]));
    extra["extra"] = json!(true);
    assert_eq!(pointers(extra), ["/extra", "/walk_speed"]);
    assert_eq!(
        pointers(current(1.0, json!(["a", "b", "a"]))),
        ["/stances/2"]
    );
}

#[test]
fn checks_material_rules_with_pointers() {
    let folder = tempfile::tempdir().unwrap();
    let context = KindContext {
        root: folder.path(),
        document: Path::new("materials.json"),
        named_files: crate::kinds::NamedFiles::Check,
    };
    let kind = engine_kind::<MaterialLibrary>().unwrap();
    let library = |materials| json!({"kind": MaterialLibrary::ID.as_str(), "version": 2, "materials": materials});
    let paint = json!({"id": "paint", "uuid": "01a2421a-2bcd-7f3c-b60b-49c1773f6c31", "name": "Paint", "roughness": 0.5,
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
    textured["textures"] = json!({"normal": "01a2421a-2bcd-7f3c-b60b-49c1773f6c32"});
    let missing = problem(library(json!([textured])));
    assert_eq!(missing.pointer, "/materials/0/textures/normal");

    let typed: MaterialLibrary = load(library(json!([paint])), &context).unwrap();
    assert_eq!(typed.materials[0].id, "paint");
}

/// A kind whose records and references are marked, as kinds will be once
/// their formats carry UUIDs.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Lights {
    kind: String,
    version: u32,
    lights: Vec<Light>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-steelgum-record" = "object"))]
struct Light {
    id: String,
    uuid: String,
    /// The surface material the light tints.
    #[schemars(extend("x-steelgum-ref" = "material"))]
    tints: String,
}

impl EngineKind for Lights {
    const ID: KindId = KindId::new("steelgum.test-lights");
    const VERSION: u32 = 2;
    const LABEL: &'static str = "Test lights";
    const DESCRIPTION: &'static str = "A kind for identity keyword tests.";
    const LOCATION: Location = Location::Declared;
    const SCOPE: Scope = Scope::Authored;
    const UNHEADED: Unheaded = Unheaded::VersionOnly { through: 1 };
    const LAYOUT: TextLayout = TextLayout::Indented;

    fn migrations() -> Vec<Migration> {
        // Version 1 had no record UUIDs. The test writes a stand-in built from
        // the document path, to show that the migration sees its context.
        vec![Migration {
            from: 1,
            upgrade: |value, context| {
                let scope = context.document.to_string_lossy().into_owned();
                let lights = value
                    .get_mut("lights")
                    .and_then(Value::as_array_mut)
                    .ok_or("expected a lights list")?;
                for light in lights {
                    let object = light.as_object_mut().ok_or("expected a light object")?;
                    let label = object
                        .get("id")
                        .and_then(Value::as_str)
                        .ok_or("expected a light id")?;
                    let uuid = format!("{scope}/{label}");
                    object.insert("uuid".into(), json!(uuid));
                }
                Ok(())
            },
        }]
    }

    fn check(&self, _: &KindContext<'_>) -> Vec<Problem> {
        Vec::new()
    }

    fn named_files(&self) -> Vec<crate::kinds::NamedFile> {
        Vec::new()
    }
}

#[test]
fn a_kind_marks_its_records_and_references() {
    let mut registry = KindRegistry::default();
    registry.register::<Lights>().unwrap();
    let kind = registry.get(Lights::ID.as_str()).unwrap();
    let light = &kind.schema()["$defs"]["Light"];
    assert_eq!(light["x-steelgum-record"], "object");
    assert_eq!(light["properties"]["tints"]["x-steelgum-ref"], "material");

    let upgraded = kind
        .upgrade(
            json!({"version": 1, "lights": [{"id": "lamp", "tints": "glass"}]}),
            &context().migration(),
        )
        .unwrap();
    assert_eq!(
        upgraded.value["lights"][0]["uuid"], "profiles/walker.json/lamp",
        "the migration reads the document path from its context"
    );
    let loaded = kind.load(upgraded.value, &context()).unwrap();
    assert_eq!(
        kind.identity_sites(&loaded),
        [
            IdentitySite {
                pointer: "/lights/0".into(),
                role: SiteRole::Record,
                kind: crate::references::IdKind::Object,
            },
            IdentitySite {
                pointer: "/lights/0/tints".into(),
                role: SiteRole::Reference,
                kind: crate::references::IdKind::Material,
            },
        ]
    );
}

#[test]
fn rejects_a_kind_that_marks_an_unknown_record_kind() {
    #[derive(Serialize, Deserialize, JsonSchema)]
    struct Arsenal {
        kind: String,
        version: u32,
        #[schemars(extend("x-steelgum-ref" = "weapon"))]
        primary: String,
    }
    impl EngineKind for Arsenal {
        const ID: KindId = KindId::new("steelgum.test-arsenal");
        const VERSION: u32 = 1;
        const LABEL: &'static str = "Test arsenal";
        const DESCRIPTION: &'static str = "";
        const LOCATION: Location = Location::Declared;
        const SCOPE: Scope = Scope::Authored;
        const UNHEADED: Unheaded = Unheaded::None;
        const LAYOUT: TextLayout = TextLayout::Indented;
        fn check(&self, _: &KindContext<'_>) -> Vec<Problem> {
            Vec::new()
        }

        fn named_files(&self) -> Vec<crate::kinds::NamedFile> {
            Vec::new()
        }
    }
    let error = KindRegistry::default().register::<Arsenal>().unwrap_err();
    assert!(
        error.contains("kind \"steelgum.test-arsenal\" derives a schema Steelgum cannot check")
            && error
                .contains("/properties/primary/x-steelgum-ref: \"weapon\" is not a record kind"),
        "{error}"
    );
}

#[test]
fn the_scene_kind_refuses_a_scene_outside_the_scene_folder() {
    let folder = tempfile::tempdir().unwrap();
    let kind = engine_kind::<crate::SceneDocument>().unwrap();
    let scene: Value = serde_json::from_str(&crate::scene_fixture::upgrade(
        r#"{"version": 1, "objects": []}"#,
        "scenes/room.json",
    ))
    .unwrap();
    let load = |document: &str| {
        let context = KindContext {
            root: folder.path(),
            document: Path::new(document),
            named_files: crate::kinds::NamedFiles::Skip,
        };
        kind.load(scene.clone(), &context)
    };
    assert!(load("scenes/room.json").is_ok());
    assert!(load("scenes/a/b/room.json").is_ok());
    for outside in ["room.json", "levels/room.json", "scenes/../room.json"] {
        let error = load(outside).unwrap_err();
        let message = &error.problems[0].message;
        assert!(
            message.contains("not under scenes/") && message.contains(UPGRADE_COMMAND),
            "{outside}: {message}"
        );
    }
}
