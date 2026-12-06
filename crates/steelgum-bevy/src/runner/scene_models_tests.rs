use std::sync::Arc;

use bevy::asset::AssetPlugin;
use steelgum::Scene;
use steelgum::project::ProjectManifest;

use super::*;
use crate::scene::{SceneAssets, SurfaceMaterials, scene_mesh};

const ROOM: &str = r#"{"version":5,"objects":[
  {"id":"crate","center":[2,0.5,0],"size":[1,1,2],"color":[9,9,9],"solid":true},
  {"id":"wall","center":[0,1,-5],"size":[10,2,1],"color":[200,0,0],"solid":true}
]}"#;

const TRIANGLE: &str = r#"{"parts":[{"positions":[[0,0,0],[1,0,0],[0,1,0]],
    "normals":[[0,0,1],[0,0,1],[0,0,1]],"colors":[[1,1,1,1],[1,1,1,1],[1,1,1,1]],
    "indices":[0,1,2],"roughness":0.5}]}"#;

fn manifest(asset: &str, object: &str) -> String {
    format!(
        r#"{{"version":1,"name":"Test","scene":"scenes/room.json","runner":null,"assets":null,
  "rendering":{{"environment":{{"background":[0,0,0],"ambient_brightness":1,
    "sun_illuminance":1,"sun_from":[0,1,0],"sun_shadows":false}},
    "scenes":[{{"scene":"scenes/room.json","preview_models":[
      {{"asset":"{asset}","objects":["{object}"]}}]}}]}}}}"#
    )
}

fn project(asset: &str, object: &str) -> (tempfile::TempDir, Arc<ProjectRendering>) {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    for (path, text) in [
        ("steelgum.json", manifest(asset, object).as_str()),
        ("scenes/room.json", ROOM),
        ("models/crate.preview.json", TRIANGLE),
    ] {
        std::fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
        std::fs::write(root.join(path), text).unwrap();
    }
    let rendering = ProjectManifest::discover(root)
        .unwrap()
        .unwrap()
        .rendering
        .unwrap();
    (folder, rendering)
}

fn app() -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Mesh>()
        .init_asset::<StandardMaterial>()
        .init_asset::<Image>();
    app
}

/// A game's scene boxes, spawned with `scene_mesh` as runners do.
fn spawn_boxes(world: &mut World, scene: &Scene) {
    let surfaces = SurfaceMaterials::default();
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
                .map(|object| scene_mesh(object, &mut assets, false))
                .collect()
        })
    });
    world.spawn_batch(bundles);
}

/// The part entities of a box's bound model.
fn parts_of(world: &World, entity: Entity) -> Vec<Entity> {
    let root = world.entity(entity).get::<Children>().unwrap()[0];
    world.entity(root).get::<Children>().unwrap().to_vec()
}

fn load_error(asset: &str, object: &str, decode: bool) -> String {
    let (folder, rendering) = project(asset, object);
    let mut app = app();
    match load(app.world_mut(), folder.path(), &rendering, decode) {
        Ok(_) => panic!("{asset} on {object} should not load"),
        Err(problem) => problem,
    }
}

