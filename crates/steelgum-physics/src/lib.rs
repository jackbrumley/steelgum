//! Collision queries over authored Steelgum scenes, backed by Rapier.
//!
//! Games ask spatial questions in Steelgum's terms: world positions as arrays
//! and objects by stable ID. Rapier supplies the broad phase and the geometry,
//! and stays behind this boundary so a game never handles Rapier handles.
//! Rapier's `enhanced-determinism` feature keeps results identical across
//! platforms, which headless playtests rely on.
//!
//! It covers static scene boxes, ray queries, character bodies moving
//! through filtered queries (loose debris included), and destructible
//! structures of glued pieces that share the same collider set,
//! so queries see pieces wherever they have moved.
//!
//! Every object has a collider that blocks the collision layers its object
//! blocks, and every query names the one layer it asks about
//! ([`steelgum::CollisionLayer`]): a camera ray stops at a ceiling that
//! blocks `camera` while a character walks through it. Simulated bodies
//! collide only with objects that block `movement`. The layers change in
//! play through [`steelgum::logic::Logic::set_blocks`] and
//! [`SceneColliders::follow`]; this crate has no other notion of solid.

use std::collections::HashMap;

mod character;
mod layers;
#[cfg(test)]
mod layers_cost_tests;
#[cfg(test)]
mod layers_tests;
mod structures;
mod support;
pub use character::{CharacterQueries, ColliderFilter};
pub use structures::{Blast, BrokenBond, ImpulseError, PieceState, STEP_SECONDS};

use rapier3d::math::Rotation;
use rapier3d::prelude::{
    Collider, ColliderBuilder, ColliderHandle, PhysicsWorld, QueryFilter, Ray, Vector,
};
use steelgum::logic::Logic;
use steelgum::{CollisionLayer, Scene, SceneObject};

/// An authored rotation as Rapier's scaled axis, composed in the scene
/// format's order: yaw about Y, then pitch about X, then roll about Z.
fn scaled_axis(rotation: Option<[f32; 3]>) -> Vector {
    // An object without a rotation is not turned.
    let Some(rotation) = rotation else {
        return Vector::ZERO;
    };
    let [pitch, yaw, roll] = rotation.map(f32::to_radians);
    let turn = |axis: Vector, angle: f32| Rotation::from_scaled_axis(axis * angle);
    (turn(Vector::Y, yaw) * turn(Vector::X, pitch) * turn(Vector::Z, roll)).to_scaled_axis()
}

/// A ray's first contact with an authored object.
#[derive(Clone, Debug, PartialEq)]
pub struct RayHit {
    /// The stable ID of the object that was hit.
    pub object_id: String,
    /// Distance from the ray origin along the normalised direction.
    pub distance: f32,
    pub point: [f32; 3],
    /// The unit surface normal at the hit, facing back towards the ray origin.
    /// A ray that starts inside an object reports a zero normal.
    pub normal: [f32; 3],
}

/// Colliders for a set of authored scene objects, queryable by ray.
pub struct SceneColliders {
    world: PhysicsWorld,
    ids: HashMap<ColliderHandle, String>,
    handles: HashMap<String, ColliderHandle>,
    structures: structures::Structures,
}

/// An object ID that has no collider in this set.
#[derive(Debug, PartialEq, Eq)]
pub struct UnknownObject(pub String);

impl std::fmt::Display for UnknownObject {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "object {:?} has no collider", self.0)
    }
}

impl std::error::Error for UnknownObject {}

/// A collider that [`SceneColliders::move_objects`] cannot move.
#[derive(Debug, PartialEq, Eq)]
pub enum MoveError {
    UnknownObject(String),
    /// The object is a simulated structure piece. Push it with an impulse.
    Simulated(String),
}

impl std::fmt::Display for MoveError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownObject(id) => UnknownObject(id.clone()).fmt(formatter),
            Self::Simulated(id) => write!(
                formatter,
                "object {id:?} is a simulated structure piece and moves only by impulses"
            ),
        }
    }
}

impl std::error::Error for MoveError {}

