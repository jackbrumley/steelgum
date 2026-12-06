//! Drives the whole reload path in a headless app: file edit, poll,
//! validation, message, and the scene renderer's hook.

use std::time::Duration;

use bevy::asset::AssetPlugin;
use bevy::ecs::message::Messages;

use super::*;
use crate::live_reload::LiveReloadPlugin;

const MANIFEST: &str = r#"{"kind":"steelgum.project","version":2,"uuid":"01900000-0000-7000-8000-000000000000","name":"Test","scene":"2b07fb6b-87fe-5113-a764-17fb82174732","runner":null,"assets":null}"#;

const ROOM: &str = r#"{"version":5,"objects":[
  {"id":"wall","center":[0,1,0],"size":[4,2,0.2],"color":[200,0,0],"solid":true},
  {"id":"crate","center":[3,0.5,0],"size":[1,1,1],"color":[9,9,9],"solid":true,"material":"paint"},
  {"id":"marker","center":[0,0,5],"size":[1,1,1],"color":[0,0,255],"solid":false}
]}"#;

/// `paint` has the UUID the scene migration derives from its label.
const MATERIALS: &str = r#"{"kind":"steelgum.surface-materials","version":2,"materials":[
  {"id":"paint","uuid":"79cf1ecc-9df0-54a6-9178-7516345ac41d","name":"Paint","roughness":0.5,"uv":{"projection":"world_box","tile_size":1}}
]}"#;

/// The room, authored in version 5, at the current version.
fn room() -> String {
    upgrade(ROOM)
}

fn upgrade(legacy: &str) -> String {
    steelgum::scene_fixture::upgrade(legacy, "scenes/room.json")
}

struct Game {
    folder: tempfile::TempDir,
    app: App,
}

impl Game {
    /// A game that spawned its scene with `scene_mesh`, skipping markers, as runners do.
    fn start() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        for (path, text) in [
            ("steelgum.json", MANIFEST.to_owned()),
            ("scenes/room.json", room()),
            ("materials.json", MATERIALS.to_owned()),
        ] {
            std::fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
            std::fs::write(root.join(path), text).unwrap();
        }
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Mesh>()
            .init_asset::<StandardMaterial>()
            .init_asset::<Image>()
            .add_plugins(
                LiveReloadPlugin::new(root)
                    .enabled(true)
                    .poll_every(Duration::ZERO),
            )
            .add_plugins(SceneReloadPlugin);

        let library = Arc::new(MaterialLibrary::load(root).unwrap().unwrap());
        let scene = Arc::new(Scene::from_json(&room()).unwrap());
        let world = app.world_mut();
        let surfaces = world.resource_scope(|_, mut images: Mut<Assets<Image>>| {
            SurfaceMaterials::load(root, library, &mut images).unwrap()
        });
        let cube = world
            .resource_mut::<Assets<Mesh>>()
            .add(Cuboid::new(1., 1., 1.));
        let bundles: Vec<_> = world.resource_scope(|world, mut meshes: Mut<Assets<Mesh>>| {
            world.resource_scope(|_, mut materials: Mut<Assets<StandardMaterial>>| {
                let mut assets = SceneAssets {
                    cube,
                    meshes: &mut meshes,
                    materials: &mut materials,
                    surfaces: &surfaces,
                };
                scene
                    .objects()
                    .iter()
                    .filter(|object| !object.blocks.is_empty())
                    .map(|object| scene_mesh(object, &mut assets, false))
                    .collect()
            })
        });
        world.spawn_batch(bundles);
        world.insert_resource(surfaces);
        world.insert_resource(
            DisplayedScene::new("scenes/room.json", scene)
                .draws(|object| !object.blocks.is_empty()),
        );
        app.update();
        Self { folder, app }
    }

    fn write(&mut self, path: &str, text: &str) {
        std::fs::write(self.folder.path().join(path), text).unwrap();
        self.app.update();
    }

    /// Each drawn object's translation and material, by ID.
    fn drawn(&mut self) -> HashMap<String, (Vec3, StandardMaterial)> {
        let world = self.app.world_mut();
        let mut query =
            world.query::<(&SceneMesh, &Transform, &MeshMaterial3d<StandardMaterial>)>();
        let materials = world.resource::<Assets<StandardMaterial>>();
        query
            .iter(world)
            .map(|(mesh, transform, material)| {
                let material = materials.get(&material.0).unwrap().clone();
                (mesh.id.clone(), (transform.translation, material))
            })
            .collect()
    }

    fn rejections(&self) -> Vec<String> {
        self.app
            .world()
            .resource::<Messages<ReloadRejected>>()
            .iter_current_update_messages()
            .map(|rejected| rejected.reason.clone())
            .collect()
    }
}

#[test]
fn applies_scene_edits_to_the_drawn_meshes() {
    let mut game = Game::start();
    let mut drawn: Vec<String> = game.drawn().into_keys().collect();
    drawn.sort();
    assert_eq!(drawn, ["crate", "wall"]);

    let edited = ROOM
        .replace("[0,1,0]", "[0,1,-2]")
        .replace("[200,0,0]", "[0,200,0]")
        .replace(
            r#"{"id":"marker""#,
            r#"{"id":"post","center":[5,1,0],"size":[0.2,2,0.2],"color":[1,1,1],"solid":true},
  {"id":"marker""#,
        )
        .replace(r#"  {"id":"crate","center":[3,0.5,0],"size":[1,1,1],"color":[9,9,9],"solid":true,"material":"paint"},
"#, "");
    game.write("scenes/room.json", &upgrade(&edited));
    let after = game.drawn();
    let (wall, wall_material) = &after["wall"];
    assert_eq!(*wall, Vec3::new(0., 1., -2.));
    assert_eq!(wall_material.base_color, Color::srgb_u8(0, 200, 0));
    assert!(after.contains_key("post"), "new blocking objects are drawn");
    assert!(!after.contains_key("crate"), "deleted objects disappear");
    assert!(
        !after.contains_key("marker"),
        "the game's draw rule still applies"
    );
    assert_eq!(
        game.app
            .world()
            .resource::<DisplayedScene>()
            .scene()
            .objects()
            .len(),
        3
    );
}

#[test]
fn keeps_the_last_valid_scene_when_an_edit_is_rejected() {
    let mut game = Game::start();
    let before = game.drawn()["wall"].0;
    game.write(
        "scenes/room.json",
        &upgrade(
            &ROOM
                .replace("[0,1,0]", "[9,9,9]")
                .replace("\"paint\"", "\"marble\""),
        ),
    );
    let rejections = game.rejections();
    assert!(
        rejections
            .iter()
            .any(|reason| reason.contains("\"crate\" uses material")),
        "{rejections:?}"
    );
    assert_eq!(game.drawn()["wall"].0, before);
}

#[test]
fn redraws_objects_when_their_material_changes() {
    let mut game = Game::start();
    assert_eq!(game.drawn()["crate"].1.perceptual_roughness, 0.5);
    game.write("materials.json", &MATERIALS.replace("0.5", "0.9"));
    assert_eq!(game.drawn()["crate"].1.perceptual_roughness, 0.9);
    assert_eq!(game.drawn()["wall"].1.base_color, Color::srgb_u8(200, 0, 0));

    game.write("materials.json", &MATERIALS.replace("0.5", "2"));
    let rejections = game.rejections();
    assert!(
        rejections
            .iter()
            .any(|reason| reason.contains("/materials/0/roughness")),
        "{rejections:?}"
    );
    assert_eq!(game.drawn()["crate"].1.perceptual_roughness, 0.9);
}