#[test]
fn a_bound_object_draws_its_model_and_keeps_its_box() {
    let (folder, rendering) = project("models/crate.preview.json", "crate");
    let mut app = app();
    let models = load(app.world_mut(), folder.path(), &rendering, true).unwrap();
    let scene = Arc::new(Scene::from_json(ROOM).unwrap());
    app.insert_resource(models)
        .insert_resource(DisplayedScene::new("scenes/room.json", Arc::clone(&scene)));
    add_systems(&mut app);
    spawn_boxes(app.world_mut(), &scene);
    app.update();

    let world = app.world_mut();
    let mut boxes = world.query::<(&SceneMesh, &Transform, Option<&Mesh3d>, Option<&Children>)>();
    let mut drawn = HashMap::new();
    for (mesh, transform, box_mesh, children) in boxes.iter(world) {
        drawn.insert(
            mesh.id.clone(),
            (
                *transform,
                box_mesh.is_some(),
                children.map(|children| children.to_vec()),
            ),
        );
    }
    // The wall is unbound: it draws its box as before.
    let (_, wall_drawn, wall_children) = &drawn["wall"];
    assert!(*wall_drawn && wall_children.is_none());
    // The crate's box keeps its place and size for movers and picking,
    // but no longer draws: its model, one child, does.
    let (crate_box, crate_drawn, crate_children) = &drawn["crate"];
    assert!(!crate_drawn);
    assert_eq!(crate_box.translation, Vec3::new(2., 0.5, 0.));
    assert_eq!(crate_box.scale, Vec3::new(1., 1., 2.));
    let children = crate_children.as_ref().unwrap();
    assert_eq!(children.len(), 1);
    let root = world.entity(children[0]);
    assert!(root.contains::<BoundModelRoot>());
    // At the default bottom-centre anchor, at the model's own scale.
    let local = root.get::<Transform>().unwrap();
    let world_origin = crate_box.mul_transform(*local);
    assert!(
        world_origin
            .translation
            .abs_diff_eq(Vec3::new(2., 0., 0.), 1e-6)
    );
    assert!(world_origin.scale.abs_diff_eq(Vec3::ONE, 1e-6));
    let parts = root.get::<Children>().unwrap();
    assert_eq!(parts.len(), 1);
    assert!(world.entity(parts[0]).contains::<Mesh3d>());

    // A camera region's layers on the box reach the model's parts.
    let crate_entity = world
        .query::<(Entity, &SceneMesh)>()
        .iter(world)
        .find(|(_, mesh)| mesh.id == "crate")
        .unwrap()
        .0;
    world
        .entity_mut(crate_entity)
        .insert(RenderLayers::layer(3));
    app.update();
    let world = app.world_mut();
    let part = world.entity(parts_of(world, crate_entity)[0]);
    assert_eq!(part.get::<RenderLayers>(), Some(&RenderLayers::layer(3)));

    // Drawing the box again, as a scene reload does, replaces the model.
    world.entity_mut(crate_entity).insert(SceneMesh {
        id: "crate".into(),
        rest_y: 0.5,
    });
    app.update();
    let world = app.world_mut();
    let models = world
        .query_filtered::<(), With<BoundModelRoot>>()
        .iter(world)
        .count();
    assert_eq!(models, 1);
}

#[cfg(feature = "character")]
#[test]
fn the_box_stays_the_collider_of_a_bound_object() {
    // Colliders are built from the scene data, which loading and drawing a
    // binding leave alone: the bound crate collides as its authored box.
    let (folder, rendering) = project("models/crate.preview.json", "crate");
    let mut app = app();
    load(app.world_mut(), folder.path(), &rendering, true).unwrap();
    let scene =
        steelgum::scene_links::read_scene(folder.path(), std::path::Path::new("scenes/room.json"))
            .unwrap()
            .scene;
    assert_eq!(steelgum_physics::SceneColliders::solids(&scene).len(), 2);
}

#[test]
fn a_binding_to_a_missing_object_or_file_stops_the_run_with_context() {
    for decode in [true, false] {
        let problem = load_error("models/crate.preview.json", "barrel", decode);
        assert!(
            problem.contains("scenes/room.json") && problem.contains("barrel"),
            "{problem}"
        );
    }
    let problem = load_error("models/gone.preview.json", "crate", true);
    assert!(problem.contains("gone.preview.json"), "{problem}");
    // A rules-only run reads no model file, as it reads no texture.
    let (folder, rendering) = project("models/gone.preview.json", "crate");
    let mut app = app();
    let models = load(app.world_mut(), folder.path(), &rendering, false).unwrap();
    assert!(
        models
            .scene(std::path::Path::new("scenes/room.json"))
            .is_none()
    );
}

#[test]
fn a_model_that_cannot_be_read_names_the_file_and_the_reason() {
    let (folder, rendering) = project("models/crate.preview.json", "crate");
    std::fs::write(folder.path().join("models/crate.preview.json"), "{}").unwrap();
    let mut app = app();
    let Err(problem) = load(app.world_mut(), folder.path(), &rendering, true) else {
        panic!("a broken model should not load");
    };
    assert!(
        problem.contains("models/crate.preview.json") && problem.contains("parts"),
        "{problem}"
    );
}

#[test]
fn a_lens_screen_on_a_bound_object_is_refused_with_the_reason() {
    let (folder, rendering) = project("models/crate.preview.json", "crate");
    let mut app = app();
    let models = load(app.world_mut(), folder.path(), &rendering, true).unwrap();
    check_lens_screens(&models, &[("monitor", "wall")]).unwrap();
    let problem = check_lens_screens(&models, &[("monitor", "crate")]).unwrap_err();
    assert!(
        problem.contains("lens monitor")
            && problem.contains("object crate")
            && problem.contains("models/crate.preview.json")
            && problem.contains("scenes/room.json"),
        "{problem}"
    );
}