impl SceneColliders {
    /// Colliders for every object in the scene, each blocking the layers
    /// its object blocks. Structure pieces are static here; see
    /// [`Self::with_structures`] to simulate them.
    pub fn new(scene: &Scene) -> Self {
        Self::from_objects(scene.objects())
    }

    fn from_objects<'a>(objects: impl IntoIterator<Item = &'a SceneObject>) -> Self {
        let mut world = PhysicsWorld::new();
        world.integration_parameters.dt = STEP_SECONDS;
        let mut colliders = Self {
            world,
            ids: HashMap::new(),
            handles: HashMap::new(),
            structures: structures::Structures::default(),
        };
        for object in objects {
            let [x, y, z] = object.size.map(|size| size / 2.);
            let collider = layers::blocking(ColliderBuilder::cuboid(x, y, z), object.blocks)
                .translation(Vector::from_array(object.center))
                .rotation(scaled_axis(object.rotation));
            let handle = colliders.world.insert_collider(collider, None);
            colliders.index(handle, &object.id);
        }
        colliders
    }

    /// Name a collider and put it in the broad phase, so queries see it
    /// before the first step.
    fn index(&mut self, handle: ColliderHandle, id: &str) {
        self.ids.insert(handle, id.to_owned());
        self.handles.insert(id.to_owned(), handle);
        self.refresh(handle);
    }

    /// Update the broad phase for one collider without advancing the
    /// simulation, so moving a door never moves a falling piece.
    fn refresh(&mut self, handle: ColliderHandle) {
        let aabb = self.world.colliders[handle].compute_aabb();
        self.world
            .broad_phase
            .set_aabb(&self.world.integration_parameters, handle, aabb);
    }

    /// Move one static object's collider, such as a door that has lifted at
    /// runtime. Queries see the new position at once.
    pub fn move_object(&mut self, id: &str, center: [f32; 3]) -> Result<(), MoveError> {
        self.move_objects([(id, center)])
    }

    /// Move several static objects' colliders. Queries see the new positions
    /// at once, and the simulation does not advance.
    pub fn move_objects<'a>(
        &mut self,
        moves: impl IntoIterator<Item = (&'a str, [f32; 3])>,
    ) -> Result<(), MoveError> {
        for (id, center) in moves {
            let handle = self.static_handle(id)?;
            self.world.colliders[handle].set_translation(Vector::from_array(center));
            self.refresh(handle);
        }
        Ok(())
    }

    /// The handle of a collider that only its owner moves, not the simulation.
    fn static_handle(&self, id: &str) -> Result<ColliderHandle, MoveError> {
        let handle = *self
            .handles
            .get(id)
            .ok_or_else(|| MoveError::UnknownObject(id.to_owned()))?;
        if self.world.colliders[handle].parent().is_some() {
            return Err(MoveError::Simulated(id.to_owned()));
        }
        Ok(handle)
    }

    /// Put the colliders of every object `logic` has moved where it has them
    /// now: movers, so queries see open doors and raised lifts, and objects
    /// the game placed, such as a driven vehicle, with their rotation. Give
    /// every object whose layers the game changed those layers, such as a
    /// door it opened.
    pub fn follow(&mut self, logic: &Logic) -> Result<(), MoveError> {
        for (id, layers) in logic.changed_blocks() {
            let handle = *self
                .handles
                .get(id)
                .ok_or_else(|| MoveError::UnknownObject(id.to_owned()))?;
            layers::set(&mut self.world.colliders[handle], layers);
        }
        for (id, pose) in logic.poses() {
            let handle = self.static_handle(id)?;
            let collider = &mut self.world.colliders[handle];
            collider.set_translation(Vector::from_array(pose.center));
            collider.set_rotation(Rotation::from_scaled_axis(scaled_axis(pose.rotation)));
            self.refresh(handle);
        }
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// Whether the object's collider is a sensor, which nothing touches.
    #[cfg(test)]
    fn is_sensor(&self, id: &str) -> Option<bool> {
        let handle = self.handles.get(id)?;
        Some(self.world.colliders[*handle].is_sensor())
    }

    /// The first object that blocks `layer` along a ray within `max_distance`.
    ///
    /// `skip` names objects the ray passes through, such as the shooter's own
    /// cover. A ray that starts inside an object hits it at distance zero. A
    /// zero or non-finite direction defines no ray and hits nothing.
    pub fn cast_ray(
        &self,
        layer: CollisionLayer,
        origin: [f32; 3],
        direction: [f32; 3],
        max_distance: f32,
        skip: impl Fn(&str) -> bool,
    ) -> Option<RayHit> {
        let ray = ray(origin, direction)?;
        let keep = |handle: ColliderHandle, collider: &Collider| {
            layers::blocks(collider, layer) && !skip(&self.ids[&handle])
        };
        let filter = QueryFilter::default().predicate(&keep);
        let (handle, hit) = self
            .world
            .query_pipeline_with_filter(filter)
            .cast_ray_and_get_normal(&ray, max_distance, true)?;
        Some(self.hit(&ray, handle, hit.time_of_impact, hit.normal))
    }

    /// Every object that blocks `layer` a ray passes through within
    /// `max_distance`, nearest first.
    ///
    /// Penetrating shots use this to spend their budget on each object in turn.
    pub fn ray_hits(
        &self,
        layer: CollisionLayer,
        origin: [f32; 3],
        direction: [f32; 3],
        max_distance: f32,
    ) -> Vec<RayHit> {
        self.ray_hits_with(layer, origin, direction, max_distance, |_| false)
    }

    /// Like [`Self::ray_hits`], passing through the objects `skip` names,
    /// such as fallen actors.
    pub fn ray_hits_with(
        &self,
        layer: CollisionLayer,
        origin: [f32; 3],
        direction: [f32; 3],
        max_distance: f32,
        skip: impl Fn(&str) -> bool,
    ) -> Vec<RayHit> {
        let Some(ray) = ray(origin, direction) else {
            return Vec::new();
        };
        let keep = |handle: ColliderHandle, collider: &Collider| {
            layers::blocks(collider, layer) && !skip(&self.ids[&handle])
        };
        let filter = QueryFilter::default().predicate(&keep);
        let mut hits: Vec<_> = self
            .world
            .query_pipeline_with_filter(filter)
            .intersect_ray(ray, max_distance, true)
            .map(|(handle, _, hit)| self.hit(&ray, handle, hit.time_of_impact, hit.normal))
            .collect();
        // Sort by distance, then ID, so equal distances keep a platform-independent order.
        hits.sort_by(|a, b| {
            a.distance
                .total_cmp(&b.distance)
                .then_with(|| a.object_id.cmp(&b.object_id))
        });
        hits
    }

    fn hit(&self, ray: &Ray, handle: ColliderHandle, distance: f32, normal: Vector) -> RayHit {
        let point = ray.point_at(distance);
        RayHit {
            object_id: self.ids[&handle].clone(),
            distance,
            point: [point.x, point.y, point.z],
            normal: [normal.x, normal.y, normal.z],
        }
    }
}

fn ray(origin: [f32; 3], direction: [f32; 3]) -> Option<Ray> {
    let direction = Vector::from_array(direction);
    let length = direction.length();
    (length.is_finite() && length > f32::EPSILON)
        .then(|| Ray::new(Vector::from_array(origin), direction / length))
}

#[cfg(test)]
mod tests {
    use super::*;
    use steelgum::logic::Pose;

    const SCENE: &str = r#"{"version":1,"objects":[
      {"id":"floor","center":[0,-0.5,0],"size":[40,1,40],"color":[1,1,1],"solid":true},
      {"id":"near-wall","center":[0,1,-5],"size":[4,2,1],"color":[1,1,1],"solid":true},
      {"id":"far-wall","center":[0,1,-10],"size":[4,2,1],"color":[1,1,1],"solid":true},
      {"id":"trigger","center":[0,1,-2],"size":[2,2,2],"color":[1,1,1],"solid":false}
    ]}"#;

    fn colliders() -> SceneColliders {
        SceneColliders::new(&steelgum::scene_fixture::load(SCENE).unwrap())
    }

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4)
    }

    #[test]
    fn a_pitched_roof_collides_along_its_slope() {
        let roof = steelgum::scene_fixture::load(
            r#"{"version":4,"objects":[{"id":"roof","center":[0,2,0],"size":[4,0.2,4],
                "color":[1,1,1],"solid":true,"rotation":[0,0,45]}]}"#,
        )
        .unwrap();
        let hit = SceneColliders::new(&roof)
            .cast_ray(
                CollisionLayer::Projectiles,
                [1., 10., 0.],
                [0., -1., 0.],
                100.,
                |_| false,
            )
            .unwrap();
        // The top face is 0.1 above the centre along the tilted normal.
        let half = std::f32::consts::FRAC_1_SQRT_2;
        let height = 2. + (0.1 + half) / half;
        assert!(close(hit.point, [1., height, 0.]), "{:?}", hit.point);
        assert!(close(hit.normal, [-half, half, 0.]), "{:?}", hit.normal);
    }

    #[test]
    fn builds_a_collider_for_every_object() {
        assert_eq!(colliders().len(), 4);
    }

    #[test]
    fn a_ray_stops_at_the_nearest_blocking_face_and_ignores_pass_through_objects() {
        let hit = colliders()
            .cast_ray(
                CollisionLayer::Projectiles,
                [0., 1., 0.],
                [0., 0., -1.],
                100.,
                |_| false,
            )
            .unwrap();
        assert_eq!(hit.object_id, "near-wall");
        assert!((hit.distance - 4.5).abs() < 1e-4, "{}", hit.distance);
        assert!(close(hit.point, [0., 1., -4.5]));
        assert!(close(hit.normal, [0., 0., 1.]));
    }

    #[test]
    fn skipped_objects_let_the_ray_continue() {
        let hit = colliders()
            .cast_ray(
                CollisionLayer::Projectiles,
                [0., 1., 0.],
                [0., 0., -2.],
                100.,
                |id| id == "near-wall",
            )
            .unwrap();
        assert_eq!(hit.object_id, "far-wall");
        assert!((hit.distance - 9.5).abs() < 1e-4);
    }

    #[test]
    fn range_limits_and_degenerate_directions_hit_nothing() {
        let colliders = colliders();
        assert!(
            colliders
                .cast_ray(
                    CollisionLayer::Projectiles,
                    [0., 1., 0.],
                    [0., 0., -1.],
                    4.,
                    |_| false
                )
                .is_none()
        );
        assert!(
            colliders
                .cast_ray(
                    CollisionLayer::Projectiles,
                    [0., 1., 0.],
                    [0., 0., 0.],
                    100.,
                    |_| false
                )
                .is_none()
        );
        assert!(
            colliders
                .cast_ray(
                    CollisionLayer::Projectiles,
                    [0., 1., 0.],
                    [f32::NAN, 0., -1.],
                    100.,
                    |_| false
                )
                .is_none()
        );
    }

    #[test]
    fn a_ray_starting_inside_an_object_hits_it_at_once() {
        let hit = colliders()
            .cast_ray(
                CollisionLayer::Projectiles,
                [0., 1., -5.],
                [0., 0., -1.],
                100.,
                |_| false,
            )
            .unwrap();
        assert_eq!(hit.object_id, "near-wall");
        assert_eq!(hit.distance, 0.);
    }

    #[test]
    fn ray_hits_lists_every_object_nearest_first() {
        let ids: Vec<_> = colliders()
            .ray_hits(
                CollisionLayer::Projectiles,
                [0., 1., 0.],
                [0., 0., -1.],
                100.,
            )
            .into_iter()
            .map(|hit| hit.object_id)
            .collect();
        assert_eq!(ids, ["near-wall", "far-wall"]);
    }

    #[test]
    fn ray_hits_with_passes_through_skipped_objects() {
        let ids: Vec<_> = colliders()
            .ray_hits_with(
                CollisionLayer::Projectiles,
                [0., 1., 0.],
                [0., 0., -1.],
                100.,
                |id| id == "near-wall",
            )
            .into_iter()
            .map(|hit| hit.object_id)
            .collect();
        assert_eq!(ids, ["far-wall"]);
    }

    #[test]
    fn a_moved_object_is_hit_at_its_new_position() {
        let mut colliders = colliders();
        // Lift the near wall out of the ray's path, as a door opens.
        colliders.move_object("near-wall", [0., 4., -5.]).unwrap();
        let hit = colliders
            .cast_ray(
                CollisionLayer::Projectiles,
                [0., 1., 0.],
                [0., 0., -1.],
                100.,
                |_| false,
            )
            .unwrap();
        assert_eq!(hit.object_id, "far-wall");
        assert_eq!(
            colliders.move_object("missing", [0., 0., 0.]),
            Err(MoveError::UnknownObject("missing".to_owned()))
        );
    }

    #[test]
    fn colliders_follow_a_door_that_scene_logic_opens() {
        let scene = steelgum::scene_fixture::load(
            r#"{"version":6,"objects":[
              {"id":"door","center":[0,1,-5],"size":[4,2,1],"color":[1,1,1],"solid":true,
               "mover":{"kind":"door","axis":"y","distance":3,"speed":30,"easing":"linear"}},
              {"id":"far-wall","center":[0,1,-10],"size":[4,2,1],"color":[1,1,1],"solid":true},
              {"id":"lever","center":[2,1,-1],"size":[0.2,0.5,0.2],"color":[1,1,1],"solid":false,
               "interactable":{"action":"use","prompt":"Open","radius":2},
               "behavior":{"kind":"activate","target":"door","on":"interact"}}
            ]}"#,
        )
        .unwrap();
        let mut colliders = SceneColliders::new(&scene);
        let mut logic = Logic::new(&scene).unwrap();
        let first = |colliders: &SceneColliders| {
            colliders
                .cast_ray(
                    CollisionLayer::Projectiles,
                    [0., 1., 0.],
                    [0., 0., -1.],
                    100.,
                    |_| false,
                )
                .map(|hit| hit.object_id)
        };
        assert_eq!(first(&colliders).as_deref(), Some("door"));
        logic.step(0.02, None, &["lever".to_owned()]);
        colliders.follow(&logic).unwrap();
        // A fifth of the way up, the door still spans the ray's height.
        assert_eq!(first(&colliders).as_deref(), Some("door"));
        logic.step(0.1, None, &[]);
        colliders.follow(&logic).unwrap();
        assert_eq!(first(&colliders).as_deref(), Some("far-wall"));
    }

    #[test]
    fn colliders_follow_an_object_the_game_places() {
        let scene = steelgum::scene_fixture::load(
            r#"{"version":6,"objects":[
              {"id":"rover","center":[0,1,-5],"size":[4,2,1],"color":[1,1,1],"solid":true},
              {"id":"far-wall","center":[0,1,-10],"size":[4,2,1],"color":[1,1,1],"solid":true}
            ]}"#,
        )
        .unwrap();
        let mut colliders = SceneColliders::new(&scene);
        let mut logic = Logic::new(&scene).unwrap();
        let first = |colliders: &SceneColliders, x: f32| {
            colliders
                .cast_ray(
                    CollisionLayer::Projectiles,
                    [x, 1., 0.],
                    [0., 0., -1.],
                    100.,
                    |_| false,
                )
                .map(|hit| (hit.object_id, hit.distance))
        };
        // Driven aside and turned a quarter: 4 m long now runs along Z.
        let pose = Pose {
            center: [10., 1., -5.],
            rotation: Some([0., 90., 0.]),
        };
        logic.place("rover", pose).unwrap();
        colliders.follow(&logic).unwrap();
        assert_eq!(first(&colliders, 0.).unwrap().0, "far-wall");
        let (id, distance) = first(&colliders, 10.).unwrap();
        assert_eq!(id, "rover");
        assert!((distance - 3.).abs() < 1e-4, "{distance}");
        // Its old width no longer stands at the side of the turned box.
        assert_eq!(first(&colliders, 11.).map(|hit| hit.0).as_deref(), None);
    }

    #[test]
    fn a_downward_ray_finds_the_floor() {
        let hit = colliders()
            .cast_ray(
                CollisionLayer::Projectiles,
                [10., 5., 10.],
                [0., -1., 0.],
                100.,
                |_| false,
            )
            .unwrap();
        assert_eq!(hit.object_id, "floor");
        assert!(close(hit.point, [10., 0., 10.]));
        assert!(close(hit.normal, [0., 1., 0.]));
    }
}
